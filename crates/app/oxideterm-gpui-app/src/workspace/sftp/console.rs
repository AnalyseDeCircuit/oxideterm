// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{path::PathBuf, sync::Arc};

use gpui::{App, Context, Window, prelude::*};
use oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget;
use oxideterm_gpui_sftp::SftpRemoteId;
use oxideterm_gpui_terminal::TerminalPane;

use oxideterm_sftp_console::{
    SftpConsoleConfig, SftpConsoleHost, SftpConsoleSnapshot, spawn_sftp_console,
};
use oxideterm_terminal::{TerminalSession, TerminalSessionKind};
use oxideterm_workspace::{
    PaneId, PaneNode, SplitDirection, Tab, TabKind, TabTitleSource, TerminalSessionId,
};

use crate::workspace::{ActiveSurface, WorkspaceApp};

const SFTP_CONSOLE_DEFAULT_COLS: usize = 80;
const SFTP_CONSOLE_DEFAULT_ROWS: usize = 24;

pub(in crate::workspace) use oxideterm_gpui_sftp::native::SftpConsoleRuntime;
use oxideterm_gpui_sftp::native::WorkspaceSftpConsoleHost;
impl WorkspaceApp {
    pub(in crate::workspace) fn close_matching_sftp_consoles(
        &mut self,
        remote: &SftpRemoteId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = self
            .sftp_consoles
            .iter()
            .filter_map(|(id, console)| (&console.remote_id == remote).then_some(*id))
            .collect::<Vec<_>>();
        for id in ids {
            self.close_terminal_session(id, window, cx);
        }
    }
    pub(in crate::workspace) fn standalone_endpoint_has_interactive_users(
        &self,
        endpoint_id: &str,
    ) -> bool {
        self.standalone_sftp_tabs
            .values()
            .any(|binding| binding.contains_endpoint(endpoint_id))
            || self.sftp_consoles.values().any(|runtime| {
                matches!(&runtime.remote_id, SftpRemoteId::Standalone(id) if id == endpoint_id)
            })
    }

    pub(in crate::workspace) fn sftp_console_snapshot(
        &self,
        session_id: TerminalSessionId,
    ) -> Option<(SftpRemoteId, String, SftpConsoleSnapshot)> {
        let runtime = self.sftp_consoles.get(&session_id)?;
        Some((
            runtime.remote_id.clone(),
            runtime.title.clone(),
            runtime.controller.current_cwd(),
        ))
    }

    pub(in crate::workspace) fn notify_sftp_consoles_for_node(
        &self,
        node_id: &oxideterm_ssh::NodeId,
        connected: bool,
    ) {
        for runtime in self.sftp_consoles.values() {
            if matches!(&runtime.remote_id, SftpRemoteId::Node(id) if id == node_id) {
                runtime.controller.connection_state_changed(connected);
            }
        }
    }

    pub(in crate::workspace) fn sync_standalone_consoles(&mut self) {
        for console in self.sftp_consoles.values_mut() {
            let SftpRemoteId::Standalone(id) = &console.remote_id else {
                continue;
            };
            let live = self.standalone_sftp_sessions.get(id).filter(|s| {
                s.handle.has_open_transport()
                    && matches!(
                        s.handle.state(),
                        oxideterm_ssh::ConnectionState::Idle
                            | oxideterm_ssh::ConnectionState::Active
                    )
            });
            let mut connected = false;
            if let Some(endpoint) = live {
                let same = matches!(
                    &*console.backend.read(),
                    oxideterm_gpui_sftp::native::SftpRemoteBackend::Standalone { handle }
                        if handle.connection_id() == endpoint.connection_id
                            && handle.transport_identity() == endpoint.handle.transport_identity()
                );
                if same && console._standalone_lease.is_some() {
                    connected = true;
                } else if let Some(lease) = self.ssh_registry.lease_consumer(
                    &endpoint.connection_id,
                    oxideterm_ssh::ConnectionConsumer::Sftp(format!(
                        "standalone-console:{id}:{}",
                        uuid::Uuid::new_v4()
                    )),
                ) {
                    if console.connected {
                        console.controller.connection_state_changed(false);
                        console.connected = false;
                    }
                    *console.backend.write() =
                        oxideterm_gpui_sftp::native::SftpRemoteBackend::Standalone {
                            handle: endpoint.handle.clone(),
                        };
                    console._standalone_lease = Some(lease);
                    connected = true;
                }
            }
            if !connected {
                console._standalone_lease = None;
            }
            if console.connected != connected {
                console.connected = connected;
                console.controller.connection_state_changed(connected);
            }
        }
    }

