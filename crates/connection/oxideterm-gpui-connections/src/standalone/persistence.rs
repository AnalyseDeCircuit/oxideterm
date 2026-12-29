// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_connections::{
    MoshProfile, RemoteDesktopProfile, SavedAuth, SavedEtJumphost, SavedEtProfile, SavedEtTunnel,
    SavedEtTunnelEndpoint, SavedProxyHop, SavedUpstreamProxyAuth, SavedUpstreamProxyConfig,
    SavedUpstreamProxyPolicy, SavedUpstreamProxyProtocol,
};
use oxideterm_ssh::AuthMethod;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Serialize, Deserialize)]
struct SessionSnapshot {
    id: String,
    title: String,
    kind: StandaloneConnectionKind,
    launch: LaunchSnapshot,
}

// Only this projection crosses the disk boundary. Runtime launch values own credentials,
// provider processes and attempt identities and must never derive Serialize.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum LaunchSnapshot {
    Saved {
        profile_id: String,
    },
    Serial {
        config: SerialSessionConfig,
        terminal: ConnectionTerminalOptions,
    },
    Telnet {
        config: TelnetSessionConfig,
        #[serde(default = "oxideterm_connections::default_telnet_upstream_proxy")]
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal: ConnectionTerminalOptions,
    },
    Container {
        config: oxideterm_docker::ContainerConnectionConfig,
        terminal: ConnectionTerminalOptions,
    },
    Ble {
        clues: BleConnectionClues,
        terminal: ConnectionTerminalOptions,
    },
    Mosh {
        profile: MoshProfile,
    },
    Et {
        profile: SavedEtProfile,
    },
    RemoteDesktop {
        profile: RemoteDesktopProfile,
    },
    Sqlite {
        path: String,
        read_only: bool,
    },
}

impl StandaloneConnectionRegistry {
    pub fn restore(path: PathBuf, store: &ConnectionStore) -> Self {
        let snapshots = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Vec<SessionSnapshot>>(&bytes) {
                Ok(snapshots) => snapshots,
                Err(error) => {
                    tracing::warn!(
                        path = %path.display(),
                        error = %error,
                        "failed to parse standalone session snapshot"
                    );
                    Vec::new()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %error,
                    "failed to read standalone session snapshot"
                );
                Vec::new()
            }
        };
        let mut ids = HashSet::new();
        let records = snapshots
            .into_iter()
            .filter_map(|snapshot| {
                if !ids.insert(snapshot.id.clone()) {
                    return None;
                }
                let launch = snapshot.launch.restore(snapshot.kind, store)?;
                if !restart_safe(&launch) {
                    return None;
                }
                Some(StandaloneConnectionRecord {
                    pending_ble: None,
                    pending_start: None,
                    preflight: None,
                    id: snapshot.id,
                    attempt_id: uuid::Uuid::new_v4().to_string(),
                    kind: snapshot.kind,
                    title: snapshot.title,
                    launch,
                    surface: None,
                    readiness: ActiveSessionReadiness::Disconnected,
                })
            })
            .collect();
        Self {
            records,
            surface_revision: 0,
            snapshot_path: Some(path),
            writer: Default::default(),
            write_runtime: None,
        }
    }

    pub fn use_background_writer(&mut self, runtime: tokio::runtime::Handle) {
        self.write_runtime = Some(runtime);
    }

    pub fn flush(&self) -> bool {
        self.writer.flush()
    }

    pub fn persist(&self) {
        let Some(path) = &self.snapshot_path else {
            return;
        };
        let snapshots = self
            .records
            .iter()
            .filter(|record| restart_safe(&record.launch))
            .map(|record| SessionSnapshot {
                id: record.id.clone(),
                title: record.title.clone(),
                kind: record.kind,
                launch: LaunchSnapshot::from_record(record),
            })
            .collect::<Vec<_>>();
        let schedule = self
            .writer
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace((path.clone(), snapshots))
            .is_none();
        if let Some(runtime) = &self.write_runtime {
            if schedule
                || self
                    .writer
                    .failed
                    .swap(false, std::sync::atomic::Ordering::Relaxed)
            {
                let writer = self.writer.clone();
                runtime.spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                    let _ = tokio::task::spawn_blocking(move || writer.flush()).await;
                });
            }
        } else {
            self.flush();
        }
    }
}
fn restart_safe(launch: &StandaloneConnectionLaunch) -> bool {
    use StandaloneConnectionLaunch::*;
    match launch {
        Serial { config, .. } => config.pre_connect_command.is_none(),
        Telnet { config, .. } => config.pre_connect_command.is_none(),
        Ble { clues, .. } => clues.pre_connect_command.is_none(),
        Container { config, .. } => !matches!(
            config.launch,
            oxideterm_docker::ContainerLaunchMode::Command { .. }
        ),
        // Metadata-only reauthentication must not turn a required proxy into a direct route.
        MoshPreflight { config, .. } | EtPreflight { config, .. } => {
            config.upstream_proxy.is_none()
                && config.proxy_command.is_none()
                && config.pre_connect_command.is_none()
        }
        RemoteDesktop { profile, .. } => profile.pre_connect_command.is_none(),
        Sqlite {
            remote_source_label,
            ..
        } => remote_source_label.is_none(),
        _ => true,
    }
}

