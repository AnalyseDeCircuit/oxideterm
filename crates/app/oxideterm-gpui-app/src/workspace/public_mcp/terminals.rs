use gpui::{App, Context, Entity, Window};
use oxideterm_connections::ConnectionTerminalOptions;
use oxideterm_gpui_connections::{EtJumphostConnectionOptions, profiles::et_options_from_profile};
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_public_mcp::{
    DomainRequest, PublicToolCall, TerminalOpenSource, TerminalRef, ToolEnvelope,
};
use oxideterm_public_mcp_host::PublicMcpSavedTerminal;
use oxideterm_terminal::{SerialSessionConfig, TelnetSessionConfig};
use serde_json::json;

use super::{
    PublicMcpPendingTerminalOpen, PublicMcpTerminalRecord, WorkspaceApp, finish_serialized,
};
use crate::workspace::{
    TerminalSessionId,
    new_connection::{
        SshConnectionIntent, mosh_options_from_profile, terminal_serial_flow_from_profile,
        terminal_serial_parity_from_profile, terminal_serial_runtime_options_from_profile,
    },
};

pub(in crate::workspace) enum PublicMcpTerminalWindowEffect {
    Open(DomainRequest),
    Close(DomainRequest),
    Revoke(Vec<TerminalSessionId>),
}

impl PublicMcpTerminalWindowEffect {
    pub(in crate::workspace) fn finish_without_window(self) {
        let request = match self {
            Self::Open(request) | Self::Close(request) => Some(request),
            Self::Revoke(_) => None,
        };
        if let Some(request) = request {
            request.finish(ToolEnvelope::failed(
                "A live OxideTerm window is required for terminal sessions",
            ));
        }
    }
}

impl WorkspaceApp {
    pub(super) fn handle_public_mcp_terminal_open(
        &mut self,
        request: DomainRequest,
        cx: &mut Context<Self>,
    ) {
        if request.is_cancelled() {
            return;
        }
        self.enqueue_public_mcp_terminal_window_effect(
            PublicMcpTerminalWindowEffect::Open(request),
            cx,
        );
    }

    pub(super) fn handle_public_mcp_terminal_close(
        &mut self,
        request: DomainRequest,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_public_mcp_terminal_window_effect(
            PublicMcpTerminalWindowEffect::Close(request),
            cx,
        );
    }

    pub(in crate::workspace) fn apply_public_mcp_terminal_window_effect(
        &mut self,
        effect: PublicMcpTerminalWindowEffect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match effect {
            PublicMcpTerminalWindowEffect::Open(request) => {
                self.apply_public_mcp_terminal_open(request, window, cx)
            }
            PublicMcpTerminalWindowEffect::Close(request) => {
                self.apply_public_mcp_terminal_close(request, window, cx)
            }
            PublicMcpTerminalWindowEffect::Revoke(session_ids) => {
                for session_id in session_ids {
                    self.close_terminal_session(session_id, window, cx);
                }
            }
        }
    }

