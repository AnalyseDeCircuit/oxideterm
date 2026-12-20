// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{AiToolHost, AiTurnRuntime};
use crate::{
    conversation::{
        terminal_tools::{
            AiTerminalRequest, AiTerminalTool, AiTerminalToolReply, AiTerminalWatchBindings,
            capture_terminal_watch,
        },
        terminal_watch::{AiTerminalWatchSample, AiTerminalWatchStatus},
    },
    state::local_command::AiToolRunContext,
};
use gpui::{App, Context, Entity, Subscription};
use oxideterm_ai::{
    AiExecutedToolResult, ToolSessionId,
    agent::AgentText,
    tool_resources::{AiActionResultLite, AiApplicationTool, AiOrchestratorRuntimeSnapshot},
};
use oxideterm_gpui_terminal::{TerminalPane, TerminalPaneEvent};
use oxideterm_ssh::{ConnectionState, NodeId};
use oxideterm_workspace::TerminalSessionId;
use std::time::Duration;

impl<T: AiToolHost> TerminalExecution for T {}

pub(super) trait TerminalExecution: AiToolHost {
    fn execute_ai_terminal_tool(
        &self,
        kind: AiTerminalTool,
        turn: &ToolSessionId,
        args: &serde_json::Value,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        let snapshot = self.ai_orchestrator_snapshot_for_tool_session(None, cx);
        let session = self
            .conversations()
            .authority
            .read(cx)
            .validate_terminal_handle(
                turn,
                args.get("handle_id").and_then(serde_json::Value::as_str),
                kind.capability(),
            );
        match session {
            Ok(session) => kind.execute(
                &snapshot,
                session,
                self.ai_terminal_pane_for_session(session, cx).as_ref(),
                args,
                cx,
            ),
            Err(error) => kind.denied(&snapshot, &error),
        }
    }

