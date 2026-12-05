fn should_retry_password_auth(result: &client::AuthResult) -> bool {
    matches!(
        result,
        client::AuthResult::Failure {
            partial_success: false,
            ..
        }
    )
}

enum PasswordFallbackOutcome {
    NotAuthenticated,
    Authenticated { password_confirmed: bool },
}

async fn try_password_as_keyboard_interactive(
    handle: &mut client::Handle<NativeClientHandler>,
    config: &SshConfig,
    password: &str,
    password_result: &client::AuthResult,
    prompt_handler: Option<&dyn SshPromptHandler>,
    audit: &mut AuthenticationAudit,
) -> Result<PasswordFallbackOutcome, SshTransportError> {
    let client::AuthResult::Failure {
        partial_success: false,
        remaining_methods,
    } = password_result
    else {
        return Ok(PasswordFallbackOutcome::NotAuthenticated);
    };
    if !remaining_methods.contains(&MethodKind::KeyboardInteractive)
        || remaining_methods.contains(&MethodKind::Password)
    {
        return Ok(PasswordFallbackOutcome::NotAuthenticated);
    }
    tracing::debug!("SSH attempting password-as-keyboard-interactive fallback");

    let mut password_prompt_consumed = false;
    let mut response = audit
        .interactive("start", async {
            tokio::time::timeout(
                AUTH_NETWORK_TIMEOUT,
                handle.authenticate_keyboard_interactive_start(
                    config.username.clone(),
                    None::<String>,
                ),
            )
            .await
            .map_err(|_| {
                SshTransportError::AuthenticationFailed(
                    "keyboard-interactive password fallback timed out".to_string(),
                )
            })?
            .map_err(|error| {
                SshTransportError::AuthenticationFailed(format!(
                    "keyboard-interactive password fallback failed: {error}"
                ))
            })
        })
        .await?;

    for _ in 0..MAX_PASSWORD_KBI_FALLBACK_ROUNDS {
        match response {
            client::KeyboardInteractiveAuthResponse::Success => {
                return Ok(PasswordFallbackOutcome::Authenticated {
                    password_confirmed: password_prompt_consumed,
                });
            }
            client::KeyboardInteractiveAuthResponse::Failure { .. } => {
                return Ok(PasswordFallbackOutcome::NotAuthenticated);
            }
            client::KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                tracing::debug!(
                    prompt_count = prompts.len(),
                    has_name = !name.trim().is_empty(),
                    has_instructions = !instructions.trim().is_empty(),
                    "SSH keyboard-interactive password fallback prompt received"
                );
                let replies = if prompts.is_empty() {
                    Vec::new()
                } else if !password_prompt_consumed
                    && prompts.len() == 1
                    && !prompts[0].echo
                    && prompt_looks_like_password(&prompts[0].prompt)
                    && !totp::matches_bound_prompt(config.totp.as_ref(), &prompts[0].prompt).await
                {
                    password_prompt_consumed = true;
                    vec![password.to_string()]
                } else {
                    let Some(prompt_handler) = prompt_handler else {
                        return Ok(PasswordFallbackOutcome::NotAuthenticated);
                    };
                    let authenticated = continue_keyboard_interactive_flow(
                        handle,
                        prompt_handler,
                        client::KeyboardInteractiveAuthResponse::InfoRequest {
                            name,
                            instructions,
                            prompts,
                        },
                        false,
                        audit,
                    )
                    .await?;
                    // Further user answers can replace a rejected password; success alone cannot confirm it.
                    return Ok(if authenticated {
                        PasswordFallbackOutcome::Authenticated {
                            password_confirmed: false,
                        }
                    } else {
                        PasswordFallbackOutcome::NotAuthenticated
                    });
                };
                response = audit
                    .interactive("response", async {
                        tokio::time::timeout(
                            AUTH_NETWORK_TIMEOUT,
                            handle.authenticate_keyboard_interactive_respond(replies),
                        )
                        .await
                        .map_err(|_| {
                            SshTransportError::AuthenticationFailed(
                                "keyboard-interactive password fallback response timed out"
                                    .to_string(),
                            )
                        })?
                        .map_err(|error| {
                            SshTransportError::AuthenticationFailed(format!(
                                "keyboard-interactive password fallback response failed: {error}"
                            ))
                        })
                    })
                    .await?;
            }
        }
    }
    Ok(PasswordFallbackOutcome::NotAuthenticated)
}

