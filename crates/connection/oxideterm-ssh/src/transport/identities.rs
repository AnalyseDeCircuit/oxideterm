// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

// The selector is local metadata, never a key supplied by the SSH peer.
fn read_identity_text(path: &std::path::Path) -> Option<Zeroizing<String>> {
    use std::io::Read;
    const MAX_BYTES: u64 = 1024 * 1024;
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut text = Zeroizing::new(String::new());
    std::fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= MAX_BYTES as usize).then_some(text)
}

fn identity_path(value: &str) -> PathBuf {
    let path = expand_tilde_path(value);
    if path.is_relative() {
        // GUI launch directories vary. Never resolve a selector against an arbitrary working directory.
        return oxideterm_connections::default_ssh_config_path().with_file_name(path);
    }
    path
}

struct IdentityCandidates {
    selected: Vec<AgentIdentity>,
    other: Vec<AgentIdentity>,
    files: Vec<PathBuf>,
    certificates: Vec<Certificate>,
    require_certificate: bool,
}

fn select_identities(
    ids: &oxideterm_connections::SshIdentities,
    available: Vec<AgentIdentity>,
) -> IdentityCandidates {
    use russh::keys::ssh_key::PublicKey;
    let unrestricted = ids.agent_only && !ids.identities_only && ids.certs().next().is_none();
    if unrestricted {
        return IdentityCandidates {
            selected: available,
            other: Vec::new(),
            files: Vec::new(),
            certificates: Vec::new(),
            require_certificate: false,
        };
    }
    let mut files = Vec::new();
    let mut other = Vec::new();
    let mut selectors = Vec::new();
    let mut certificates = Vec::new();
    let mut require_certificate = ids.certs().next().is_some();
    for path in ids.certs() {
        if let Some(cert) = read_identity_text(&identity_path(path))
            .and_then(|s| Certificate::from_openssh(s.trim()).ok())
        {
            certificates.push(cert);
        }
    }
    let paths = if ids.files.is_empty() && !require_certificate {
        preferred_default_key_paths()
    } else {
        ids.keys().map(identity_path).collect()
    };
    let mut public_only = false;
    for path in paths {
        let public_name = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pub"));
        let text = if ids.agent_only && !public_name {
            None
        } else {
            read_identity_text(&path)
        };
        if let Some(key) = text
            .as_ref()
            .and_then(|s| PublicKey::from_openssh(s.trim()).ok())
        {
            selectors.push(key);
            public_only = true;
            continue;
        }
        if let Some(cert) = text
            .as_ref()
            .and_then(|s| Certificate::from_openssh(s.trim()).ok())
        {
            selectors.push(russh::keys::ssh_key::PublicKey::new(
                cert.public_key().clone(),
                "",
            ));
            certificates.push(cert);
            require_certificate = true;
            continue;
        }
        if public_name {
            // A missing or malformed public selector must never unlock another identity.
            public_only = true;
            continue;
        }
        let mut companion = path.as_os_str().to_owned();
        companion.push(".pub");
        let public = read_identity_text(std::path::Path::new(&companion))
            .and_then(|s| PublicKey::from_openssh(s.trim()).ok());
        if let Some(key) = public {
            selectors.push(key);
        } else if !available.is_empty()
            && let Some(text) = text.as_ref()
            && text.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")
            && let Ok(key) = PrivateKey::from_openssh(text.as_bytes())
        {
            // OpenSSH stores the public half outside the encrypted key payload.
            selectors.push(key.public_key().clone());
        }
        // Don't retain private file buffers across an agent's interactive approval.
        if !ids.agent_only
            && text.is_some()
            && (!ids.files.is_empty() || private_key_permissions_are_strict(&path))
        {
            files.push(path);
        }
    }
    let mut selected = Vec::new();
    if require_certificate {
        for cert in &certificates {
            if (ids.keys().next().is_none()
                || selectors
                    .iter()
                    .any(|key| key.key_data() == cert.public_key()))
                && available
                    .iter()
                    .any(|id| id.public_key().key_data() == cert.public_key())
            {
                selected.push(AgentIdentity::from(cert.clone()));
            }
        }
    } else {
        let mut seen = HashSet::new();
        for key in &selectors {
            if let Some(identity) = available.iter().find(|id| {
                matches!(id, AgentIdentity::PublicKey { key: candidate, .. } if candidate.key_data() == key.key_data())
            }) && seen.insert(key.public_key_base64()) {
                selected.push(identity.clone());
            }
        }
        if !ids.identities_only && !public_only {
            for id in available {
                if matches!(id, AgentIdentity::Certificate { .. })
                    || seen.insert(id.public_key().public_key_base64())
                {
                    other.push(id);
                }
            }
        }
    }
    IdentityCandidates {
        selected,
        other,
        files,
        certificates,
        require_certificate,
    }
}

