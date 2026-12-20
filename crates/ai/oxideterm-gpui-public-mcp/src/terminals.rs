// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::LiveSessions;
use gpui::{App, Entity};
use oxideterm_gpui_terminal::{TerminalPane, TerminalSerialAction, TerminalTelnetAction};
use oxideterm_public_mcp::{ClientRef, TerminalInputState, ToolGroup};
use oxideterm_public_mcp::{
    DomainRequest, PublicToolCall, TerminalControlAction, TerminalRef, ToolEnvelope,
};
use oxideterm_public_mcp_host::{PublicMcpTerminalRecord, finish_serialized};
use oxideterm_public_mcp_host::{
    PublicMcpTerminalSerialState, finish_terminal_read, telnet_control, terminal_projection,
};
use oxideterm_terminal::TerminalSessionKind;
use serde_json::json;
use std::sync::Arc;
impl LiveSessions<'_> {
    pub fn handle_public_mcp_terminal_state(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::TerminalState(args) = &request.call else {
            return;
        };
        let terminal_ref = args.terminal_ref.clone();
        match self.public_mcp_terminal_projection(&request.client_ref, &terminal_ref, cx) {
            Ok(state) => finish_serialized(request, json!({ "terminal": state })),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub fn handle_public_mcp_terminal_read(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::ReadTerminal(args) = &request.call else {
            return;
        };
        let terminal_ref = args.terminal_ref.clone();
        let client = request.client_ref.clone();
        let Ok((record, pane)) = self.public_mcp_observed_terminal_pane(&client, &terminal_ref, cx)
        else {
            request.finish(ToolEnvelope::failed("The terminal handle is unavailable"));
            return;
        };
        let pane = pane.read(cx);
        if record.borrowed_backend.is_some() {
            let (snapshot, alternate, stamp) = pane.public_mcp_live_screen();
            finish_terminal_read(
                request,
                snapshot.generation,
                (snapshot.cols, snapshot.rows),
                snapshot.display_offset,
                alternate,
                || {
                    stamp.and_then(|s| {
                        self.public_mcp
                            .terminal_input_observation(&client, &terminal_ref, s)
                    })
                },
                || TerminalPane::public_mcp_screen_text(&snapshot),
            );
            return;
        }
        let snapshot = pane.ai_screen_snapshot();
        finish_terminal_read(
            request,
            snapshot.generation,
            (snapshot.cols, snapshot.rows),
            snapshot.display_offset,
            pane.ai_screen_is_alternate_buffer(),
            || None,
            || pane.visible_text_snapshot(),
        );
    }

    pub fn handle_public_mcp_terminal_find(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::FindTerminal(args) = &request.call else {
            return;
        };
        let terminal_ref = args.terminal_ref.clone();
        let Ok((record, pane)) =
            self.public_mcp_observed_terminal_pane(&request.client_ref, &terminal_ref, cx)
        else {
            request.finish(ToolEnvelope::failed("The terminal handle is unavailable"));
            return;
        };
        self.public_mcp.background().find_terminal(
            request,
            record.session_id,
            record.backend_lifetime,
            pane.read(cx).shared_session(),
        );
    }

    pub fn handle_public_mcp_terminal_submit(&self, mut request: DomainRequest, cx: &mut App) {
        let approved = request.was_approved_in_app();
        let cancellation = request.cancellation_token();
        let (terminal_ref, accepted) = {
            let PublicToolCall::SubmitTerminal(args) = &mut request.call else {
                return;
            };
            let terminal_ref = args.terminal_ref.clone();
            let protected = match self.public_mcp_terminal_input_check(
                &request.client_ref,
                &terminal_ref,
                args.input_state.as_ref(),
                None,
                cx,
            ) {
                Ok(true) if !approved => {
                    request.finish(ToolEnvelope::failed(
                        "This terminal requires approval in OxideTerm",
                    ));
                    return;
                }
                Ok(value) => value,
                Err(reason) => {
                    request.finish(ToolEnvelope::failed(reason));
                    return;
                }
            };
            let Ok((record, pane)) =
                self.public_mcp_observed_terminal_pane(&request.client_ref, &terminal_ref, cx)
            else {
                request.finish(ToolEnvelope::failed("The terminal handle is unavailable"));
                return;
            };
            if args.append_enter {
                args.input.push(b'\r');
            }
            if protected {
                let accepted = pane.update(cx, |pane, cx| {
                    pane.send_approved_mcp_input(
                        &args.input,
                        args.is_text,
                        record.input_state.map(|(_, stamp)| stamp),
                        cancellation,
                        cx,
                    )
                });
                Self::finish_protected_terminal_input(
                    request,
                    terminal_ref,
                    "accepted",
                    accepted,
                    cx,
                );
                return;
            }
            let accepted = if args.is_text {
                std::str::from_utf8(&args.input).is_ok_and(|text| {
                    pane.update(cx, |pane, cx| pane.send_command_sender_text_chunk(text, cx))
                })
            } else {
                pane.update(cx, |pane, cx| {
                    pane.send_command_sender_raw_bytes(&args.input, cx)
                })
            };
            (terminal_ref, accepted)
        };
        if accepted {
            finish_serialized(
                request,
                json!({ "terminal_ref": terminal_ref, "accepted": true }),
            );
        } else {
            request.finish(ToolEnvelope::failed(
                "The live terminal rejected the submitted input",
            ));
        }
    }

    pub fn handle_public_mcp_terminal_resize(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::ResizeTerminal(args) = &request.call else {
            return;
        };
        let terminal_ref = args.terminal_ref.clone();
        let cols = usize::from(args.cols);
        let rows = usize::from(args.rows);
        let Ok((_, pane)) = self.public_mcp_terminal_pane(&request.client_ref, &terminal_ref, cx)
        else {
            request.finish(ToolEnvelope::failed("The terminal handle is unavailable"));
            return;
        };
        match pane.update(cx, |pane, cx| pane.resize_grid(cols, rows, cx)) {
            Ok((cols, rows)) => finish_serialized(
                request,
                json!({ "terminal_ref": terminal_ref, "cols": cols, "rows": rows }),
            ),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub fn handle_public_mcp_terminal_control(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::ControlTerminal(args) = &request.call else {
            return;
        };
        let terminal_ref = args.terminal_ref.clone();
        let action = args.action;
        let protected = match self.public_mcp_terminal_input_check(
            &request.client_ref,
            &terminal_ref,
            args.input_state.as_ref(),
            Some(action),
            cx,
        ) {
            Ok(true) if !request.was_approved_in_app() => {
                request.finish(ToolEnvelope::failed(
                    "This terminal requires approval in OxideTerm",
                ));
                return;
            }
            Ok(value) => value,
            Err(reason) => {
                request.finish(ToolEnvelope::failed(reason));
                return;
            }
        };
        let Ok((record, pane)) =
            self.public_mcp_observed_terminal_pane(&request.client_ref, &terminal_ref, cx)
        else {
            request.finish(ToolEnvelope::failed("The terminal handle is unavailable"));
            return;
        };
        let session_kind = pane.read(cx).session_kind();
        if matches!(
            action,
            TerminalControlAction::Terminate | TerminalControlAction::Kill
        ) && session_kind != TerminalSessionKind::LocalPty
        {
            // Remote transports can send an interrupt byte but cannot deliver local OS signals.
            request.finish(ToolEnvelope::failed(
                "Process terminate and kill signals are available only for local terminals",
            ));
            return;
        }
        if matches!(action, TerminalControlAction::SerialReconnect) {
            request.finish(ToolEnvelope::failed(
                "Serial reconnect must create a new terminal tab from Active Sessions",
            ));
            return;
        }
        if protected && matches!(action, TerminalControlAction::Interrupt) {
            let accepted = pane.update(cx, |pane, cx| {
                pane.send_approved_mcp_input(
                    &[0x03],
                    false,
                    record.input_state.map(|(_, stamp)| stamp),
                    request.cancellation_token(),
                    cx,
                )
            });
            Self::finish_protected_terminal_input(request, terminal_ref, "applied", accepted, cx);
            return;
        }
        let result = pane.update(cx, |pane, cx| match action {
            TerminalControlAction::Interrupt => pane
                .send_command_sender_raw_bytes(&[0x03], cx)
                .then_some(())
                .ok_or_else(|| "The terminal rejected the interrupt input".to_string()),
            TerminalControlAction::Terminate => pane
                .shared_session()
                .lock()
                .terminate_active_task()
                .map_err(|error| error.to_string()),
            TerminalControlAction::Kill => pane
                .shared_session()
                .lock()
                .kill_active_task()
                .map_err(|error| error.to_string()),
            TerminalControlAction::SerialBreak => {
                pane.apply_serial_action(TerminalSerialAction::SendBreak, cx)
            }
            TerminalControlAction::SerialReconnect => unreachable!("handled above"),
            TerminalControlAction::SerialDataTerminalReady { asserted } => {
                pane.apply_serial_action(TerminalSerialAction::SetDataTerminalReady(asserted), cx)
            }
            TerminalControlAction::SerialRequestToSend { asserted } => {
                pane.apply_serial_action(TerminalSerialAction::SetRequestToSend(asserted), cx)
            }
            TerminalControlAction::Telnet { command } => pane.apply_telnet_action(
                TerminalTelnetAction::SendControl(telnet_control(command)),
                cx,
            ),
        });
        match result {
            Ok(()) => finish_serialized(
                request,
                json!({ "terminal_ref": terminal_ref, "applied": true }),
            ),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    fn finish_protected_terminal_input(
        request: DomainRequest,
        terminal_ref: TerminalRef,
        result_field: &'static str,
        accepted: gpui::Task<oxideterm_terminal::ObservedInputOutcome>,
        cx: &mut App,
    ) {
        cx.spawn(async move |_| {
            use oxideterm_terminal::ObservedInputOutcome::*;
            match accepted.await {
                Accepted => finish_serialized(request, json!({"terminal_ref":terminal_ref, (result_field):true})),
                PartiallyDelivered => request.finish(ToolEnvelope::failed("Only part of the approved input was delivered; read the terminal before retrying")),
                Rejected => request.finish(ToolEnvelope::failed("The terminal rejected the approved input")),
            }
        })
        .detach();
    }

    pub fn public_mcp_terminal_projection(
        &self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        terminal_ref: &TerminalRef,
        cx: &App,
    ) -> Result<serde_json::Value, String> {
        let (mut record, pane) =
            self.public_mcp_observed_terminal_pane(client_ref, terminal_ref, cx)?;
        if record.borrowed_backend.is_some()
            && let Some((_, label)) = self.public_mcp.terminal_creators.get(&record.session_id)
        {
            record.title = if label.is_empty() {
                record.transport.to_owned()
            } else {
                label.clone()
            };
        }
        let client = self
            .public_mcp
            .state
            .clients
            .get(client_ref)
            .ok_or("The client is unavailable")?;
        let pane = pane.read(cx);
        // Collect pane projections before holding the shared terminal lock because
        // these accessors acquire that same lock internally.
        let snapshot = pane.ai_screen_snapshot();
        let alternate_buffer = pane.ai_screen_is_alternate_buffer();
        let session_kind = pane.session_kind();
        let serial = pane
            .serial_status()
            .map(|status| PublicMcpTerminalSerialState {
                port_available: status.port_available,
                can_reconnect: status.can_reconnect,
                data_terminal_ready: status.control_state.data_terminal_ready,
                request_to_send: status.control_state.request_to_send,
            });
        Ok(terminal_projection(
            &record,
            terminal_ref,
            (snapshot.cols, snapshot.rows),
            alternate_buffer,
            session_kind,
            serial,
            pane.shared_session(),
            &client.tool_groups,
        ))
    }

    pub fn public_mcp_terminal_pane(
        &self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        terminal_ref: &TerminalRef,
        cx: &App,
    ) -> Result<(PublicMcpTerminalRecord, Entity<TerminalPane>), String> {
        let record = self
            .public_mcp
            .terminal(client_ref, terminal_ref)
            .ok_or_else(|| "The terminal handle is unavailable".to_owned())?;
        let pane = self
            .lookup
            .pane(record.session_id, cx)
            .ok_or_else(|| "The terminal session is no longer live".to_owned())?;
        Ok((record, pane))
    }

    pub fn public_mcp_observed_terminal_pane(
        &self,
        client: &ClientRef,
        id: &TerminalRef,
        cx: &App,
    ) -> Result<(PublicMcpTerminalRecord, gpui::Entity<TerminalPane>), String> {
        let record = self
            .public_mcp
            .observable_terminal(client, id)
            .ok_or("The terminal handle is unavailable")?;
        let pane = self
            .lookup
            .pane(record.session_id, cx)
            .ok_or("The terminal session is no longer live")?;
        if record.borrowed_backend.is_none() && record.backend_lifetime.is_cancelled() {
            let live = pane.read(cx).shared_session().lock().backend_lifetime();
            let record = self
                .public_mcp
                .bind_replacement_backend(id, live)
                .ok_or("The terminal handle is unavailable")?;
            return Ok((record, pane));
        }
        if record.borrowed_backend.as_ref().is_some_and(|old| {
            record.backend_lifetime.is_cancelled()
                || !old.ptr_eq(&Arc::downgrade(&pane.read(cx).shared_session()))
        }) {
            let _ = self.public_mcp.release_borrowed_terminal(client, id);
            return Err("The borrowed terminal backend has been replaced".into());
        }
        Ok((record, pane))
    }

    pub fn public_mcp_terminal_input_check(
        &self,
        client: &ClientRef,
        id: &TerminalRef,
        token: Option<&TerminalInputState>,
        action: Option<TerminalControlAction>,
        cx: &App,
    ) -> Result<bool, String> {
        let (record, pane) = self.public_mcp_observed_terminal_pane(client, id, cx)?;
        if record.borrowed_backend.is_none() {
            return Ok(record.discovered);
        }
        let policy = self
            .public_mcp
            .state
            .clients
            .get(client)
            .ok_or("The client is unavailable")?;
        if !pane.read(cx).session_kind().supports_observed_input()
            || !policy.enabled
            || !policy.include_user_terminals
            || ![ToolGroup::TerminalInput, ToolGroup::TerminalObserve]
                .iter()
                .all(|g| policy.tool_groups.contains(g))
            || action.is_some_and(|a| !matches!(a, TerminalControlAction::Interrupt))
        {
            return Err("This action is unavailable for the borrowed terminal".into());
        }
        let current = pane.read(cx).public_mcp_input_stamp();
        if !record
            .input_state
            .as_ref()
            .is_some_and(|(expected, stamp)| {
                token == Some(expected) && current.as_ref() == Some(stamp)
            })
        {
            return Err("Read the live terminal viewport again before sending input".into());
        }
        Ok(true)
    }
}
