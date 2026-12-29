// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{HashMap, HashSet};

use oxideterm_remote_desktop::RemoteDesktopSessionStatus;
use oxideterm_sftp::TransferProtocol;
use oxideterm_topology::{
    CanvasHostMeta, ConnectionTopologyConsumerSummary, ConnectionTopologyEdge,
    ConnectionTopologyNode, ConnectionTopologyStatus,
};

use super::*;
use crate::workspace::standalone_connections::{
    StandaloneConnectionKind, StandaloneConnectionLaunch, StandaloneConnectionRecord,
    StandaloneConnectionSurface,
};

impl WorkspaceApp {
    pub(super) fn append_non_ssh_canvas_nodes(
        &self,
        known_ssh_ids: &HashSet<&str>,
        nodes: &mut Vec<ConnectionTopologyNode>,
        edges: &mut Vec<ConnectionTopologyEdge>,
        host_meta: &mut HashMap<String, CanvasHostMeta>,
        cx: &App,
    ) {
        // Standalone connections (Mosh, ET, Telnet, Serial, Container, BLE, RDP, VNC, SPICE)
        for record in self.standalone_connections.records() {
            let Some(status) = self.standalone_record_topology_status(record, cx) else {
                continue;
            };
            let conn_id = format!("standalone:{}", record.id);
            let (badge, subtitle, parent_id) = standalone_record_badge_and_detail(record);
            let parent_connection_id = parent_id.filter(|pid| known_ssh_ids.contains(pid.as_str()));
            let depth = if parent_connection_id.is_some() { 1 } else { 0 };
            if let Some(parent_id) = &parent_connection_id {
                edges.push(ConnectionTopologyEdge {
                    parent_connection_id: parent_id.clone(),
                    child_connection_id: conn_id.clone(),
                });
            }
            let terminals = usize::from(matches!(
                record.surface,
                Some(StandaloneConnectionSurface::Terminal(_))
            ));
            nodes.push(ConnectionTopologyNode {
                connection_id: conn_id.clone(),
                parent_connection_id,
                host: subtitle.clone(),
                port: 0,
                username: String::new(),
                status,
                depth,
                ref_count: 1,
                consumers: ConnectionTopologyConsumerSummary {
                    terminals,
                    sftp: 0,
                    port_forwards: 0,
                    ide: 0,
                    node_router: 0,
                    public_mcp: 0,
                    other: usize::from(terminals == 0),
                },
            });
            host_meta.insert(
                conn_id.clone(),
                CanvasHostMeta {
                    display_name: Some(record.title.clone()),
                    node_id: None,
                    non_ssh_id: Some(conn_id),
                    protocol_badge: Some(badge.to_string()),
                    detail_subtitle: Some(subtitle),
                    ide_count: 0,
                    forwards: Vec::new(),
                },
            );
        }

        // Active FTP / FTPS file transfer runtimes
        for (key, runtime) in &self.ftp_sessions {
            if runtime.cancel.is_cancelled() {
                continue;
            }
            let conn_id = format!("ftp:{key}");
            let badge = if runtime.transfer_protocol() == TransferProtocol::Ftps {
                "FTPS"
            } else {
                "FTP"
            };
            let subtitle = format!(
                "{}@{}:{}",
                runtime.options.username, runtime.options.host, runtime.options.port
            );
            nodes.push(ConnectionTopologyNode {
                connection_id: conn_id.clone(),
                parent_connection_id: None,
                host: runtime.options.host.clone(),
                port: runtime.options.port,
                username: runtime.options.username.clone(),
                status: ConnectionTopologyStatus::Active,
                depth: 0,
                ref_count: 1,
                consumers: ConnectionTopologyConsumerSummary {
                    terminals: 0,
                    sftp: 1,
                    port_forwards: 0,
                    ide: 0,
                    node_router: 0,
                    public_mcp: 0,
                    other: 0,
                },
            });
            host_meta.insert(
                conn_id.clone(),
                CanvasHostMeta {
                    display_name: Some(runtime.options.host.clone()),
                    node_id: None,
                    non_ssh_id: Some(conn_id),
                    protocol_badge: Some(badge.to_string()),
                    detail_subtitle: Some(subtitle),
                    ide_count: 0,
                    forwards: Vec::new(),
                },
            );
        }

        // Active Docker / Kubernetes container file browsers
        for (key, runtime) in &self.container_file_sessions {
            if runtime.cancel.is_cancelled() {
                continue;
            }
            let conn_id = format!("container:{key}");
            let subtitle = runtime
                .config
                .namespace
                .as_deref()
                .map(|ns| format!("{ns}/{}", runtime.config.container_id))
                .unwrap_or_else(|| runtime.config.container_id.clone());
            nodes.push(ConnectionTopologyNode {
                connection_id: conn_id.clone(),
                parent_connection_id: None,
                host: subtitle.clone(),
                port: 0,
                username: String::new(),
                status: ConnectionTopologyStatus::Active,
                depth: 0,
                ref_count: 1,
                consumers: ConnectionTopologyConsumerSummary {
                    terminals: 0,
                    sftp: 1,
                    port_forwards: 0,
                    ide: 0,
                    node_router: 0,
                    public_mcp: 0,
                    other: 0,
                },
            });
            host_meta.insert(
                conn_id.clone(),
                CanvasHostMeta {
                    display_name: Some(runtime.config.label.clone()),
                    node_id: None,
                    non_ssh_id: Some(conn_id),
                    protocol_badge: Some("DOCKER".to_string()),
                    detail_subtitle: Some(subtitle),
                    ide_count: 0,
                    forwards: Vec::new(),
                },
            );
        }
    }

