// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ble::BleConnectionClues,
    launch::{EtConnectionOptions, MoshConnectionOptions, SshConnectionIntent},
};
use oxideterm_connections::{ConnectionStore, ConnectionTerminalOptions, SavedUpstreamProxyPolicy};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_ssh::SshConfig;
use oxideterm_terminal::{SerialSessionConfig, TelnetSessionConfig};
use oxideterm_workspace::{ActiveSessionReadiness, TabId, TerminalSessionId};
use std::{collections::HashSet, path::PathBuf};
mod persistence;
use oxideterm_remote_desktop::{
    RemoteDesktopConnectionProfile, RemoteDesktopProviderManifest, RemoteDesktopSecret,
};

pub type StandaloneConnectionId = String;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum StandaloneConnectionKind {
    Mosh,
    Et,
    Telnet,
    Serial,
    Container,
    Ble,
    Rdp,
    Vnc,
    Spice,
    Sqlite,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum StandaloneConnectionSurface {
    Terminal(TerminalSessionId),
    RemoteDesktop(TabId),
    Sqlite(TabId),
}

pub enum StandaloneConnectionLaunch {
    Serial {
        config: SerialSessionConfig,
        terminal_options: ConnectionTerminalOptions,
    },
    SavedSerial {
        profile_id: String,
        config: SerialSessionConfig,
        terminal_options: ConnectionTerminalOptions,
    },
    Telnet {
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal_options: ConnectionTerminalOptions,
    },
    Container {
        config: oxideterm_docker::ContainerConnectionConfig,
        terminal_options: ConnectionTerminalOptions,
    },
    SavedTelnet {
        profile_id: String,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal_options: ConnectionTerminalOptions,
    },
    SavedContainer {
        profile_id: String,
        // Carries the last resolved identity so a deleted profile can still
        // reconnect; the live id is re-resolved from the profile on every open.
        config: oxideterm_docker::ContainerConnectionConfig,
        terminal_options: ConnectionTerminalOptions,
    },
    Ble {
        clues: BleConnectionClues,
        terminal_options: ConnectionTerminalOptions,
    },
    SavedBle {
        profile_id: String,
        clues: BleConnectionClues,
        terminal_options: ConnectionTerminalOptions,
    },
    MoshPreflight {
        // The pending record owns zeroizing SSH authentication until retry or removal.
        config: SshConfig,
        options: MoshConnectionOptions,
    },
    SavedMosh {
        profile_id: String,
    },
    EtPreflight {
        // The pending record owns zeroizing SSH authentication until retry or removal.
        config: SshConfig,
        options: EtConnectionOptions,
    },
    SavedEt {
        profile_id: String,
    },
    RemoteDesktop {
        profile: RemoteDesktopConnectionProfile,
        provider: RemoteDesktopProviderManifest,
        // Ephemeral credentials remain zeroizing and are dropped with the runtime record.
        password: Option<RemoteDesktopSecret>,
        ssh_gateway_connection_id: Option<String>,
    },
    SavedRemoteDesktop {
        profile_id: String,
    },
    RestoredMosh {
        profile: oxideterm_connections::MoshProfile,
    },
    RestoredEt {
        profile: oxideterm_connections::SavedEtProfile,
    },
    RestoredRemoteDesktop {
        profile: oxideterm_connections::RemoteDesktopProfile,
    },
    Sqlite {
        path: PathBuf,
        read_only: bool,
        remote_source_label: Option<String>,
    },
    SavedSqlite {
        profile_id: String,
        path: PathBuf,
        read_only: bool,
    },
}

pub struct StandaloneConnectionRecord {
    pending_ble: Option<crate::ble::BlePendingOpen>,
    pending_start: Option<gpui::Task<()>>,
    preflight: Option<crate::entity::OpenLifetime>,
    pub id: StandaloneConnectionId,
    attempt_id: String,
    pub kind: StandaloneConnectionKind,
    pub title: String,
    pub launch: StandaloneConnectionLaunch,
    pub surface: Option<StandaloneConnectionSurface>,
    pub readiness: ActiveSessionReadiness,
}

pub enum StandaloneReconnectPlan {
    Serial {
        config: SerialSessionConfig,
        terminal_options: ConnectionTerminalOptions,
        saved_profile_id: Option<String>,
    },
    Telnet {
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal_options: ConnectionTerminalOptions,
        saved_profile_id: Option<String>,
    },
    Container {
        config: oxideterm_docker::ContainerConnectionConfig,
        terminal_options: ConnectionTerminalOptions,
        saved_profile_id: Option<String>,
    },
    Ble {
        clues: BleConnectionClues,
        terminal_options: ConnectionTerminalOptions,
        saved_profile_id: Option<String>,
    },
    MoshPreflight {
        config: SshConfig,
        options: MoshConnectionOptions,
    },
    SavedMosh {
        profile_id: String,
    },
    EtPreflight {
        config: SshConfig,
        options: EtConnectionOptions,
    },
    SavedEt {
        profile_id: String,
    },
    RemoteDesktop {
        profile: RemoteDesktopConnectionProfile,
        provider: RemoteDesktopProviderManifest,
        password: Option<RemoteDesktopSecret>,
        ssh_gateway_connection_id: Option<String>,
    },
    SavedRemoteDesktop {
        profile_id: String,
    },
    Sqlite {
        path: PathBuf,
        read_only: bool,
        saved_profile_id: Option<String>,
    },
}

/// Builds the launch config carried by saved container records before the live
/// container id is resolved. `container_id` is a placeholder holding the
/// stored container name; every open and reconnect replaces it from the
/// engine listing.
pub fn container_launch_config_from_profile(
    profile: &oxideterm_connections::ContainerProfile,
) -> oxideterm_docker::ContainerConnectionConfig {
    oxideterm_docker::ContainerConnectionConfig {
        engine: profile.engine.clone(),
        container_id: profile.container_name.clone(),
        label: profile.name.clone(),
        namespace: profile.namespace.clone(),
        pod_container: profile.pod_container.clone(),
        user: profile.user.clone(),
        working_dir: profile.working_dir.clone(),
        term_type: profile.terminal.term_type.clone(),
        launch: profile.launch.clone(),
    }
}

pub enum SavedContainerResolveError {
    /// The engine surface itself (daemon socket or kubeconfig) is unreachable.
    Engine(oxideterm_docker::ContainerError),
    /// No live container matched the stored name, so the id cannot be resolved.
    ContainerNotFound,
}

pub fn saved_container_error_label(
    error: SavedContainerResolveError,
    i18n: &oxideterm_i18n::I18n,
) -> String {
    match error {
        SavedContainerResolveError::Engine(error) => format!(
            "{}: {error}",
            i18n.t("sessionManager.container_profiles.open_failed")
        ),
        SavedContainerResolveError::ContainerNotFound => {
            i18n.t("sessionManager.container_profiles.container_not_found")
        }
    }
}

/// Resolves a saved container profile against the live engine listing. The
/// profile stores the container name (ids are volatile), so the current id
/// must be re-resolved on every open.
pub async fn resolve_saved_container_launch(
    profile: oxideterm_connections::ContainerProfile,
) -> Result<oxideterm_docker::ContainerConnectionConfig, SavedContainerResolveError> {
    let entry = oxideterm_docker::list::resolve_named(
        &profile.engine,
        &profile.container_name,
        profile.namespace.as_deref(),
    )
    .await
    .map_err(SavedContainerResolveError::Engine)?
    .ok_or(SavedContainerResolveError::ContainerNotFound)?;
    // Normalize the pin with the rule the form applies on selection; keeping
    // the launch identity equal to a form-opened session lets reconnect dedup
    // match instead of stacking a second pane.
    if profile
        .pod_container
        .as_deref()
        .is_some_and(|pin| !entry.contains_pod_container(pin))
    {
        return Err(SavedContainerResolveError::ContainerNotFound);
    }
    let pod_container = entry.normalize_pod_container(profile.pod_container.as_deref());
    Ok(oxideterm_docker::ContainerConnectionConfig {
        engine: entry.launch_target(),
        container_id: entry.id,
        label: profile.name,
        namespace: profile.namespace,
        pod_container,
        user: profile.user,
        working_dir: profile.working_dir,
        term_type: profile.terminal.term_type,
        launch: profile.launch,
    })
}

#[derive(Default)]
pub struct StandaloneConnectionRegistry {
    records: Vec<StandaloneConnectionRecord>,
    surface_revision: u64,
    snapshot_path: Option<PathBuf>,
    writer: std::sync::Arc<persistence::SnapshotWriter>,
    write_runtime: Option<tokio::runtime::Handle>,
}

impl StandaloneConnectionLaunch {
    /// Saved desktops reacquire credentials from the profile. Only an ad-hoc
    /// launch needs its own zeroizing credential for a later reconnect.
    pub fn remote_desktop(
        store: &ConnectionStore,
        profile: &RemoteDesktopConnectionProfile,
        provider: &RemoteDesktopProviderManifest,
        password: Option<&RemoteDesktopSecret>,
        ssh_gateway_connection_id: Option<&str>,
    ) -> Self {
        if let Some(saved) = store.get_remote_desktop_profile(&profile.id) {
            return Self::SavedRemoteDesktop {
                profile_id: saved.id.clone(),
            };
        }
        Self::RemoteDesktop {
            profile: profile.clone(),
            provider: provider.clone(),
            password: password.map(RemoteDesktopSecret::duplicate_for_reauthentication),
            ssh_gateway_connection_id: ssh_gateway_connection_id.map(str::to_owned),
        }
    }
}

impl StandaloneConnectionKind {
    pub fn remote_desktop(protocol: oxideterm_remote_desktop::RemoteDesktopProtocol) -> Self {
        use oxideterm_remote_desktop::RemoteDesktopProtocol;
        match protocol {
            RemoteDesktopProtocol::Rdp => Self::Rdp,
            RemoteDesktopProtocol::Vnc => Self::Vnc,
            RemoteDesktopProtocol::Spice => Self::Spice,
        }
    }

    pub fn icon(self) -> LucideIcon {
        match self {
            StandaloneConnectionKind::Mosh => LucideIcon::Wifi,
            StandaloneConnectionKind::Et => LucideIcon::Wifi,
            StandaloneConnectionKind::Telnet => LucideIcon::Terminal,
            StandaloneConnectionKind::Serial => LucideIcon::Cable,
            StandaloneConnectionKind::Container => LucideIcon::Package,
            StandaloneConnectionKind::Ble => LucideIcon::Bluetooth,
            StandaloneConnectionKind::Rdp => LucideIcon::Monitor,
            StandaloneConnectionKind::Vnc => LucideIcon::Layers,
            StandaloneConnectionKind::Spice => LucideIcon::Gpu,
            StandaloneConnectionKind::Sqlite => LucideIcon::Database,
        }
    }

    pub fn protocol_badge(
        self,
        record: Option<&StandaloneConnectionRecord>,
    ) -> (&'static str, oxideterm_gpui_ui::StatusTone) {
        use self::{StandaloneConnectionKind as Kind, StandaloneConnectionLaunch};
        use oxideterm_gpui_ui::StatusTone;
        match self {
            Kind::Mosh => ("MOSH", StatusTone::Neutral),
            Kind::Et => ("ET", StatusTone::Neutral),
            Kind::Telnet => ("TELNET", StatusTone::Neutral),
            Kind::Rdp => ("RDP", StatusTone::Info),
            Kind::Vnc => ("VNC", StatusTone::Info),
            Kind::Spice => ("SPICE", StatusTone::Info),
            Kind::Sqlite => ("SQLITE", StatusTone::Info),
            Kind::Serial => ("SERIAL", StatusTone::Success),
            Kind::Ble => ("BLE", StatusTone::Success),
            Kind::Container => {
                let is_kube = record.is_some_and(|record| match &record.launch {
                    StandaloneConnectionLaunch::Container { config, .. }
                    | StandaloneConnectionLaunch::SavedContainer { config, .. } => {
                        matches!(config.engine, oxideterm_docker::EngineTarget::Kube { .. })
                    }
                    _ => false,
                });
                (if is_kube { "KUBE" } else { "DOCKER" }, StatusTone::Success)
            }
        }
    }
}

impl StandaloneConnectionRegistry {
    pub fn register_preflight(
        &mut self,
        config: &SshConfig,
        title: &str,
        intent: &mut SshConnectionIntent,
    ) {
        if let SshConnectionIntent::Mosh(options) = intent {
            let mut reconnect_options = options.clone();
            // A later manual retry must not reuse an automation request correlation token.
            reconnect_options.public_mcp_open_token = None;
            let reconnect_launch = options.saved_profile_id.as_ref().map_or_else(
                || StandaloneConnectionLaunch::MoshPreflight {
                    config: config.clone(),
                    options: reconnect_options,
                },
                |profile_id| StandaloneConnectionLaunch::SavedMosh {
                    profile_id: profile_id.clone(),
                },
            );
            if let Some(attempt) = &options.runtime_connection_attempt_id {
                self.replace_launch_for_attempt(attempt, title.to_owned(), reconnect_launch);
            } else {
                options.runtime_connection_attempt_id = Some(self.insert_pending(
                    StandaloneConnectionKind::Mosh,
                    title.to_owned(),
                    reconnect_launch,
                ));
            }
        }
        if let SshConnectionIntent::Et(options) = intent {
            let reconnect_launch = if let Some(profile_id) = &options.saved_profile_id {
                StandaloneConnectionLaunch::SavedEt {
                    profile_id: profile_id.clone(),
                }
            } else {
                let mut reconnect_options = options.clone();
                reconnect_options.public_mcp_open_token = None;
                StandaloneConnectionLaunch::EtPreflight {
                    config: config.clone(),
                    options: reconnect_options,
                }
            };
            if let Some(attempt) = &options.runtime_connection_attempt_id {
                self.replace_launch_for_attempt(attempt, title.to_owned(), reconnect_launch);
            } else {
                options.runtime_connection_attempt_id = Some(self.insert_pending(
                    StandaloneConnectionKind::Et,
                    title.to_owned(),
                    reconnect_launch,
                ));
            }
        }
        if let Some(id) = intent.standalone_attempt()
            && let Some(record) = self.records.iter_mut().find(|r| r.attempt_id == id)
        {
            record.preflight = Some(Default::default());
        }
    }

    pub fn preflight_cancellation(&self, id: &str) -> Option<tokio_util::sync::CancellationToken> {
        self.records
            .iter()
            .find(|r| r.attempt_id == id)?
            .preflight
            .as_ref()
            .map(|guard| guard.0.clone())
    }
    pub fn reconnect_plan(
        &self,
        connection_id: &str,
        store: &ConnectionStore,
    ) -> Option<(
        String,
        Option<StandaloneConnectionSurface>,
        StandaloneReconnectPlan,
    )> {
        let record = self.record(connection_id)?;
        let plan = match &record.launch {
            StandaloneConnectionLaunch::RestoredMosh { .. }
            | StandaloneConnectionLaunch::RestoredEt { .. }
            | StandaloneConnectionLaunch::RestoredRemoteDesktop { .. } => return None,
            StandaloneConnectionLaunch::Serial {
                config,
                terminal_options,
            } => StandaloneReconnectPlan::Serial {
                config: config.clone(),
                terminal_options: terminal_options.clone(),
                saved_profile_id: None,
            },
            StandaloneConnectionLaunch::SavedSerial {
                profile_id,
                config,
                terminal_options,
            } => {
                let current_profile = store
                    .serial_profiles()
                    .iter()
                    .find(|profile| profile.id == *profile_id);
                StandaloneReconnectPlan::Serial {
                    config: current_profile.map_or_else(
                        || config.clone(),
                        |profile| SerialSessionConfig {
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
                    ),
                    terminal_options: current_profile.map_or_else(
                        || terminal_options.clone(),
                        |profile| profile.terminal.clone(),
                    ),
                    saved_profile_id: Some(profile_id.clone()),
                }
            }
            StandaloneConnectionLaunch::Telnet {
                config,
                upstream_proxy,
                terminal_options,
            } => StandaloneReconnectPlan::Telnet {
                config: config.clone(),
                upstream_proxy: upstream_proxy.clone(),
                terminal_options: terminal_options.clone(),
                saved_profile_id: None,
            },
            StandaloneConnectionLaunch::Container {
                config,
                terminal_options,
            } => StandaloneReconnectPlan::Container {
                config: config.clone(),
                terminal_options: terminal_options.clone(),
                saved_profile_id: None,
            },
            StandaloneConnectionLaunch::SavedContainer {
                profile_id,
                config,
                terminal_options,
            } => {
                // The saved profile stays authoritative; the container id is
                // re-resolved by name on every reconnect.
                let current_profile = store
                    .container_profiles()
                    .iter()
                    .find(|profile| profile.id == *profile_id);
                StandaloneReconnectPlan::Container {
                    config: current_profile
                        .map_or_else(|| config.clone(), container_launch_config_from_profile),
                    terminal_options: current_profile.map_or_else(
                        || terminal_options.clone(),
                        |profile| profile.terminal.clone(),
                    ),
                    saved_profile_id: Some(profile_id.clone()),
                }
            }
            StandaloneConnectionLaunch::SavedTelnet {
                profile_id,
                config,
                upstream_proxy,
                terminal_options,
            } => {
                let current_profile = store
                    .telnet_profiles()
                    .iter()
                    .find(|profile| profile.id == *profile_id);
                StandaloneReconnectPlan::Telnet {
                    upstream_proxy: current_profile.map_or_else(
                        || upstream_proxy.clone(),
                        |profile| profile.upstream_proxy.clone(),
                    ),
                    config: current_profile.map_or_else(
                        || config.clone(),
                        |profile| TelnetSessionConfig {
                            pre_connect_command: profile.pre_connect_command.clone(),
                            line_endings:
                                crate::form_state::terminal_telnet_line_endings_from_profile(
                                    profile,
                                ),
                            host: profile.host.clone(),
                            port: profile.port,
                            term_type: profile.terminal.term_type.clone(),
                        },
                    ),
                    terminal_options: current_profile.map_or_else(
                        || terminal_options.clone(),
                        |profile| profile.terminal.clone(),
                    ),
                    saved_profile_id: Some(profile_id.clone()),
                }
            }
            StandaloneConnectionLaunch::Ble {
                clues,
                terminal_options,
            } => StandaloneReconnectPlan::Ble {
                clues: clues.clone(),
                terminal_options: terminal_options.clone(),
                saved_profile_id: None,
            },
            StandaloneConnectionLaunch::SavedBle {
                profile_id,
                clues,
                terminal_options,
            } => {
                // A saved profile stays authoritative so edits (renamed device,
                // changed service) apply on the next reconnect.
                let current_profile = store
                    .ble_profiles()
                    .iter()
                    .find(|profile| profile.id == *profile_id);
                StandaloneReconnectPlan::Ble {
                    clues: current_profile.map_or_else(
                        || clues.clone(),
                        |profile| BleConnectionClues {
                            adapter_mac: profile.adapter_mac.clone(),
                            device_mac: profile.device_mac.clone(),
                            device_name: profile.device_name.clone(),
                            platform_identifier: profile.platform_identifier.clone(),
                            service_uuid: profile.service_uuid.clone(),
                            pre_connect_command: profile.pre_connect_command.clone(),
                        },
                    ),
                    terminal_options: current_profile.map_or_else(
                        || terminal_options.clone(),
                        |profile| profile.terminal.clone(),
                    ),
                    saved_profile_id: Some(profile_id.clone()),
                }
            }
            StandaloneConnectionLaunch::MoshPreflight { config, options } => {
                StandaloneReconnectPlan::MoshPreflight {
                    config: config.clone(),
                    options: options.clone(),
                }
            }
            StandaloneConnectionLaunch::SavedMosh { profile_id } => {
                StandaloneReconnectPlan::SavedMosh {
                    profile_id: profile_id.clone(),
                }
            }
            StandaloneConnectionLaunch::EtPreflight { config, options } => {
                StandaloneReconnectPlan::EtPreflight {
                    config: config.clone(),
                    options: options.clone(),
                }
            }
            StandaloneConnectionLaunch::SavedEt { profile_id } => {
                StandaloneReconnectPlan::SavedEt {
                    profile_id: profile_id.clone(),
                }
            }
            StandaloneConnectionLaunch::RemoteDesktop {
                profile,
                provider,
                password,
                ssh_gateway_connection_id,
            } => StandaloneReconnectPlan::RemoteDesktop {
                profile: profile.clone(),
                provider: provider.clone(),
                password: password
                    .as_ref()
                    .map(RemoteDesktopSecret::duplicate_for_reauthentication),
                ssh_gateway_connection_id: ssh_gateway_connection_id.clone(),
            },
            StandaloneConnectionLaunch::SavedRemoteDesktop { profile_id } => {
                StandaloneReconnectPlan::SavedRemoteDesktop {
                    profile_id: profile_id.clone(),
                }
            }
            StandaloneConnectionLaunch::Sqlite {
                path,
                read_only,
                remote_source_label,
            } => {
                if remote_source_label.is_some() {
                    return None;
                }
                StandaloneReconnectPlan::Sqlite {
                    path: path.clone(),
                    read_only: *read_only,
                    saved_profile_id: None,
                }
            }
            StandaloneConnectionLaunch::SavedSqlite {
                profile_id,
                path,
                read_only,
            } => {
                let current_profile = store.get_sqlite_profile(profile_id);
                StandaloneReconnectPlan::Sqlite {
                    path: current_profile
                        .map_or_else(|| path.clone(), |profile| PathBuf::from(&profile.path)),
                    read_only: current_profile.map_or(*read_only, |profile| profile.read_only),
                    saved_profile_id: Some(profile_id.clone()),
                }
            }
        };
        Some((record.title.clone(), record.surface, plan))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn serial_launch() -> StandaloneConnectionLaunch {
        StandaloneConnectionLaunch::Serial {
            config: SerialSessionConfig {
                pre_connect_command: None,
                port_path: "/dev/tty.test".to_string(),
                baud_rate: 115_200,
                data_bits: 8,
                stop_bits: 1,
                parity: oxideterm_terminal::SerialParity::None,
                flow_control: oxideterm_terminal::SerialFlowControl::None,
                runtime_options: Default::default(),
            },
            terminal_options: ConnectionTerminalOptions::default(),
        }
    }

    #[test]
    fn reconnect_rejects_stale_and_cancelled_attempts_before_binding_a_fresh_surface() {
        let first_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(41));
        let next_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(73));
        let mut registry = StandaloneConnectionRegistry::default();
        let connection_id = registry.insert(
            StandaloneConnectionKind::Serial,
            "Test serial".to_string(),
            serial_launch(),
            first_surface,
        );

        registry.release_surface(first_surface);

        let disconnected = registry
            .record(&connection_id)
            .expect("record must survive");
        assert_eq!(disconnected.surface, None);
        assert_eq!(disconnected.readiness, ActiveSessionReadiness::Disconnected);

        let next_attempt_id = registry.begin_reconnect(&connection_id).unwrap();
        registry.mark_attempt_error(&connection_id);
        assert!(registry.is_connecting_attempt(&next_attempt_id));
        assert_eq!(
            registry.record(&connection_id).unwrap().readiness,
            ActiveSessionReadiness::Connecting
        );

        registry.mark_disconnected(&connection_id);
        registry.mark_attempt_error(&next_attempt_id);
        let cancelled = registry.record(&connection_id).unwrap();
        assert_eq!(cancelled.readiness, ActiveSessionReadiness::Disconnected);
        assert!(!registry.is_connecting_attempt(&next_attempt_id));

        let fresh_attempt_id = registry.begin_reconnect(&connection_id).unwrap();
        assert!(!registry.bind_surface_for_attempt(&next_attempt_id, next_surface));
        assert!(registry.bind_surface_for_attempt(&fresh_attempt_id, next_surface));
        let rebound = registry.record(&connection_id).expect("record must remain");
        assert_eq!(rebound.surface, Some(next_surface));
        assert_ne!(rebound.surface, Some(first_surface));
    }

    fn saved_ble_launch(profile_id: &str) -> StandaloneConnectionLaunch {
        StandaloneConnectionLaunch::SavedBle {
            profile_id: profile_id.to_string(),
            clues: BleConnectionClues {
                adapter_mac: None,
                device_mac: Some("AA:BB:CC:DD:EE:FF".to_string()),
                device_name: Some("test-nus".to_string()),
                platform_identifier: None,
                service_uuid: "6e400001-b5a3-f393-e0a9-e50e24dcca9e".to_string(),
                pre_connect_command: None,
            },
            terminal_options: ConnectionTerminalOptions::default(),
        }
    }

    #[test]
    fn released_saved_ble_record_revives_latest_released_row() {
        let mut registry = StandaloneConnectionRegistry::default();
        let released_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(11));
        let released_id = registry.insert(
            StandaloneConnectionKind::Ble,
            "BLE released".to_string(),
            saved_ble_launch("profile-1"),
            released_surface,
        );
        registry.release_surface(released_surface);
        assert_eq!(
            registry.released_saved_ble_record("profile-1").as_deref(),
            Some(released_id.as_str())
        );

        // A newer open row for the same profile must not shadow the released
        // row: a surface-bound row is a live session, not a revival target.
        let open_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(12));
        registry.insert(
            StandaloneConnectionKind::Ble,
            "BLE open".to_string(),
            saved_ble_launch("profile-1"),
            open_surface,
        );
        assert_eq!(
            registry.released_saved_ble_record("profile-1").as_deref(),
            Some(released_id.as_str())
        );

        // An in-flight reconnect is not a candidate until it settles.
        let attempt_id = registry.begin_reconnect(&released_id).unwrap();
        assert_eq!(registry.released_saved_ble_record("profile-1"), None);

        // A failed attempt leaves an Error row the next open revives.
        registry.mark_attempt_error(&attempt_id);
        assert_eq!(
            registry.released_saved_ble_record("profile-1").as_deref(),
            Some(released_id.as_str())
        );

        // With two released rows for the profile the most recently inserted
        // one wins, so reopening never stacks onto the stale first row.
        let second_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(13));
        let second_id = registry.insert(
            StandaloneConnectionKind::Ble,
            "BLE released second".to_string(),
            saved_ble_launch("profile-1"),
            second_surface,
        );
        registry.release_surface(second_surface);
        assert_eq!(
            registry.released_saved_ble_record("profile-1").as_deref(),
            Some(second_id.as_str())
        );

        // Profiles without a released row never revive another profile's row.
        assert_eq!(registry.released_saved_ble_record("profile-2"), None);
    }

    fn container_config(container_id: &str) -> oxideterm_docker::ContainerConnectionConfig {
        oxideterm_docker::ContainerConnectionConfig {
            engine: oxideterm_docker::EngineTarget::DockerSocket {
                socket_path: "/var/run/docker.sock".to_string(),
            },
            container_id: container_id.to_string(),
            label: format!("Docker {container_id}"),
            namespace: None,
            pod_container: None,
            user: None,
            working_dir: None,
            term_type: None,
            launch: oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
        }
    }

    #[test]
    fn transient_container_commands_are_not_written_to_session_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let mut registry = StandaloneConnectionRegistry {
            snapshot_path: Some(path.clone()),
            ..Default::default()
        };
        for (name, launch) in [
            (
                "shell",
                oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
            ),
            (
                "temporary",
                oxideterm_docker::ContainerLaunchMode::Command {
                    command: "private-test-argument".into(),
                },
            ),
        ] {
            let mut config = container_config(name);
            config.launch = launch;
            registry.insert_pending(
                StandaloneConnectionKind::Container,
                name.into(),
                StandaloneConnectionLaunch::Container {
                    config,
                    terminal_options: Default::default(),
                },
            );
        }
        let entries: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|e| e["title"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["shell"]
        );
    }

    #[test]
    fn released_container_record_revives_matching_released_row() {
        let mut registry = StandaloneConnectionRegistry::default();
        let first_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(71));
        let first = registry.insert(
            StandaloneConnectionKind::Container,
            "web first".to_string(),
            StandaloneConnectionLaunch::Container {
                config: container_config("abc"),
                terminal_options: ConnectionTerminalOptions::default(),
            },
            first_surface,
        );
        registry.release_surface(first_surface);
        // A live row for another container is never a revive candidate.
        registry.insert(
            StandaloneConnectionKind::Container,
            "db live".to_string(),
            StandaloneConnectionLaunch::Container {
                config: container_config("xyz"),
                terminal_options: ConnectionTerminalOptions::default(),
            },
            StandaloneConnectionSurface::Terminal(TerminalSessionId(72)),
        );
        assert_eq!(
            registry
                .released_container_record(&container_config("abc"))
                .as_deref(),
            Some(first.as_str())
        );
        assert_eq!(
            registry.released_container_record(&container_config("xyz")),
            None
        );
        // An in-flight attempt is not released; its failure is.
        let attempt_id = registry.begin_reconnect(&first).unwrap();
        assert_eq!(
            registry.released_container_record(&container_config("abc")),
            None
        );
        registry.mark_attempt_error(&attempt_id);
        assert_eq!(
            registry
                .released_container_record(&container_config("abc"))
                .as_deref(),
            Some(first.as_str())
        );
        // With two released rows for the target the most recently inserted one
        // wins, so reopening never stacks onto the stale first row.
        let second_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(73));
        let second = registry.insert(
            StandaloneConnectionKind::Container,
            "web second".to_string(),
            StandaloneConnectionLaunch::Container {
                config: container_config("abc"),
                terminal_options: ConnectionTerminalOptions::default(),
            },
            second_surface,
        );
        registry.release_surface(second_surface);
        assert_eq!(
            registry
                .released_container_record(&container_config("abc"))
                .as_deref(),
            Some(second.as_str())
        );
    }

    #[test]
    fn released_saved_container_record_matches_profile_only() {
        let mut registry = StandaloneConnectionRegistry::default();
        let record_surface = StandaloneConnectionSurface::Terminal(TerminalSessionId(74));
        let record = registry.insert(
            StandaloneConnectionKind::Container,
            "web".to_string(),
            StandaloneConnectionLaunch::SavedContainer {
                profile_id: "profile-1".to_string(),
                config: container_config("abc"),
                terminal_options: ConnectionTerminalOptions::default(),
            },
            record_surface,
        );
        registry.release_surface(record_surface);
        registry.insert(
            StandaloneConnectionKind::Container,
            "api".to_string(),
            StandaloneConnectionLaunch::SavedContainer {
                profile_id: "profile-2".to_string(),
                config: container_config("def"),
                terminal_options: ConnectionTerminalOptions::default(),
            },
            StandaloneConnectionSurface::Terminal(TerminalSessionId(75)),
        );
        assert_eq!(
            registry
                .released_saved_container_record("profile-1")
                .as_deref(),
            Some(record.as_str())
        );
        assert_eq!(registry.released_saved_container_record("profile-2"), None);
    }

    #[test]
    fn ble_pending_open_is_cancelled_on_disconnect_retry_and_remove() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut registry = StandaloneConnectionRegistry::default();
        let id = registry.insert(
            StandaloneConnectionKind::Serial,
            "Pending".into(),
            serial_launch(),
            StandaloneConnectionSurface::Terminal(TerminalSessionId(41)),
        );
        for action in ["disconnect", "retry", "remove"] {
            let attempt = registry.begin_reconnect(&id).unwrap();
            let cancellation = tokio_util::sync::CancellationToken::new();
            registry.set_ble_pending(
                &attempt,
                crate::ble::BlePendingOpen {
                    cancellation: cancellation.clone(),
                    _worker: runtime.spawn(std::future::pending()),
                },
            );
            match action {
                "disconnect" => registry.mark_disconnected(&id),
                "retry" => {
                    registry.begin_reconnect(&id).unwrap();
                }
                "remove" => {
                    registry.remove(&id);
                }
                _ => unreachable!(),
            }
            assert!(cancellation.is_cancelled(), "{action}");
            assert!(!registry.is_connecting_attempt(&attempt), "{action}");
            assert!(
                !registry.bind_surface_for_attempt(
                    &attempt,
                    StandaloneConnectionSurface::Terminal(TerminalSessionId(73))
                ),
                "{action}"
            );
        }
    }
}

