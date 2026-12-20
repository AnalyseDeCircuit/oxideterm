fn migrate_legacy_auth_credentials(
    auth: &mut SavedAuth,
    keychain: &ConnectionKeychain,
) -> Result<bool> {
    match auth {
        SavedAuth::Password {
            keychain_id,
            plaintext_password,
            ..
        } => {
            if let Some(password) = plaintext_password.take() {
                let next_keychain_id = keychain_id.clone().unwrap_or_else(new_password_keychain_id);
                keychain.store(&next_keychain_id, &password)?;
                *keychain_id = Some(next_keychain_id);
                Ok(true)
            } else {
                Ok(false)
            }
        }
        SavedAuth::Key {
            has_passphrase,
            passphrase_keychain_id,
            plaintext_passphrase,
            ..
        } => {
            if let Some(passphrase) = plaintext_passphrase.take() {
                let next_keychain_id = passphrase_keychain_id
                    .clone()
                    .unwrap_or_else(new_key_passphrase_keychain_id);
                keychain.store(&next_keychain_id, &passphrase)?;
                *has_passphrase = true;
                *passphrase_keychain_id = Some(next_keychain_id);
                Ok(true)
            } else {
                Ok(false)
            }
        }
        SavedAuth::Certificate {
            has_passphrase,
            passphrase_keychain_id,
            plaintext_passphrase,
            ..
        } => {
            if let Some(passphrase) = plaintext_passphrase.take() {
                let next_keychain_id = passphrase_keychain_id
                    .clone()
                    .unwrap_or_else(new_key_passphrase_keychain_id);
                keychain.store(&next_keychain_id, &passphrase)?;
                *has_passphrase = true;
                *passphrase_keychain_id = Some(next_keychain_id);
                Ok(true)
            } else {
                Ok(false)
            }
        }
        SavedAuth::ManagedKey {
            passphrase_keychain_id,
            plaintext_passphrase,
            ..
        } => {
            if let Some(passphrase) = plaintext_passphrase.take() {
                let next_keychain_id = passphrase_keychain_id
                    .clone()
                    .unwrap_or_else(new_key_passphrase_keychain_id);
                keychain.store(&next_keychain_id, &passphrase)?;
                *passphrase_keychain_id = Some(next_keychain_id);
                Ok(true)
            } else {
                Ok(false)
            }
        }
        SavedAuth::KerberosPreferred { fallback, .. } => {
            migrate_legacy_auth_credentials(fallback, keychain)
        }
        SavedAuth::Shared { .. } | SavedAuth::KeyboardInteractive | SavedAuth::Agent => Ok(false),
    }
}

pub fn validate_group_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("group name cannot be empty");
    }
    if name.split('/').any(|part| part.trim().is_empty()) {
        bail!("group path cannot contain empty segments");
    }
    Ok(name.to_string())
}

/// Returns whether `candidate` is the selected group or one of its descendants.
fn group_path_is_within(candidate: &str, group: &str) -> bool {
    candidate == group
        || candidate
            .strip_prefix(group)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

/// Rewrites a group path while preserving its relative path inside the subtree.
fn rename_group_path(candidate: &str, old_group: &str, new_group: &str) -> Option<String> {
    group_path_is_within(candidate, old_group).then(|| {
        let suffix = &candidate[old_group.len()..];
        format!("{new_group}{suffix}")
    })
}

pub(crate) fn canonical_group_name(group: Option<&str>) -> Option<&str> {
    group
        .map(str::trim)
        .filter(|group| !group.is_empty() && !matches!(*group, "Ungrouped" | "未分组"))
}

fn normalize_optional_group_name(group: Option<&str>) -> Result<Option<String>> {
    canonical_group_name(group)
        .map(validate_group_name)
        .transpose()
}

fn non_empty<'a>(value: &'a str, label: &str) -> Result<&'a str> {
    if value.is_empty() {
        bail!("{label} is required");
    }
    Ok(value)
}

pub(crate) fn normalize_optional_text(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let value = value.trim().to_string();
        (!value.is_empty()).then_some(value)
    })
}

fn remote_desktop_credential_ref(profile_id: &str) -> String {
    format!("remote-desktop:{profile_id}")
}

