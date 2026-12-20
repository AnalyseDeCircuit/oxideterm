// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{LiveSessions, PublicMcpWorkspaceBridge};
use gpui::App;
use oxideterm_public_mcp::{ClientRef, DomainRequest, PublicToolCall, TerminalRef, ToolEnvelope};
use oxideterm_public_mcp_host::{PublicMcpClientEffect, VisibleTerminal, finish_serialized};
use oxideterm_terminal::TerminalSessionKind;
use oxideterm_workspace::{PaneId, Tab, TabId, TerminalSessionId};

pub enum ClientCleanup {
    Terminals {
        sessions: Vec<TerminalSessionId>,
        revoke_pending: bool,
    },
    Desktops(Vec<TabId>),
}
impl LiveSessions<'_> {
    // Window-owned operations are returned to the caller inside the admission and audit scope.
    pub fn dispatch_session(&self, request: DomainRequest, cx: &mut App) -> Option<DomainRequest> {
        match &request.call {
            PublicToolCall::ReleaseTerminal(_) => {
                self.public_mcp.handle_public_mcp_terminal_release(request)
            }
            PublicToolCall::TerminalState(_) => self.handle_public_mcp_terminal_state(request, cx),
            PublicToolCall::TerminalHistory(_) => {
                self.handle_public_mcp_terminal_history(request, cx)
            }
            PublicToolCall::ReadTerminal(_) => self.handle_public_mcp_terminal_read(request, cx),
            PublicToolCall::FindTerminal(_) => self.handle_public_mcp_terminal_find(request, cx),
            PublicToolCall::CheckDiscoveryTarget { target_ref } => {
                let available = self
                    .public_mcp
                    .resolve_discovery_target(&request.client_ref, target_ref)
                    .is_some();
                if available {
                    finish_serialized(request, serde_json::Value::Bool(true));
                } else {
                    request.finish(ToolEnvelope::failed(
                        "The discovery target changed or is unavailable",
                    ));
                }
            }
            PublicToolCall::CheckTerminalInput {
                terminal_ref,
                input_state,
                control,
            } => {
                match self.public_mcp_terminal_input_check(
                    &request.client_ref,
                    terminal_ref,
                    input_state.as_ref(),
                    *control,
                    cx,
                ) {
                    Ok(confirm) => {
                        let mut result =
                            ToolEnvelope::completed(confirm).expect("booleans are serializable");
                        result.terminal_backend = self
                            .public_mcp
                            .observable_terminal(&request.client_ref, terminal_ref)
                            .map(|record| record.backend_lifetime);
                        request.finish(result);
                    }
                    Err(reason) => request.finish(ToolEnvelope::failed(reason)),
                }
            }
            PublicToolCall::SubmitTerminal(_) => {
                self.handle_public_mcp_terminal_submit(request, cx)
            }
            PublicToolCall::ResizeTerminal(_) => {
                self.handle_public_mcp_terminal_resize(request, cx)
            }
            PublicToolCall::ControlTerminal(_) => {
                self.handle_public_mcp_terminal_control(request, cx)
            }
            PublicToolCall::RecordingsControl(_) | PublicToolCall::RecordingsStatus(_) => {
                self.handle_public_mcp_recording(request, cx)
            }
            PublicToolCall::DesktopState(_) => self.handle_public_mcp_desktop_state(request, cx),
            PublicToolCall::DesktopFrame(_) | PublicToolCall::DesktopAct(_) => {
                self.handle_public_mcp_desktop_frame(request, cx)
            }
            PublicToolCall::DesktopInput(_) => self.handle_public_mcp_desktop_input(request, cx),
            PublicToolCall::ResizeDesktop(_) => self.handle_public_mcp_desktop_resize(request, cx),
            PublicToolCall::ReadDesktopClipboard(_) => {
                self.handle_public_mcp_desktop_clipboard_read(request, cx)
            }
            PublicToolCall::WriteDesktopClipboard(_) => {
                self.handle_public_mcp_desktop_clipboard_write(request, cx)
            }
            _ => return Some(request),
        }
        None
    }

    pub fn apply_client_effect(
        &self,
        client: &ClientRef,
        effect: PublicMcpClientEffect,
        cx: &mut App,
    ) -> Option<ClientCleanup> {
        use PublicMcpClientEffect::*;
        match effect {
            RevokeRecordings => self.stop_public_mcp_recordings(client, None, true, cx),
            StopRecordings => self.stop_public_mcp_recordings(client, None, false, cx),
            CloseTerminals => {
                return Some(ClientCleanup::Terminals {
                    sessions: self.revoke_public_mcp_client_terminals(client, None, cx),
                    revoke_pending: true,
                });
            }
            CloseNodeTerminals(ids) => {
                return Some(ClientCleanup::Terminals {
                    sessions: self.revoke_public_mcp_client_terminals(client, Some(ids), cx),
                    revoke_pending: false,
                });
            }
            ReleaseBorrowedTerminals => self
                .public_mcp
                .release_public_mcp_borrowed_terminals(client),
            CloseDesktops => {
                return Some(ClientCleanup::Desktops(
                    self.revoke_public_mcp_client_desktops(client, cx),
                ));
            }
            SetDesktopObservation(enabled) => {
                self.set_public_mcp_client_desktop_observation(client, enabled, cx)
            }
            ReleaseDesktopInputs => self.release_public_mcp_client_desktop_inputs(client, cx),
            ClearDesktopClipboard => {
                self.revoke_public_mcp_client_desktop_clipboard_content(client, cx)
            }
        }
        None
    }
    fn revoke_public_mcp_client_terminals(
        &self,
        client_ref: &ClientRef,
        node_terminals: Option<Vec<TerminalRef>>,
        cx: &mut App,
    ) -> Vec<TerminalSessionId> {
        let node_only = node_terminals.is_some();
        let terminal_refs = node_terminals.unwrap_or_else(|| {
            self.public_mcp
                .client_terminals(client_ref)
                .into_iter()
                .filter(|id| self.public_mcp.terminal(client_ref, id).is_some())
                .collect()
        });
        for terminal_ref in &terminal_refs {
            self.stop_public_mcp_recordings(client_ref, Some(terminal_ref), node_only, cx);
        }
        let session_ids = terminal_refs
            .into_iter()
            .filter_map(|terminal_ref| self.public_mcp.remove_terminal(&terminal_ref))
            .map(|record| record.session_id)
            .collect::<Vec<_>>();
        session_ids
    }
    fn revoke_public_mcp_client_desktops(
        &self,
        client_ref: &ClientRef,
        cx: &mut App,
    ) -> Vec<TabId> {
        let records = self.public_mcp.remove_client_desktops(client_ref);
        for record in &records {
            if record.observing_frames
                && let Some(session) = self.lookup.desktop(record.tab_id, cx)
            {
                session.update(cx, |session, cx| {
                    session.detach_public_mcp_frame_observer(cx)
                });
            }
        }
        let tab_ids = records
            .into_iter()
            .map(|record| record.tab_id)
            .collect::<Vec<_>>();
        tab_ids
    }
    fn set_public_mcp_client_desktop_observation(
        &self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        enabled: bool,
        cx: &mut App,
    ) {
        for tab_id in self.public_mcp.set_desktop_observation(client_ref, enabled) {
            if let Some(session) = self.lookup.desktop(tab_id, cx) {
                session.update(cx, |session, cx| {
                    if enabled {
                        session.attach_public_mcp_frame_observer(cx);
                    } else {
                        session.detach_public_mcp_frame_observer(cx);
                    }
                });
            }
        }
    }

    fn release_public_mcp_client_desktop_inputs(
        &self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        cx: &mut App,
    ) {
        for tab_id in self.public_mcp.client_desktop_tabs(client_ref) {
            if let Some(session) = self.lookup.desktop(tab_id, cx) {
                session.update(cx, |session, _cx| session.release_public_mcp_inputs());
            }
        }
    }

    fn revoke_public_mcp_client_desktop_clipboard_content(
        &self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        cx: &mut App,
    ) {
        for tab_id in self.public_mcp.revoke_desktop_clipboard_content(client_ref) {
            if let Some(session) = self.lookup.desktop(tab_id, cx) {
                session.update(cx, |session, _cx| session.clear_public_mcp_clipboard());
            }
        }
    }

    pub fn end_terminal_backend(&self, session_id: TerminalSessionId, closed: bool, cx: &mut App) {
        self.public_mcp.revoke_borrowed_session_handles(session_id);
        for (terminal_ref, client_ref) in self.public_mcp.terminals_for_session(session_id) {
            if !closed {
                self.public_mcp.replace_terminal_backend(&terminal_ref);
            }
            self.stop_public_mcp_recordings(&client_ref, Some(&terminal_ref), false, cx);
            if closed {
                self.public_mcp.remove_terminal(&terminal_ref);
            }
        }
    }
}
fn transport(kind: TerminalSessionKind) -> &'static str {
    match kind {
        TerminalSessionKind::LocalPty => "local",
        TerminalSessionKind::SshPty => "ssh",
        TerminalSessionKind::Telnet => "telnet",
        TerminalSessionKind::Mosh => "mosh",
        TerminalSessionKind::Et => "et",
        TerminalSessionKind::Serial => "serial",
        TerminalSessionKind::Ble => "ble",
        TerminalSessionKind::ContainerExec => "container",
        TerminalSessionKind::SftpConsole => "sftp_console",
    }
}

