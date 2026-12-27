use std::{
    collections::HashSet,
    fmt::Write as _,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use oxideterm_atomic_file::durable_write;
use serde::Serialize;

use crate::{
    ConnectionX11ForwardingMode, SavedAuth, SavedConnection, SavedProxyHop,
    SshAlgorithmPreferences, SshLoginCredential, default_ssh_config_path,
    ssh_config::is_literal_ssh_algorithm, ssh_paths::user_ssh_dir,
};

pub const DEFAULT_SSH_CONFIG_EXPORT_FILENAME: &str = "oxideterm_ssh_config";

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigExportSummary {
    pub exported_hosts: usize,
    pub skipped_invalid: usize,
    pub managed_key_hosts: usize,
    pub omitted_proxy_commands: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshConfigExport {
    pub content: String,
    pub summary: SshConfigExportSummary,
}

/// Renders saved SSH connections into a standalone OpenSSH `ssh_config` document.
///
/// Passwords, passphrases, managed private keys, TOTP bindings, manual `ProxyCommand`
/// values, and free-form notes are intentionally omitted.
pub fn export_connections_to_ssh_config(
    connections: &[SavedConnection],
    logins: &[SshLoginCredential],
) -> SshConfigExport {
    let mut ordered = connections.iter().collect::<Vec<_>>();
    ordered.sort_by(|left, right| {
        let left_group = left.group.as_deref().unwrap_or("");
        let right_group = right.group.as_deref().unwrap_or("");
        (
            left_group.to_ascii_lowercase(),
            left_group,
            left.name.to_ascii_lowercase(),
            left.name.as_str(),
            left.host.as_str(),
            left.port,
            left.username.as_str(),
            left.id.as_str(),
        )
            .cmp(&(
                right_group.to_ascii_lowercase(),
                right_group,
                right.name.to_ascii_lowercase(),
                right.name.as_str(),
                right.host.as_str(),
                right.port,
                right.username.as_str(),
                right.id.as_str(),
            ))
    });

    let mut content = String::new();
    content.push_str(
        "# Exported by OxideTerm (OpenSSH ssh_config, without passwords or managed private keys)\n",
    );
    content.push_str(
        "# Tip: Add `Include <path>` at the top of ~/.ssh/config to use these hosts with ssh or VS Code.\n",
    );

    let mut summary = SshConfigExportSummary::default();
    let mut used_aliases = HashSet::new();
    let mut current_group: Option<String> = None;

    for connection in ordered {
        let host = connection.host.trim();
        if !is_safe_ssh_token(host)
            || connection.port == 0
            || std::iter::once(&connection.auth)
                .chain(connection.proxy_chain.iter().map(|h| &h.auth))
                .filter_map(SavedAuth::shared_credential_id)
                .any(|id| !logins.iter().any(|p| p.id == id))
        {
            summary.skipped_invalid += 1;
            continue;
        }

        let group_label = connection
            .group
            .as_deref()
            .map(sanitize_comment)
            .filter(|value| !value.is_empty());
        if group_label != current_group {
            current_group = group_label;
            if let Some(group) = &current_group {
                let _ = write!(content, "\n# Group: {group}\n");
            }
        }

        let alias = unique_host_alias(&connection.name, host, &mut used_aliases);
        let _ = write!(content, "\nHost {alias}\n");
        let _ = writeln!(content, "    HostName {host}");
        if connection.port != 22 {
            let _ = writeln!(content, "    Port {}", connection.port);
        }
        let username = connection.username.trim();
        if is_safe_ssh_token(username) {
            let _ = writeln!(content, "    User {username}");
        }

        let signing_agent = emit_auth_directives(
            &connection.auth,
            connection
                .options
                .ssh_config_auth
                .as_ref()
                .map(|p| &p.target),
            connection.options.identity_agent.as_deref(),
            logins,
            &mut content,
            &mut summary,
        );
        emit_algorithm_directives(&connection.options.ssh_algorithms, &mut content);

        let mut jump_blocks = String::new();
        if let Some(proxy_jump) = format_proxy_jump(
            &connection.proxy_chain,
            connection.options.ssh_config_auth.as_deref(),
            connection.options.jump_host.as_deref(),
            &alias,
            &mut used_aliases,
            &mut jump_blocks,
            logins,
            &mut summary,
        ) {
            let _ = writeln!(content, "    ProxyJump {proxy_jump}");
        }
        if connection.proxy_command.is_some() {
            summary.omitted_proxy_commands += 1;
        }

        if connection.options.agent_forwarding {
            emit_agent_forwarding(
                &mut content,
                signing_agent,
                connection.options.identity_agent.as_deref(),
                connection.options.agent_forwarding_socket.as_deref(),
            );
        }
        if connection.options.x11_forwarding.enabled {
            content.push_str("    ForwardX11 yes\n");
            if connection.options.x11_forwarding.mode == ConnectionX11ForwardingMode::Trusted {
                content.push_str("    ForwardX11Trusted yes\n");
            }
        }
        if connection.options.compression {
            content.push_str("    Compression yes\n");
        }
        if let Some(timeout) = connection
            .options
            .connect_timeout_seconds
            .filter(|value| *value > 0)
        {
            let _ = writeln!(content, "    ConnectTimeout {timeout}");
        }
        if connection.options.keep_alive_interval > 0 {
            let _ = writeln!(
                content,
                "    ServerAliveInterval {}",
                connection.options.keep_alive_interval
            );
        }
        if let Some(count_max) = connection
            .options
            .keep_alive_count_max
            .filter(|value| *value > 0)
        {
            let _ = writeln!(content, "    ServerAliveCountMax {count_max}");
        }
        content.push_str(&jump_blocks);

        summary.exported_hosts += 1;
    }

    SshConfigExport { content, summary }
}

/// Writes exported SSH hosts to a standalone file while refusing to overwrite active `~/.ssh/config`.
pub fn write_connections_to_ssh_config_file(
    path: &Path,
    connections: &[SavedConnection],
    logins: &[SshLoginCredential],
) -> Result<SshConfigExportSummary> {
    if is_protected_ssh_config_path(path) {
        bail!(
            "Refusing to overwrite ~/.ssh/config directly; export to a separate file and use Include instead"
        );
    }
    let export = export_connections_to_ssh_config(connections, logins);
    durable_write(path, export.content.as_bytes())
        .with_context(|| format!("Failed to write OpenSSH config to {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(export.summary)
}

fn is_protected_ssh_config_path(path: &Path) -> bool {
    let target = normalize_comparison_path(path);
    let protected = [default_ssh_config_path(), user_ssh_dir().join("config")];
    protected
        .into_iter()
        .any(|candidate| normalize_comparison_path(&candidate) == target)
}

fn normalize_comparison_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canonical_parent) = parent.canonicalize()
    {
        return canonical_parent.join(name);
    }
    path.to_path_buf()
}

fn emit_auth_directives<'a>(
    auth: &SavedAuth,
    identities: Option<&crate::SshIdentities>,
    identity_agent: Option<&'a str>,
    logins: &'a [SshLoginCredential],
    content: &mut String,
    summary: &mut SshConfigExportSummary,
) -> Option<&'a str> {
    if let Some((server_identity, delegate_credentials)) = auth.gssapi_options() {
        content.push_str("    GSSAPIAuthentication yes\n");
        if delegate_credentials {
            content.push_str("    GSSAPIDelegateCredentials yes\n");
        }
        if let Some(identity) = server_identity
            .map(str::trim)
            .filter(|v| is_safe_ssh_token(v))
        {
            let _ = writeln!(content, "    GSSAPIServerIdentity {identity}");
        }
    }

    if let Some(ids) = identities.filter(|p| p.configured())
        && matches!(
            auth.conventional_fallback(),
            SavedAuth::Agent | SavedAuth::Key { .. } | SavedAuth::Certificate { .. }
        )
    {
        if ids.identities_only {
            content.push_str("    IdentitiesOnly yes\n");
        }
        if ids.agent_only && !ids.identities_only {
            content.push_str("    IdentityFile none\n");
        } else {
            for file in &ids.files {
                if let Some(path) = format_ssh_path_arg(file) {
                    let _ = writeln!(content, "    IdentityFile {path}");
                }
            }
            for file in &ids.certificates {
                if let Some(path) = format_ssh_path_arg(file) {
                    let _ = writeln!(content, "    CertificateFile {path}");
                }
            }
        }
    } else {
        match auth.conventional_fallback() {
            SavedAuth::Key { key_path, .. } => {
                if let Some(formatted) = format_ssh_path_arg(key_path) {
                    let _ = writeln!(content, "    IdentityFile {formatted}");
                }
            }
            SavedAuth::Certificate {
                key_path,
                cert_path,
                ..
            } => {
                if let Some(formatted) = format_ssh_path_arg(key_path) {
                    let _ = writeln!(content, "    IdentityFile {formatted}");
                }
                if let Some(formatted) = format_ssh_path_arg(cert_path) {
                    let _ = writeln!(content, "    CertificateFile {formatted}");
                }
            }
            SavedAuth::ManagedKey { .. } => {
                // Managed keys live in the protected store and are never exported to ssh_config.
                summary.managed_key_hosts += 1;
            }
            SavedAuth::Shared { credential_id } => {
                if let Some(item) = logins.iter().find(|p| p.id == *credential_id) {
                    if item.validate().is_ok() {
                        let endpoint = if matches!(item.auth, SavedAuth::Agent) {
                            item.identity_agent.as_deref()
                        } else {
                            identity_agent
                        };
                        return emit_auth_directives(
                            &item.auth,
                            None,
                            endpoint,
                            &[],
                            content,
                            summary,
                        );
                    }
                }
                return None;
            }
            SavedAuth::Password { .. }
            | SavedAuth::KeyboardInteractive
            | SavedAuth::Agent
            | SavedAuth::KerberosPreferred { .. } => {}
        }
    }
    if let Some(agent) = identity_agent.and_then(format_ssh_path_arg) {
        let _ = writeln!(content, "    IdentityAgent {agent}");
    }
    identity_agent
}