fn managed_key_display_name(name: Option<String>, fallback: &str) -> String {
    name.as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

struct LegacyManagedPrivateKeyRecovery {
    private_key: SecretString,
    safe_to_persist: bool,
}

fn recover_legacy_hex_managed_private_key(
    private_key: &SecretString,
    expected_fingerprint: &str,
    requires_passphrase: bool,
) -> Result<Option<LegacyManagedPrivateKeyRecovery>> {
    if has_supported_private_key_container(private_key.expose_secret()) {
        return Ok(None);
    }

    let Some(recovered) = decode_ascii_hex_secret(private_key.expose_secret()) else {
        return Ok(None);
    };
    if !has_supported_private_key_container(recovered.expose_secret()) {
        return Ok(None);
    }
    let safe_to_persist = if requires_passphrase {
        // The encrypted key cannot be fingerprint-validated until the caller supplies its
        // passphrase. Return the recovered value for authentication, but leave Keychain
        // unchanged rather than persisting unverified material.
        false
    } else {
        let decoded_key = decode_managed_private_key(&recovered, None)?;
        if fingerprint_public_key(decoded_key.public_key()) != expected_fingerprint {
            bail!("Managed SSH key integrity check failed");
        }
        true
    };
    Ok(Some(LegacyManagedPrivateKeyRecovery {
        private_key: recovered,
        safe_to_persist,
    }))
}

fn has_supported_private_key_container(private_key: &str) -> bool {
    let private_key = private_key.trim();
    if private_key.starts_with("PuTTY-User-Key-File-") {
        return private_key
            .lines()
            .any(|line| line.starts_with("Private-Lines:"))
            && private_key
                .lines()
                .any(|line| line.starts_with("Private-MAC:"));
    }

    [
        (
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "-----END OPENSSH PRIVATE KEY-----",
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----",
            "-----END RSA PRIVATE KEY-----",
        ),
        (
            "-----BEGIN ENCRYPTED PRIVATE KEY-----",
            "-----END ENCRYPTED PRIVATE KEY-----",
        ),
        ("-----BEGIN PRIVATE KEY-----", "-----END PRIVATE KEY-----"),
        (
            "-----BEGIN EC PRIVATE KEY-----",
            "-----END EC PRIVATE KEY-----",
        ),
    ]
    .iter()
    .any(|(begin, end)| private_key.starts_with(begin) && private_key.ends_with(end))
}

fn decode_ascii_hex_secret(secret: &str) -> Option<SecretString> {
    let encoded = secret.as_bytes();
    if encoded.is_empty() || !encoded.len().is_multiple_of(2) {
        return None;
    }

    let mut decoded = zeroize::Zeroizing::new(Vec::with_capacity(encoded.len() / 2));
    for pair in encoded.chunks_exact(2) {
        let high = decode_ascii_hex_digit(pair[0])?;
        let low = decode_ascii_hex_digit(pair[1])?;
        decoded.push((high << 4) | low);
    }
    let decoded = std::str::from_utf8(decoded.as_slice()).ok()?;
    Some(SecretString::from(decoded.to_owned()))
}

fn decode_ascii_hex_digit(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn prepare_managed_ssh_key(
    secret: SecretString,
    name: String,
    passphrase: Option<&SecretString>,
    origin: ManagedSshKeyOrigin,
    allow_locked_openssh: bool,
) -> Result<ImportedManagedSshKey> {
    // Store the normalized form so later authentication does not depend on a
    // decoder-side repair for this Xshell export bug. The repair already
    // validated and decoded the key, so reuse it instead of decoding again.
    let (secret, repaired_key) =
        match crate::ssh_keys::repair_xshell_openssh_ed25519_private_key(secret.expose_secret()) {
            Some(repaired) => (
                SecretString::from(repaired.openssh_text),
                Some(repaired.private_key),
            ),
            None => (secret, None),
        };
    let locked_key = if repaired_key.is_none() && allow_locked_openssh && passphrase.is_none() {
        // OpenSSH stores the public key alongside the encrypted private data.
        PrivateKey::from_openssh(secret.expose_secret())
            .ok()
            .filter(PrivateKey::is_encrypted)
    } else {
        None
    };
    let decoded_key = match repaired_key.or(locked_key) {
        Some(key) => key,
        None => decode_managed_private_key(&secret, passphrase)?,
    };
    let id = Uuid::new_v4().to_string();
    let now = Utc::now();
    Ok(ImportedManagedSshKey {
        key: ManagedSshKey {
            certificate: None,
            secret_id: format!("managed-key-{id}"),
            id,
            name,
            fingerprint: fingerprint_public_key(decoded_key.public_key()),
            public_key: public_key_line_from_private_key(&decoded_key),
            requires_passphrase: decoded_key.is_encrypted()
                || managed_key_requires_passphrase(&secret, passphrase),
            origin,
            created_at: now,
            updated_at: now,
        },
        secret,
    })
}

fn decode_managed_private_key(
    private_key: &SecretString,
    passphrase: Option<&SecretString>,
) -> Result<PrivateKey> {
    let private_key = private_key.expose_secret();
    let passphrase = passphrase.map(SecretString::expose_secret);
    russh::keys::decode_secret_key(private_key, passphrase).map_err(|error| {
        if passphrase.is_none() && matches!(error, russh::keys::Error::KeyIsEncrypted) {
            return anyhow::anyhow!("SSH key requires a passphrase");
        }
        let normalized = error.to_string().to_ascii_lowercase();
        if matches!(
            error,
            russh::keys::Error::UnsupportedKeyType { .. } | russh::keys::Error::UnknownAlgorithm(_)
        ) || normalized.contains("unsupported")
            || normalized.contains("not supported")
            || normalized.contains("unknown cipher")
            || normalized.contains("unknown algorithm")
            || normalized.contains("unknown key type")
            || normalized.contains("unknown format")
        {
            anyhow::anyhow!("Unsupported SSH private key format")
        } else if normalized.contains("encrypted")
            || normalized.contains("decrypt")
            || normalized.contains("password")
            || normalized.contains("passphrase")
            || normalized.contains("bcrypt")
            || normalized.contains("kdf")
            || normalized.contains("cryptographic error")
            || private_key.contains("ENCRYPTED")
        {
            if passphrase.is_some() {
                anyhow::anyhow!("Invalid SSH key passphrase")
            } else {
                anyhow::anyhow!("SSH key requires a passphrase")
            }
        } else {
            anyhow::anyhow!("Invalid SSH private key")
        }
    })
}

fn fingerprint_public_key(public_key: &russh::keys::PublicKey) -> String {
    let mut hasher = Sha256::new();
    hasher.update(public_key.public_key_bytes());
    let hash = hasher.finalize();
    format!("SHA256:{}", BASE64.encode(hash).trim_end_matches('='))
}

/// CPU-bound generation can run on a worker without borrowing the connection store.
pub fn generate_openssh_keypair(
    algorithm: SshKeyGenerationAlgorithm,
    comment: Option<&str>,
    passphrase: Option<&SecretString>,
) -> Result<GeneratedSshKeyMaterial> {
    use rand10::{rand_core::UnwrapErr, rngs::SysRng};
    use russh::keys::ssh_key::{Algorithm, EcdsaCurve, LineEnding, private::RsaKeypair};

    let comment = comment.unwrap_or_default();
    if comment.chars().any(char::is_control) {
        bail!("SSH key comments cannot contain control characters");
    }
    let mut rng = UnwrapErr(SysRng);
    let mut key = match algorithm {
        SshKeyGenerationAlgorithm::Ed25519 => PrivateKey::random(&mut rng, Algorithm::Ed25519),
        SshKeyGenerationAlgorithm::EcdsaP256 => PrivateKey::random(
            &mut rng,
            Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256,
            },
        ),
        SshKeyGenerationAlgorithm::Rsa4096 => {
            RsaKeypair::random(&mut rng, 4096).map(PrivateKey::from)
        }
    }
    .map_err(|_| anyhow::anyhow!("Failed to generate SSH key"))?;
    key.set_comment(comment.trim());
    let public_key = public_key_line_from_private_key(&key);
    let fingerprint = fingerprint_public_key(key.public_key());
    if let Some(password) = passphrase.filter(|value| !value.is_empty()) {
        key = key
            .encrypt(&mut rng, password.expose_secret())
            .map_err(|_| anyhow::anyhow!("Failed to encrypt SSH key"))?;
    }
    let pem = key
        .to_openssh(LineEnding::LF)
        .map_err(|_| anyhow::anyhow!("Failed to encode SSH key"))?;
    Ok(GeneratedSshKeyMaterial {
        private_key: SecretString::from(pem),
        public_key,
        fingerprint,
        algorithm,
        requires_passphrase: key.is_encrypted(),
    })
}

fn public_key_line_from_private_key(private_key: &PrivateKey) -> String {
    let public_key = private_key.public_key();
    let mut line = format!(
        "{} {}",
        public_key.algorithm(),
        BASE64.encode(public_key.public_key_bytes())
    );
    // Imported keys may contain arbitrary comment bytes; never emit extra key lines.
    if let Ok(comment) = private_key.comment().as_str()
        && !comment.chars().any(char::is_control)
        && !comment.trim().is_empty()
    {
        line.push(' ');
        line.push_str(comment.trim());
    }
    line
}

fn managed_key_requires_passphrase(
    private_key: &SecretString,
    passphrase: Option<&SecretString>,
) -> bool {
    let private_key = private_key.expose_secret();
    passphrase.is_some()
        || private_key.contains("ENCRYPTED")
        || private_key.contains("Proc-Type: 4,ENCRYPTED")
}

fn fallback_name_from_path(path: &Path) -> String {
    path.file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("Managed SSH Key")
        .to_string()
}

fn managed_key_usage_from_data(data: &ConnectionStoreData, key_id: &str) -> ManagedSshKeyUsage {
    let mut items = Vec::new();
    for credential in &data.ssh_login_credentials {
        if credential.auth.managed_key_id() == Some(key_id) {
            items.push(ManagedSshKeyUsageItem {
                connection_id: credential.id.clone(),
                connection_name: credential.name.clone(),
                location: "ssh_login_credential".into(),
            });
        }
    }
    for connection in &data.connections {
        if matches!(&connection.auth, SavedAuth::ManagedKey { key_id: id, .. } if id == key_id) {
            items.push(ManagedSshKeyUsageItem {
                connection_id: connection.id.clone(),
                connection_name: connection.name.clone(),
                location: "connection".to_string(),
            });
        }

        for (index, hop) in connection.proxy_chain.iter().enumerate() {
            if matches!(&hop.auth, SavedAuth::ManagedKey { key_id: id, .. } if id == key_id) {
                items.push(ManagedSshKeyUsageItem {
                    connection_id: connection.id.clone(),
                    connection_name: connection.name.clone(),
                    location: format!("proxy_chain[{}]", index),
                });
            }
        }
    }
    for profile in &data.standalone_sftp_profiles {
        if matches!(&profile.auth, SavedAuth::ManagedKey { key_id: id, .. } if id == key_id) {
            items.push(ManagedSshKeyUsageItem {
                connection_id: profile.id.clone(),
                connection_name: profile.name.clone(),
                location: "standalone_sftp".to_string(),
            });
        }
        for (index, hop) in profile.proxy_chain.iter().enumerate() {
            if matches!(&hop.auth, SavedAuth::ManagedKey { key_id: id, .. } if id == key_id) {
                items.push(ManagedSshKeyUsageItem {
                    connection_id: profile.id.clone(),
                    connection_name: profile.name.clone(),
                    location: format!("standalone_sftp.proxy_chain[{index}]"),
                });
            }
        }
        if let Some(endpoint) = &profile.secondary_endpoint {
            if matches!(&endpoint.auth, SavedAuth::ManagedKey { key_id: id, .. } if id == key_id) {
                items.push(ManagedSshKeyUsageItem {
                    connection_id: profile.id.clone(),
                    connection_name: profile.name.clone(),
                    location: "standalone_sftp.secondary_endpoint".to_string(),
                });
            }
            for (index, hop) in endpoint.proxy_chain.iter().enumerate() {
                if matches!(&hop.auth, SavedAuth::ManagedKey { key_id: id, .. } if id == key_id) {
                    items.push(ManagedSshKeyUsageItem {
                        connection_id: profile.id.clone(),
                        connection_name: profile.name.clone(),
                        location: format!(
                            "standalone_sftp.secondary_endpoint.proxy_chain[{index}]"
                        ),
                    });
                }
            }
        }
    }

    ManagedSshKeyUsage {
        key_id: key_id.to_string(),
        count: items.len(),
        items,
    }
}

fn existing_password_keychain_id(auth: Option<&SavedAuth>) -> Option<String> {
    match auth {
        Some(SavedAuth::Password {
            keychain_id: Some(keychain_id),
            ..
        }) => Some(keychain_id.clone()),
        _ => None,
    }
}

fn existing_upstream_proxy_password_keychain_id(
    policy: Option<&SavedUpstreamProxyPolicy>,
) -> Option<String> {
    match policy {
        Some(SavedUpstreamProxyPolicy::Custom {
            proxy:
                SavedUpstreamProxyConfig {
                    auth:
                        SavedUpstreamProxyAuth::Password {
                            keychain_id: Some(keychain_id),
                            ..
                        },
                    ..
                },
        }) => Some(keychain_id.clone()),
        _ => None,
    }
}

fn existing_proxy_command_keychain_id(proxy_command: Option<&SavedProxyCommand>) -> Option<String> {
    proxy_command.and_then(|command| command.keychain_id.clone())
}

fn collect_connection_keychain_ids(connection: &SavedConnection) -> Vec<String> {
    collect_keychain_ids_for_parts(
        &connection.auth,
        &connection.proxy_chain,
        &connection.upstream_proxy,
        connection.proxy_command.as_ref(),
    )
}

fn collect_mosh_keychain_ids(profile: &MoshProfile) -> Vec<String> {
    let mut ids = collect_keychain_ids_for_auth(&profile.auth);
    for hop in &profile.proxy_chain {
        ids.extend(collect_keychain_ids_for_auth(&hop.auth));
    }
    ids
}

fn collect_et_keychain_ids(profile: &SavedEtProfile) -> Vec<String> {
    let mut ids = collect_keychain_ids_for_auth(&profile.auth);
    for hop in &profile.proxy_chain {
        ids.extend(collect_keychain_ids_for_auth(&hop.auth));
    }
    if let Some(jump) = &profile.jumphost {
        ids.extend(collect_keychain_ids_for_auth(&jump.auth));
    }
    ids
}

fn et_jumphost_identity_matches(left: &SavedEtJumphost, right: &SavedEtJumphost) -> bool {
    left.host == right.host && left.ssh_port == right.ssh_port && left.username == right.username
}

fn collect_standalone_sftp_keychain_ids(profile: &StandaloneSftpProfile) -> Vec<String> {
    let mut ids = collect_keychain_ids_for_parts(
        &profile.auth,
        &profile.proxy_chain,
        &profile.upstream_proxy,
        profile.proxy_command.as_ref(),
    );
    if let Some(endpoint) = &profile.secondary_endpoint {
        ids.extend(collect_keychain_ids_for_parts(
            &endpoint.auth,
            &endpoint.proxy_chain,
            &endpoint.upstream_proxy,
            endpoint.proxy_command.as_ref(),
        ));
    }
    ids
}

fn collect_privilege_keychain_ids(connection: &SavedConnection) -> Vec<String> {
    connection
        .privilege_credentials
        .iter()
        .filter_map(|credential| credential.keychain_id.clone())
        .collect()
}

fn collect_active_privilege_keychain_ids(data: &ConnectionStoreData) -> HashSet<String> {
    data.connections
        .iter()
        .flat_map(collect_privilege_keychain_ids)
        .chain(
            data.local_privilege_credentials
                .iter()
                .chain(&data.ssh_common_privilege_credentials)
                .filter_map(|credential| credential.keychain_id.clone()),
        )
        .collect()
}

fn collect_imported_privilege_keychain_ids(connections: &[SavedConnection]) -> HashSet<String> {
    // Only imported plaintext values can overwrite the protected store. Existing
    // metadata without a secret leaves the local keychain entry unchanged.
    connections
        .iter()
        .flat_map(|connection| {
            connection
                .privilege_credentials
                .iter()
                .filter(|credential| credential.plaintext_secret.is_some())
                .map(|credential| {
                    let connection_id = privilege_credential_connection_id(
                        &credential.connection_id,
                        &connection.id,
                    );
                    privilege_keychain_id(connection_id, &credential.id)
                })
        })
        .collect()
}

fn privilege_credential_connection_id<'a>(
    credential_connection_id: &'a str,
    owner_connection_id: &'a str,
) -> &'a str {
    if credential_connection_id.trim().is_empty() {
        owner_connection_id
    } else {
        credential_connection_id
    }
}

