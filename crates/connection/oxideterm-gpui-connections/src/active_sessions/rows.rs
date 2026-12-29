// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::standalone as standalone_connections;
use oxideterm_connections::LocalTerminalProfile;
use oxideterm_gpui_shell::sessions::group;
use oxideterm_i18n::I18n;
use oxideterm_remote_desktop::RemoteDesktopSessionStatus;
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::NodeId;
use oxideterm_terminal::{BleConnectionStatus, TerminalLifecycle, TerminalSession};
use oxideterm_workspace::{
    ActiveSessionNode, ActiveSessionReadiness, ActiveSessionStatus, TerminalSessionId,
};
use std::collections::HashSet;
pub fn total_active_connections<'a>(
    rows: &[ActiveSessionSidebarRow],
    router: &oxideterm_ssh::NodeRouter,
    sftp: impl Iterator<Item = (&'a String, oxideterm_ssh::ConnectionState)>,
    ftp: usize,
    containers: usize,
) -> usize {
    // Search and tree expansion affect presentation, never the workspace total.
    let node_connections: HashSet<_> = rows
        .iter()
        .filter_map(|row| router.connection_id_for_node(&row.node_id))
        .collect();
    let independent = sftp
        .filter(|(id, state)| {
            matches!(
                state,
                oxideterm_ssh::ConnectionState::Active | oxideterm_ssh::ConnectionState::Idle
            ) && !node_connections.contains(*id)
        })
        .map(|(id, _)| id)
        .collect::<HashSet<_>>();
    active_connection_count(rows) + independent.len() + ftp + containers
}

impl ActiveSessionSidebarRow {
    pub fn from_surface(
        record: &standalone_connections::StandaloneConnectionRecord,
        desktop: impl FnOnce(oxideterm_workspace::TabId) -> Option<RemoteDesktopSessionStatus>,
        sqlite: impl FnOnce(oxideterm_workspace::TabId) -> Option<ActiveSessionReadiness>,
        terminal: impl FnOnce(TerminalSessionId) -> Option<ActiveSessionReadiness>,
    ) -> Self {
        use standalone_connections::StandaloneConnectionSurface;
        let live = match record.surface {
            Some(StandaloneConnectionSurface::RemoteDesktop(tab)) => {
                desktop(tab).map(|status| (remote_desktop_readiness(status), vec![]))
            }
            Some(StandaloneConnectionSurface::Sqlite(tab)) => {
                sqlite(tab).map(|state| (state, vec![]))
            }
            Some(StandaloneConnectionSurface::Terminal(id)) => {
                terminal(id).map(|state| (state, vec![id]))
            }
            None => None,
        };
        Self::standalone(record, live)
    }
}
pub fn active_connection_count(rows: &[ActiveSessionSidebarRow]) -> usize {
    // Count connection owners, including SSH nodes with only SFTP/forwarding consumers.
    rows.iter()
        .filter(|row| {
            matches!(
                row.node_view.status(),
                ActiveSessionStatus::Active | ActiveSessionStatus::Connected
            )
        })
        .map(|row| {
            if row.terminal_group.is_some() {
                row.active_local_session_count
            } else {
                1
            }
        })
        .sum()
}
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct StandaloneActiveSession {
    pub connection_id: String,
    pub kind: standalone_connections::StandaloneConnectionKind,
    pub target: Option<standalone_connections::StandaloneConnectionSurface>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct PluginActiveSession {
    pub instance_id: String,
    pub plugin_id: String,
    pub profile_id: String,
    pub icon: String,
    pub badge: Option<String>,
    pub summary: Option<String>,
    pub error_message: Option<String>,
    pub status: String,
    pub busy: bool,
    pub has_unsaved_changes: bool,
    pub supports_reconnect: bool,
    pub tab: Option<oxideterm_workspace::TabId>,
    pub terminal: Option<TerminalSessionId>,
}

impl PluginActiveSession {
    pub fn is_live(&self) -> bool {
        matches!(
            self.status.as_str(),
            "connecting" | "authenticating" | "connected" | "reconnecting" | "degraded"
        )
    }
}

pub fn plugin_connection_readiness(status: &str) -> ActiveSessionReadiness {
    match status {
        "connected" | "degraded" => ActiveSessionReadiness::Ready,
        "connecting" | "authenticating" | "reconnecting" => ActiveSessionReadiness::Connecting,
        "failed" => ActiveSessionReadiness::Error,
        _ => ActiveSessionReadiness::Disconnected,
    }
}
#[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum TerminalGroup {
    Local,
    Profile(String),
    Discovery(String),
}