fn emit_agent_forwarding(
    content: &mut String,
    signing: Option<&str>,
    inline: Option<&str>,
    forwarding_socket: Option<&str>,
) {
    // ForwardAgent yes follows IdentityAgent in OpenSSH. A reusable signing
    // credential must never silently become the agent exposed to the remote host.
    let selector = match forwarding_socket {
        Some(explicit) => Some(explicit),
        None if signing == inline => {
            content.push_str("    ForwardAgent yes\n");
            return;
        }
        None => inline.filter(|agent| !agent.eq_ignore_ascii_case("none")),
    };
    let value = selector.and_then(|s| {
        if s.eq_ignore_ascii_case("yes") || s.eq_ignore_ascii_case("no") {
            Some(format!("./{s}"))
        } else if s == "SSH_AUTH_SOCK" {
            Some("$SSH_AUTH_SOCK".into())
        } else {
            format_ssh_path_arg(s)
        }
    });
    let _ = writeln!(
        content,
        "    ForwardAgent {}",
        value.as_deref().unwrap_or("no")
    );
}

fn emit_algorithm_directives(preferences: &SshAlgorithmPreferences, content: &mut String) {
    for (directive, algorithms) in [
        ("KexAlgorithms", &preferences.kex),
        ("HostKeyAlgorithms", &preferences.host_key),
        ("Ciphers", &preferences.cipher),
        ("MACs", &preferences.mac),
    ] {
        if !algorithms.is_empty() && algorithms.iter().all(|name| is_literal_ssh_algorithm(name)) {
            let _ = writeln!(content, "    {directive} {}", algorithms.join(","));
        }
    }
}