fn collect_keychain_ids_for_parts(
    auth: &SavedAuth,
    proxy_chain: &[SavedProxyHop],
    upstream_proxy: &SavedUpstreamProxyPolicy,
    proxy_command: Option<&SavedProxyCommand>,
) -> Vec<String> {
    let mut ids = collect_keychain_ids_for_auth(auth);
    for hop in proxy_chain {
        ids.extend(collect_keychain_ids_for_auth(&hop.auth));
    }
    ids.extend(collect_keychain_ids_for_upstream_proxy(upstream_proxy));
    ids.extend(proxy_command.and_then(|command| command.keychain_id.clone()));
    ids
}

fn collect_keychain_ids_for_auth(auth: &SavedAuth) -> Vec<String> {
    let auth = auth.conventional_fallback();
    match auth {
        SavedAuth::Password {
            keychain_id: Some(keychain_id),
            ..
        } => vec![keychain_id.clone()],
        SavedAuth::Key {
            passphrase_keychain_id: Some(keychain_id),
            ..
        }
        | SavedAuth::Certificate {
            passphrase_keychain_id: Some(keychain_id),
            ..
        }
        | SavedAuth::ManagedKey {
            passphrase_keychain_id: Some(keychain_id),
            ..
        } => vec![keychain_id.clone()],
        _ => Vec::new(),
    }
}