async fn authenticate_keyboard_interactive(
    handle: &mut client::Handle<NativeClientHandler>,
    username: &str,
    prompt_handler: Option<&dyn SshPromptHandler>,
    audit: &mut AuthenticationAudit,
) -> Result<client::AuthResult, SshTransportError> {
    let Some(prompt_handler) = prompt_handler else {
        return Err(SshTransportError::UnsupportedAuth(
            "keyboard-interactive requires a native prompt flow",
        ));
    };
    let response = audit
        .interactive("start", async {
            tokio::time::timeout(
                AUTH_NETWORK_TIMEOUT,
                handle.authenticate_keyboard_interactive_start(username, None::<String>),
            )
            .await
            .map_err(|_| {
                SshTransportError::AuthenticationFailed(
                    "keyboard-interactive authentication timed out".to_string(),
                )
            })?
            .map_err(|error| {
                SshTransportError::AuthenticationFailed(format!(
                    "keyboard-interactive authentication start failed: {error}"
                ))
            })
        })
        .await?;
    let success =
        continue_keyboard_interactive_flow(handle, prompt_handler, response, false, audit).await?;
    Ok(if success {
        client::AuthResult::Success
    } else {
        client::AuthResult::Failure {
            remaining_methods: russh::MethodSet::empty(),
            partial_success: false,
        }
    })
}

async fn try_keyboard_interactive_chain(
    handle: &mut client::Handle<NativeClientHandler>,
    username: &str,
    auth_result: &client::AuthResult,
    prompt_handler: Option<&dyn SshPromptHandler>,
    audit: &mut AuthenticationAudit,
) -> Result<bool, SshTransportError> {
    let client::AuthResult::Failure {
        partial_success: true,
        remaining_methods,
    } = auth_result
    else {
        return Ok(false);
    };
    if !remaining_methods.contains(&MethodKind::KeyboardInteractive) {
        return Ok(false);
    }
    let Some(prompt_handler) = prompt_handler else {
        return Ok(false);
    };
    tracing::debug!("SSH chained keyboard-interactive authentication starting");
    let response = audit
        .interactive("start", async {
            auth_network_request(
                handle.authenticate_keyboard_interactive_start(username, None::<String>),
            )
            .await?
            .map_err(|error| {
                SshTransportError::AuthenticationFailed(format!(
                    "keyboard-interactive chained authentication start failed: {error}"
                ))
            })
        })
        .await?;
    continue_keyboard_interactive_flow(handle, prompt_handler, response, true, audit).await
}

async fn continue_keyboard_interactive_flow(
    handle: &mut client::Handle<NativeClientHandler>,
    prompt_handler: &dyn SshPromptHandler,
    mut response: client::KeyboardInteractiveAuthResponse,
    chained: bool,
    audit: &mut AuthenticationAudit,
) -> Result<bool, SshTransportError> {
    loop {
        match response {
            client::KeyboardInteractiveAuthResponse::Success => return Ok(true),
            client::KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            client::KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                tracing::debug!(
                    prompt_count = prompts.len(),
                    has_name = !name.trim().is_empty(),
                    has_instructions = !instructions.trim().is_empty(),
                    chained,
                    "SSH keyboard-interactive prompt received"
                );
                let request = KeyboardInteractivePromptRequest {
                    flow_id: uuid::Uuid::new_v4().to_string(),
                    name,
                    instructions,
                    prompts: prompts
                        .into_iter()
                        .map(|prompt| KeyboardInteractivePrompt {
                            prompt: prompt.prompt,
                            echo: prompt.echo,
                        })
                        .collect(),
                    chained,
                };
                let replies = audit
                    .prompt(prompt_handler, request, Some(KBI_USER_PROMPT_TIMEOUT))
                    .await
                    .map_err(|error| SshTransportError::AuthenticationFailed(error.to_string()))?;
                response = audit
                    .interactive("response", async {
                        tokio::time::timeout(
                            AUTH_NETWORK_TIMEOUT,
                            handle.authenticate_keyboard_interactive_respond(replies),
                        )
                        .await
                        .map_err(|_| {
                            SshTransportError::AuthenticationFailed(
                                "keyboard-interactive response timed out".to_string(),
                            )
                        })?
                        .map_err(|error| {
                            SshTransportError::AuthenticationFailed(format!(
                                "keyboard-interactive response failed: {error}"
                            ))
                        })
                    })
                    .await?;
            }
        }
    }
}

fn prompt_looks_like_password(prompt: &str) -> bool {
    let normalized = prompt.trim().to_ascii_lowercase();
    normalized.contains("password") || prompt.contains("密码")
}