    fn apply_public_mcp_terminal_open(
        &mut self,
        request: DomainRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if request.is_cancelled() {
            return;
        }
        if let Some(error) = self.public_mcp.terminal_open_rejection(&request.client_ref) {
            request.finish(ToolEnvelope::failed(error));
            return;
        }
        let PublicToolCall::OpenTerminal(args) = &request.call else {
            return;
        };
        let source = args.source.clone();
        let cols = args.cols;
        let rows = args.rows;
        let requested_title = args.title.clone();
        match source {
            TerminalOpenSource::Discovery { .. } => {
                self.open_public_discovery_terminal(request, window, cx);
            }
            TerminalOpenSource::Node { node_ref } => {
                let Some(lease) = self.public_mcp.node_lease(&request.client_ref, &node_ref) else {
                    request.finish(ToolEnvelope::failed("The node handle is unavailable"));
                    return;
                };
                let title = requested_title.unwrap_or_else(|| {
                    self.node_router
                        .node_metadata(&lease.node_id)
                        .map(|metadata| format!("{}@{}", metadata.username, metadata.host))
                        .unwrap_or_else(|| "SSH terminal".to_owned())
                });
                match self.create_ssh_terminal_tab_for_existing_node(
                    &lease.node_id,
                    None,
                    title.clone(),
                    window,
                    cx,
                ) {
                    Ok(session_id) => self.finish_public_mcp_terminal_open(
                        request,
                        TerminalRef::new(),
                        session_id,
                        "ssh",
                        title,
                        Some(node_ref),
                        cols,
                        rows,
                        cx,
                    ),
                    Err(error) => request.finish(ToolEnvelope::failed(error.to_string())),
                }
            }
            TerminalOpenSource::Local => {
                let title = requested_title.unwrap_or_else(|| self.local_terminal_tab_title());
                match self.create_local_terminal_tab_with_owned_session(
                    self.local_terminal_config(),
                    title.clone(),
                    window,
                    cx,
                ) {
                    Ok((session_id, _)) => self.finish_public_mcp_terminal_open(
                        request,
                        TerminalRef::new(),
                        session_id,
                        "local",
                        title,
                        None,
                        cols,
                        rows,
                        cx,
                    ),
                    Err(error) => request.finish(ToolEnvelope::failed(error.to_string())),
                }
            }
            TerminalOpenSource::Connection { connection_ref } => {
                self.apply_public_mcp_saved_terminal_open(
                    request,
                    connection_ref,
                    requested_title,
                    cols,
                    rows,
                    window,
                    cx,
                );
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the arguments are the frozen MCP open request"
    )]
    fn apply_public_mcp_saved_terminal_open(
        &mut self,
        request: DomainRequest,
        connection_ref: oxideterm_public_mcp::ConnectionRef,
        requested_title: Option<String>,
        cols: u16,
        rows: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profile = match self.public_mcp.saved_terminal_profile(
            &request.client_ref,
            &connection_ref,
            &self.connection_store,
        ) {
            Ok(profile) => profile,
            Err(error) => {
                request.finish(ToolEnvelope::failed(error));
                return;
            }
        };
        match profile {
            PublicMcpSavedTerminal::Serial(profile) => {
                let profile_id = profile.id.clone();
                let title = requested_title.unwrap_or_else(|| profile.name.clone());
                let runtime_options = terminal_serial_runtime_options_from_profile(&profile);
                let config = SerialSessionConfig {
                    pre_connect_command: profile.pre_connect_command.clone(),
                    port_path: profile.port_path,
                    baud_rate: profile.baud_rate,
                    data_bits: profile.data_bits,
                    stop_bits: profile.stop_bits,
                    parity: terminal_serial_parity_from_profile(&profile.parity),
                    flow_control: terminal_serial_flow_from_profile(&profile.flow_control),
                    runtime_options,
                };
                match self.create_serial_terminal_tab_with_title(
                    config,
                    ConnectionTerminalOptions::default(),
                    title.clone(),
                    window,
                    cx,
                ) {
                    Ok(session_id) => {
                        self.register_terminal_saved_connection(
                            session_id,
                            oxideterm_terminal_triggers::SavedConnectionKind::Serial,
                            profile_id.clone(),
                            cx,
                        );
                        let _ = self.connection_store.mark_serial_profile_used(&profile_id);
                        self.finish_public_mcp_terminal_open(
                            request,
                            TerminalRef::new(),
                            session_id,
                            "serial",
                            title,
                            None,
                            cols,
                            rows,
                            cx,
                        );
                    }
                    Err(error) => request.finish(ToolEnvelope::failed(error.to_string())),
                }
                return;
            }
            PublicMcpSavedTerminal::Telnet(profile) => {
                let profile_id = profile.id.clone();
                let title = requested_title.unwrap_or_else(|| profile.name.clone());
                let config = TelnetSessionConfig {
                    pre_connect_command: profile.pre_connect_command.clone(),
                    line_endings:
                        crate::workspace::new_connection::terminal_telnet_line_endings_from_profile(
                            &profile,
                        ),
                    host: profile.host,
                    port: profile.port,
                };
                match self.create_telnet_terminal_tab_with_title(
                    config,
                    profile.upstream_proxy,
                    profile.terminal,
                    title.clone(),
                    window,
                    cx,
                ) {
                    Ok(session_id) => {
                        self.register_terminal_saved_connection(
                            session_id,
                            oxideterm_terminal_triggers::SavedConnectionKind::Telnet,
                            profile_id.clone(),
                            cx,
                        );
                        let _ = self.connection_store.mark_telnet_profile_used(&profile_id);
                        self.finish_public_mcp_terminal_open(
                            request,
                            TerminalRef::new(),
                            session_id,
                            "telnet",
                            title,
                            None,
                            cols,
                            rows,
                            cx,
                        );
                    }
                    Err(error) => request.finish(ToolEnvelope::failed(error.to_string())),
                }
                return;
            }
            PublicMcpSavedTerminal::Mosh { profile, config } => {
                let title = requested_title.unwrap_or_else(|| profile.name.clone());
                let terminal_ref = TerminalRef::new();
                let pending_token = terminal_ref.to_string();
                self.public_mcp.pending_terminal_opens.insert(
                    pending_token.clone(),
                    PublicMcpPendingTerminalOpen {
                        client_ref: request.client_ref.clone(),
                        terminal_ref,
                        request,
                        cols,
                        rows,
                        title: title.clone(),
                    },
                );
                let mut options = mosh_options_from_profile(&profile);
                options.public_mcp_open_token = Some(pending_token);
                self.start_ssh_preflight(*config, title, SshConnectionIntent::Mosh(options), cx);
                return;
            }
            PublicMcpSavedTerminal::Et {
                profile,
                mut config,
                jumphost_config,
            } => {
                let mut options = match et_options_from_profile(&profile) {
                    Ok(options) => options,
                    Err(error) => {
                        request.finish(ToolEnvelope::failed(error.to_string()));
                        return;
                    }
                };
                options.jumphost = profile.jumphost.zip(jumphost_config).map(|(jump, ssh)| {
                    EtJumphostConnectionOptions::new(
                        jump.et_port,
                        *ssh,
                        jump.server_executable,
                        jump.server_fifo,
                    )
                });
                config.pre_connect_command = profile.pre_connect_command;
                let title = requested_title.unwrap_or(profile.name);
                let terminal_ref = TerminalRef::new();
                let token = terminal_ref.to_string();
                options.public_mcp_open_token = Some(token.clone());
                self.public_mcp.pending_terminal_opens.insert(
                    token,
                    PublicMcpPendingTerminalOpen {
                        client_ref: request.client_ref.clone(),
                        terminal_ref,
                        request,
                        cols,
                        rows,
                        title: title.clone(),
                    },
                );
                self.start_ssh_preflight(*config, title, SshConnectionIntent::Et(options), cx);
            }
        }
    }

    fn apply_public_mcp_terminal_close(
        &mut self,
        request: DomainRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PublicToolCall::CloseTerminal(args) = &request.call else {
            return;
        };
        let terminal_ref = args.terminal_ref.clone();
        let Some(record) = self.public_mcp.terminal(&request.client_ref, &terminal_ref) else {
            request.finish(ToolEnvelope::failed("The terminal handle is unavailable"));
            return;
        };
        self.live_sessions().stop_public_mcp_recordings(
            &request.client_ref,
            Some(&terminal_ref),
            false,
            cx,
        );
        self.public_mcp.remove_terminal(&terminal_ref);
        self.close_terminal_session(record.session_id, window, cx);
        finish_serialized(
            request,
            json!({ "terminal_ref": terminal_ref, "close_requested": true }),
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "registration returns the exact open result"
    )]
    fn finish_public_mcp_terminal_open(
        &mut self,
        request: DomainRequest,
        terminal_ref: TerminalRef,
        session_id: TerminalSessionId,
        transport: &'static str,
        title: String,
        node_ref: Option<oxideterm_public_mcp::NodeRef>,
        cols: u16,
        rows: u16,
        cx: &mut Context<Self>,
    ) {
        self.mark_public_mcp_terminal_created(session_id, &request.client_ref, cx);
        let Some(pane) = self.terminal_pane_for_session(session_id, cx) else {
            // A created session must not survive failure to register its public handle.
            let _ = self.enqueue_public_mcp_terminal_window_effect(
                PublicMcpTerminalWindowEffect::Revoke(vec![session_id]),
                cx,
            );
            request.finish(ToolEnvelope::failed(
                "The created terminal did not register its live pane",
            ));
            return;
        };
        let _ = pane.update(cx, |pane, cx| {
            pane.resize_grid(usize::from(cols), usize::from(rows), cx)
        });
        self.public_mcp.register_terminal(
            terminal_ref.clone(),
            PublicMcpTerminalRecord {
                backend_lifetime: pane.read(cx).shared_session().lock().backend_lifetime(),
                client_ref: request.client_ref.clone(),
                session_id,
                transport,
                title,
                node_ref,
                borrowed_backend: None,
                discovered: false,
                input_state: None,
            },
        );
        match self.live_sessions().public_mcp_terminal_projection(
            &request.client_ref,
            &terminal_ref,
            cx,
        ) {
            Ok(state) => finish_serialized(request, json!({ "terminal": state })),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub(in crate::workspace) fn complete_public_mcp_standalone_terminal_open(
        &mut self,
        token: String,
        transport: &'static str,
        result: Result<TerminalSessionId, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.public_mcp.pending_terminal_opens.remove(&token) else {
            return;
        };
        match result {
            Ok(session_id) => self.finish_public_mcp_terminal_open(
                pending.request,
                pending.terminal_ref,
                session_id,
                transport,
                pending.title,
                None,
                pending.cols,
                pending.rows,
                cx,
            ),
            Err(error) => pending.request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub(in crate::workspace) fn cancel_public_mcp_terminal_open_if_request_ended(
        &mut self,
        token: &str,
    ) -> bool {
        let cancelled = self
            .public_mcp
            .pending_terminal_opens
            .get(token)
            .is_none_or(|pending| pending.request.is_cancelled());
        if cancelled {
            self.public_mcp.pending_terminal_opens.remove(token);
        }
        cancelled
    }

    pub(in crate::workspace) fn fail_standalone_terminal_open(
        &mut self,
        intent: &SshConnectionIntent,
        error: impl Into<String>,
    ) {
        let (attempt, token) = match intent {
            SshConnectionIntent::Mosh(options) => (
                options.runtime_connection_attempt_id.as_deref(),
                options.public_mcp_open_token.as_deref(),
            ),
            SshConnectionIntent::Et(options) => (
                options.runtime_connection_attempt_id.as_deref(),
                options.public_mcp_open_token.as_deref(),
            ),
            _ => return,
        };
        if let Some(attempt) = attempt {
            self.standalone_connections.mark_attempt_error(attempt);
        }
        if let Some(token) = token
            && let Some(pending) = self.public_mcp.pending_terminal_opens.remove(token)
        {
            pending.request.finish(ToolEnvelope::failed(error));
        }
    }

    pub(super) fn revoke_public_mcp_client_terminals(
        &mut self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        node_terminals: Option<Vec<TerminalRef>>,
        cx: &mut Context<Self>,
    ) {
        let node_only = node_terminals.is_some();
        let terminal_refs = node_terminals.unwrap_or_else(|| {
            self.public_mcp
                .client_terminals(client_ref)
                .into_iter()
                .filter(|id| self.public_mcp.terminal(client_ref, id).is_some())
                .collect()
        });
        for terminal_ref in &terminal_refs {
            self.live_sessions().stop_public_mcp_recordings(
                client_ref,
                Some(terminal_ref),
                node_only,
                cx,
            );
        }
        let session_ids = terminal_refs
            .into_iter()
            .filter_map(|terminal_ref| self.public_mcp.remove_terminal(&terminal_ref))
            .map(|record| record.session_id)
            .collect::<Vec<_>>();
        // The queued saved Mosh/ET opens do not use a public node lease.
        if !node_only {
            self.public_mcp.revoke_pending_terminal_opens(client_ref);
        }
        if !session_ids.is_empty() {
            let _ = self.enqueue_public_mcp_terminal_window_effect(
                PublicMcpTerminalWindowEffect::Revoke(session_ids),
                cx,
            );
        }
    }

    pub(in crate::workspace) fn release_public_mcp_terminal_for_closed_session(
        &mut self,
        session_id: TerminalSessionId,
        cx: &mut Context<Self>,
    ) {
        if !self.detached_local_terminals.contains_key(&session_id) {
            self.public_mcp.forget_creator(session_id);
        }
        self.public_mcp.revoke_borrowed_session_handles(session_id);
        let terminal_refs = self.public_mcp.terminals_for_session(session_id);
        for (terminal_ref, client_ref) in terminal_refs {
            // A UI-owned pane close revokes only its public handle; an SSH node
            // remains owned by NodeRouter and any other registered consumers.
            self.live_sessions().stop_public_mcp_recordings(
                &client_ref,
                Some(&terminal_ref),
                false,
                cx,
            );
            self.public_mcp.remove_terminal(&terminal_ref);
        }
    }

    pub(in crate::workspace) fn stop_public_mcp_recordings_for_session(
        &mut self,
        session_id: TerminalSessionId,
        cx: &mut Context<Self>,
    ) {
        self.public_mcp.revoke_borrowed_session_handles(session_id);
        let terminal_refs = self.public_mcp.terminals_for_session(session_id);
        for (terminal_ref, client_ref) in terminal_refs {
            self.public_mcp.replace_terminal_backend(&terminal_ref);
            // The public handle stays stable; recordings end at the old shell boundary.
            self.live_sessions().stop_public_mcp_recordings(
                &client_ref,
                Some(&terminal_ref),
                false,
                cx,
            );
        }
    }

    pub(in crate::workspace) fn terminal_pane_for_session(
        &self,
        session_id: TerminalSessionId,
        cx: &App,
    ) -> Option<Entity<TerminalPane>> {
        let location = self.tab_host.read(cx).terminal_location(session_id)?;
        self.tab_host
            .read(cx)
            .panes()
            .get(&location.pane_id)
            .cloned()
    }
}