fn collect_keychain_ids_for_upstream_proxy(policy: &SavedUpstreamProxyPolicy) -> Vec<String> {
    match policy {
        SavedUpstreamProxyPolicy::Custom {
            proxy:
                SavedUpstreamProxyConfig {
                    auth:
                        SavedUpstreamProxyAuth::Password {
                            keychain_id: Some(keychain_id),
                            ..
                        },
                    ..
                },
        } => vec![keychain_id.clone()],
        _ => Vec::new(),
    }
}

fn auth_with_protected_credential(auth: SavedAuth) -> Result<(SavedAuth, String)> {
    match auth {
        SavedAuth::Password { keychain_id, .. } => {
            let reference = keychain_id.unwrap_or_else(new_password_keychain_id);
            Ok((
                SavedAuth::Password {
                    empty_password: false,

                    keychain_id: Some(reference.clone()),
                    plaintext_password: None,
                },
                reference,
            ))
        }
        SavedAuth::Key {
            key_path,
            passphrase_keychain_id,
            ..
        } => {
            let reference = passphrase_keychain_id.unwrap_or_else(new_key_passphrase_keychain_id);
            Ok((
                SavedAuth::Key {
                    key_path,
                    has_passphrase: true,
                    passphrase_keychain_id: Some(reference.clone()),
                    plaintext_passphrase: None,
                },
                reference,
            ))
        }
        SavedAuth::Certificate {
            key_path,
            cert_path,
            passphrase_keychain_id,
            ..
        } => {
            let reference = passphrase_keychain_id.unwrap_or_else(new_key_passphrase_keychain_id);
            Ok((
                SavedAuth::Certificate {
                    key_path,
                    cert_path,
                    has_passphrase: true,
                    passphrase_keychain_id: Some(reference.clone()),
                    plaintext_passphrase: None,
                },
                reference,
            ))
        }
        SavedAuth::ManagedKey {
            key_id,
            passphrase_keychain_id,
            ..
        } => {
            let reference = passphrase_keychain_id.unwrap_or_else(new_key_passphrase_keychain_id);
            Ok((
                SavedAuth::ManagedKey {
                    key_id,
                    passphrase_keychain_id: Some(reference.clone()),
                    plaintext_passphrase: None,
                },
                reference,
            ))
        }
        SavedAuth::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
        } => {
            let (fallback, reference) = auth_with_protected_credential(*fallback)?;
            Ok((
                SavedAuth::with_kerberos_preferred(fallback, server_identity, delegate_credentials),
                reference,
            ))
        }
        SavedAuth::Shared { .. } | SavedAuth::KeyboardInteractive | SavedAuth::Agent => {
            bail!("The selected authentication method has no stored credential slot")
        }
    }
}

