// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{AiCompactionRuntime, AiToolHost, AiTurnHost, AiTurnRuntime, execution::ToolExecution};
use crate::conversation::acp_file_review::AcpFileReviewBindings;
use crate::stream::AiChatWindowDelivery;
use crate::{state::ai_now_ms, stream::AiStreamDeliveryEvent};
use gpui::{Context, Window};
use oxideterm_ai::{AiStreamEvent, ToolSessionId, tool_loop::ai_direction_changed_result};
use std::rc::Rc;

/// Consume the owner's next delivery rather than accepting an independently
/// constructed tool request. Acknowledge its ticket only after dispatch.
pub fn deliver_next<H: AiToolHost>(host: &mut H, window: &mut Window, cx: &mut Context<H>) {
    let request = host
        .chat_state()
        .update(cx, |ai, cx| ai.take_chat_window_request(cx));
    if let Some((ticket, request)) = request {
        host.apply_ai_chat_window_request(request, window, cx);
        host.chat_state()
            .update(cx, |ai, cx| ai.acknowledge_chat_window_request(ticket, cx));
    }
}

pub fn follow_chat<H: AiTurnHost>(
    state: &gpui::Entity<crate::state::AiWorkspaceEntity>,
    enqueue: impl Fn(&mut H, &crate::state::AiWorkspaceEvent, &mut Context<H>) + 'static,
    cx: &mut Context<H>,
) -> gpui::Subscription {
    let owner = cx.weak_entity();
    state.update(cx, |ai, _| {
        ai.set_chat_stream_frame(Rc::new(move |cx| {
            let host = owner.upgrade()?.read(cx);
            Some(crate::stream::AiChatStreamFrame::from_settings(
                host.chat_settings(),
                host.chat_i18n().clone(),
            ))
        }));
    });
    cx.subscribe(
        state,
        move |host, _, event: &crate::state::AiWorkspaceEvent, cx| {
            use crate::state::AiWorkspaceEvent;
            match event {
                AiWorkspaceEvent::CompactionDeliveryReady => host.drain_compaction(cx),
                AiWorkspaceEvent::CompactionStateChanged => {}
                _ => enqueue(host, event, cx),
            }
        },
    )
}

impl<T: AiToolHost> WindowDelivery for T {}

trait WindowDelivery: AiToolHost {
    fn acp_file_review_bindings(&self, cx: &Context<Self>) -> AcpFileReviewBindings {
        let owner = cx.weak_entity();
        let attention = owner.clone();
        AcpFileReviewBindings {
            preview: oxideterm_ai::tool_resources::acp_file_write_preview,
            frame: Rc::new(move |cx| {
                let app = owner.upgrade()?.read(cx);
                Some(crate::stream::AiChatStreamFrame::from_settings(
                    app.chat_settings(),
                    app.chat_i18n().clone(),
                ))
            }),
            request_attention: Rc::new(move |conversation_id, assistant_id, cx| {
                let _ = attention.update(cx, |app, cx| {
                    app.notify_ai_agent_attention(
                        conversation_id,
                        assistant_id,
                        "ai.agents.approval",
                        cx,
                    );
                });
            }),
        }
    }