pub fn local_profile_node_id(id: &str) -> NodeId {
    NodeId::new(format!("local-profile-{id}"))
}
pub fn discovery_group_id(source: &str) -> NodeId {
    NodeId::new(format!("discovery-terminals-{source}"))
}
impl TerminalGroup {
    fn node_id(&self) -> NodeId {
        match self {
            Self::Local => NodeId::new("local-terminal-group"),
            Self::Profile(id) => local_profile_node_id(id),
            Self::Discovery(id) => discovery_group_id(id),
        }
    }
}
#[derive(Clone)]
pub struct ActiveSessionSidebarRow {
    pub node_id: NodeId,
    pub parent_id: Option<NodeId>,
    pub saved_connection_id: Option<String>,
    pub title: String,
    pub host: String,
    pub username: String,
    pub port: u16,
    pub node_view: ActiveSessionNode,
    pub depth: usize,
    pub is_last: bool,
    pub has_children: bool,
    pub standalone_session: Option<StandaloneActiveSession>,
    pub plugin_session: Option<PluginActiveSession>,
    pub terminal_group: Option<TerminalGroup>,
    pub active_local_session_count: usize,
    pub group: Option<SessionGroupRow>,
}

#[derive(Clone)]
pub struct SessionGroupRow {
    // Host headers only carry a label; user rows embed their member session
    // rows so option items render without re-querying the node maps.
    pub user_level: bool,
    pub label: String,
    /// Saved connection names owned by a user row's members, deduplicated in
    /// member order. SSH node titles mirror the saved name, so grouping can
    /// name the owning connections without reading the connection store.
    pub connection_name: Option<String>,
    pub members: Vec<ActiveSessionSidebarRow>,
}

/// Group rows fold several nodes into one line, so the saved connection name is
/// the only place a user row can still say which connection it belongs to.
/// Nodes without a saved connection have no name to show; their title is
/// `user@host` and would just repeat the row label.
pub(super) fn session_group_connection_name(members: &[ActiveSessionSidebarRow]) -> Option<String> {
    group::connection_names(
        members
            .iter()
            .filter(|member| member.saved_connection_id.is_some())
            .map(|m| m.title.as_str()),
    )
}

pub fn session_endpoint_label(username: &str, host: &str, port: u16) -> String {
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    if username.is_empty() {
        format!("{host}:{port}")
    } else {
        format!("{username}@{host}:{port}")
    }
}

struct LocalSessionRowState {
    terminal_ids: Vec<TerminalSessionId>,
    search: String,
    source_name: Option<String>,
    readiness: ActiveSessionReadiness,
    active_count: usize,
}

impl Default for LocalSessionRowState {
    fn default() -> Self {
        Self {
            terminal_ids: Vec::new(),
            search: String::new(),
            source_name: None,
            readiness: ActiveSessionReadiness::Disconnected,
            active_count: 0,
        }
    }
}

impl LocalSessionRowState {
    fn into_sidebar_row(self, group: TerminalGroup, title: String) -> ActiveSessionSidebarRow {
        let node_id = group.node_id();
        ActiveSessionSidebarRow {
            node_id: node_id.clone(),
            parent_id: None,
            saved_connection_id: None,
            title: title.clone(),
            host: self.search,
            username: String::new(),
            port: 0,
            node_view: ActiveSessionNode {
                id: node_id.0,
                title,
                port: 0,
                terminal_ids: self.terminal_ids,
                readiness: self.readiness,
            },
            depth: 0,
            is_last: true,
            has_children: false,
            standalone_session: None,
            plugin_session: None,
            terminal_group: Some(group),
            active_local_session_count: self.active_count,
            group: None,
        }
    }
}