#[derive(Default)]
pub(super) struct SnapshotWriter {
    failed: std::sync::atomic::AtomicBool,
    pending: std::sync::Mutex<Option<(PathBuf, Vec<SessionSnapshot>)>>,
    serial: std::sync::Mutex<()>,
}

impl SnapshotWriter {
    fn flush(&self) -> bool {
        let _serial = self.serial.lock().unwrap_or_else(|e| e.into_inner());
        let Some((path, snapshots)) = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return true;
        };
        let result = serde_json::to_vec_pretty(&snapshots)
            .map_err(std::io::Error::other)
            .and_then(|bytes| oxideterm_atomic_file::durable_write(&path, &bytes));
        if let Err(error) = result {
            self.failed
                .store(true, std::sync::atomic::Ordering::Relaxed);
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(|| (path.clone(), snapshots));
            tracing::warn!(
                path = %path.display(),
                error = %error,
                "failed to persist standalone session snapshot"
            );
            return false;
        }
        true
    }
}

impl StandaloneConnectionRegistry {
    pub fn connection_id_for_attempt(&self, attempt: &str) -> Option<String> {
        self.records
            .iter()
            .find(|record| record.attempt_id == attempt)
            .map(|record| record.id.clone())
    }

    pub fn replace_launch_for_attempt(
        &mut self,
        attempt: &str,
        title: String,
        launch: StandaloneConnectionLaunch,
    ) {
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.attempt_id == attempt)
        {
            record.title = title;
            record.launch = launch;
            self.persist();
        }
    }
}