fn auth_without_protected_credential(auth: &SavedAuth) -> (SavedAuth, Option<String>) {
    if auth.uses_empty_password() {
        return (auth.clone(), None);
    }
    match auth {
        SavedAuth::Password { keychain_id, .. } => (
            SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: None,
            },
            keychain_id.clone(),
        ),
        SavedAuth::Key {
            key_path,
            passphrase_keychain_id,
            ..
        } => (
            SavedAuth::Key {
                key_path: key_path.clone(),
                has_passphrase: false,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            },
            passphrase_keychain_id.clone(),
        ),
        SavedAuth::Certificate {
            key_path,
            cert_path,
            passphrase_keychain_id,
            ..
        } => (
            SavedAuth::Certificate {
                key_path: key_path.clone(),
                cert_path: cert_path.clone(),
                has_passphrase: false,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            },
            passphrase_keychain_id.clone(),
        ),
        SavedAuth::ManagedKey {
            key_id,
            passphrase_keychain_id,
            ..
        } => (
            SavedAuth::ManagedKey {
                key_id: key_id.clone(),
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            },
            passphrase_keychain_id.clone(),
        ),
        SavedAuth::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
        } => {
            let (fallback, reference) = auth_without_protected_credential(fallback);
            (
                SavedAuth::with_kerberos_preferred(
                    fallback,
                    server_identity.clone(),
                    *delegate_credentials,
                ),
                reference,
            )
        }
        SavedAuth::KeyboardInteractive => (SavedAuth::KeyboardInteractive, None),
        SavedAuth::Shared { .. } => (auth.clone(), None),
        SavedAuth::Agent => (SavedAuth::Agent, None),
    }
}