fn terminal_lifecycle_readiness(lifecycle: &TerminalLifecycle) -> ActiveSessionReadiness {
    match lifecycle {
        TerminalLifecycle::Running => ActiveSessionReadiness::Ready,
        TerminalLifecycle::Exited(_) => ActiveSessionReadiness::Error,
        TerminalLifecycle::Closed => ActiveSessionReadiness::Disconnected,
    }
}

/// BLE reports a lost link through the worker rather than the pane lifecycle.
/// A dropped peer is a failure the user must act on, so it reads as Error;
/// only closing the tab releases the surface and returns the row to Idle.
fn ble_connection_readiness(status: BleConnectionStatus) -> ActiveSessionReadiness {
    match status {
        BleConnectionStatus::Connecting => ActiveSessionReadiness::Connecting,
        BleConnectionStatus::Connected => ActiveSessionReadiness::Ready,
        BleConnectionStatus::Disconnected => ActiveSessionReadiness::Error,
    }
}

pub fn remote_desktop_readiness(status: RemoteDesktopSessionStatus) -> ActiveSessionReadiness {
    match status {
        RemoteDesktopSessionStatus::Connected => ActiveSessionReadiness::Ready,
        RemoteDesktopSessionStatus::Connecting | RemoteDesktopSessionStatus::Reconnecting => {
            ActiveSessionReadiness::Connecting
        }
        RemoteDesktopSessionStatus::Failed => ActiveSessionReadiness::Error,
        RemoteDesktopSessionStatus::Idle | RemoteDesktopSessionStatus::Disconnected => {
            ActiveSessionReadiness::Disconnected
        }
    }
}

pub fn standalone_terminal_readiness(
    kind: standalone_connections::StandaloneConnectionKind,
    terminal: &TerminalSession,
) -> ActiveSessionReadiness {
    if kind == standalone_connections::StandaloneConnectionKind::Mosh {
        terminal
            .mosh_connection_status()
            .map(|status| match status {
                oxideterm_terminal::MoshConnectionStatus::Connecting => {
                    ActiveSessionReadiness::Connecting
                }
                oxideterm_terminal::MoshConnectionStatus::Connected => {
                    ActiveSessionReadiness::Ready
                }
                oxideterm_terminal::MoshConnectionStatus::Interrupted => {
                    ActiveSessionReadiness::Error
                }
            })
            .unwrap_or(ActiveSessionReadiness::Connecting)
    } else if kind == standalone_connections::StandaloneConnectionKind::Et {
        use oxideterm_terminal::EtConnectionStatus;
        terminal
            .et_connection_status()
            .map_or(ActiveSessionReadiness::Connecting, |status| match status {
                EtConnectionStatus::Connecting | EtConnectionStatus::Reconnecting => {
                    ActiveSessionReadiness::Connecting
                }
                EtConnectionStatus::Connected => ActiveSessionReadiness::Ready,
                EtConnectionStatus::Interrupted => ActiveSessionReadiness::Error,
            })
    } else if kind == standalone_connections::StandaloneConnectionKind::Ble {
        terminal
            .ble_connection_status()
            .map(ble_connection_readiness)
            .unwrap_or_else(|| terminal_lifecycle_readiness(&terminal.lifecycle()))
    } else {
        terminal_lifecycle_readiness(&terminal.lifecycle())
    }
}
impl ActiveSessionSidebarRow {
    pub fn standalone(
        record: &standalone_connections::StandaloneConnectionRecord,
        live: Option<(ActiveSessionReadiness, Vec<TerminalSessionId>)>,
    ) -> Self {
        let target = if live.is_some() { record.surface } else { None };
        let (readiness, terminal_ids) =
            live.unwrap_or_else(|| (record.readiness.clone(), Vec::new()));
        let row_id = format!("standalone-connection-{}", record.id);
        ActiveSessionSidebarRow {
            node_id: NodeId::new(row_id.clone()),
            parent_id: None,
            saved_connection_id: None,
            title: record.title.clone(),
            host: String::new(),
            username: String::new(),
            port: 0,
            node_view: ActiveSessionNode {
                id: row_id,
                title: record.title.clone(),
                port: 0,
                terminal_ids,
                readiness,
            },
            depth: 0,
            is_last: true,
            has_children: false,
            terminal_group: None,
            active_local_session_count: 0,
            group: None,
            standalone_session: Some(StandaloneActiveSession {
                connection_id: record.id.clone(),
                kind: record.kind,
                target,
            }),
            plugin_session: None,
        }
    }