impl StandaloneConnectionRegistry {
    pub fn closed_records(&self) -> impl Iterator<Item = &StandaloneConnectionRecord> {
        self.records.iter().filter(|record| {
            record.readiness == ActiveSessionReadiness::Disconnected
                && record.surface.is_none()
                && record.pending_ble.is_none()
        })
    }

    pub fn records(&self) -> &[StandaloneConnectionRecord] {
        &self.records
    }

    pub fn record(&self, id: &str) -> Option<&StandaloneConnectionRecord> {
        self.records.iter().find(|record| record.id == id)
    }

    // A reconnect can change the owner of an existing pane without a tab edit.
    pub fn surface_revision(&self) -> u64 {
        self.surface_revision
    }

    pub fn record_mut(&mut self, id: &str) -> Option<&mut StandaloneConnectionRecord> {
        self.surface_revision = self.surface_revision.wrapping_add(1);
        self.records.iter_mut().find(|record| record.id == id)
    }

    pub fn set_telnet_line_endings(
        &mut self,
        session_id: TerminalSessionId,
        input: Option<oxideterm_terminal::SerialLineEnding>,
        output: Option<oxideterm_terminal::SerialLineEnding>,
    ) {
        // Only this surface's launch defaults change; sibling live sessions retain theirs.
        let Some(record) = self.records.iter_mut().find(|record| {
            record.surface == Some(StandaloneConnectionSurface::Terminal(session_id))
        }) else {
            return;
        };
        match &mut record.launch {
            StandaloneConnectionLaunch::Telnet { config, .. }
            | StandaloneConnectionLaunch::SavedTelnet { config, .. } => {
                if let Some(value) = input {
                    config.line_endings.input = value;
                }
                if let Some(value) = output {
                    config.line_endings.output = value;
                }
            }
            _ => return,
        }
        self.persist();
    }