fn new_password_keychain_id() -> String {
    format!("oxide_conn_{}", Uuid::new_v4())
}

fn new_key_passphrase_keychain_id() -> String {
    format!("oxide_conn_key_{}", Uuid::new_v4())
}

fn new_upstream_proxy_password_keychain_id() -> String {
    format!("oxide_conn_upstream_proxy_{}", Uuid::new_v4())
}

fn new_proxy_command_keychain_id() -> String {
    format!("oxide_conn_proxy_command_{}", Uuid::new_v4())
}

fn privilege_keychain_id(connection_id: &str, credential_id: &str) -> String {
    format!("privilege:v1:{connection_id}:{credential_id}")
}

fn default_privilege_prompt_patterns(prompt_type: PrivilegePromptType) -> Vec<String> {
    match prompt_type {
        PrivilegePromptType::Sudo => vec![
            "[sudo]".to_string(),
            "password for".to_string(),
            "的密码".to_string(),
            "sudo password".to_string(),
        ],
        PrivilegePromptType::Su => {
            vec![
                "su: password".to_string(),
                "password:".to_string(),
                "密码：".to_string(),
            ]
        }
        PrivilegePromptType::Custom => Vec::new(),
    }
}

fn legacy_privilege_prompt_patterns(prompt_type: PrivilegePromptType) -> Vec<String> {
    match prompt_type {
        PrivilegePromptType::Sudo => vec![
            "[sudo] password for".to_string(),
            "sudo password".to_string(),
        ],
        PrivilegePromptType::Su => {
            vec!["Password:".to_string(), "su: Password:".to_string()]
        }
        PrivilegePromptType::Custom => Vec::new(),
    }
}