impl LaunchSnapshot {
    fn from_record(record: &StandaloneConnectionRecord) -> Self {
        match &record.launch {
            StandaloneConnectionLaunch::SavedSerial { profile_id, .. }
            | StandaloneConnectionLaunch::SavedTelnet { profile_id, .. }
            | StandaloneConnectionLaunch::SavedContainer { profile_id, .. }
            | StandaloneConnectionLaunch::SavedMosh { profile_id }
            | StandaloneConnectionLaunch::SavedEt { profile_id }
            | StandaloneConnectionLaunch::SavedRemoteDesktop { profile_id }
            | StandaloneConnectionLaunch::SavedSqlite { profile_id, .. } => Self::Saved {
                profile_id: profile_id.clone(),
            },
            StandaloneConnectionLaunch::Serial {
                config,
                terminal_options,
            } => Self::Serial {
                config: config.clone(),
                terminal: terminal_options.clone(),
            },
            StandaloneConnectionLaunch::Telnet {
                config,
                upstream_proxy,
                terminal_options,
            } => Self::Telnet {
                config: config.clone(),
                upstream_proxy: upstream_proxy.clone(),
                terminal: terminal_options.clone(),
            },
            StandaloneConnectionLaunch::Container {
                config,
                terminal_options,
            } => Self::Container {
                config: config.clone(),
                terminal: terminal_options.clone(),
            },
            StandaloneConnectionLaunch::Ble {
                clues,
                terminal_options,
            } => Self::Ble {
                clues: clues.clone(),
                terminal: terminal_options.clone(),
            },
            StandaloneConnectionLaunch::SavedBle { profile_id, .. } => Self::Saved {
                profile_id: profile_id.clone(),
            },
            StandaloneConnectionLaunch::MoshPreflight { config, options } => {
                let mut profile = MoshProfile::new(
                    &record.title,
                    &config.host,
                    config.port,
                    &config.username,
                    auth_metadata(&config.auth),
                );
                profile.id = record.id.clone();
                profile.proxy_chain = proxy_chain_metadata(config);
                profile.server_executable = options.server_executable.clone();
                profile.default_project_directory = options.default_project_directory.clone();
                profile.udp_host_override = options.udp_host_override.clone();
                profile.udp_port = options.udp_port;
                profile.ip_family = options.ip_family;
                profile.prediction = options.prediction;
                profile.locale = options.locale.clone();
                profile.terminal = options.terminal.clone();
                profile.identity_agent = config.identity_agent.clone();
                profile.legacy_ssh_compatibility = config.legacy_ssh_compatibility;
                profile.ssh_algorithms = config.ssh_algorithms.clone();
                Self::Mosh { profile }
            }
            StandaloneConnectionLaunch::EtPreflight { config, options } => {
                let mut profile = SavedEtProfile::new(
                    &record.title,
                    &config.host,
                    config.port,
                    &config.username,
                    auth_metadata(&config.auth),
                );
                profile.id = record.id.clone();
                profile.proxy_chain = proxy_chain_metadata(config);
                profile.et_port = options.et_port;
                profile.et_host_override = options.et_host_override.clone();
                profile.server_executable = options.server_executable.clone();
                profile.default_project_directory = options.default_project_directory.clone();
                profile.server_fifo = options.server_fifo.clone();
                profile.ip_family = options.ip_family;
                profile.disconnect_timeout_secs = options.disconnect_timeout_secs;
                profile.jumphost = options.jumphost.as_ref().map(|jump| SavedEtJumphost {
                    host: jump.ssh.host.clone(),
                    ssh_port: jump.ssh.port,
                    et_port: jump.et_port,
                    username: jump.ssh.username.clone(),
                    auth: auth_metadata(&jump.ssh.auth),
                    server_executable: jump.server_executable.clone(),
                    server_fifo: jump.server_fifo.clone(),
                });
                profile.tunnels = et_tunnel_metadata(&options.tunnels);
                profile.reverse_tunnels = et_tunnel_metadata(&options.reverse_tunnels);
                profile.identity_agent = config.identity_agent.clone();
                profile.legacy_ssh_compatibility = config.legacy_ssh_compatibility;
                profile.ssh_algorithms = config.ssh_algorithms.clone();
                profile.terminal = options.terminal.clone();
                // Unsaved commands may contain credentials; keep them in the live attempt only.
                Self::Et { profile }
            }
            StandaloneConnectionLaunch::RemoteDesktop {
                profile,
                ssh_gateway_connection_id,
                ..
            } => {
                let mut saved = RemoteDesktopProfile::new(
                    &record.title,
                    profile.protocol,
                    &profile.endpoint.host,
                    profile.endpoint.port,
                );
                saved.id = record.id.clone();
                saved.username = profile.username.clone();
                saved.domain = profile.domain.clone();
                saved.read_only = profile.read_only;
                saved.session_options = profile.session_options.clone();
                saved.ssh_gateway_connection_id = ssh_gateway_connection_id.clone();
                if let Some(proxy) = &profile.socks_proxy {
                    saved.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
                        proxy: SavedUpstreamProxyConfig {
                            host: proxy.host.clone(),
                            port: proxy.port,
                            protocol: SavedUpstreamProxyProtocol::Socks5,
                            remote_dns: proxy.remote_dns,
                            no_proxy: proxy.no_proxy.clone(),
                            auth: proxy.auth.as_ref().map_or(
                                SavedUpstreamProxyAuth::None,
                                |auth| SavedUpstreamProxyAuth::Password {
                                    username: auth.username.clone(),
                                    keychain_id: None,
                                    plaintext_password: None,
                                },
                            ),
                        },
                    };
                }
                Self::RemoteDesktop { profile: saved }
            }
            StandaloneConnectionLaunch::RestoredMosh { profile } => Self::Mosh {
                profile: profile.clone(),
            },
            StandaloneConnectionLaunch::RestoredEt { profile } => Self::Et {
                profile: profile.clone(),
            },
            StandaloneConnectionLaunch::RestoredRemoteDesktop { profile } => Self::RemoteDesktop {
                profile: profile.clone(),
            },
            StandaloneConnectionLaunch::Sqlite {
                path, read_only, ..
            } => Self::Sqlite {
                path: path.display().to_string(),
                read_only: *read_only,
            },
        }
    }

    fn restore(
        self,
        kind: StandaloneConnectionKind,
        store: &ConnectionStore,
    ) -> Option<StandaloneConnectionLaunch> {
        Some(match self {
            Self::Saved { profile_id } => match kind {
                StandaloneConnectionKind::Serial => {
                    let profile = store
                        .serial_profiles()
                        .iter()
                        .find(|profile| profile.id == profile_id)?;
                    StandaloneConnectionLaunch::SavedSerial {
                        profile_id,
                        config: SerialSessionConfig {
                            pre_connect_command: profile.pre_connect_command.clone(),
                            port_path: profile.port_path.clone(),
                            baud_rate: profile.baud_rate,
                            data_bits: profile.data_bits,
                            stop_bits: profile.stop_bits,
                            parity: crate::form_state::terminal_serial_parity_from_profile(
                                &profile.parity,
                            ),
                            flow_control: crate::form_state::terminal_serial_flow_from_profile(
                                &profile.flow_control,
                            ),
                            runtime_options:
                                crate::form_state::terminal_serial_runtime_options_from_profile(
                                    profile,
                                ),
                        },
                        terminal_options: profile.terminal.clone(),
                    }
                }
                StandaloneConnectionKind::Telnet => {
                    let profile = store
                        .telnet_profiles()
                        .iter()
                        .find(|profile| profile.id == profile_id)?;
                    StandaloneConnectionLaunch::SavedTelnet {
                        profile_id,
                        upstream_proxy: profile.upstream_proxy.clone(),
                        config: TelnetSessionConfig {
                            pre_connect_command: profile.pre_connect_command.clone(),
                            line_endings:
                                crate::form_state::terminal_telnet_line_endings_from_profile(
                                    profile,
                                ),
                            host: profile.host.clone(),
                            port: profile.port,
                            term_type: profile.terminal.term_type.clone(),
                        },
                        terminal_options: profile.terminal.clone(),
                    }
                }
                StandaloneConnectionKind::Ble => {
                    let profile = store
                        .ble_profiles()
                        .iter()
                        .find(|profile| profile.id == profile_id)?;
                    // The runtime peripheral handle cannot survive a restart;
                    // the saved identity is the reconnect input.
                    StandaloneConnectionLaunch::SavedBle {
                        profile_id,
                        clues: BleConnectionClues {
                            adapter_mac: profile.adapter_mac.clone(),
                            device_mac: profile.device_mac.clone(),
                            device_name: profile.device_name.clone(),
                            platform_identifier: profile.platform_identifier.clone(),
                            service_uuid: profile.service_uuid.clone(),
                            pre_connect_command: profile.pre_connect_command.clone(),
                        },
                        terminal_options: profile.terminal.clone(),
                    }
                }
                StandaloneConnectionKind::Mosh => {
                    store.get_mosh_profile(&profile_id)?;
                    StandaloneConnectionLaunch::SavedMosh { profile_id }
                }
                StandaloneConnectionKind::Et => {
                    store.get_et_profile(&profile_id)?;
                    StandaloneConnectionLaunch::SavedEt { profile_id }
                }
                StandaloneConnectionKind::Rdp
                | StandaloneConnectionKind::Vnc
                | StandaloneConnectionKind::Spice => {
                    store.get_remote_desktop_profile(&profile_id)?;
                    StandaloneConnectionLaunch::SavedRemoteDesktop { profile_id }
                }
                StandaloneConnectionKind::Container => {
                    let profile = store.get_container_profile(&profile_id)?;
                    // The placeholder id is replaced by a live name match on
                    // every reconnect.
                    StandaloneConnectionLaunch::SavedContainer {
                        profile_id,
                        config: container_launch_config_from_profile(profile),
                        terminal_options: profile.terminal.clone(),
                    }
                }
                StandaloneConnectionKind::Sqlite => {
                    let profile = store.get_sqlite_profile(&profile_id)?;
                    StandaloneConnectionLaunch::SavedSqlite {
                        profile_id,
                        path: PathBuf::from(&profile.path),
                        read_only: profile.read_only,
                    }
                }
            },
            Self::Serial { config, terminal } if kind == StandaloneConnectionKind::Serial => {
                StandaloneConnectionLaunch::Serial {
                    config,
                    terminal_options: terminal,
                }
            }
            Self::Telnet {
                config,
                upstream_proxy,
                terminal,
            } if kind == StandaloneConnectionKind::Telnet => StandaloneConnectionLaunch::Telnet {
                config,
                upstream_proxy,
                terminal_options: terminal,
            },
            Self::Container { config, terminal } if kind == StandaloneConnectionKind::Container => {
                StandaloneConnectionLaunch::Container {
                    config,
                    terminal_options: terminal,
                }
            }
            Self::Ble { clues, terminal } if kind == StandaloneConnectionKind::Ble => {
                StandaloneConnectionLaunch::Ble {
                    clues,
                    terminal_options: terminal,
                }
            }
            Self::Mosh { profile } if kind == StandaloneConnectionKind::Mosh => {
                StandaloneConnectionLaunch::RestoredMosh { profile }
            }
            Self::Et { profile } if kind == StandaloneConnectionKind::Et => {
                StandaloneConnectionLaunch::RestoredEt { profile }
            }
            Self::RemoteDesktop { profile }
                if matches!(
                    kind,
                    StandaloneConnectionKind::Rdp
                        | StandaloneConnectionKind::Vnc
                        | StandaloneConnectionKind::Spice
                ) =>
            {
                StandaloneConnectionLaunch::RestoredRemoteDesktop { profile }
            }
            Self::Sqlite { path, read_only } if kind == StandaloneConnectionKind::Sqlite => {
                StandaloneConnectionLaunch::Sqlite {
                    path: PathBuf::from(path),
                    read_only,
                    remote_source_label: None,
                }
            }
            _ => return None,
        })
    }
}