    pub fn connection_id_for_surface(
        &self,
        surface: StandaloneConnectionSurface,
    ) -> Option<StandaloneConnectionId> {
        self.records
            .iter()
            .find(|record| record.surface == Some(surface))
            .map(|record| record.id.clone())
    }

    pub fn insert(
        &mut self,
        kind: StandaloneConnectionKind,
        title: String,
        launch: StandaloneConnectionLaunch,
        surface: StandaloneConnectionSurface,
    ) -> StandaloneConnectionId {
        self.surface_revision = self.surface_revision.wrapping_add(1);
        let id = uuid::Uuid::new_v4().to_string();
        self.records.push(StandaloneConnectionRecord {
            pending_ble: None,
            pending_start: None,
            preflight: None,
            id: id.clone(),
            attempt_id: id.clone(),
            kind,
            title,
            launch,
            surface: Some(surface),
            readiness: ActiveSessionReadiness::Ready,
        });
        self.persist();
        id
    }

    pub fn insert_pending(
        &mut self,
        kind: StandaloneConnectionKind,
        title: String,
        launch: StandaloneConnectionLaunch,
    ) -> StandaloneConnectionId {
        let id = uuid::Uuid::new_v4().to_string();
        self.records.push(StandaloneConnectionRecord {
            pending_ble: None,
            pending_start: None,
            preflight: None,
            id: id.clone(),
            attempt_id: id.clone(),
            kind,
            title,
            launch,
            surface: None,
            readiness: ActiveSessionReadiness::Connecting,
        });
        self.persist();
        id
    }