    fn standalone_record_topology_status(
        &self,
        record: &StandaloneConnectionRecord,
        cx: &App,
    ) -> Option<ConnectionTopologyStatus> {
        let status = match record.surface {
            Some(StandaloneConnectionSurface::RemoteDesktop(tab_id)) => {
                let session = self.remote_desktop.read(cx).session(tab_id)?;
                match session.read(cx).active_session_status() {
                    RemoteDesktopSessionStatus::Connected => ConnectionTopologyStatus::Active,
                    RemoteDesktopSessionStatus::Connecting => ConnectionTopologyStatus::Connecting,
                    RemoteDesktopSessionStatus::Reconnecting => {
                        ConnectionTopologyStatus::Reconnecting
                    }
                    RemoteDesktopSessionStatus::Failed => ConnectionTopologyStatus::Error,
                    RemoteDesktopSessionStatus::Idle => ConnectionTopologyStatus::Idle,
                    RemoteDesktopSessionStatus::Disconnected => return None,
                }
            }
            Some(StandaloneConnectionSurface::Sqlite(tab_id)) => {
                self.sqlite.entity.read(cx).session(tab_id)?;
                ConnectionTopologyStatus::Active
            }
            Some(StandaloneConnectionSurface::Terminal(session_id)) => {
                let location = self.tab_host.read(cx).terminal_location(session_id)?;
                let pane = self.tab_host.read(cx).panes().get(&location.pane_id)?;
                let shared_session = pane.read(cx).shared_session();
                let terminal = shared_session.lock();
                if record.kind == StandaloneConnectionKind::Mosh {
                    match terminal.mosh_connection_status() {
                        Some(oxideterm_terminal::MoshConnectionStatus::Connected) => {
                            ConnectionTopologyStatus::Active
                        }
                        Some(oxideterm_terminal::MoshConnectionStatus::Interrupted) => {
                            ConnectionTopologyStatus::Error
                        }
                        _ => ConnectionTopologyStatus::Connecting,
                    }
                } else if record.kind == StandaloneConnectionKind::Et {
                    use oxideterm_terminal::EtConnectionStatus;
                    match terminal.et_connection_status() {
                        Some(EtConnectionStatus::Connected) => ConnectionTopologyStatus::Active,
                        Some(EtConnectionStatus::Reconnecting) => {
                            ConnectionTopologyStatus::Reconnecting
                        }
                        Some(EtConnectionStatus::Interrupted) => ConnectionTopologyStatus::Error,
                        _ => ConnectionTopologyStatus::Connecting,
                    }
                } else {
                    match terminal.lifecycle() {
                        TerminalLifecycle::Running => ConnectionTopologyStatus::Active,
                        TerminalLifecycle::Exited(_) => ConnectionTopologyStatus::Error,
                        TerminalLifecycle::Closed => return None,
                    }
                }
            }
            None => match record.readiness {
                ActiveSessionReadiness::Ready => ConnectionTopologyStatus::Active,
                ActiveSessionReadiness::Connecting => ConnectionTopologyStatus::Connecting,
                ActiveSessionReadiness::Error => ConnectionTopologyStatus::Error,
                ActiveSessionReadiness::Disconnected => return None,
            },
        };
        Some(status)
    }