    fn start_ai_terminal_execution(
        &mut self,
        run: bool,
        owner: AiToolRunContext,
        turn: ToolSessionId,
        call: String,
        name: String,
        args: serde_json::Value,
        approved: bool,
        dangerous_approved: bool,
        sender: tokio::sync::oneshot::Sender<AiExecutedToolResult>,
        cx: &mut Context<Self>,
    ) {
        let reply = AiTerminalToolReply::new(
            self.ai_orchestrator_snapshot_for_tool_session(Some(&turn), cx),
            call,
            name,
            sender,
            approved,
        );
        let mut handle = args
            .get("handle_id")
            .and_then(serde_json::Value::as_str)
            .and_then(|id| oxideterm_ai::RuntimeHandleId::parse(id.to_owned()).ok());
        let raw = handle.as_ref().map(oxideterm_ai::RuntimeHandleId::as_str);
        let authority = self.conversations().authority.read(cx);
        let capability = if run {
            oxideterm_ai::RuntimeCapability::TerminalRunCommand
        } else {
            oxideterm_ai::RuntimeCapability::TerminalObserve
        };
        use oxideterm_ai::AiRunCommandOwner::{LocalShell, Terminal};
        let bound = if run {
            authority.validate_run_command_handle(&turn, raw)
        } else {
            authority
                .validate_terminal_handle(&turn, raw, capability)
                .map(Terminal)
        };
        let bound = match bound {
            Ok(bound) => bound,
            Err(error) => return reply.deny(&error, run),
        };
        let request = if run {
            match reply.snapshot.plan_terminal_command(&args) {
                Ok(command) => AiTerminalRequest::Run(command),
                Err(error) => return reply.complete(*error),
            }
        } else {
            AiTerminalRequest::Wait(args)
        };
        let leases = if run {
            self.chat_state()
                .read(cx)
                .agents
                .tool_leases
                .get(&(turn.clone(), reply.call.clone()))
                .cloned()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let session = match bound {
            Terminal(id) => id,
            LocalShell => {
                let AiTerminalRequest::Run(command) = request else {
                    unreachable!()
                };
                for lease in &leases {
                    lease.dispatched();
                }
                return self.start_ai_owned_local_command(
                    owner,
                    reply.call,
                    reply.name,
                    command.text,
                    command.cwd.map(str::to_owned),
                    dangerous_approved,
                    command.timeout,
                    reply.snapshot,
                    leases,
                    reply.sender,
                    cx,
                );
            }
        };
        let Some(pane) = self.ai_terminal_pane_for_session(session, cx) else {
            return reply.owner_closed(session, run);
        };
        let node = self.ai_terminal_node(session, cx);
        let weak = cx.weak_entity();
        let sample_host = weak.clone();
        let sample_turn = turn.clone();
        let sample_node = node.clone();
        let sample = move |recovered, command: Option<&str>, cx: &mut gpui::AsyncApp| {
            sample_host
                .update(cx, |app, cx| {
                    app.sample_ai_watched_terminal(
                        &sample_turn,
                        session,
                        sample_node.as_ref(),
                        &mut handle,
                        capability,
                        recovered,
                        command,
                        cx,
                    )
                })
                .unwrap_or(AiTerminalWatchSample::HostClosed)
        };
        let finish_host = weak.clone();
        let finish = move |cx: &mut gpui::AsyncApp| {
            finish_host
                .update(cx, |app, cx| {
                    app.ai_orchestrator_snapshot_for_tool_session(Some(&turn), cx)
                })
                .ok()
        };
        let status_owner = owner.clone();
        let status_call = reply.call.clone();
        let status_name = reply.name.clone();
        let status = move |command: Option<&str>, status, deadline, cx: &mut gpui::AsyncApp| {
            let _ = weak.update(cx, |app, cx| {
                app.report_ai_terminal_watch_status(
                    &status_owner,
                    &status_call,
                    &status_name,
                    command,
                    status,
                    deadline,
                    run,
                    cx,
                )
            });
        };
        // The current pane is resolved only after final authority validation.
        let (activity, pane_observer, runtime_observer) =
            self.watch_ai_terminal_activity(&pane, cx);
        let bindings = AiTerminalWatchBindings {
            activity,
            pane_observer,
            runtime_observer,
            sample,
            finish,
            status,
        };
        let state = self.chat_state().clone();
        let command_label =
            crate::sidebar::transcript::tool_display_name(self.chat_i18n(), "run_command");
        let observation_label = self.chat_i18n().t("settings_view.ai.waiting_condition");
        request.start(
            reply,
            &pane,
            session,
            leases,
            owner,
            &state,
            &command_label,
            &observation_label,
            bindings,
            |id, before, leases, record, cx| {
                self.monitor_ai_terminal_command(session, node, id, before, leases, record, cx)
            },
            cx,
        );
    }

    fn watch_ai_terminal_activity(
        &self,
        pane: &Entity<TerminalPane>,
        cx: &mut Context<Self>,
    ) -> (
        tokio::sync::watch::Receiver<u64>,
        Subscription,
        Subscription,
    ) {
        let (activity, activity_rx) = tokio::sync::watch::channel(0u64);
        let runtime_activity = activity.clone();
        let runtime_subscription = self.observe_session_changes(
            move || {
                runtime_activity.send_modify(|revision| *revision = revision.wrapping_add(1));
            },
            cx,
        );
        let subscription = cx.subscribe(pane, move |_, _, event, _| {
            if matches!(
                event,
                TerminalPaneEvent::OutputActivity
                    | TerminalPaneEvent::Exited { .. }
                    | TerminalPaneEvent::PrivilegePromptStateChanged
            ) {
                activity.send_modify(|revision| *revision = revision.wrapping_add(1));
            }
        });
        (activity_rx, subscription, runtime_subscription)
    }

    fn sample_ai_watched_terminal(
        &self,
        tool_session_id: &ToolSessionId,
        session_id: TerminalSessionId,
        node_id: Option<&NodeId>,
        handle_id: &mut Option<oxideterm_ai::RuntimeHandleId>,
        capability: oxideterm_ai::RuntimeCapability,
        recovered: bool,
        command: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AiTerminalWatchSample {
        if let Some(node_id) = node_id {
            let Some(state) = self.connection_state(node_id) else {
                return AiTerminalWatchSample::OwnerClosed;
            };
            match state {
                ConnectionState::Connecting
                | ConnectionState::LinkDown
                | ConnectionState::Reconnecting
                | ConnectionState::Error(_) => return AiTerminalWatchSample::Recovering,
                ConnectionState::Disconnected | ConnectionState::Disconnecting => {
                    return AiTerminalWatchSample::OwnerClosed;
                }
                _ => {}
            }
        }
        // Sample only the current owner; a retained pane is not authority.
        if recovered {
            *handle_id = self
                .conversations()
                .authority
                .update(cx, |authority, _| {
                    authority
                        .issue_terminal_handle(tool_session_id, session_id)
                        .ok()
                })
                .map(|projection| projection.handle_id);
        }
        if self
            .conversations()
            .authority
            .read(cx)
            .validate_terminal_handle(
                tool_session_id,
                handle_id
                    .as_ref()
                    .map(oxideterm_ai::RuntimeHandleId::as_str),
                capability,
            )
            .ok()
            != Some(session_id)
        {
            return AiTerminalWatchSample::OwnerClosed;
        }
        let Some(pane) = self.ai_terminal_pane_for_session(session_id, cx) else {
            return AiTerminalWatchSample::OwnerClosed;
        };
        capture_terminal_watch(
            pane.read(cx),
            capability == oxideterm_ai::RuntimeCapability::TerminalRunCommand,
            command,
        )
    }

    fn report_ai_terminal_watch_status(
        &mut self,
        owner: &AiToolRunContext,
        call_id: &str,
        tool_name: &str,
        command_id: Option<&str>,
        status: AiTerminalWatchStatus,
        deadline_ms: i64,
        run: bool,
        cx: &mut Context<Self>,
    ) {
        let (data, risk) = self.chat_state().read(cx).terminal_watch_status(
            owner.generation,
            command_id,
            status,
            deadline_ms,
            run,
        );
        self.report_ai_tool_progress(
            owner,
            call_id,
            tool_name,
            status.protocol_status(),
            Some(data),
            risk,
            cx,
        );
    }

    fn execute_ai_terminal_transport_tool(
        &self,
        operation: &AiApplicationTool,
        turn: &ToolSessionId,
        arguments: &serde_json::Value,
        cx: &mut Context<Self>,
    ) -> Result<serde_json::Value, String> {
        use crate::conversation::terminal_tools::{
            serial_control, telnet_control, transport_state,
        };
        use oxideterm_ai::RuntimeCapability;
        let (capability, missing, effect) = match operation {
            AiApplicationTool::ManageSerialSession => (
                RuntimeCapability::TerminalSendInput,
                "The serial terminal owner is no longer available.",
                Some(serial_control as fn(_, _, _, &mut App) -> _),
            ),
            AiApplicationTool::ManageTelnetSession => (
                RuntimeCapability::TerminalSendInput,
                "The Telnet terminal owner is no longer available.",
                Some(telnet_control as fn(_, _, _, &mut App) -> _),
            ),
            _ => (
                RuntimeCapability::TerminalObserve,
                "The terminal session owner is no longer available.",
                None,
            ),
        };
        let id = self
            .conversations()
            .authority
            .read(cx)
            .validate_terminal_handle(
                turn,
                arguments
                    .get("handle_id")
                    .and_then(serde_json::Value::as_str),
                capability,
            )
            .map_err(|error| error.public_code().to_owned())?;
        let pane = self
            .ai_terminal_pane_for_session(id, cx)
            .ok_or_else(|| missing.to_owned())?;
        match effect {
            Some(apply) => apply(&pane, id, arguments, cx),
            None => transport_state(&pane, cx),
        }
    }

    fn ai_owned_resource(
        &self,
        owner: &AiToolRunContext,
        cx: &App,
        kind: oxideterm_ai::agent::OwnedResourceKind,
        label: &str,
    ) -> Option<oxideterm_ai::agent::AgentResourceRecord> {
        let ai = self.chat_state().read(cx);
        let run = ai.agent_run(owner.generation)?;
        ai.agents
            .services
            .runtime
            .register_resource(&run, kind, AgentText::new(label))
            .ok()
    }

    #[allow(clippy::too_many_arguments)]
    fn start_ai_owned_local_command(
        &mut self,
        owner: AiToolRunContext,
        call_id: String,
        name: String,
        command: zeroize::Zeroizing<String>,
        cwd: Option<String>,
        approved: bool,
        wait_timeout: Duration,
        snapshot: AiOrchestratorRuntimeSnapshot,
        leases: Vec<oxideterm_ai::agent::AgentToolLease>,
        sender: tokio::sync::oneshot::Sender<AiExecutedToolResult>,
        cx: &mut Context<Self>,
    ) {
        let resource = self.ai_owned_resource(
            &owner,
            cx,
            oxideterm_ai::agent::OwnedResourceKind::LocalProcess,
            &crate::sidebar::transcript::tool_display_name(self.chat_i18n(), "run_command"),
        );
        let weak = cx.weak_entity();
        let context = owner.clone();
        let status_call = call_id.clone();
        let status_name = name.clone();
        let report = move |status: &str, data, risk: &str, cx: &mut App| {
            let _ = weak.update(cx, |app, cx| {
                app.report_ai_tool_progress(
                    &context,
                    &status_call,
                    &status_name,
                    status,
                    data,
                    risk,
                    cx,
                )
            });
        };
        self.chat_state().update(cx, |state, cx| {
            state.start_ai_owned_local_command(
                owner,
                call_id,
                name,
                command,
                cwd,
                approved,
                wait_timeout,
                snapshot,
                leases,
                sender,
                resource,
                report,
                cx,
            );
        });
    }

    fn monitor_ai_terminal_command(
        &mut self,
        session_id: TerminalSessionId,
        node_id: Option<NodeId>,
        command_id: Option<String>,
        before: &str,
        leases: Vec<oxideterm_ai::agent::AgentToolLease>,
        record: Option<oxideterm_ai::agent::AgentResourceRecord>,
        cx: &mut Context<Self>,
    ) {
        use crate::conversation::terminal_watch::{AiCommandEvidence, AiCommandMonitorSample};
        use oxideterm_ai::tool_resources::AiTerminalCommandStatus;
        use oxideterm_gpui_terminal::TerminalCommandFactStatus;
        let host = cx.weak_entity();
        let sample_host = host.clone();
        let sample_id = command_id.clone();
        let sample = move |cx: &mut App| {
            let Some(app) = sample_host.upgrade() else {
                return AiCommandMonitorSample::Unavailable;
            };
            let app = app.read(cx);
            let recovering = node_id
                .as_ref()
                .and_then(|node| app.connection_state(node))
                .is_some_and(|state| {
                    matches!(
                        state,
                        ConnectionState::Connecting
                            | ConnectionState::LinkDown
                            | ConnectionState::Reconnecting
                            | ConnectionState::Error(_)
                    )
                });
            if recovering {
                return AiCommandMonitorSample::Recovering;
            }
            let Some(pane) = app.ai_terminal_pane_for_session(session_id, cx) else {
                return AiCommandMonitorSample::Unavailable;
            };
            let pane = pane.read(cx);
            if !pane.ai_accepts_input() {
                return AiCommandMonitorSample::Unavailable;
            }
            let status = sample_id
                .as_deref()
                .and_then(|id| pane.ai_command_status(id));
            AiCommandMonitorSample::Current(status.map(|status| match status {
                TerminalCommandFactStatus::Open => AiTerminalCommandStatus::Running,
                TerminalCommandFactStatus::Closed => AiTerminalCommandStatus::Completed,
                TerminalCommandFactStatus::Stale => AiTerminalCommandStatus::Stale,
            }))
        };
        let evidence = move |require_closed: bool, cx: &mut App| {
            let app = host.upgrade()?;
            let pane = app.read(cx).ai_terminal_pane_for_session(session_id, cx)?;
            let pane = pane.read(cx);
            let completed = command_id.as_deref().and_then(|id| {
                pane.ai_command_records().into_iter().find(|entry| {
                    entry.command_id == id
                        && (!require_closed || entry.status == TerminalCommandFactStatus::Closed)
                })
            });
            if require_closed && completed.is_none() {
                return None;
            }
            Some(AiCommandEvidence {
                buffer: zeroize::Zeroizing::new(pane.ai_buffer_snapshot()),
                exit_code: completed.and_then(|entry| entry.exit_code),
            })
        };
        self.chat_state().update(cx, |ai, cx| {
            ai.monitor_terminal_command(before, leases, record, sample, evidence, cx);
        });
    }

    fn report_ai_tool_progress(
        &mut self,
        owner: &AiToolRunContext,
        call: &str,
        name: &str,
        status: &str,
        data: Option<serde_json::Value>,
        risk: &str,
        cx: &mut Context<Self>,
    ) {
        if status == "pending_user_approval"
            && self
                .chat_state()
                .read(cx)
                .is_chat_stream_generation(owner.generation)
        {
            self.notify_ai_agent_attention(
                &owner.conversation_id,
                &owner.assistant_id,
                "ai.agents.approval",
                cx,
            );
        }
        self.chat_state().update(cx, |ai, cx| {
            ai.apply_owned_tool_progress(
                owner,
                call,
                name,
                status,
                data,
                risk,
                |value| self.ai_diagnostic_base(value),
                cx,
            );
        });
    }
}