    pub fn plugin(
        title: String,
        parent_id: Option<NodeId>,
        depth: usize,
        session: PluginActiveSession,
    ) -> Self {
        let row_id = format!("plugin-connection-{}", session.instance_id);
        let readiness = plugin_connection_readiness(&session.status);
        let terminal_ids = session.terminal.into_iter().collect();
        ActiveSessionSidebarRow {
            node_id: NodeId::new(row_id.clone()),
            parent_id,
            saved_connection_id: Some(session.profile_id.clone()),
            title: title.clone(),
            host: session.summary.clone().unwrap_or_default(),
            username: String::new(),
            port: 0,
            node_view: ActiveSessionNode {
                id: row_id,
                title,
                port: 0,
                terminal_ids,
                readiness,
            },
            depth,
            is_last: true,
            has_children: false,
            standalone_session: None,
            plugin_session: Some(session),
            terminal_group: None,
            active_local_session_count: 0,
            group: None,
        }
    }
}
pub struct LocalSession<'a> {
    pub id: TerminalSessionId,
    pub profile_id: Option<&'a str>,
    pub discovery: Option<(&'a str, &'a str)>,
    pub title: &'a str,
    pub cwd: Option<&'a std::path::Path>,
    pub lifecycle: TerminalLifecycle,
}

pub fn append_local_rows<'a>(
    rows: &mut Vec<ActiveSessionSidebarRow>,
    locals: impl Iterator<Item = LocalSession<'a>>,
    profiles: &[LocalTerminalProfile],
    settings: &PersistedSettings,
    i18n: &I18n,
) {
    let known_profiles = profiles
        .iter()
        .map(|profile| profile.id.as_str())
        .collect::<HashSet<_>>();
    let mut local_rows = std::collections::BTreeMap::<TerminalGroup, LocalSessionRowState>::new();
    for instance in locals {
        let group = match instance.discovery {
            Some((id, _)) => TerminalGroup::Discovery(id.to_owned()),
            None => instance
                .profile_id
                .filter(|id| known_profiles.contains(*id))
                .map(|id| TerminalGroup::Profile(id.to_owned()))
                .unwrap_or(TerminalGroup::Local),
        };
        let state = local_rows.entry(group).or_default();
        if let Some((_, name)) = instance.discovery {
            state.source_name.get_or_insert_with(|| name.to_owned());
        }
        state.terminal_ids.push(instance.id);
        state.search.push(' ');
        state.search.push_str(instance.title);
        if let Some(cwd) = &instance.cwd {
            state.search.push(' ');
            state.search.push_str(&cwd.display().to_string());
        }
        let session_readiness = terminal_lifecycle_readiness(&instance.lifecycle);
        if session_readiness == ActiveSessionReadiness::Ready {
            state.active_count += 1;
        }
        if session_readiness == ActiveSessionReadiness::Ready
            || state.readiness == ActiveSessionReadiness::Disconnected
        {
            state.readiness = session_readiness;
        }
    }
    for profile in profiles {
        if settings
            .sidebar_ui
            .hidden_local_terminal_profile_ids
            .contains(&profile.id)
        {
            continue;
        }
        let group = TerminalGroup::Profile(profile.id.clone());
        let mut state = local_rows.remove(&group).unwrap_or_default();
        if let Some(cwd) = profile.cwd.as_deref() {
            state.search.push(' ');
            state.search.push_str(cwd);
        }
        rows.push(state.into_sidebar_row(group, profile.name.clone()));
    }
    for (group, mut state) in local_rows {
        let title = match &group {
            TerminalGroup::Local => i18n.t("modals.new_connection.transport_local_terminal"),
            TerminalGroup::Discovery(id) => settings
                .discovery_sources
                .iter()
                .find(|source| &source.id == id)
                .map(|source| source.name.clone())
                .or_else(|| state.source_name.take())
                .unwrap_or_else(|| i18n.t("settings_view.discovery.title")),
            TerminalGroup::Profile(_) => continue,
        };
        rows.push(state.into_sidebar_row(group, title));
    }
}