fn normalize_privilege_prompt_patterns(
    prompt_type: PrivilegePromptType,
    patterns: Vec<String>,
) -> Vec<String> {
    let patterns = patterns
        .into_iter()
        .map(|pattern| pattern.trim().to_string())
        .filter(|pattern| !pattern.is_empty())
        .collect::<Vec<_>>();
    if patterns.is_empty() {
        return default_privilege_prompt_patterns(prompt_type);
    }
    // Older builds stored narrow English-only defaults. Treat only that exact
    // generated shape as migratable so real custom prompt fragments survive.
    if matches!(
        prompt_type,
        PrivilegePromptType::Sudo | PrivilegePromptType::Su
    ) && patterns == legacy_privilege_prompt_patterns(prompt_type)
    {
        return default_privilege_prompt_patterns(prompt_type);
    }
    patterns
}

fn normalize_privilege_second_factor_patterns(
    response_mode: PrivilegeResponseMode,
    patterns: Vec<String>,
) -> Vec<String> {
    if !response_mode.waits_for_totp() {
        return Vec::new();
    }
    patterns
        .into_iter()
        .map(|pattern| pattern.trim().to_string())
        .filter(|pattern| !pattern.is_empty())
        .collect()
}

fn normalize_privilege_host_patterns(patterns: Vec<String>) -> Vec<String> {
    let mut normalized = Vec::new();
    for pattern in patterns {
        let pattern = pattern.trim();
        if pattern.is_empty() {
            continue;
        }
        // Host patterns are display metadata, so preserve the user's casing
        // while deduplicating case-insensitively.
        if normalized
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(pattern))
        {
            continue;
        }
        normalized.push(pattern.to_string());
    }
    normalized
}