    fn apply_ai_chat_window_request(
        &mut self,
        delivery: AiChatWindowDelivery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delivery = match delivery {
            AiChatWindowDelivery::Host(delivery) => delivery,
            AiChatWindowDelivery::Attention {
                conversation_id,
                assistant_id,
                label,
                ..
            } => {
                self.notify_ai_agent_attention(&conversation_id, &assistant_id, label, cx);
                return;
            }
            AiChatWindowDelivery::FocusCandidate { .. } => {
                self.focus_picker_window(window, cx);
                return;
            }
        };
        match delivery.event {
            AiStreamDeliveryEvent::ToolResourcesRequested {
                tool_session_id,
                name,
                args,
                sender,
            } => {
                let result = self.conversations().tool_resource_keys(
                    delivery.generation,
                    &tool_session_id,
                    &name,
                    &args,
                    cx,
                );
                let _ = sender.send(result);
            }
            AiStreamDeliveryEvent::AgentCommandRequested {
                dispatch,
                tool_session_id,
                call,
                sender,
            } => {
                if dispatch
                    .as_ref()
                    .is_some_and(|guard| guard.check().is_err())
                {
                    let _ = sender.send(ai_direction_changed_result(&call));
                    return;
                }
                self.conversations().handle_ai_agent_command(
                    delivery.generation,
                    &tool_session_id,
                    call,
                    sender,
                    self.global_agent_options(),
                    cx,
                );
            }
            AiStreamDeliveryEvent::Stream(event) => {
                self.apply_ai_stream_event(
                    delivery.generation,
                    &delivery.conversation_id,
                    &delivery.assistant_id,
                    event,
                    cx,
                );
            }
            AiStreamDeliveryEvent::AcpClientEvent { agent_id, event } => {
                let event = match self.conversations().handle_acp_session_request(
                    &agent_id,
                    delivery.generation,
                    &delivery.conversation_id,
                    &delivery.assistant_id,
                    event,
                    |data| self.ai_diagnostic_base(data),
                    self.acp_file_review_bindings(cx),
                    cx,
                ) {
                    Ok(attention) => {
                        if attention {
                            self.notify_ai_agent_attention(
                                &delivery.conversation_id,
                                &delivery.assistant_id,
                                "ai.agents.approval",
                                cx,
                            );
                        }
                        return;
                    }
                    Err(event) => *event,
                };
                self.conversations().handle_acp_terminal_event(
                    agent_id,
                    event,
                    Self::acp_terminal_bridge(cx),
                    window,
                    cx,
                );
            }
            AiStreamDeliveryEvent::ToolPreflightRequested {
                tool_session_id,
                tool_call_id,
                name,
                args,
                sender,
            } => {
                let rejection = if !self
                    .conversations()
                    .authority
                    .read(cx)
                    .is_active_tool_session(delivery.generation, &tool_session_id)
                {
                    Some(crate::conversation::agents::inactive_tool_result(
                        tool_call_id,
                        name,
                    ))
                } else if oxideterm_ai::tool_resources::ai_tool_preflights_runtime_owner(&name) {
                    self.validate_ai_runtime_authority(&tool_session_id, &name, &args, cx)
                        .err()
                        .map(|error| {
                            self.ai_orchestrator_snapshot_for_tool_session(
                                Some(&tool_session_id),
                                cx,
                            )
                            .tool_preflight_rejection(
                                tool_call_id,
                                name,
                                &error,
                            )
                        })
                } else {
                    None
                };
                let _ = sender.send(rejection);
            }
            AiStreamDeliveryEvent::RuntimeContextRequested {
                tool_session_id,
                sender,
            } => {
                let session_is_active = self
                    .conversations()
                    .authority
                    .read(cx)
                    .is_active_tool_session(delivery.generation, &tool_session_id);
                let context =
                    session_is_active.then(|| self.ai_runtime_context_prompt(&tool_session_id, cx));
                let _ = sender.send(context);
            }
            AiStreamDeliveryEvent::ToolExecutionRequested {
                audit_context,
                dispatch,
                leases,
                tool_session_id,
                tool_call_id,
                name,
                args,
                safety,
                sender,
            } => {
                // Recheck on the UI owner before marking leases dispatched.
                if let Some(rejected) = safety.rejection(&tool_call_id, &name) {
                    let _ = sender.send(rejected);
                    return;
                }
                let post_user_approval = safety.manually_approved();
                let dangerous_command_approved = safety.dangerous_command_approved(&name);
                let owner = match self.conversations().admit_tool_execution(
                    delivery.generation,
                    delivery.conversation_id,
                    delivery.assistant_id,
                    &tool_session_id,
                    &tool_call_id,
                    &name,
                    &args,
                    dispatch,
                    leases,
                    || sender.is_closed(),
                    cx,
                ) {
                    Ok(owner) => owner,
                    Err(result) => {
                        let _ = sender.send(*result);
                        return;
                    }
                };
                oxideterm_audit::AuditContext::with_sync_request(audit_context.as_ref(), || {
                    self.start_ai_ui_orchestrator_tool_execution(
                        owner,
                        tool_session_id,
                        tool_call_id,
                        name,
                        args,
                        post_user_approval,
                        dangerous_command_approved,
                        sender,
                        window,
                        cx,
                    );
                });
            }
            _ => {
                unreachable!("conversation-local events are consumed before dispatch to the window")
            }
        }
    }
    /// Rebuilds the model-visible authority projection on the GPUI thread for
    /// every provider round. It deliberately owns no transport or pane state.
    fn ai_runtime_context_prompt(
        &self,
        tool_session_id: &ToolSessionId,
        cx: &mut Context<Self>,
    ) -> String {
        // Issuing from authoritative owners here makes the first provider
        // round useful without trusting the internal target scan as authority.
        let snapshot = self.ai_orchestrator_snapshot_for_tool_session(Some(tool_session_id), cx);
        oxideterm_ai::tool_resources::ai_runtime_context_prompt(
            &snapshot,
            self.conversations().authority.read(cx),
            tool_session_id,
            ai_now_ms(),
        )
    }
    fn ai_stream_error_text(&self, error: &str) -> Option<String> {
        let text = self.chat_i18n().t(oxideterm_ai::stream_error_label(error)?);
        Some(match oxideterm_ai::stream_error_http_status(error) {
            Some(status) => format!("{text} (HTTP {status})"),
            None => text,
        })
    }

    fn apply_ai_stream_event(
        &mut self,
        generation: u64,
        conversation_id: &str,
        message_id: &str,
        event: AiStreamEvent,
        cx: &mut Context<Self>,
    ) {
        use crate::conversation::AiChatCompletion;
        let safe_error = match &event {
            AiStreamEvent::Error(error) => {
                Some(self.ai_stream_error_text(error).unwrap_or_else(|| {
                    self.chat_i18n()
                        .t("settings_view.ai.acp_agent_error_unknown")
                }))
            }
            _ => None,
        };
        let completion = self.conversations().apply_stream_event(
            generation,
            conversation_id,
            message_id,
            event,
            safe_error,
            self.chat_settings().enabled,
            |payload| self.ai_diagnostic_base(payload),
            cx,
        );
        match completion {
            AiChatCompletion::None => {}
            AiChatCompletion::NextTurn(pending) => self.launch_prepared_queued_turn(pending, cx),
            AiChatCompletion::AutoCompact => {
                self.maybe_start_ai_auto_compaction(conversation_id, cx)
            }
            AiChatCompletion::AgentFailed => {
                self.notify_ai_agent_attention(conversation_id, message_id, "ai.agents.failed", cx)
            }
            AiChatCompletion::Error(message) => self.chat_notice(message, true, cx),
        }
    }
}