    pub(super) fn focus_non_ssh_canvas_node(
        &mut self,
        non_ssh_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = non_ssh_id.strip_prefix("standalone:") {
            if let Some(record) = self.standalone_connections.record(id) {
                match record.surface {
                    Some(StandaloneConnectionSurface::Terminal(session_id)) => {
                        self.focus_terminal_session(session_id, window, cx);
                        return;
                    }
                    Some(StandaloneConnectionSurface::RemoteDesktop(tab_id))
                    | Some(StandaloneConnectionSurface::Sqlite(tab_id)) => {
                        if !self.focus_detached_tab_window(tab_id, cx) {
                            self.set_main_window_active_tab(Some(tab_id), cx);
                            self.active_surface = ActiveSurface::Terminal;
                            self.reveal_active_tab(window, cx);
                        }
                        return;
                    }
                    None => {}
                }
            }
            self.set_sidebar_section(SidebarSection::Sessions, cx);
            cx.notify();
        } else if let Some(endpoint) = non_ssh_id
            .strip_prefix("standalone-sftp:")
            .or_else(|| non_ssh_id.strip_prefix("ftp:"))
            .or_else(|| non_ssh_id.strip_prefix("container:"))
        {
            // Activate an existing standalone/dual-pane SFTP tab directly without
            // re-initializing its view state.
            if let Some(tab_id) = self
                .standalone_sftp_tabs
                .iter()
                .find(|(_, binding)| binding.contains_endpoint(endpoint))
                .map(|(tab_id, _)| *tab_id)
            {
                if !self.focus_detached_tab_window(tab_id, cx) {
                    self.set_main_window_active_tab(Some(tab_id), cx);
                    self.active_surface = ActiveSurface::Terminal;
                    self.reveal_active_tab(window, cx);
                }
                return;
            }
            let title = self.background_transfer_host_label(non_ssh_id);
            self.open_standalone_sftp_tab_surface(endpoint.to_owned(), title, None, cx);
        }
    }

    pub(super) fn disconnect_non_ssh_canvas_node(
        &mut self,
        non_ssh_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = non_ssh_id.strip_prefix("standalone:") {
            self.disconnect_standalone_connection(id, window, cx);
        } else if let Some(endpoint) = non_ssh_id.strip_prefix("standalone-sftp:") {
            self.connections
                .flow
                .update(cx, |flow, _| flow.cancel_saved_sftp_open(endpoint));
            self.close_matching_sftp_consoles(
                &oxideterm_gpui_sftp::SftpRemoteId::Standalone(endpoint.to_owned()),
                window,
                cx,
            );
            let tab_ids: Vec<TabId> = self
                .standalone_sftp_tabs
                .iter()
                .filter(|(_, binding)| binding.contains_endpoint(endpoint))
                .map(|(tab_id, _)| *tab_id)
                .collect();
            for tab_id in tab_ids {
                self.close_tab_by_id(tab_id, window, cx);
            }
            if let Some(runtime) = self.standalone_sftp_sessions.remove(endpoint) {
                // Release only the standalone SFTP consumer so any shared SSH node stays alive.
                self.ssh_registry
                    .release(&runtime.connection_id, &runtime.consumer);
            }
            cx.notify();
        } else if let Some(endpoint) = non_ssh_id.strip_prefix("ftp:") {
            if let Some(runtime) = self.ftp_sessions.get(endpoint) {
                runtime.cancel.cancel();
            }
            let tab_ids: Vec<TabId> = self
                .standalone_sftp_tabs
                .iter()
                .filter(|(_, binding)| binding.contains_endpoint(endpoint))
                .map(|(tab_id, _)| *tab_id)
                .collect();
            for tab_id in tab_ids {
                self.close_tab_by_id(tab_id, window, cx);
            }
            if let Some(runtime) = self.ftp_sessions.remove(endpoint) {
                runtime.cancel.cancel();
            }
            cx.notify();
        } else if let Some(endpoint) = non_ssh_id.strip_prefix("container:") {
            if let Some(runtime) = self.container_file_sessions.get(endpoint) {
                runtime.cancel.cancel();
            }
            let tab_ids: Vec<TabId> = self
                .standalone_sftp_tabs
                .iter()
                .filter(|(_, binding)| binding.contains_endpoint(endpoint))
                .map(|(tab_id, _)| *tab_id)
                .collect();
            for tab_id in tab_ids {
                self.close_tab_by_id(tab_id, window, cx);
            }
            if let Some(runtime) = self.container_file_sessions.remove(endpoint) {
                runtime.cancel.cancel();
            }
            cx.notify();
        }
    }
}