/// Matches a host against a single `*`/`?` glob without invoking a regex
/// engine. Matching is case-insensitive and consumes the whole host.
pub fn privilege_host_pattern_matches(host: &str, pattern: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let pattern = pattern.trim().to_ascii_lowercase();
    if pattern.is_empty() {
        return false;
    }
    let host = host.as_bytes();
    let pattern = pattern.as_bytes();
    let (mut host_index, mut pattern_index) = (0, 0);
    let (mut star_index, mut star_host_index) = (None, 0);
    while host_index < host.len() {
        if pattern_index < pattern.len()
            && (pattern[pattern_index] == b'?' || pattern[pattern_index] == host[host_index])
        {
            host_index += 1;
            pattern_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == b'*' {
            star_index = Some(pattern_index);
            star_host_index = host_index;
            pattern_index += 1;
        } else if let Some(star) = star_index {
            // Backtrack to the last `*` and consume one more host byte.
            star_host_index += 1;
            host_index = star_host_index;
            pattern_index = star + 1;
        } else {
            return false;
        }
    }
    while pattern_index < pattern.len() && pattern[pattern_index] == b'*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

/// Whether a shared SSH credential's host restriction covers `host`. An empty
/// pattern list and a bare `*` both mean "every SSH host".
pub fn privilege_host_scope_matches(host: &str, patterns: &[String]) -> bool {
    let has_specific_pattern = patterns.iter().any(|pattern| {
        let pattern = pattern.trim();
        !pattern.is_empty() && pattern != "*"
    });
    !has_specific_pattern
        || patterns
            .iter()
            .any(|pattern| privilege_host_pattern_matches(host, pattern))
}

fn normalize_saved_privilege_credential_for_display(
    mut credential: SavedPrivilegeCredential,
) -> SavedPrivilegeCredential {
    credential.prompt_patterns =
        normalize_privilege_prompt_patterns(credential.prompt_type, credential.prompt_patterns);
    credential.host_patterns = normalize_privilege_host_patterns(credential.host_patterns);
    credential.second_factor_patterns = normalize_privilege_second_factor_patterns(
        credential.response_mode,
        credential.second_factor_patterns,
    );
    credential.second_factor_user_hint = if credential.response_mode.waits_for_totp() {
        credential
            .second_factor_user_hint
            .as_deref()
            .map(str::trim)
            .filter(|hint| !hint.is_empty())
            .map(ToOwned::to_owned)
    } else {
        None
    };
    if !credential.response_mode.uses_totp() {
        credential.totp_credential_id = None;
    }
    credential
}

fn matching_key_passphrase_id(auth: Option<&SavedAuth>, key_path: &str) -> Option<String> {
    matching_key_passphrase(auth, key_path).and_then(|(_, id)| id)
}

fn matching_key_passphrase(
    auth: Option<&SavedAuth>,
    key_path: &str,
) -> Option<(bool, Option<String>)> {
    match auth {
        Some(SavedAuth::Key {
            key_path: existing_key_path,
            has_passphrase,
            passphrase_keychain_id,
            ..
        }) if existing_key_path == key_path => {
            Some((*has_passphrase, passphrase_keychain_id.clone()))
        }
        _ => None,
    }
}

fn matching_certificate_passphrase_id(
    auth: Option<&SavedAuth>,
    key_path: &str,
    cert_path: &str,
) -> Option<String> {
    matching_certificate_passphrase(auth, key_path, cert_path).and_then(|(_, id)| id)
}

fn matching_certificate_passphrase(
    auth: Option<&SavedAuth>,
    key_path: &str,
    cert_path: &str,
) -> Option<(bool, Option<String>)> {
    match auth {
        Some(SavedAuth::Certificate {
            key_path: existing_key_path,
            cert_path: existing_cert_path,
            has_passphrase,
            passphrase_keychain_id,
            ..
        }) if existing_key_path == key_path && existing_cert_path == cert_path => {
            Some((*has_passphrase, passphrase_keychain_id.clone()))
        }
        _ => None,
    }
}

fn matching_managed_key_passphrase_id(auth: Option<&SavedAuth>, key_id: &str) -> Option<String> {
    match auth {
        Some(SavedAuth::ManagedKey {
            key_id: existing_key_id,
            passphrase_keychain_id,
            ..
        }) if existing_key_id == key_id => passphrase_keychain_id.clone(),
        _ => None,
    }
}
fn rollback_keychain_result(errors: Vec<String>) -> Result<()> {
    if errors.is_empty() {
        Ok(())
    } else {
        bail!(
            "failed to restore {} keychain entries: {}",
            errors.len(),
            errors.join("; ")
        )
    }
}