async fn authenticate_imported(
    handle: &mut client::Handle<NativeClientHandler>,
    config: &SshConfig,
    audit: &mut AuthenticationAudit,
    prompt_handler: Option<&dyn SshPromptHandler>,
    primary: &AuthMethod,
    ids: &oxideterm_connections::SshIdentities,
) -> Result<client::AuthResult, SshTransportError> {
    let failed = |s: &str| SshTransportError::AuthenticationFailed(s.to_owned());
    let endpoint = resolve_ssh_agent_endpoint(config.identity_agent.as_deref()).ok();
    let mut reason = "SSH agent is disabled or unavailable";
    let available = if let Some(endpoint) = endpoint.as_ref() {
        match request_agent_identities(endpoint).await {
            Ok(keys) => {
                reason = "No matching SSH agent identity";
                keys
            }
            Err(error) => {
                reason = error;
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let policy = ids.clone();
    let candidates = tokio::task::spawn_blocking(move || select_identities(&policy, available))
        .await
        .map_err(|_| failed("Cannot read OpenSSH identities"))?;
    let mut last = None;
    let mut offered = HashSet::new();
    if let Some(endpoint) = endpoint.as_ref()
        && !candidates.selected.is_empty()
    {
        let attempt =
            authenticate_agent_identities(handle, config, audit, endpoint, &candidates.selected)
                .await?;
        if let Some(result) = attempt.result {
            if result.success() || !server_allows_more_publickey_attempts(&result) {
                return Ok(result);
            }
            last = Some(result);
        }
        offered = attempt.offered_public_keys;
    }
    let mut error = None;
    for path in candidates.files {
        // A saved passphrase belongs only to the primary key, never another IdentityFile.
        let passphrase = match primary {
            AuthMethod::Key {
                key_path,
                passphrase,
            }
            | AuthMethod::Certificate {
                key_path,
                passphrase,
                ..
            } if identity_path(key_path) == path => passphrase.as_ref().map(|p| p.as_str()),
            _ => None,
        };
        let text = tokio::task::spawn_blocking(move || read_identity_text(&path))
            .await
            .map_err(|_| failed("Cannot read OpenSSH identity file"))?;
        let Some(text) = text else {
            error.get_or_insert_with(|| failed("Cannot read OpenSSH identity file"));
            continue;
        };
        let decoded = decode_private_key_for_auth(&text, passphrase);
        drop(text);
        let key = match decoded {
            Ok(key) => Arc::new(key),
            Err(e) => {
                error.get_or_insert(e);
                continue;
            }
        };
        if candidates.require_certificate {
            for cert in candidates
                .certificates
                .iter()
                .filter(|cert| cert.public_key() == key.public_key().key_data())
            {
                let result = authenticate_certificate_best_algo(
                    handle,
                    &config.username,
                    key.clone(),
                    cert.clone(),
                    config.legacy_ssh_compatibility,
                    prompt_handler,
                    audit,
                )
                .await?;
                if result.success() || !server_allows_more_publickey_attempts(&result) {
                    return Ok(result);
                }
                last = Some(result);
            }
        } else if offered.insert(key.public_key().public_key_base64()) {
            let result = authenticate_publickey_best_algo(
                handle,
                &config.username,
                key,
                config.legacy_ssh_compatibility,
                prompt_handler,
                audit,
            )
            .await?;
            if result.success() || !server_allows_more_publickey_attempts(&result) {
                return Ok(result);
            }
            last = Some(result);
        }
    }
    // Unconstrained agent identities come last, never ahead of an explicit file.
    if let Some(endpoint) = endpoint.as_ref() {
        let remaining = candidates
            .other
            .into_iter()
            .filter(|id| {
                matches!(id, AgentIdentity::Certificate { .. })
                    || !offered.contains(&id.public_key().public_key_base64())
            })
            .collect::<Vec<_>>();
        if !remaining.is_empty() {
            let attempt =
                authenticate_agent_identities(handle, config, audit, endpoint, &remaining).await?;
            last = attempt.result.or(last);
        }
    }
    last.ok_or_else(|| error.unwrap_or_else(|| failed(reason)))
}