fn authentication_failure_message(result: &client::AuthResult) -> String {
    match result {
        client::AuthResult::Success => "authentication succeeded".to_string(),
        client::AuthResult::Failure {
            remaining_methods,
            partial_success,
        } => {
            let methods = remaining_methods
                .iter()
                .map(|method| String::from(<&str>::from(method)))
                .collect::<Vec<_>>()
                .join(", ");
            if methods.is_empty() {
                format!("rejected by server; partial_success={partial_success}")
            } else {
                format!(
                    "rejected by server; remaining methods: {methods}; partial_success={partial_success}"
                )
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PrivateKeyAuthErrorKind {
    MissingPassphrase,
    InvalidPassphrase,
    InvalidSecurityKey,
    UnsupportedDsaKey,
    UnsupportedFormat,
    Other,
}

fn private_key_text_looks_encrypted(private_key: &str) -> bool {
    private_key.contains("ENCRYPTED")
        || private_key.contains("Proc-Type: 4,ENCRYPTED")
        || private_key.contains("bcrypt")
}

fn private_key_text_looks_hardware_key(private_key: &str) -> bool {
    private_key.contains("sk-ecdsa-sha2-nistp256")
        || private_key.contains("sk-ssh-ed25519")
        || private_key.contains("id_ecdsa_sk")
        || private_key.contains("id_ed25519_sk")
}

fn private_key_text_looks_dsa(private_key: &str) -> bool {
    private_key.contains("-----BEGIN DSA PRIVATE KEY-----")
        || private_key.contains("ssh-dss")
        || private_key.contains("id_dsa")
}

fn private_key_error_is_passphrase_related(error: &russh::keys::Error) -> bool {
    let normalized = error.to_string().to_ascii_lowercase();
    normalized.contains("decrypt")
        || normalized.contains("password")
        || normalized.contains("passphrase")
        || normalized.contains("encrypted")
        || normalized.contains("bcrypt")
        || normalized.contains("kdf")
        || normalized.contains("crypto")
        || normalized.contains("cryptographic")
}

fn classify_private_key_decode_error(
    private_key: &str,
    error: &russh::keys::Error,
    passphrase_supplied: bool,
) -> PrivateKeyAuthErrorKind {
    if private_key_text_looks_hardware_key(private_key) {
        return PrivateKeyAuthErrorKind::InvalidSecurityKey;
    }
    if private_key_text_looks_dsa(private_key) {
        return PrivateKeyAuthErrorKind::UnsupportedDsaKey;
    }
    if private_key_error_is_passphrase_related(error)
        || private_key_text_looks_encrypted(private_key)
    {
        return if passphrase_supplied {
            PrivateKeyAuthErrorKind::InvalidPassphrase
        } else {
            PrivateKeyAuthErrorKind::MissingPassphrase
        };
    }

    let normalized = error.to_string().to_ascii_lowercase();
    if normalized.contains("unsupported")
        || normalized.contains("unknown")
        || normalized.contains("could not read key")
    {
        PrivateKeyAuthErrorKind::UnsupportedFormat
    } else {
        PrivateKeyAuthErrorKind::Other
    }
}

fn private_key_auth_error_message(kind: PrivateKeyAuthErrorKind, fallback: String) -> String {
    match kind {
        PrivateKeyAuthErrorKind::MissingPassphrase => "SSH key requires a passphrase".to_string(),
        PrivateKeyAuthErrorKind::InvalidPassphrase => "Invalid SSH key passphrase".to_string(),
        PrivateKeyAuthErrorKind::InvalidSecurityKey => "Invalid FIDO/security-key SSH private key".to_string(),
        PrivateKeyAuthErrorKind::UnsupportedDsaKey => {
            "DSA SSH private keys are deprecated and are not supported for direct private-key authentication".to_string()
        }
        PrivateKeyAuthErrorKind::UnsupportedFormat => {
            "Unsupported SSH private key format".to_string()
        }
        PrivateKeyAuthErrorKind::Other => fallback,
    }
}

fn private_key_auth_error_is_missing_passphrase(error: &SshTransportError) -> bool {
    error.to_string().contains(&private_key_auth_error_message(
        PrivateKeyAuthErrorKind::MissingPassphrase,
        String::new(),
    ))
}

fn decode_private_key_for_auth(
    private_key: &str,
    passphrase: Option<&str>,
) -> Result<PrivateKey, SshTransportError> {
    let passphrase_supplied = passphrase.is_some_and(|value| !value.is_empty());
    // Xshell omits the empty comment string from unencrypted Ed25519 exports.
    // Normalize that exact structure before the strict parser reports the file
    // as an unsupported private-key format.
    let repaired = oxideterm_connections::repair_xshell_openssh_ed25519_private_key(private_key);
    let private_key = repaired
        .as_deref()
        .map(String::as_str)
        .unwrap_or(private_key);
    let key = russh::keys::decode_secret_key(private_key, passphrase).map_err(|error| {
        let kind = classify_private_key_decode_error(private_key, &error, passphrase_supplied);
        SshTransportError::AuthenticationFailed(private_key_auth_error_message(
            kind,
            error.to_string(),
        ))
    })?;
    Ok(key)
}

fn load_secret_key_for_auth(
    key_path: &PathBuf,
    passphrase: Option<&str>,
) -> Result<PrivateKey, SshTransportError> {
    // Private key material is auth-only secret data. Keep the file buffer in a
    // zeroizing wrapper and return only the parsed key or a redacted reason.
    let private_key = Zeroizing::new(std::fs::read_to_string(key_path).map_err(|error| {
        SshTransportError::AuthenticationFailed(format!("failed to read SSH key: {error}"))
    })?);
    decode_private_key_for_auth(&private_key, passphrase)
}

fn load_private_key_material(
    key_path: &str,
    passphrase: Option<&str>,
) -> Result<Arc<PrivateKey>, SshTransportError> {
    let key = if key_path.trim().is_empty() {
        load_first_available_default_key(passphrase)?
    } else {
        let key_path = expand_tilde_path(key_path);
        load_secret_key_for_auth(&key_path, passphrase)?
    };
    Ok(Arc::new(key))
}

fn load_private_key_from_memory(
    private_key: &str,
    passphrase: Option<&str>,
) -> Result<Arc<PrivateKey>, SshTransportError> {
    let key = decode_private_key_for_auth(private_key, passphrase)?;
    Ok(Arc::new(key))
}

fn load_certificate_auth_material(
    key_path: &str,
    cert_path: &str,
    passphrase: Option<&str>,
) -> Result<(Arc<PrivateKey>, Certificate), SshTransportError> {
    let key = load_private_key_material(key_path, passphrase)?;
    let cert_path = expand_tilde_path(cert_path);
    let cert = load_openssh_certificate(&cert_path)
        .map_err(|error| SshTransportError::AuthenticationFailed(error.to_string()))?;
    Ok((key, cert))
}

async fn auth_network_request<T>(request: impl Future<Output = T>) -> Result<T, SshTransportError> {
    timeout(AUTH_NETWORK_TIMEOUT, request)
        .await
        .map_err(|_| SshTransportError::Timeout)
}

async fn resolve_server_rsa_preference(
    handle: &client::Handle<NativeClientHandler>,
) -> Result<Option<Option<HashAlg>>, SshTransportError> {
    Ok(auth_network_request(handle.best_supported_rsa_hash())
        .await?
        .ok()
        .flatten())
}

fn auth_algorithm_attempt_order(
    is_rsa: bool,
    server_preference: Option<Option<HashAlg>>,
    legacy_compatibility: bool,
) -> Vec<Option<HashAlg>> {
    if !is_rsa {
        return vec![None];
    }

    match server_preference {
        Some(None) => vec![None],
        Some(Some(preferred_hash)) => {
            let mut algorithms = vec![Some(preferred_hash)];
            algorithms.extend(
                RSA_AUTH_ALGORITHMS
                    .iter()
                    .copied()
                    .filter(|candidate| *candidate != Some(preferred_hash)),
            );
            algorithms
        }
        // When a legacy server omits RFC 8308 server-sig-algs, try legacy ssh-rsa
        // first so strict MaxAuthTries limits are not exhausted on RSA-SHA2 probes.
        None if legacy_compatibility => vec![None, Some(HashAlg::Sha256), Some(HashAlg::Sha512)],
        None => RSA_AUTH_ALGORITHMS.to_vec(),
    }
}

fn server_allows_more_publickey_attempts(result: &client::AuthResult) -> bool {
    matches!(
        result,
        client::AuthResult::Failure {
            remaining_methods,
            ..
        } if remaining_methods.contains(&MethodKind::PublicKey)
    )
}

async fn authenticate_publickey_best_algo(
    handle: &mut client::Handle<NativeClientHandler>,
    username: &str,
    key: Arc<PrivateKey>,
    legacy_compatibility: bool,
    prompt_handler: Option<&dyn SshPromptHandler>,
    audit: &mut AuthenticationAudit,
) -> Result<client::AuthResult, SshTransportError> {
    if matches!(
        key.key_data(),
        KeypairData::SkEd25519(_) | KeypairData::SkEcdsaSha2NistP256(_)
    ) {
        let public_key = key.public_key().clone();
        let signer = SecurityKeySigner::new(key, prompt_handler).await?;
        return audit
            .authenticate(
                "security-key",
                Some(public_key.algorithm().as_str()),
                authenticate_with_interactive_signer(
                    handle,
                    username,
                    public_key.into(),
                    None,
                    signer,
                ),
            )
            .await
            .map_err(Into::into);
    }
    let algorithms = auth_algorithm_attempt_order(
        matches!(key.algorithm(), Algorithm::Rsa { .. }),
        resolve_server_rsa_preference(handle).await?,
        legacy_compatibility,
    );
    let mut last_result = None;

    for hash_alg in algorithms {
        tracing::debug!(
            key_algorithm = key.algorithm().to_string(),
            rsa_hash_algorithm = ?hash_alg,
            "SSH public-key authentication attempt"
        );
        let result = audit
            .authenticate("publickey", Some(key.algorithm().as_str()), async {
                auth_network_request(handle.authenticate_publickey(
                    username,
                    PrivateKeyWithHashAlg::new(Arc::clone(&key), hash_alg),
                ))
                .await?
                .map_err(|error| SshTransportError::AuthenticationFailed(error.to_string()))
            })
            .await?;
        if result.success() || !server_allows_more_publickey_attempts(&result) {
            return Ok(result);
        }
        last_result = Some(result);
    }

    Ok(last_result.unwrap_or_else(|| client::AuthResult::Failure {
        remaining_methods: russh::MethodSet::empty(),
        partial_success: false,
    }))
}

async fn authenticate_certificate_best_algo(
    handle: &mut client::Handle<NativeClientHandler>,
    username: &str,
    key: Arc<PrivateKey>,
    cert: Certificate,
    legacy_compatibility: bool,
    prompt_handler: Option<&dyn SshPromptHandler>,
    audit: &mut AuthenticationAudit,
) -> Result<client::AuthResult, SshTransportError> {
    if matches!(
        key.key_data(),
        KeypairData::SkEd25519(_) | KeypairData::SkEcdsaSha2NistP256(_)
    ) {
        let signer = SecurityKeySigner::new(key, prompt_handler).await?;
        return audit
            .authenticate(
                "security-key-certificate",
                Some(cert.algorithm().as_str()),
                authenticate_with_interactive_signer(handle, username, cert.into(), None, signer),
            )
            .await
            .map_err(Into::into);
    }
    let algorithms = auth_algorithm_attempt_order(
        matches!(cert.algorithm(), Algorithm::Rsa { .. }),
        resolve_server_rsa_preference(handle).await?,
        legacy_compatibility,
    );
    let mut signer = LocalKeySigner::new(key);
    let mut last_result = None;

    for hash_alg in algorithms {
        tracing::debug!(
            certificate_algorithm = cert.algorithm().to_string(),
            rsa_hash_algorithm = ?hash_alg,
            "SSH certificate authentication attempt"
        );
        let result = audit
            .authenticate("certificate", Some(cert.algorithm().as_str()), async {
                auth_network_request(handle.authenticate_certificate_with(
                    username,
                    cert.clone(),
                    hash_alg,
                    &mut signer,
                ))
                .await?
                .map_err(|error| {
                    SshTransportError::AuthenticationFailed(format!(
                        "certificate authentication failed: {error}"
                    ))
                })
            })
            .await?;
        if result.success() || !server_allows_more_publickey_attempts(&result) {
            return Ok(result);
        }
        last_result = Some(result);
    }

    Ok(last_result.unwrap_or_else(|| client::AuthResult::Failure {
        remaining_methods: russh::MethodSet::empty(),
        partial_success: false,
    }))
}

fn sign_auth_payload_with_hash_alg(
    key: &PrivateKey,
    hash_alg: Option<HashAlg>,
    mut data: Vec<u8>,
) -> Result<Vec<u8>, LocalSignerError> {
    let signature = match key.key_data() {
        KeypairData::Rsa(rsa_keypair) => {
            SignatureSigner::try_sign(&(rsa_keypair, hash_alg), data.as_slice())
                .map_err(|error| LocalSignerError::Sign(error.to_string()))?
        }
        keypair => SignatureSigner::try_sign(keypair, data.as_slice())
            .map_err(|error| LocalSignerError::Sign(error.to_string()))?,
    };

    let mut encoded_signature = Vec::new();
    signature
        .encode(&mut encoded_signature)
        .map_err(|error| LocalSignerError::Sign(error.to_string()))?;
    encoded_signature
        .encode(&mut data)
        .map_err(|error| LocalSignerError::Sign(error.to_string()))?;
    Ok(data)
}

struct AgentAuthenticationAttempt {
    result: Option<client::AuthResult>,
    offered_public_keys: HashSet<String>,
    failure_reason: Option<String>,
}

async fn authenticate_agent(
    handle: &mut client::Handle<NativeClientHandler>,
    config: &SshConfig,
    audit: &mut AuthenticationAudit,
) -> Result<AgentAuthenticationAttempt, SshTransportError> {
    let mut offered_public_keys = HashSet::new();
    let mut agent = match connect_agent_client(config.identity_agent.as_deref()).await {
        Ok(agent) => agent,
        Err(_) => {
            return Ok(AgentAuthenticationAttempt {
                result: None,
                offered_public_keys,
                failure_reason: Some("SSH agent is unavailable".to_string()),
            });
        }
    };
    let identities = match agent.request_identities().await {
        Ok(identities) => identities,
        Err(_) => {
            return Ok(AgentAuthenticationAttempt {
                result: None,
                offered_public_keys,
                failure_reason: Some("SSH agent identities could not be read".to_string()),
            });
        }
    };
    if identities.is_empty() {
        return Ok(AgentAuthenticationAttempt {
            result: None,
            offered_public_keys,
            failure_reason: Some("SSH agent has no identities".to_string()),
        });
    }
    tracing::debug!(
        identity_count = identities.len(),
        "SSH agent identities loaded"
    );

    let server_rsa_preference = resolve_server_rsa_preference(handle).await?;
    let rsa_algorithms =
        auth_algorithm_attempt_order(true, server_rsa_preference, config.legacy_ssh_compatibility);
    let mut last_result = None;
    let mut failure_reason = None;
    let mut publickey_exhausted = false;
    // Give every identity a chance before RSA compatibility retries consume
    // the server's authentication budget on a rejected key.
    for (algorithm_round, rsa_hash_alg) in rsa_algorithms.into_iter().enumerate() {
        for (identity_index, identity) in identities.iter().enumerate() {
            let public_key = identity.public_key().into_owned();
            let hash_alg = if matches!(public_key.algorithm(), Algorithm::Rsa { .. }) {
                rsa_hash_alg
            } else if algorithm_round == 0 {
                None
            } else {
                continue;
            };
            if matches!(identity, AgentIdentity::PublicKey { .. }) {
                // A certificate and its underlying public key are distinct SSH
                // identities. Keep the plain key eligible for disk fallback when
                // the agent only offered the certificate form.
                offered_public_keys.insert(public_key.public_key_base64());
            }
            tracing::debug!(
                identity_index,
                key_algorithm = public_key.algorithm().to_string(),
                rsa_hash_algorithm = ?hash_alg,
                "SSH agent authentication attempt"
            );
            let result = audit
                .authenticate(
                    "agent",
                    Some(public_key.algorithm().as_str()),
                    authenticate_with_interactive_signer(
                        handle,
                        &config.username,
                        identity.clone(),
                        hash_alg,
                        AgentSigner { agent: &mut agent },
                    ),
                )
                .await;
            match result {
                Ok(result) if result.success() => {
                    return Ok(AgentAuthenticationAttempt {
                        result: Some(client::AuthResult::Success),
                        offered_public_keys,
                        failure_reason: None,
                    });
                }
                Ok(result) => {
                    if !server_allows_more_publickey_attempts(&result) {
                        publickey_exhausted = true;
                    }
                    last_result = Some(result);
                    if publickey_exhausted {
                        break;
                    }
                }
                Err(SignedAuthError::Timeout) => return Err(SshTransportError::Timeout),
                Err(SignedAuthError::Signer(AgentAuthError::Send(_))) => {
                    failure_reason = Some("SSH agent communication failed".to_string());
                    publickey_exhausted = true;
                    break;
                }
                Err(SignedAuthError::Signer(AgentAuthError::Key(_))) => {
                    failure_reason = Some("SSH agent could not sign with an identity".to_string());
                }
            }
        }

        if publickey_exhausted {
            break;
        }
    }

    Ok(AgentAuthenticationAttempt {
        result: last_result,
        offered_public_keys,
        failure_reason: failure_reason
            .or_else(|| Some("No agent key was accepted by the server".to_string())),
    })
}

async fn connect_agent_client(
    configured_endpoint: Option<&str>,
) -> Result<NativeAgentClient, String> {
    let endpoint = resolve_ssh_agent_endpoint(configured_endpoint)?;
    #[cfg(unix)]
    {
        let SshAgentEndpoint::UnixSocket(socket_path) = endpoint;
        AgentClient::connect_uds(socket_path)
            .await
            .map(|agent| agent.dynamic())
            .map_err(|_| "Failed to connect to the configured SSH Agent".to_string())
    }

    #[cfg(windows)]
    {
        let SshAgentEndpoint::WindowsNamedPipe(pipe_name) = endpoint;
        AgentClient::connect_named_pipe(pipe_name)
            .await
            .map(|agent| agent.dynamic())
            .map_err(|_| "Failed to connect to SSH Agent via named pipe".to_string())
    }

    #[cfg(not(any(unix, windows)))]
    {
        Err("SSH Agent is not supported on this platform".to_string())
    }
}

#[cfg(test)]
mod private_key_auth_error_tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    use rand10::{rand_core::UnwrapErr, rngs::SysRng};
    use russh::keys::PublicKeyBase64;
    use russh::keys::ssh_key::LineEnding;

    const OPENSSH_PRIVATE_KEY_HEADER: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
    const OPENSSH_PRIVATE_KEY_FOOTER: &str = "-----END OPENSSH PRIVATE KEY-----";
    const OPENSSH_KEY_MAGIC: &[u8] = b"openssh-key-v1\0";
    const OPENSSH_BLOCK_SIZE: usize = 8;
    const OPENSSH_PADDING: [u8; OPENSSH_BLOCK_SIZE] = [1, 2, 3, 4, 5, 6, 7, 8];

    fn fixture_read_u32(bytes: &[u8], offset: &mut usize) -> u32 {
        let value = u32::from_be_bytes(
            bytes[*offset..*offset + 4]
                .try_into()
                .expect("fixture integer"),
        );
        *offset += 4;
        value
    }

    fn fixture_read_string<'a>(bytes: &'a [u8], offset: &mut usize) -> &'a [u8] {
        let len = usize::try_from(fixture_read_u32(bytes, offset)).expect("fixture length");
        let value = &bytes[*offset..*offset + len];
        *offset += len;
        value
    }

    fn xshell_malformed_ed25519_key_text() -> (String, Vec<u8>) {
        let mut rng = UnwrapErr(SysRng);
        let key = PrivateKey::random(&mut rng, Algorithm::Ed25519).unwrap();
        let public_key = key.public_key().public_key_bytes();
        let valid = key.to_openssh(LineEnding::LF).unwrap().to_string();
        let body = valid
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect::<String>();
        let raw = BASE64.decode(body).unwrap();

        let mut offset = OPENSSH_KEY_MAGIC.len();
        let _cipher = fixture_read_string(&raw, &mut offset);
        let _kdf = fixture_read_string(&raw, &mut offset);
        let _kdf_options = fixture_read_string(&raw, &mut offset);
        assert_eq!(fixture_read_u32(&raw, &mut offset), 1);
        let _outer_public = fixture_read_string(&raw, &mut offset);
        let private_length_offset = offset;
        let private_length =
            usize::try_from(fixture_read_u32(&raw, &mut offset)).expect("fixture private length");
        let private = &raw[offset..offset + private_length];

        let mut private_offset = 0;
        let _ = fixture_read_u32(private, &mut private_offset);
        let _ = fixture_read_u32(private, &mut private_offset);
        let _ = fixture_read_string(private, &mut private_offset);
        let _ = fixture_read_string(private, &mut private_offset);
        let _ = fixture_read_string(private, &mut private_offset);
        assert_eq!(
            fixture_read_u32(private, &mut private_offset),
            0,
            "fixture comment must be empty"
        );
        assert_eq!(
            &private[private_offset..],
            &OPENSSH_PADDING
                [..OPENSSH_BLOCK_SIZE - (private_offset % OPENSSH_BLOCK_SIZE)]
        );

        // Xshell omits the four-byte empty comment field and repads the section.
        let mut malformed_private = private[..private_offset - 4].to_vec();
        let padding_len = OPENSSH_BLOCK_SIZE - (malformed_private.len() % OPENSSH_BLOCK_SIZE);
        malformed_private.extend_from_slice(&OPENSSH_PADDING[..padding_len]);
        let mut malformed_raw = raw[..private_length_offset].to_vec();
        malformed_raw.extend_from_slice(
            &u32::try_from(malformed_private.len())
                .expect("malformed private length")
                .to_be_bytes(),
        );
        malformed_raw.extend_from_slice(&malformed_private);

        let encoded = BASE64.encode(malformed_raw);
        let mut text = String::new();
        text.push_str(OPENSSH_PRIVATE_KEY_HEADER);
        text.push('\n');
        for line in encoded.as_bytes().chunks(70) {
            text.push_str(std::str::from_utf8(line).expect("fixture base64"));
            text.push('\n');
        }
        text.push_str(OPENSSH_PRIVATE_KEY_FOOTER);
        text.push('\n');
        (text, public_key)
    }

    fn generated_key_text(passphrase: Option<&str>) -> String {
        let path = std::env::temp_dir().join(format!(
            "oxideterm-ssh-auth-error-{}-{}.key",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut rng = UnwrapErr(SysRng);
        let key = PrivateKey::random(&mut rng, Algorithm::Ed25519).unwrap();
        let key = match passphrase {
            Some(passphrase) => key.encrypt(&mut rng, passphrase).unwrap(),
            None => key,
        };
        key.write_openssh_file(&path, LineEnding::LF).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(path);
        text
    }

    #[test]
    fn private_key_auth_errors_distinguish_passphrases_and_unsupported_material() {
        let key = generated_key_text(Some("secret-pass"));
        for (input, passphrase, diagnostic) in [
            (key.as_str(), None, "requires a passphrase"),
            (
                key.as_str(),
                Some("wrong-pass"),
                "Invalid SSH key passphrase",
            ),
            (
                "not a private key",
                None,
                "Unsupported SSH private key format",
            ),
            ("sk-ssh-ed25519", None, "FIDO/security-key"),
        ] {
            let error = decode_private_key_for_auth(input, passphrase).unwrap_err();
            assert!(
                error.to_string().contains(diagnostic),
                "{diagnostic}: {error}"
            );
        }
    }

    #[test]
    fn auth_accepts_xshell_ed25519_export_missing_comment_field() {
        let (malformed, expected_public_key) = xshell_malformed_ed25519_key_text();
        assert!(
            russh::keys::decode_secret_key(&malformed, None).is_err(),
            "fixture must reproduce the Xshell parse failure"
        );

        let key = decode_private_key_for_auth(&malformed, None)
            .expect("Xshell Ed25519 export should be normalized before decoding");
        assert_eq!(key.algorithm(), Algorithm::Ed25519);
        assert_eq!(key.public_key().public_key_bytes(), expected_public_key);
    }
}

async fn handle_agent_forward_channel(
    channel: Channel<client::Msg>,
    endpoint: Option<&SshAgentEndpoint>,
) {
    let agent_stream = match connect_agent_stream(endpoint).await {
        Ok(stream) => stream,
        Err(_) => {
            let _ = channel.eof().await;
            return;
        }
    };
    relay_agent_forward_channel(channel, agent_stream).await;
}

async fn relay_agent_forward_channel(
    channel: Channel<client::Msg>,
    mut agent_stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
) {
    let mut channel_stream = channel.into_stream();
    let _ = tokio::io::copy_bidirectional(&mut channel_stream, &mut agent_stream).await;
}

#[cfg(unix)]
async fn connect_agent_stream(
    endpoint: Option<&SshAgentEndpoint>,
) -> Result<tokio::net::UnixStream, String> {
    let Some(SshAgentEndpoint::UnixSocket(socket_path)) = endpoint else {
        return Err("SSH agent forwarding socket is unavailable".to_string());
    };
    tokio::net::UnixStream::connect(socket_path)
        .await
        .map_err(|_| "failed to connect to SSH agent forwarding socket".to_string())
}

#[cfg(windows)]
async fn connect_agent_stream(
    endpoint: Option<&SshAgentEndpoint>,
) -> Result<tokio::net::windows::named_pipe::NamedPipeClient, String> {
    use tokio::net::windows::named_pipe::ClientOptions;
    let Some(SshAgentEndpoint::WindowsNamedPipe(pipe_name)) = endpoint else {
        return Err("SSH agent forwarding named pipe is unavailable".to_string());
    };
    ClientOptions::new()
        .open(pipe_name)
        .map_err(|_| "failed to connect to SSH agent forwarding named pipe".to_string())
}

#[cfg(not(any(unix, windows)))]
async fn connect_agent_stream(_endpoint: Option<&SshAgentEndpoint>) -> Result<(), String> {
    Err("SSH agent forwarding is not supported on this platform".to_string())
}