fn format_proxy_jump(
    proxy_chain: &[SavedProxyHop],
    policy: Option<&crate::SshImportPolicy>,
    jump_host: Option<&str>,
    target_alias: &str,
    used_aliases: &mut HashSet<String>,
    jump_blocks: &mut String,
    logins: &[SshLoginCredential],
    summary: &mut SshConfigExportSummary,
) -> Option<String> {
    if !proxy_chain.is_empty() {
        let mut hops = Vec::with_capacity(proxy_chain.len());
        for (index, hop) in proxy_chain.iter().enumerate() {
            let host = hop.host.trim();
            if !is_safe_proxy_jump_host(host) || hop.port == 0 {
                continue;
            }
            let user = hop.username.trim();
            let mut algorithms = String::new();
            emit_algorithm_directives(&hop.ssh_algorithms, &mut algorithms);
            let signing_agent = emit_auth_directives(
                &hop.auth,
                policy.and_then(|p| p.hop(index, &hop.host, hop.port, &hop.username)),
                hop.identity_agent.as_deref(),
                logins,
                &mut algorithms,
                summary,
            );
            if hop.agent_forwarding {
                emit_agent_forwarding(
                    &mut algorithms,
                    signing_agent,
                    hop.identity_agent.as_deref(),
                    hop.agent_forwarding_socket.as_deref(),
                );
            }
            if !algorithms.is_empty() {
                // A ProxyJump endpoint cannot carry algorithm directives inline.
                // Use a dedicated alias so the policy doesn't affect other uses of the host.
                let name = format!("{target_alias}-jump-{}", index + 1);
                let alias = unique_host_alias(&name, host, used_aliases);
                let _ = write!(jump_blocks, "\nHost {alias}\n    HostName {host}\n");
                if is_safe_ssh_token(user) {
                    let _ = writeln!(jump_blocks, "    User {user}");
                }
                let _ = writeln!(jump_blocks, "    Port {}", hop.port);
                jump_blocks.push_str(&algorithms);
                hops.push(alias);
                continue;
            }
            let formatted_host = if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]")
            } else {
                host.to_string()
            };
            let mut entry = String::new();
            if is_safe_proxy_jump_user(user) {
                entry.push_str(user);
                entry.push('@');
            }
            entry.push_str(&formatted_host);
            if hop.port != 22 {
                let _ = write!(entry, ":{}", hop.port);
            }
            hops.push(entry);
        }
        if !hops.is_empty() {
            return Some(hops.join(","));
        }
    }

    jump_host
        .map(str::trim)
        .filter(|value| is_safe_ssh_token(value))
        .map(str::to_string)
}