    pub(in crate::workspace) fn close_sftp_console_for_session(
        &mut self,
        session_id: TerminalSessionId,
    ) {
        let Some(runtime) = self.sftp_consoles.remove(&session_id) else {
            return;
        };
        runtime.controller.shutdown();
        drop(runtime._standalone_lease);
        if let SftpRemoteId::Standalone(endpoint_id) = runtime.remote_id
            && !self.standalone_endpoint_has_interactive_users(&endpoint_id)
            && let Some(standalone) = self.standalone_sftp_sessions.remove(&endpoint_id)
        {
            self.ssh_registry
                .release(&standalone.connection_id, &standalone.consumer);
        }
    }

    pub(in crate::workspace) fn open_sftp_console_for_node(
        &mut self,
        node_id: oxideterm_ssh::NodeId,
        initial_remote_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_store.settings().sftp.console_enabled || !self.node_allows_sftp(&node_id)
        {
            return;
        }
        let remote_id = SftpRemoteId::Node(node_id.clone());
        let title = self
            .ssh_nodes
            .get(&node_id)
            .map(|node| {
                let trimmed = node.title.trim();
                if trimmed.is_empty() {
                    format!("{}@{}", node.endpoint.username, node.endpoint.host)
                } else {
                    trimmed.to_string()
                }
            })
            .unwrap_or_else(|| node_id.0.clone());
        let initial_remote =
            initial_remote_path.or_else(|| self.active_ssh_terminal_cwd_for_node(&node_id, cx));
        let local_cwd = self.default_sftp_console_local_cwd(cx);
        let _ =
            self.create_sftp_console_tab(remote_id, title, initial_remote, local_cwd, window, cx);
    }

