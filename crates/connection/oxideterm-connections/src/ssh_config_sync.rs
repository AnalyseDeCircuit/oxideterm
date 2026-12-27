use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

use anyhow::Result;

use crate::{
    ConnectionStore, SSH_CONFIG_TAG, SSH_PROXY_COMMAND_TAG, SSH_REMOTE_COMMAND_TAG, SavedAuth,
    SavedConnection, SshConfigHost, list_ssh_config_hosts_from_path,
    saved_connection_from_ssh_host_with_policy,
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SshConfigSyncOutcome {
    pub imported: Vec<String>,
    pub updated: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
}

pub struct SshConfigSyncService {
    pub use_agent: bool,
    stop_tx: Option<mpsc::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl SshConfigSyncService {
    pub fn start(
        connection_store_path: PathBuf,
        ssh_config_path: PathBuf,
        interval: Duration,
    ) -> Self {
        Self::start_with_policy(connection_store_path, ssh_config_path, interval, false)
    }
    pub fn start_with_policy(
        connection_store_path: PathBuf,
        ssh_config_path: PathBuf,
        interval: Duration,
        use_agent: bool,
    ) -> Self {
        let (stop_tx, stop_rx) = mpsc::channel();
        let interval = interval.max(Duration::from_secs(1));
        let worker = thread::Builder::new()
            .name("oxideterm-ssh-config-sync".to_string())
            .spawn(move || {
                let mut previous_hosts = None;
                loop {
                    let hosts = list_ssh_config_hosts_from_path(&ssh_config_path, &HashSet::new());
                    if let Ok(hosts) = hosts
                        && previous_hosts.as_ref() != Some(&hosts)
                    {
                        // The connection layer owns parsing, drift calculation,
                        // and persistence; GPUI only observes the resulting store file.
                        if sync_resolved_ssh_config_hosts(
                            &connection_store_path,
                            hosts.clone(),
                            use_agent,
                        )
                        .is_ok()
                        {
                            previous_hosts = Some(hosts);
                        }
                    }
                    match stop_rx.recv_timeout(interval) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            })
            .ok();
        Self {
            use_agent,
            stop_tx: Some(stop_tx),
            worker,
        }
    }
}

impl Drop for SshConfigSyncService {
    fn drop(&mut self) {
        if let Some(stop_tx) = self.stop_tx.take() {
            let _ = stop_tx.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn sync_ssh_config_path_into_store(
    connection_store_path: &Path,
    ssh_config_path: &Path,
) -> Result<SshConfigSyncOutcome> {
    let hosts = list_ssh_config_hosts_from_path(ssh_config_path, &HashSet::new())?;
    sync_resolved_ssh_config_hosts(connection_store_path, hosts, false)
}

fn sync_resolved_ssh_config_hosts(
    connection_store_path: &Path,
    hosts: Vec<SshConfigHost>,
    use_agent: bool,
) -> Result<SshConfigSyncOutcome> {
    let mut store = ConnectionStore::load(connection_store_path.to_path_buf())?;
    let mut pending = Vec::new();
    let mut outcome = SshConfigSyncOutcome::default();

    let mut by_name = HashMap::new();
    let mut occupied = HashSet::new();
    for saved in store.connections() {
        occupied.insert(saved.name.to_ascii_lowercase());
        if saved.tags.iter().any(|t| t == SSH_CONFIG_TAG) {
            let name = saved
                .options
                .ssh_config_auth
                .as_ref()
                .map_or(saved.name.as_str(), |p| p.alias.as_str());
            by_name.entry(name.to_ascii_lowercase()).or_insert(saved);
        }
    }
    for host in hosts {
        let alias = host.alias.clone();
        let key = alias.to_ascii_lowercase();
        let existing = by_name.get(&key).copied();
        let choice = existing
            .and_then(|row| row.options.ssh_config_auth.as_ref())
            .map_or(use_agent, |policy| policy.use_agent);
        let Ok(mut resolved) = saved_connection_from_ssh_host_with_policy(host, choice) else {
            outcome.failed.push(alias);
            continue;
        };
        let Some(existing) = existing else {
            if occupied.contains(&key) {
                outcome.skipped.push(alias);
                continue;
            }
            pending.push(resolved);
            outcome.imported.push(alias);
            continue;
        };
        if !existing.name.eq_ignore_ascii_case(&alias) && occupied.contains(&key) {
            // A same-name manual connection always wins over automatic import.
            outcome.skipped.push(alias);
            continue;
        }

        let prior = existing.options.ssh_config_auth.as_deref();
        let bound = |auth: &SavedAuth| {
            !matches!(
                auth.conventional_fallback(),
                SavedAuth::Agent
                    | SavedAuth::Key {
                        has_passphrase: false,
                        passphrase_keychain_id: None,
                        plaintext_passphrase: None,
                        ..
                    }
                    | SavedAuth::Certificate {
                        has_passphrase: false,
                        passphrase_keychain_id: None,
                        plaintext_passphrase: None,
                        ..
                    }
            )
        };
        let manual = |auth: &SavedAuth, next: &SavedAuth, ids: Option<&crate::SshIdentities>| {
            bound(auth)
                || ids.is_some_and(|p| p.manual)
                || (ids.is_none()
                    && matches!(auth.conventional_fallback(), SavedAuth::Agent)
                    && !auth_source_matches(auth, next))
        };
        let keep_target = manual(&existing.auth, &resolved.auth, prior.map(|p| &p.target));
        let bound_route = keep_target
            || existing.options.login_actions.is_some()
            || existing.options.totp_credential_id.is_some()
            || !existing.privilege_credentials.is_empty()
            || existing.options.pre_connect_command.is_some()
            || (existing.post_connect_command().is_some()
                && !has_remote_command_tag(&existing.tags))
            || existing.options.jump_host.is_some()
            || existing.proxy_command.is_some()
            || prior.is_some_and(|p| p.hops.iter().any(|h| h.identities.manual))
            || existing.proxy_chain.iter().any(|h| {
                bound(&h.auth) || h.totp_credential_id.is_some() || h.saved_connection_id.is_some()
            });
        if bound_route {
            // A changed external alias must not carry a local login to another destination or route.
            if existing.host != resolved.host
                || existing.port != resolved.port
                || existing.username != resolved.username
                || existing.proxy_chain.len() != resolved.proxy_chain.len()
                || !existing
                    .proxy_chain
                    .iter()
                    .zip(&resolved.proxy_chain)
                    .all(|(a, b)| a.host == b.host && a.port == b.port && a.username == b.username)
                || existing.proxy_command.is_some()
                || existing.tags.iter().any(|t| t == SSH_PROXY_COMMAND_TAG)
                    != resolved.tags.iter().any(|t| t == SSH_PROXY_COMMAND_TAG)
            {
                outcome.skipped.push(alias);
                continue;
            }
        }
        let policy = resolved
            .options
            .ssh_config_auth
            .as_mut()
            .expect("OpenSSH import policy");
        if keep_target || auth_source_matches(&existing.auth, &resolved.auth) {
            resolved.auth = existing.auth.clone();
        }
        if keep_target {
            policy.target = prior.map(|p| p.target.clone()).unwrap_or_default();
            if existing.auth.shared_credential_id().is_none() {
                if prior.is_none() {
                    policy.target.manual_override();
                }
                resolved
                    .options
                    .identity_agent
                    .clone_from(&existing.options.identity_agent);
            }
        }
        for (i, (new, old)) in resolved
            .proxy_chain
            .iter_mut()
            .zip(&existing.proxy_chain)
            .enumerate()
        {
            if new.host != old.host || new.port != old.port || new.username != old.username {
                continue;
            }
            let ids = prior.and_then(|p| p.hop(i, &old.host, old.port, &old.username));
            if manual(&old.auth, &new.auth, ids) {
                new.auth = old.auth.clone();
                let retained = &mut policy.hops[i].identities;
                *retained = ids.cloned().unwrap_or_default();
                if old.auth.shared_credential_id().is_none() {
                    if ids.is_none() {
                        retained.manual_override();
                    }
                    new.identity_agent.clone_from(&old.identity_agent);
                }
            } else if auth_source_matches(&old.auth, &new.auth) {
                new.auth = old.auth.clone();
            }
            new.totp_credential_id.clone_from(&old.totp_credential_id);
            new.saved_connection_id.clone_from(&old.saved_connection_id);
            new.legacy_ssh_compatibility = old.legacy_ssh_compatibility;
        }
        if existing
            .options
            .ssh_channel_strategy
            .requires_dedicated_consumers()
        {
            resolved.options.agent_forwarding = false;
            resolved.options.x11_forwarding = Default::default();
        }
        if ssh_config_fields_match(existing, &resolved) {
            outcome.skipped.push(alias);
            continue;
        }
        resolved.id.clone_from(&existing.id);
        resolved.name.clone_from(&existing.name);
        resolved.notes.clone_from(&existing.notes);
        resolved
            .icon_background_color
            .clone_from(&existing.icon_background_color);
        resolved.group.clone_from(&existing.group);
        resolved.color.clone_from(&existing.color);
        resolved.icon.clone_from(&existing.icon);
        resolved.tags = merged_ssh_config_tags(&existing.tags, &resolved.tags);
        // Only the imported fields belong to OpenSSH; preserve local settings.
        let mut options = existing.options.clone();
        options.ssh_config_auth = resolved.options.ssh_config_auth;
        options.keep_alive_interval = resolved.options.keep_alive_interval;
        options.keep_alive_count_max = resolved.options.keep_alive_count_max;
        options.compression = resolved.options.compression;
        options.ssh_algorithms = resolved.options.ssh_algorithms;
        options.connect_timeout_seconds = resolved.options.connect_timeout_seconds;
        options.agent_forwarding = resolved.options.agent_forwarding;
        options.identity_agent = resolved.options.identity_agent;
        options.agent_forwarding_socket = resolved.options.agent_forwarding_socket;
        options.x11_forwarding = resolved.options.x11_forwarding;
        if has_remote_command_tag(&existing.tags) || has_remote_command_tag(&resolved.tags) {
            // Removing RemoteCommand must also clear the previously managed command.
            options.post_connect_command = resolved.options.post_connect_command;
            resolved.post_connect_command = None;
        } else {
            resolved
                .post_connect_command
                .clone_from(&existing.post_connect_command);
        }
        resolved.options = options;
        resolved.upstream_proxy.clone_from(&existing.upstream_proxy);
        pending.push(resolved);
        outcome.updated.push(alias);
    }

    if !pending.is_empty() {
        store.save_ssh_config_batch(pending)?;
    }
    Ok(outcome)
}

fn ssh_config_fields_match(existing: &SavedConnection, resolved: &SavedConnection) -> bool {
    existing.host == resolved.host
        && existing.port == resolved.port
        && existing.username == resolved.username
        && auth_source_matches(&existing.auth, &resolved.auth)
        && existing.options.ssh_config_auth == resolved.options.ssh_config_auth
        && existing.options.keep_alive_interval == resolved.options.keep_alive_interval
        && existing.options.keep_alive_count_max == resolved.options.keep_alive_count_max
        && existing.options.compression == resolved.options.compression
        && existing.options.ssh_algorithms == resolved.options.ssh_algorithms
        && existing.options.connect_timeout_seconds == resolved.options.connect_timeout_seconds
        && existing.options.agent_forwarding == resolved.options.agent_forwarding
        && existing.options.identity_agent == resolved.options.identity_agent
        && existing.options.agent_forwarding_socket == resolved.options.agent_forwarding_socket
        && existing.options.x11_forwarding == resolved.options.x11_forwarding
        && remote_command_fields_match(existing, resolved)
        && existing.proxy_chain.len() == resolved.proxy_chain.len()
        && existing
            .proxy_chain
            .iter()
            .zip(&resolved.proxy_chain)
            .all(|(existing, resolved)| {
                existing.host == resolved.host
                    && existing.port == resolved.port
                    && existing.username == resolved.username
                    && auth_source_matches(&existing.auth, &resolved.auth)
                    && existing.ssh_algorithms == resolved.ssh_algorithms
                    && existing.agent_forwarding == resolved.agent_forwarding
                    && existing.identity_agent == resolved.identity_agent
                    && existing.agent_forwarding_socket == resolved.agent_forwarding_socket
            })
        && has_proxy_command_tag(&existing.tags) == has_proxy_command_tag(&resolved.tags)
}

fn has_proxy_command_tag(tags: &[String]) -> bool {
    tags.iter().any(|tag| tag == SSH_PROXY_COMMAND_TAG)
}

fn has_remote_command_tag(tags: &[String]) -> bool {
    tags.iter().any(|tag| tag == SSH_REMOTE_COMMAND_TAG)
}

fn remote_command_fields_match(existing: &SavedConnection, resolved: &SavedConnection) -> bool {
    let existing_managed = has_remote_command_tag(&existing.tags);
    let resolved_managed = has_remote_command_tag(&resolved.tags);
    existing_managed == resolved_managed
        && (!resolved_managed || existing.post_connect_command() == resolved.post_connect_command())
}

fn merged_ssh_config_tags(existing: &[String], resolved: &[String]) -> Vec<String> {
    let mut tags = existing
        .iter()
        .filter(|tag| !matches!(tag.as_str(), SSH_PROXY_COMMAND_TAG | SSH_REMOTE_COMMAND_TAG))
        .cloned()
        .collect::<Vec<_>>();
    if has_proxy_command_tag(resolved) {
        tags.push(SSH_PROXY_COMMAND_TAG.to_string());
    }
    if has_remote_command_tag(resolved) {
        tags.push(SSH_REMOTE_COMMAND_TAG.to_string());
    }
    tags
}

pub(crate) fn auth_source_matches(existing: &SavedAuth, resolved: &SavedAuth) -> bool {
    if existing.gssapi_options() != resolved.gssapi_options() {
        return false;
    }
    let existing = existing.conventional_fallback();
    let resolved = resolved.conventional_fallback();
    match (existing, resolved) {
        (
            SavedAuth::Shared {
                credential_id: left,
            },
            SavedAuth::Shared {
                credential_id: right,
            },
        ) => left == right,
        (SavedAuth::Password { .. }, SavedAuth::Password { .. }) => true,
        (
            SavedAuth::ManagedKey { key_id: left, .. },
            SavedAuth::ManagedKey { key_id: right, .. },
        ) => left == right,
        (SavedAuth::Agent, SavedAuth::Agent)
        | (SavedAuth::KeyboardInteractive, SavedAuth::KeyboardInteractive) => true,
        (
            SavedAuth::Key {
                key_path: existing_path,
                ..
            },
            SavedAuth::Key {
                key_path: resolved_path,
                ..
            },
        ) => existing_path == resolved_path,
        (
            SavedAuth::Certificate {
                key_path: existing_key,
                cert_path: existing_cert,
                ..
            },
            SavedAuth::Certificate {
                key_path: resolved_key,
                cert_path: resolved_cert,
                ..
            },
        ) => existing_key == resolved_key && existing_cert == resolved_cert,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConnectionTerminalOptions, SaveConnectionRequest, SavedUpstreamProxyPolicy};
    use uuid::Uuid;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("oxideterm-ssh-sync-{name}-{}", Uuid::new_v4()))
    }

    fn write_config(path: &Path, hostname: &str) {
        std::fs::write(
            path,
            format!("Host production\n  HostName {hostname}\n  User deploy\n  Port 2222\n"),
        )
        .unwrap();
    }

    #[test]
    fn sync_imports_new_hosts_and_updates_only_managed_connections() {
        let directory = temp_path("managed-update");
        std::fs::create_dir_all(&directory).unwrap();
        let config_path = directory.join("config");
        let store_path = directory.join("connections.json");
        write_config(&config_path, "old.example.com");

        let first = sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        assert_eq!(first.imported, vec!["production"]);
        let mut store = ConnectionStore::load(store_path.clone()).unwrap();
        let original = store.connections()[0].clone();
        store
            .move_to_group(std::slice::from_ref(&original.id), Some("Custom Group"))
            .unwrap();

        write_config(&config_path, "new.example.com");
        let second = sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        assert_eq!(second.updated, vec!["production"]);
        let store = ConnectionStore::load(&store_path).unwrap();
        let updated = &store.connections()[0];
        assert_eq!(updated.id, original.id);
        assert_eq!(updated.host, "new.example.com");
        assert_eq!(updated.group.as_deref(), Some("Custom Group"));
        let external = directory.join("other.json");
        let rewrite = |key: &str, port: u16| {
            std::fs::write(&config_path,format!("Host prod\n HostName main.example\n User app\n IdentityFile {key}\n ProxyJump ops@bastion\n ServerAliveInterval {port}\nHost bastion\n IdentityFile gateway\n")).unwrap()
        };
        rewrite("first", 15);
        let hosts = list_ssh_config_hosts_from_path(&config_path, &HashSet::new()).unwrap();
        sync_resolved_ssh_config_hosts(&external, hosts, true).unwrap();
        rewrite("second", 45);
        sync_ssh_config_path_into_store(&external, &config_path).unwrap();
        let synced = ConnectionStore::load(&external).unwrap();
        let row = synced
            .connections()
            .iter()
            .find(|c| c.name == "prod")
            .unwrap();
        assert!(matches!(row.auth, SavedAuth::Agent));
        assert!(matches!(row.proxy_chain[0].auth, SavedAuth::Agent));
        assert_eq!(row.options.keep_alive_interval, 45);
        assert_eq!(
            row.options.ssh_config_auth.as_ref().unwrap().target.files,
            ["second"]
        );
        let stable = sync_ssh_config_path_into_store(&external, &config_path).unwrap();
        assert!(
            stable.updated.is_empty() && stable.imported.is_empty() && stable.failed.is_empty()
        );
        assert!(stable.skipped.iter().any(|alias| alias == "prod"));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn shared_login_sync_updates_agent_options_only_while_target_and_hops_match() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("config");
        let store_path = directory.path().join("connections.json");
        let write = |host: &str, second_hop: &str, forwarding: &str, socket: &str| {
            std::fs::write(&config_path, format!(
                "Host production\n  HostName {host}\n  User deploy\n  ProxyJump a@first.example,b@{second_hop}\n  ForwardAgent {forwarding}\n  IdentityAgent ~/.ssh/{socket}\n"
            )).unwrap();
        };
        write("prod.example.com", "second.example", "no", "agent-a.sock");
        sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        let mut store = ConnectionStore::load(&store_path).unwrap();
        let login = store
            .save_ssh_login_credential(None, "Deployment", SavedAuth::Agent, None)
            .unwrap();
        let mut connection = store.connections()[0].clone();
        connection.auth = SavedAuth::Shared {
            credential_id: login.id.clone(),
        };
        connection.proxy_chain[1].auth = connection.auth.clone();
        store.upsert_imported_connection(connection).unwrap();

        write("prod.example.com", "second.example", "yes", "agent-b.sock");
        let outcome = sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        assert_eq!(outcome.updated, ["production"]);
        for (host, second_hop) in [
            ("replacement.example", "second.example"),
            ("prod.example.com", "replacement.example"),
        ] {
            write(host, second_hop, "no", "agent-c.sock");
            let outcome = sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
            assert_eq!(outcome.skipped, ["production"]);
            let store = ConnectionStore::load(&store_path).unwrap();
            let connection = &store.connections()[0];
            assert_eq!(connection.host, "prod.example.com");
            assert_eq!(connection.proxy_chain[1].host, "second.example");
            assert_eq!(
                connection.auth.shared_credential_id(),
                Some(login.id.as_str())
            );
            assert_eq!(
                connection.proxy_chain[1].auth.shared_credential_id(),
                Some(login.id.as_str())
            );
            assert!(connection.options.agent_forwarding);
            assert!(
                connection
                    .options
                    .identity_agent
                    .as_deref()
                    .is_some_and(|path| path.ends_with("/.ssh/agent-b.sock"))
            );
        }
    }

    #[test]
    fn sync_tracks_remote_command_without_overwriting_app_owned_commands() {
        let directory = temp_path("remote-command");
        std::fs::create_dir_all(&directory).unwrap();
        let config_path = directory.join("config");
        let store_path = directory.join("connections.json");
        std::fs::write(
            &config_path,
            "Host production\n  HostName prod.example.com\n  RemoteCommand echo first\n",
        )
        .unwrap();

        sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        let store = ConnectionStore::load(&store_path).unwrap();
        assert_eq!(
            store.connections()[0].post_connect_command(),
            Some("echo first")
        );
        assert!(has_remote_command_tag(&store.connections()[0].tags));

        std::fs::write(
            &config_path,
            "Host production\n  HostName prod.example.com\n  RemoteCommand none\n",
        )
        .unwrap();
        sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        let store = ConnectionStore::load(&store_path).unwrap();
        assert!(store.connections()[0].post_connect_command().is_none());
        assert!(has_remote_command_tag(&store.connections()[0].tags));

        std::fs::write(
            &config_path,
            "Host production\n  HostName prod.example.com\n",
        )
        .unwrap();
        sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        let mut store = ConnectionStore::load(&store_path).unwrap();
        assert!(!has_remote_command_tag(&store.connections()[0].tags));
        let mut connection = store.connections()[0].clone();
        connection.options.post_connect_command = Some("echo app-owned".to_string());
        store
            .upsert_imported_connections_transaction(vec![connection])
            .unwrap();

        let outcome = sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();
        let store = ConnectionStore::load(&store_path).unwrap();
        assert_eq!(outcome.skipped, vec!["production"]);
        assert_eq!(
            store.connections()[0].post_connect_command(),
            Some("echo app-owned")
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn sync_never_overwrites_a_same_name_manual_connection() {
        let directory = temp_path("manual-conflict");
        std::fs::create_dir_all(&directory).unwrap();
        let config_path = directory.join("config");
        let store_path = directory.join("connections.json");
        write_config(&config_path, "config.example.com");
        let mut store = ConnectionStore::load(store_path.clone()).unwrap();
        store
            .upsert(SaveConnectionRequest {
                pre_connect_command: None,
                totp_credential_id: None,
                id: None,
                name: "production".to_string(),
                group: None,
                notes: None,
                host: "manual.example.com".to_string(),
                port: 22,
                username: "admin".to_string(),
                auth: SavedAuth::Agent,
                proxy_chain: Vec::new(),
                upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
                proxy_command: None,
                color: None,
                icon_background_color: None,
                icon: None,
                tags: Vec::new(),
                connect_timeout_seconds: crate::DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
                keep_alive_interval_seconds: crate::DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS,
                keep_alive_count_max: crate::DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX,
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: crate::SshAlgorithmPreferences::default(),
                x11_forwarding: crate::ConnectionX11ForwardingOptions::default(),
                dedicated_new_terminal_connection: false,
                open_sftp_on_connect: false,
                ssh_channel_strategy: crate::SshChannelStrategy::default(),
                post_connect_command: None,
                default_project_directory: None,
                disable_remote_env_detection: false,
                terminal: ConnectionTerminalOptions::default(),
            })
            .unwrap();

        let outcome = sync_ssh_config_path_into_store(&store_path, &config_path).unwrap();

        assert_eq!(outcome.skipped, vec!["production"]);
        let store = ConnectionStore::load(store_path).unwrap();
        assert_eq!(store.connections()[0].host, "manual.example.com");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn sync_updates_only_the_proxy_command_capability_marker() {
        let existing = vec![SSH_CONFIG_TAG.to_string(), "custom".to_string()];
        let resolved = vec![
            SSH_CONFIG_TAG.to_string(),
            SSH_PROXY_COMMAND_TAG.to_string(),
        ];

        let added = merged_ssh_config_tags(&existing, &resolved);
        let removed = merged_ssh_config_tags(&added, &[SSH_CONFIG_TAG.to_string()]);

        assert_eq!(
            added,
            [
                SSH_CONFIG_TAG.to_string(),
                "custom".to_string(),
                SSH_PROXY_COMMAND_TAG.to_string(),
            ]
        );
        assert_eq!(removed, [SSH_CONFIG_TAG.to_string(), "custom".to_string()]);
    }
}