fn unique_host_alias(name: &str, host: &str, used: &mut HashSet<String>) -> String {
    let base = sanitize_host_alias(name)
        .or_else(|| sanitize_host_alias(host))
        .unwrap_or_else(|| "host".to_string());
    if used.insert(base.to_ascii_lowercase()) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn sanitize_host_alias(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.trim().chars() {
        let invalid = ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, '*' | '?' | '!' | '#' | '"' | '\'' | '\\' | '=');
        if invalid {
            if !out.is_empty() && !last_dash {
                out.push('-');
                last_dash = true;
            }
        } else {
            out.push(ch);
            last_dash = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    (!out.is_empty()).then_some(out)
}

fn sanitize_comment(raw: &str) -> String {
    raw.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .trim()
        .to_string()
}

fn is_safe_ssh_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| !ch.is_whitespace() && !ch.is_control() && !matches!(ch, '"' | '\'' | '#'))
}

fn is_safe_proxy_jump_host(value: &str) -> bool {
    is_safe_ssh_token(value) && !value.contains([',', '@'])
}

fn is_safe_proxy_jump_user(value: &str) -> bool {
    is_safe_ssh_token(value) && !value.contains([',', '@', ':'])
}

fn format_ssh_path_arg(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|ch| ch.is_control() || ch == '"') {
        return None;
    }
    if trimmed.chars().any(|ch| ch.is_whitespace() || ch == '#') {
        Some(format!("\"{trimmed}\""))
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::{
        CONFIG_VERSION, ConnectionOptions, SavedProxyCommand, SavedUpstreamProxyPolicy,
        SecretString, list_ssh_config_hosts_from_path, saved_connection_from_ssh_host,
    };

    fn sample_connection(name: &str, host: &str, auth: SavedAuth) -> SavedConnection {
        SavedConnection {
            id: format!("id-{name}"),
            version: CONFIG_VERSION,
            name: name.to_string(),
            group: Some("Prod/Edge".to_string()),
            notes: Some("DO NOT EXPORT SECRET NOTE".to_string()),
            host: host.to_string(),
            port: 2222,
            username: "deploy".to_string(),
            auth,
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            options: ConnectionOptions::default(),
            post_connect_command: None,
            privilege_credentials: Vec::new(),
            created_at: Utc::now(),
            last_used_at: None,
            updated_at: None,
            color: None,
            icon_background_color: None,
            icon: None,
            tags: Vec::new(),
        }
    }

    #[test]
    fn ssh_config_round_trips_explicit_guomi_algorithms_for_host_and_jump() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        std::fs::write(
            &path,
            concat!(
                "Host euler\n",
                "  HostName euler.example\n",
                "  Compression yes\n",
                "  KexAlgorithms sm2-sm3\n",
                "  HostKeyAlgorithms sm2\n",
                "  Ciphers sm4-ctr,sm4-cbc\n",
                "  MACs hmac-sm3,hmac-sm3-etm@openssh.com\n",
                "  ProxyJump gateway\n",
                "Host gateway\n",
                "  HostName gateway.example\n",
                "  User operator\n",
                "  Port 2222\n",
                "  Ciphers sm4-cbc\n",
                "Host *\n",
                "  Ciphers aes256-ctr\n",
            ),
        )
        .unwrap();
        let import = |path: &Path| {
            let host = list_ssh_config_hosts_from_path(path, &HashSet::new())
                .unwrap()
                .into_iter()
                .find(|host| host.alias == "euler")
                .unwrap();
            saved_connection_from_ssh_host(host).unwrap()
        };
        let saved = import(&path);
        let expected = SshAlgorithmPreferences {
            kex: vec!["sm2-sm3".to_string()],
            host_key: vec!["sm2".to_string()],
            cipher: vec!["sm4-ctr".to_string(), "sm4-cbc".to_string()],
            mac: vec![
                "hmac-sm3".to_string(),
                "hmac-sm3-etm@openssh.com".to_string(),
            ],
            compression: vec![
                "zlib@openssh.com".to_string(),
                "zlib".to_string(),
                "none".to_string(),
            ],
        };
        assert_eq!(saved.options.ssh_algorithms, expected);
        assert_eq!(saved.proxy_chain[0].ssh_algorithms.cipher, ["sm4-cbc"]);

        let export_path = dir.path().join(DEFAULT_SSH_CONFIG_EXPORT_FILENAME);
        write_connections_to_ssh_config_file(&export_path, &[saved], &[]).unwrap();
        let exported = std::fs::read_to_string(&export_path).unwrap();
        assert!(exported.contains("    Ciphers sm4-ctr,sm4-cbc\n"));
        assert!(exported.contains("    MACs hmac-sm3,hmac-sm3-etm@openssh.com\n"));
        let reimported = import(&export_path);
        assert_eq!(reimported.options.ssh_algorithms, expected);
        let jump = &reimported.proxy_chain[0];
        assert_eq!(
            (jump.host.as_str(), jump.username.as_str(), jump.port),
            ("gateway.example", "operator", 2222)
        );
        assert_eq!(jump.ssh_algorithms.cipher, ["sm4-cbc"]);
    }

    #[test]
    fn ssh_config_export_round_trips_options_proxy_jump_and_omits_all_secrets() {
        let mut key_conn = sample_connection(
            "Prod GPU *1*",
            "gpu.example.com",
            SavedAuth::Certificate {
                key_path: "~/.ssh/my key/id_ed25519".to_string(),
                cert_path: "~/.ssh/id_ed25519-cert.pub".to_string(),
                has_passphrase: true,
                passphrase_keychain_id: Some("kc-passphrase".to_string()),
                plaintext_passphrase: Some(SecretString::new("super-secret-passphrase")),
            },
        );
        key_conn.proxy_chain = vec![
            SavedProxyHop {
                saved_connection_id: None,
                totp_credential_id: Some("totp-hop".to_string()),
                host: "bastion.example.com".to_string(),
                port: 22,
                username: "jump".to_string(),
                auth: SavedAuth::Agent,
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: SshAlgorithmPreferences::default(),
            },
            SavedProxyHop {
                saved_connection_id: None,
                totp_credential_id: None,
                host: "inner.example.com".to_string(),
                port: 2200,
                username: "ops".to_string(),
                auth: SavedAuth::Agent,
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: SshAlgorithmPreferences::default(),
            },
        ];
        key_conn.options.agent_forwarding = true;
        key_conn.options.compression = true;
        key_conn.options.connect_timeout_seconds = Some(15);
        key_conn.options.keep_alive_interval = 30;
        key_conn.options.keep_alive_count_max = Some(3);
        key_conn.proxy_command = Some(SavedProxyCommand {
            keychain_id: Some("kc-proxy-cmd".to_string()),
            plaintext_command: Some(SecretString::new("nc -X connect secret-proxy %h %p")),
        });

        let mut password_conn = sample_connection(
            "Prod GPU *1*",
            "db.example.com",
            SavedAuth::Password {
                empty_password: false,
                keychain_id: Some("kc-pw".to_string()),
                plaintext_password: Some(SecretString::new("top-secret-db-password")),
            },
        );
        password_conn.id = "id-db".to_string();
        password_conn.port = 22;

        let mut managed_conn = sample_connection(
            "Managed Host",
            "managed.example.com",
            SavedAuth::ManagedKey {
                key_id: "managed-key-secret-id".to_string(),
                passphrase_keychain_id: None,
                plaintext_passphrase: Some(SecretString::new("managed-passphrase")),
            },
        );
        managed_conn.id = "id-managed".to_string();

        let mut invalid_conn = sample_connection(
            "Injected",
            "evil.example.com\nProxyCommand sh -c pwned",
            SavedAuth::Agent,
        );
        invalid_conn.id = "id-invalid".to_string();

        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join(DEFAULT_SSH_CONFIG_EXPORT_FILENAME);
        let summary = write_connections_to_ssh_config_file(
            &output,
            &[key_conn, password_conn, managed_conn, invalid_conn],
            &[],
        )
        .unwrap();

        assert_eq!(summary.exported_hosts, 3);
        assert_eq!(summary.skipped_invalid, 1);
        assert_eq!(summary.managed_key_hosts, 1);
        assert_eq!(summary.omitted_proxy_commands, 1);

        let rendered = std::fs::read_to_string(&output).unwrap();
        for forbidden in [
            "DO NOT EXPORT SECRET NOTE",
            "super-secret-passphrase",
            "top-secret-db-password",
            "managed-key-secret-id",
            "managed-passphrase",
            "secret-proxy",
            "ProxyCommand",
            "pwned",
        ] {
            assert!(!rendered.contains(forbidden), "must not leak {forbidden}");
        }

        let parsed = list_ssh_config_hosts_from_path(&output, &HashSet::new()).unwrap();
        assert_eq!(parsed.len(), 3);
        let gpu = parsed
            .iter()
            .find(|h| h.hostname.as_deref() == Some("gpu.example.com"))
            .unwrap();
        // Deterministic ordering places db.example.com before gpu.example.com when names collide.
        assert_eq!(gpu.alias, "Prod-GPU-1-2");
        assert_eq!(gpu.port, Some(2222));
        assert_eq!(gpu.user.as_deref(), Some("deploy"));
        assert!(rendered.contains("    IdentityFile \"~/.ssh/my key/id_ed25519\"\n"));
        assert!(rendered.contains("    CertificateFile ~/.ssh/id_ed25519-cert.pub\n"));
        assert!(
            gpu.identities
                .keys()
                .next()
                .is_some_and(|path| path.ends_with(".ssh/my key/id_ed25519")),
            "unexpected identity_file: {:?}",
            gpu.identities
        );
        assert!(
            gpu.identities
                .certs()
                .next()
                .is_some_and(|path| path.ends_with(".ssh/id_ed25519-cert.pub")),
            "unexpected certificate_file: {:?}",
            gpu.identities
        );
        assert!(gpu.agent_forwarding);
        assert_eq!(gpu.compression, Some(true));
        assert_eq!(gpu.connect_timeout_seconds, Some(15));
        assert_eq!(gpu.keep_alive_interval_seconds, Some(30));
        assert_eq!(gpu.keep_alive_count_max, Some(3));
        assert_eq!(gpu.proxy_chain.len(), 2);
        assert_eq!(gpu.proxy_chain[0].host, "bastion.example.com");
        assert_eq!(gpu.proxy_chain[0].user.as_deref(), Some("jump"));
        assert_eq!(gpu.proxy_chain[1].host, "inner.example.com");
        assert_eq!(gpu.proxy_chain[1].port, Some(2200));

        let db = parsed
            .iter()
            .find(|h| h.hostname.as_deref() == Some("db.example.com"))
            .unwrap();
        assert_eq!(db.alias, "Prod-GPU-1");
    }

    #[test]
    fn ssh_config_export_refuses_to_overwrite_default_ssh_config_path() {
        let protected = default_ssh_config_path();
        let error = write_connections_to_ssh_config_file(&protected, &[], &[])
            .expect_err("active ~/.ssh/config must not be overwritten directly");
        assert!(error.to_string().contains("~/.ssh/config"));
    }
}