fn et_tunnel_metadata(tunnels: &[oxideterm_et::EtTunnelSpec]) -> Vec<SavedEtTunnel> {
    fn endpoint(value: &oxideterm_et::EtTunnelEndpoint) -> SavedEtTunnelEndpoint {
        match value {
            oxideterm_et::EtTunnelEndpoint::Tcp { host, port } => SavedEtTunnelEndpoint::Tcp {
                host: Some(host.clone()),
                port: *port,
            },
            oxideterm_et::EtTunnelEndpoint::Unix { path } => {
                SavedEtTunnelEndpoint::Unix { path: path.clone() }
            }
        }
    }
    tunnels
        .iter()
        .map(|tunnel| SavedEtTunnel {
            id: uuid::Uuid::new_v4().to_string(),
            // An allocated reverse socket has no fixed source; its environment variable
            // tells the saved-profile adapter to disregard the required source field.
            source: endpoint(tunnel.source.as_ref().unwrap_or(&tunnel.destination)),
            destination: endpoint(&tunnel.destination),
            environment_variable: tunnel.environment_variable.clone(),
        })
        .collect()
}

fn proxy_chain_metadata(config: &SshConfig) -> Vec<SavedProxyHop> {
    config
        .proxy_chain
        .iter()
        .flatten()
        .map(|hop| SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: hop
                .totp
                .as_ref()
                .map(|binding| binding.credential_id.clone()),
            host: hop.host.clone(),
            port: hop.port,
            username: hop.username.clone(),
            auth: auth_metadata(&hop.auth),
            agent_forwarding: hop.agent_forwarding,
            identity_agent: hop.identity_agent.clone(),
            agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
            legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
            ssh_algorithms: hop.ssh_algorithms.clone(),
        })
        .collect()
}