    pub fn bind_surface_for_attempt(
        &mut self,
        attempt_id: &str,
        surface: StandaloneConnectionSurface,
    ) -> bool {
        if !self.is_connecting_attempt(attempt_id) {
            return false;
        }
        let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.attempt_id == attempt_id)
        else {
            return false;
        };
        record.surface = Some(surface);
        self.surface_revision = self.surface_revision.wrapping_add(1);
        record.pending_ble = None;
        record.pending_start = None;
        record.preflight = None;
        record.readiness = ActiveSessionReadiness::Connecting;
        true
    }

    pub fn release_surface(&mut self, surface: StandaloneConnectionSurface) {
        let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.surface == Some(surface))
        else {
            return;
        };
        // The logical connection remains available for a fresh surface after teardown.
        self.surface_revision = self.surface_revision.wrapping_add(1);
        record.surface = None;
        record.readiness = ActiveSessionReadiness::Disconnected;
    }

    pub fn mark_attempt_error(&mut self, attempt_id: &str) {
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.attempt_id == attempt_id)
        {
            if record.readiness != ActiveSessionReadiness::Connecting {
                return;
            }
            self.surface_revision = self.surface_revision.wrapping_add(1);
            record.surface = None;
            record.readiness = ActiveSessionReadiness::Error;
            record.pending_ble = None;
            record.pending_start = None;
            record.preflight = None;
        }
    }

    pub fn mark_disconnected(&mut self, id: &str) {
        if let Some(record) = self.record_mut(id) {
            record.pending_ble = None;
            record.pending_start = None;
            record.preflight = None;
            record.surface = None;
            record.readiness = ActiveSessionReadiness::Disconnected;
        }
    }

    pub fn is_connecting_attempt(&self, attempt_id: &str) -> bool {
        self.records.iter().any(|record| {
            record.attempt_id == attempt_id
                && record.surface.is_none()
                && record.readiness == ActiveSessionReadiness::Connecting
        })
    }

    pub fn track_start(&mut self, attempt: Option<&str>, task: gpui::Task<()>) {
        let Some(attempt) = attempt else {
            task.detach();
            return;
        };
        if let Some(record) = self.records.iter_mut().find(|record| {
            record.attempt_id == attempt
                && record.surface.is_none()
                && record.readiness == ActiveSessionReadiness::Connecting
        }) {
            record.pending_start = Some(task);
        }
    }

    pub fn cancel_pending_starts(&mut self) {
        for record in &mut self.records {
            if (record.pending_ble.take().is_some()
                | record.preflight.take().is_some()
                | record.pending_start.take().is_some())
                && record.surface.is_none()
                && record.readiness == ActiveSessionReadiness::Connecting
            {
                record.readiness = ActiveSessionReadiness::Disconnected;
            }
        }
    }

    pub fn set_ble_pending(&mut self, attempt_id: &str, task: crate::ble::BlePendingOpen) {
        if !self.is_connecting_attempt(attempt_id) {
            return;
        }
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.attempt_id == attempt_id)
        {
            record.pending_ble = Some(task);
        }
    }

    pub fn cancel_attempt(&mut self, attempt_id: &str) {
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.attempt_id == attempt_id)
        {
            record.pending_ble = None;
            record.pending_start = None;
            record.preflight = None;
            record.readiness = ActiveSessionReadiness::Disconnected;
        }
    }

    /// Reopening a live container session must not stack a second active-session
    /// row: when another record already owns that surface, the new attempt
    /// record is dropped; otherwise (a reconnect attempt) it adopts the surface
    /// and keeps its own row identity.
    pub fn adopt_existing_surface_for_attempt(
        &mut self,
        attempt_id: &str,
        surface: StandaloneConnectionSurface,
    ) {
        let surface_taken_elsewhere = self
            .records
            .iter()
            .any(|record| record.attempt_id != attempt_id && record.surface == Some(surface));
        if surface_taken_elsewhere {
            self.remove_attempt(attempt_id);
        } else {
            self.bind_surface_for_attempt(attempt_id, surface);
        }
    }

    /// Stores the resolved launch identity on the in-flight record so its row
    /// carries the same container id the live pane holds; the profile-backed
    /// draft is name-keyed and would never match a later reopen otherwise. The
    /// title rides along so a revived released row shows the fresh label
    /// instead of the one from the closed session.
    pub fn set_attempt_container_config(
        &mut self,
        attempt_id: &str,
        config: &oxideterm_docker::ContainerConnectionConfig,
        title: &str,
    ) {
        let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.attempt_id == attempt_id)
        else {
            return;
        };
        let already_saved = matches!(
            &record.launch,
            StandaloneConnectionLaunch::SavedContainer { .. }
        ) && record.title == title;
        match &mut record.launch {
            StandaloneConnectionLaunch::Container {
                config: existing, ..
            }
            | StandaloneConnectionLaunch::SavedContainer {
                config: existing, ..
            } => *existing = config.clone(),
            _ => {}
        }
        record.title = title.to_string();
        if !already_saved {
            self.persist();
        }
    }

    /// Reopening a saved container profile revives its released row instead of
    /// stacking a second one, mirroring the BLE contract: the most recent row
    /// for this profile whose surface is gone and whose attempt settled.
    pub fn released_saved_container_record(&self, profile_id: &str) -> Option<String> {
        self.records.iter().rev().find_map(|record| {
            let matches_profile = matches!(
                &record.launch,
                StandaloneConnectionLaunch::SavedContainer { profile_id: id, .. } if id == profile_id
            );
            if matches_profile
                && record.surface.is_none()
                && matches!(
                    record.readiness,
                    ActiveSessionReadiness::Disconnected | ActiveSessionReadiness::Error
                )
            {
                Some(record.id.clone())
            } else {
                None
            }
        })
    }

    /// A closed container tab leaves its record visible until retention prunes
    /// it; a form reopen of the same target revives that row (matched on the
    /// resolved launch identity) instead of stacking a duplicate.
    pub fn released_container_record(
        &self,
        config: &oxideterm_docker::ContainerConnectionConfig,
    ) -> Option<String> {
        self.records.iter().rev().find_map(|record| {
            let same_target = match &record.launch {
                StandaloneConnectionLaunch::Container {
                    config: existing, ..
                }
                | StandaloneConnectionLaunch::SavedContainer {
                    config: existing, ..
                } => existing.launch_identity() == config.launch_identity(),
                _ => false,
            };
            if same_target
                && record.surface.is_none()
                && matches!(
                    record.readiness,
                    ActiveSessionReadiness::Disconnected | ActiveSessionReadiness::Error
                )
            {
                Some(record.id.clone())
            } else {
                None
            }
        })
    }

    pub fn begin_reconnect(&mut self, id: &str) -> Option<String> {
        let record = self.record_mut(id)?;
        record.pending_ble = None;
        record.pending_start = None;
        record.preflight = None;
        let attempt_id = uuid::Uuid::new_v4().to_string();
        record.attempt_id = attempt_id.clone();
        record.surface = None;
        record.readiness = ActiveSessionReadiness::Connecting;
        Some(attempt_id)
    }

    /// Record id of a saved BLE profile whose terminal surface is gone
    /// (Disconnected/Error) and whose resolver is not running. A session
    /// manager open of that profile revives this row instead of stacking a
    /// second row for the same device.
    pub fn released_saved_ble_record(&self, profile_id: &str) -> Option<String> {
        self.released_saved_record(StandaloneConnectionKind::Ble, profile_id)
    }

    pub fn released_saved_record(
        &self,
        kind: StandaloneConnectionKind,
        profile_id: &str,
    ) -> Option<String> {
        self.records.iter().rev().find_map(|record| {
            let matches_profile = record.kind == kind && matches!(
                &record.launch,
                StandaloneConnectionLaunch::SavedBle { profile_id: id, .. }
                | StandaloneConnectionLaunch::SavedSerial { profile_id: id, .. }
                | StandaloneConnectionLaunch::SavedTelnet { profile_id: id, .. } if id == profile_id
            );
            if matches_profile
                && record.surface.is_none()
                && matches!(
                    record.readiness,
                    ActiveSessionReadiness::Disconnected | ActiveSessionReadiness::Error
                )
            {
                Some(record.id.clone())
            } else {
                None
            }
        })
    }

    pub fn remove_attempt(&mut self, attempt_id: &str) {
        if let Some(index) = self
            .records
            .iter()
            .position(|record| record.attempt_id == attempt_id)
        {
            self.records.remove(index);
            self.surface_revision = self.surface_revision.wrapping_add(1);
            self.persist();
        }
    }

    pub fn remove_closed_records(&mut self, ids: &HashSet<String>) {
        self.surface_revision = self.surface_revision.wrapping_add(1);
        let before = self.records.len();
        self.records.retain(|record| !ids.contains(&record.id));
        if self.records.len() != before {
            // Expiration is a deletion boundary: a restart must not restore the old rows.
            self.persist();
            self.flush();
        }
    }

    pub fn remove(&mut self, id: &str) -> Option<StandaloneConnectionRecord> {
        let index = self.records.iter().position(|record| record.id == id)?;
        let mut record = self.records.remove(index);
        self.surface_revision = self.surface_revision.wrapping_add(1);
        record.pending_ble = None;
        record.pending_start = None;
        record.preflight = None;
        self.persist();
        self.flush();
        Some(record)
    }

    pub fn replace_with_saved_profile(
        &mut self,
        surface: StandaloneConnectionSurface,
        profile_id: String,
        store: &ConnectionStore,
    ) {
        let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.surface == Some(surface))
        else {
            return;
        };
        if matches!(&record.launch,
            StandaloneConnectionLaunch::SavedMosh{profile_id:id}|
            StandaloneConnectionLaunch::SavedEt{profile_id:id}|
            StandaloneConnectionLaunch::SavedBle{profile_id:id,..}|
            StandaloneConnectionLaunch::SavedSerial{profile_id:id,..}|
            StandaloneConnectionLaunch::SavedTelnet{profile_id:id,..} if id==&profile_id
        ) {
            return;
        }
        match record.kind {
            StandaloneConnectionKind::Container => {
                // Container launches keep their own config; a saved profile
                // replacement does not apply.
            }
            StandaloneConnectionKind::Serial => {
                if let StandaloneConnectionLaunch::Serial {
                    config,
                    terminal_options,
                } = &record.launch
                {
                    record.launch = StandaloneConnectionLaunch::SavedSerial {
                        profile_id,
                        config: config.clone(),
                        terminal_options: terminal_options.clone(),
                    };
                }
            }
            StandaloneConnectionKind::Telnet => {
                let Some(profile) = store
                    .telnet_profiles()
                    .iter()
                    .find(|profile| profile.id == profile_id)
                else {
                    return;
                };
                if let StandaloneConnectionLaunch::Telnet { config, .. } = &record.launch {
                    record.launch = StandaloneConnectionLaunch::SavedTelnet {
                        profile_id,
                        config: config.clone(),
                        // Saving transfers retry credentials to the protected store.
                        upstream_proxy: profile.upstream_proxy.clone(),
                        terminal_options: profile.terminal.clone(),
                    };
                }
            }
            StandaloneConnectionKind::Ble => {
                // Saving an ad-hoc BLE session keeps the discovered identity as
                // a fallback for when the profile is deleted or unreadable.
                if let StandaloneConnectionLaunch::Ble {
                    clues,
                    terminal_options,
                } = &record.launch
                {
                    record.launch = StandaloneConnectionLaunch::SavedBle {
                        profile_id,
                        clues: clues.clone(),
                        terminal_options: terminal_options.clone(),
                    };
                }
            }
            StandaloneConnectionKind::Mosh => {
                // Reacquire protected authentication data for each future connection attempt.
                record.launch = StandaloneConnectionLaunch::SavedMosh { profile_id };
            }
            StandaloneConnectionKind::Et => {
                // Reacquire protected authentication data for each future connection attempt.
                record.launch = StandaloneConnectionLaunch::SavedEt { profile_id };
            }
            StandaloneConnectionKind::Rdp
            | StandaloneConnectionKind::Vnc
            | StandaloneConnectionKind::Spice => {
                record.launch = StandaloneConnectionLaunch::SavedRemoteDesktop { profile_id };
            }
            StandaloneConnectionKind::Sqlite => {
                if let Some(profile) = store.get_sqlite_profile(&profile_id) {
                    record.launch = StandaloneConnectionLaunch::SavedSqlite {
                        profile_id,
                        path: PathBuf::from(&profile.path),
                        read_only: profile.read_only,
                    };
                }
            }
        }
        self.persist();
    }
}