    pub(in crate::workspace) fn open_sftp_console_for_standalone(
        &mut self,
        endpoint_id: String,
        title: String,
        initial_remote_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_store.settings().sftp.console_enabled {
            return;
        }
        let remote_id = SftpRemoteId::Standalone(endpoint_id);
        let local_cwd = self.default_sftp_console_local_cwd(cx);
        let _ = self.create_sftp_console_tab(
            remote_id,
            title,
            initial_remote_path,
            local_cwd,
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn open_sftp_console_for_active_sftp_surface(
        &mut self,
        remote_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remote_id = self.sftp_view().read(cx).current_remote_id.clone();
        let initial_remote = (!remote_path.trim().is_empty()).then_some(remote_path);
        match remote_id {
            Some(SftpRemoteId::Node(node_id)) => {
                self.open_sftp_console_for_node(node_id, initial_remote, window, cx);
            }
            Some(SftpRemoteId::Standalone(endpoint_id)) => {
                let title = self
                    .standalone_sftp_sessions
                    .get(&endpoint_id)
                    .map(|runtime| runtime.title.clone())
                    .unwrap_or_else(|| endpoint_id.clone());
                self.open_sftp_console_for_standalone(
                    endpoint_id,
                    title,
                    initial_remote,
                    window,
                    cx,
                );
            }
            _ => {}
        }
    }

    pub(in crate::workspace) fn open_sftp_console_from_catalog_target(
        &mut self,
        target: SessionManagerOpenTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_store.settings().sftp.console_enabled {
            return;
        }
        use SessionManagerOpenTarget as Target;
        match target {
            Target::StandaloneSftp(profile_id) => {
                if let Some(runtime) = self
                    .standalone_sftp_sessions
                    .get(&profile_id)
                    .filter(|r| r.handle.has_open_transport())
                {
                    let title = runtime.title.clone();
                    self.open_sftp_console_for_standalone(profile_id, title, None, window, cx);
                } else {
                    self.open_saved_standalone_sftp_profile(&profile_id, window, cx);
                    self.connections
                        .flow
                        .update(cx, |flow, _| flow.request_sftp_console(&profile_id));
                }
            }
            Target::Connection(id) => {
                if let Some(node_id) = self.ready_ssh_node_for_saved_connection(&id) {
                    self.open_sftp_console_for_node(node_id, None, window, cx);
                } else {
                    self.open_session_manager_target_with_sftp(
                        Target::Connection(id),
                        true,
                        window,
                        cx,
                    );
                }
            }
            Target::SshConfig(alias) => {
                if let Some(node_id) = self.ready_ssh_node_for_title(&alias) {
                    self.open_sftp_console_for_node(node_id, None, window, cx);
                } else {
                    self.open_session_manager_target_with_sftp(
                        Target::SshConfig(alias),
                        true,
                        window,
                        cx,
                    );
                }
            }
            other => {
                self.open_session_manager_target_with_sftp(other, false, window, cx);
            }
        }
    }

    fn ready_ssh_node_for_saved_connection(&self, saved_id: &str) -> Option<oxideterm_ssh::NodeId> {
        self.ssh_nodes
            .iter()
            .find(|(node_id, node)| {
                node.saved_connection_id.as_deref() == Some(saved_id)
                    && self.node_is_ready_for_terminal(node_id)
            })
            .map(|(node_id, _)| node_id.clone())
    }

    fn ready_ssh_node_for_title(&self, title: &str) -> Option<oxideterm_ssh::NodeId> {
        self.ssh_nodes
            .iter()
            .find(|(node_id, node)| node.title == title && self.node_is_ready_for_terminal(node_id))
            .map(|(node_id, _)| node_id.clone())
    }

    fn active_ssh_terminal_cwd_for_node(
        &self,
        node_id: &oxideterm_ssh::NodeId,
        cx: &App,
    ) -> Option<String> {
        let pane_id = self.active_tab(cx).and_then(|tab| tab.active_pane_id)?;
        let session_id = self.session_id_for_pane(pane_id, cx)?;
        if self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session_id)
            .as_ref()
            != Some(node_id)
        {
            return None;
        }
        let pane = self.tab_host.read(cx).panes().get(&pane_id)?;
        let snapshot = crate::workspace::terminal_cwd::terminal_cwd_snapshot_from_pane(
            oxideterm_environment::CurrentDirectoryScope::SshNode(node_id.0.clone()),
            pane.read(cx),
        )?;
        Some(snapshot.path().to_owned())
    }

    fn default_sftp_console_local_cwd(&self, cx: &App) -> Option<PathBuf> {
        let current_local = self.sftp_view().read(cx).local_path.trim().to_owned();
        if !current_local.is_empty() {
            let candidate = PathBuf::from(current_local);
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .filter(|path| path.is_dir())
    }

    fn build_sftp_console_pane(
        &mut self,
        remote_id: SftpRemoteId,
        title: String,
        initial_remote_path: Option<String>,
        local_cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(PaneId, TerminalSessionId, gpui::Entity<TerminalPane>), String> {
        let Some(backend) = self.sftp_remote_backend(&remote_id) else {
            return Err("SFTP backend is not available for this connection".to_string());
        };
        let standalone_lease = match &remote_id {
            SftpRemoteId::Standalone(endpoint_id) => {
                let runtime = self
                    .standalone_sftp_sessions
                    .get(endpoint_id)
                    .ok_or_else(|| "Standalone SFTP session is no longer connected".to_string())?;
                let consumer = oxideterm_ssh::ConnectionConsumer::Sftp(format!(
                    "standalone-console:{endpoint_id}:{}",
                    uuid::Uuid::new_v4()
                ));
                let lease = self
                    .ssh_registry
                    .lease_consumer(&runtime.connection_id, consumer)
                    .ok_or_else(|| "Standalone SFTP connection is closed".to_string())?;
                Some(lease)
            }
            _ => None,
        };

        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        let unicode_width_policy = preferences.unicode_width_policy;
        let scrollback = self
            .settings_store
            .settings()
            .terminal
            .scrollback
            .clamp(500, 100_000) as usize;
        let tab_title = format!("SFTP · {title}");
        let (mut terminal, handle) = TerminalSession::new_in_process(
            TerminalSessionKind::SftpConsole,
            tab_title,
            SFTP_CONSOLE_DEFAULT_COLS,
            SFTP_CONSOLE_DEFAULT_ROWS,
            scrollback,
        );
        terminal.set_unicode_width_policy(unicode_width_policy);
        let shared_session = Arc::new(parking_lot::Mutex::new(terminal));
        let backend = Arc::new(parking_lot::RwLock::new(backend));
        let host: Arc<dyn SftpConsoleHost> = Arc::new(WorkspaceSftpConsoleHost {
            remote_id: remote_id.clone(),
            worker: self.sftp_view().read(cx).worker_sender(),
            backend: backend.clone(),
            transfer_manager: self.sftp_transfer_manager.clone(),
            label: title.clone(),
            unicode_width_policy,
        });
        let controller = spawn_sftp_console(
            handle,
            host,
            SftpConsoleConfig {
                remote_cwd: initial_remote_path,
                local_cwd,
            },
            self.forwarding_runtime.handle(),
        );
        let pane = cx.new(|cx| {
            TerminalPane::from_shared_session(shared_session, preferences, window, cx)
                .expect("failed to initialize SFTP console terminal pane")
        });
        self.sftp_consoles.insert(
            session_id,
            SftpConsoleRuntime {
                remote_id,
                title,
                controller,
                backend,
                connected: true,
                _standalone_lease: standalone_lease,
            },
        );
        Ok((pane_id, session_id, pane))
    }

    pub(in crate::workspace) fn create_sftp_console_tab(
        &mut self,
        remote_id: SftpRemoteId,
        title: String,
        initial_remote_path: Option<String>,
        local_cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId, String> {
        let tab_title = format!("SFTP · {title}");
        let (pane_id, session_id, pane) = self.build_sftp_console_pane(
            remote_id,
            title,
            initial_remote_path,
            local_cwd,
            window,
            cx,
        )?;
        let tab_id = self.alloc_tab_id(cx);
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::LocalTerminal,
                title: tab_title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.mark_manual_terminal_created(session_id, cx);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok(session_id)
    }

    pub(in crate::workspace) fn split_sftp_console_pane(
        &mut self,
        tab_id: oxideterm_workspace::TabId,
        active_pane_id: PaneId,
        remote_id: SftpRemoteId,
        title: String,
        remote_cwd: Option<String>,
        local_cwd: Option<PathBuf>,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let group_id = self.alloc_pane_id(cx);
        let Ok((pane_id, session_id, pane)) =
            self.build_sftp_console_pane(remote_id, title, remote_cwd, local_cwd, window, cx)
        else {
            return;
        };
        let mounted = self.tab_host.update(cx, |tab_host, _| {
            tab_host.split_pane(
                tab_id,
                active_pane_id,
                group_id,
                direction,
                pane_id,
                session_id,
            )
        });
        if mounted {
            self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
            self.bind_terminal_location(tab_id, pane_id, session_id, cx);
            self.mark_manual_terminal_split(active_pane_id, session_id, cx);
            self.needs_active_pane_focus = true;
            pane.update(cx, |pane, cx| pane.focus(window, cx));
            cx.notify();
        } else {
            self.close_sftp_console_for_session(session_id);
            let _ = pane.update(cx, |pane, cx| {
                pane.set_render_cache_visible(false, cx);
                pane.shutdown();
            });
        }
    }
}