pub enum WindowLocation {
    Main,
    Detached,
    Hidden,
}
impl PublicMcpWorkspaceBridge {
    pub fn visible_terminals<'a>(
        &self,
        tabs: impl IntoIterator<Item = &'a Tab>,
        location: impl Fn(TabId) -> WindowLocation,
        lookup: impl Fn(
            TabId,
            PaneId,
            TerminalSessionId,
        ) -> Option<(
            bool,
            TerminalSessionKind,
            oxideterm_public_mcp_host::PublicMcpTerminalSession,
        )>,
    ) -> Vec<VisibleTerminal> {
        let mut rows = Vec::new();
        let (mut main_tab, mut detached_windows) = (0, 0);
        for tab in tabs {
            let (window, tab_index) = match location(tab.id) {
                WindowLocation::Hidden => continue,
                WindowLocation::Detached => {
                    detached_windows += 1;
                    (1 + detached_windows, 1)
                }
                WindowLocation::Main => {
                    main_tab += 1;
                    (1, main_tab)
                }
            };
            let Some(root) = &tab.root_pane else {
                continue;
            };
            let mut panes = Vec::new();
            root.collect_pane_ids(&mut panes);
            for (index, pane_id) in panes.into_iter().enumerate() {
                let Some(session_id) = root.session_id_for_pane(pane_id) else {
                    continue;
                };
                let Some((creator, label)) = self.terminal_creator(session_id) else {
                    continue;
                };
                let Some((discovery, kind, session)) = lookup(tab.id, pane_id, session_id) else {
                    continue;
                };
                let kind = if discovery {
                    "discovery_terminal"
                } else {
                    transport(kind)
                };
                rows.push(VisibleTerminal {
                    session_id,
                    session,
                    creator: creator.clone(),
                    title: if label.is_empty() {
                        kind.to_owned()
                    } else {
                        label.clone()
                    },
                    transport: kind,
                    window,
                    tab: tab_index,
                    pane: index + 1,
                });
            }
        }
        rows
    }
}