fn auth_metadata(auth: &AuthMethod) -> SavedAuth {
    match auth {
        AuthMethod::OpenSsh { primary, .. } => auth_metadata(primary),
        // Restoring an unsaved workspace draft must not grant access to a catalog credential.
        AuthMethod::Shared(_) | AuthMethod::Password { .. } => SavedAuth::Password {
            empty_password: false,

            keychain_id: None,
            plaintext_password: None,
        },
        AuthMethod::Key {
            key_path,
            passphrase,
        } => SavedAuth::Key {
            key_path: key_path.clone(),
            has_passphrase: passphrase.is_some(),
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthMethod::ManagedKey { key_id, .. } => SavedAuth::ManagedKey {
            key_id: key_id.clone(),
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthMethod::Certificate {
            key_path,
            cert_path,
            passphrase,
        } => SavedAuth::Certificate {
            key_path: key_path.clone(),
            cert_path: cert_path.clone(),
            has_passphrase: passphrase.is_some(),
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthMethod::Agent => SavedAuth::Agent,
        AuthMethod::KeyboardInteractive => SavedAuth::KeyboardInteractive,
        AuthMethod::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
        } => SavedAuth::KerberosPreferred {
            server_identity: server_identity.clone(),
            delegate_credentials: *delegate_credentials,
            fallback: Box::new(auth_metadata(fallback)),
        },
    }
}

impl StandaloneConnectionRecord {
    pub fn reauthentication_form(&self) -> Option<crate::form_state::NewConnectionForm> {
        let mut form = match &self.launch {
            StandaloneConnectionLaunch::RestoredMosh { profile } => {
                let mut form = crate::form_state::form_from_mosh_profile(profile, String::new());
                form.mosh_profile_id = None;
                form.select_login_credential(None);
                for hop in &mut form.proxy_hops {
                    hop.select_login_credential(None);
                }
                form
            }
            StandaloneConnectionLaunch::RestoredEt { profile } => {
                let mut form = crate::form_state::form_from_et_profile(profile, String::new());
                form.et_profile_id = None;
                form
            }
            StandaloneConnectionLaunch::RestoredRemoteDesktop { profile } => {
                let mut form =
                    crate::form_state::form_from_remote_desktop_profile(profile, String::new());
                form.remote_desktop_profile_id = None;
                form
            }
            _ => return None,
        };
        form.save_password = false;
        form.standalone_connection_id = Some(self.id.clone());
        Some(form)
    }
}
#[cfg(test)]
mod tests;