fn standalone_record_badge_and_detail(
    record: &StandaloneConnectionRecord,
) -> (&'static str, String, Option<String>) {
    let badge = match record.kind {
        StandaloneConnectionKind::Mosh => "MOSH",
        StandaloneConnectionKind::Et => "ET",
        StandaloneConnectionKind::Telnet => "TELNET",
        StandaloneConnectionKind::Serial => "SERIAL",
        StandaloneConnectionKind::Container => "DOCKER",
        StandaloneConnectionKind::Ble => "BLE",
        StandaloneConnectionKind::Rdp => "RDP",
        StandaloneConnectionKind::Vnc => "VNC",
        StandaloneConnectionKind::Spice => "SPICE",
        StandaloneConnectionKind::Sqlite => "SQLITE",
    };

    let (subtitle, parent) = match &record.launch {
        StandaloneConnectionLaunch::Serial { config, .. }
        | StandaloneConnectionLaunch::SavedSerial { config, .. } => {
            (format!("{} · {}", config.port_path, config.baud_rate), None)
        }
        StandaloneConnectionLaunch::Telnet { config, .. }
        | StandaloneConnectionLaunch::SavedTelnet { config, .. } => {
            (format!("{}:{}", config.host, config.port), None)
        }
        StandaloneConnectionLaunch::Container { config, .. }
        | StandaloneConnectionLaunch::SavedContainer { config, .. } => (config.label.clone(), None),
        StandaloneConnectionLaunch::Ble { clues, .. }
        | StandaloneConnectionLaunch::SavedBle { clues, .. } => (
            clues
                .device_name
                .clone()
                .or_else(|| clues.device_mac.clone())
                .unwrap_or_else(|| record.title.clone()),
            None,
        ),
        StandaloneConnectionLaunch::MoshPreflight { config, .. } => (
            format!("{}@{}:{}", config.username, config.host, config.port),
            None,
        ),
        StandaloneConnectionLaunch::EtPreflight { config, .. } => (
            format!("{}@{}:{}", config.username, config.host, config.port),
            None,
        ),
        StandaloneConnectionLaunch::RestoredMosh { profile } => (
            format!("{}@{}:{}", profile.username, profile.host, profile.ssh_port),
            None,
        ),
        StandaloneConnectionLaunch::RestoredEt { profile } => (
            format!("{}@{}:{}", profile.username, profile.host, profile.et_port),
            None,
        ),
        StandaloneConnectionLaunch::RemoteDesktop {
            profile,
            ssh_gateway_connection_id,
            ..
        } => (
            format!("{}:{}", profile.endpoint.host, profile.endpoint.port),
            ssh_gateway_connection_id.clone(),
        ),
        StandaloneConnectionLaunch::RestoredRemoteDesktop { profile } => {
            (format!("{}:{}", profile.host, profile.port), None)
        }
        StandaloneConnectionLaunch::Sqlite {
            remote_source_label: Some(label),
            ..
        } => (label.clone(), None),
        StandaloneConnectionLaunch::Sqlite { path, .. }
        | StandaloneConnectionLaunch::SavedSqlite { path, .. } => {
            (path.display().to_string(), None)
        }
        StandaloneConnectionLaunch::SavedMosh { .. }
        | StandaloneConnectionLaunch::SavedEt { .. }
        | StandaloneConnectionLaunch::SavedRemoteDesktop { .. } => (record.title.clone(), None),
    };

    (badge, subtitle, parent)
}
