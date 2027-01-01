#[cfg(not(target_family = "wasm"))]
use std::hash::Hash;

#[cfg(not(target_family = "wasm"))]
pub mod acp_file_review;
pub mod acp_terminal;
#[cfg(not(target_family = "wasm"))]
mod acp_turn;
pub mod actions;
#[cfg(not(target_family = "wasm"))]
pub mod agents;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod native {
    mod acp_terminal;
    pub(crate) mod pane;
    pub(super) mod tools;
    pub(super) mod watch;
}
#[cfg(not(target_family = "wasm"))]
pub mod runtime;
pub mod terminal_tools;
pub mod terminal_watch;
#[cfg(not(target_family = "wasm"))]
pub use acp_turn::{AiAcpChatLaunch, prepare_acp_chat_launch};
#[cfg(not(target_family = "wasm"))]
mod provider;
#[cfg(not(target_family = "wasm"))]
pub use provider::{AiProviderSendPlan, AiProviderTurn};

#[cfg(not(target_family = "wasm"))]
use gpui::{App, Entity};
#[cfg(not(target_family = "wasm"))]
use oxideterm_ai::{AiRuntimeAuthority, stream_state::AiStoppedAssistantTurn};

use crate::state::{AiModelSelectorScope, AiWorkspaceEntity};
#[cfg(not(target_family = "wasm"))]
use crate::{acp::AcpWorkspaceEntity, background::AiBackgroundTaskEntity};

pub enum AiChatCompletion {
    None,
    NextTurn(crate::state::AiPendingChatStream),
    AutoCompact,
    AgentFailed,
    Error(String),
}

/// Coordinates feature-owned conversations without access to workspace tabs or panes.
#[cfg(not(target_family = "wasm"))]
pub struct AiConversationController<Node: 'static, Terminal: Clone + 'static> {
    state: Entity<AiWorkspaceEntity>,
    authority: Entity<AiRuntimeAuthority<Node>>,
    acp: Entity<AcpWorkspaceEntity<Terminal>>,
    background: Entity<AiBackgroundTaskEntity>,
}

#[cfg(not(target_family = "wasm"))]
impl<Node: Clone + Eq + Hash + 'static, Terminal: Clone + 'static>
    AiConversationController<Node, Terminal>
{
    pub fn new(
        state: Entity<AiWorkspaceEntity>,
        authority: Entity<AiRuntimeAuthority<Node>>,
        acp: Entity<AcpWorkspaceEntity<Terminal>>,
        background: Entity<AiBackgroundTaskEntity>,
    ) -> Self {
        Self {
            state,
            authority,
            acp,
            background,
        }
    }

    pub fn sync_acp_plugins(
        &self,
        revisions: Vec<crate::acp::AcpPluginRevision>,
        settings: &oxideterm_settings::AiSettings,
        cx: &mut App,
    ) -> Vec<String> {
        let bindings = settings
            .acp_agents
            .iter()
            .filter_map(|agent| Some((agent.id.clone(), agent.plugin_id.clone()?)))
            .collect::<Vec<_>>();
        let changed = self.acp.update(cx, |entity, cx| {
            entity.sync_plugins(revisions, &bindings, cx)
        });
        for id in &changed {
            self.state
                .update(cx, |ai, _| ai.invalidate_acp_agent_metadata(id));
        }
        changed
    }

    pub fn stop_acp_plugin(
        &self,
        plugin_id: Option<&str>,
        settings: &oxideterm_settings::AiSettings,
        cx: &mut App,
    ) {
        let ids = settings
            .acp_agents
            .iter()
            .filter(|agent| {
                agent
                    .plugin_id
                    .as_deref()
                    .is_some_and(|id| plugin_id.is_none_or(|plugin| plugin == id))
            })
            .map(|agent| agent.id.clone())
            .collect::<Vec<_>>();
        self.acp
            .update(cx, |entity, cx| entity.stop_agents(&ids, cx));
        for id in &ids {
            self.state
                .update(cx, |ai, _| ai.invalidate_acp_agent_metadata(id));
        }
    }

    pub fn resolve_acp_permission(
        &self,
        generation: u64,
        call: &str,
        option: Option<String>,
        cx: &mut App,
    ) {
        self.state.update(cx, |ai, cx| {
            ai.resolve_acp_permission_choice(generation, call, option);
            cx.notify();
        });
        self.acp.update(cx, |entity, cx| {
            entity.remove_file_write_preview(call);
            cx.notify();
        });
    }

    pub fn apply_stream_event(
        &self,
        generation: u64,
        conversation_id: &str,
        message_id: &str,
        event: oxideterm_ai::AiStreamEvent,
        safe_error: Option<String>,
        chat_enabled: bool,
        diagnostic_base: impl Fn(serde_json::Value) -> serde_json::Value,
        cx: &mut App,
    ) -> AiChatCompletion {
        use crate::state::AiStreamApplyOutcome;
        let child = self.state.read(cx).is_agent_message(message_id);
        let outcome = self.state.update(cx, |ai, _| {
            ai.apply_stream_event_state(generation, conversation_id, message_id, event, safe_error)
        });
        if matches!(
            outcome,
            AiStreamApplyOutcome::Applied | AiStreamApplyOutcome::Stale
        ) {
            return AiChatCompletion::None;
        }
        self.authority.update(cx, |authority, _| {
            authority.finish_tool_session(
                generation,
                oxideterm_ai::RuntimeRevocationReason::ToolSessionFinished,
            );
        });
        self.state.update(cx, |ai, cx| {
            cx.notify();
            if child {
                ai.persist_agent_records();
                return match outcome {
                    AiStreamApplyOutcome::Failed(_) => AiChatCompletion::AgentFailed,
                    _ => AiChatCompletion::None,
                };
            }
            match outcome {
                AiStreamApplyOutcome::Completed => {
                    ai.persist_ai_assistant_turn_end(conversation_id, message_id, "complete");
                    if let Some(pending) =
                        ai.prepare_next_queued_turn(conversation_id, chat_enabled)
                    {
                        AiChatCompletion::NextTurn(pending)
                    } else {
                        AiChatCompletion::AutoCompact
                    }
                }
                AiStreamApplyOutcome::Failed(error) => {
                    ai.persist_ai_assistant_turn_end(conversation_id, message_id, "error");
                    let now = crate::state::ai_now_ms();
                    ai.persist_diagnostic_events(
                        conversation_id.to_owned(),
                        vec![oxideterm_ai::stream_state::ai_diagnostic_event(
                            format!("diagnostic-error-{message_id}-{now}"),
                            conversation_id,
                            "error",
                            Some(message_id.to_owned()),
                            None,
                            now,
                            diagnostic_base(
                                serde_json::json!({"requestKind": "chat", "message": &error}),
                            ),
                        )],
                    );
                    AiChatCompletion::Error(error)
                }
                AiStreamApplyOutcome::Applied | AiStreamApplyOutcome::Stale => {
                    unreachable!("handled before releasing authority")
                }
            }
        })
    }

    pub fn delete_ai_conversation(&mut self, id: &str, cx: &mut App) {
        self.delete_ai_conversations(&[id.to_owned()], cx);
    }

    pub fn delete_ai_conversations(&mut self, ids: &[String], cx: &mut App) -> usize {
        if ids.is_empty() {
            return 0;
        }
        let mut generations = Vec::new();
        for id in ids {
            generations.extend(self.state.read(cx).conversation_stream_generations(id));
        }
        self.state.update(cx, |ai, _cx| {
            for id in ids {
                ai.cancel_chat_stream_for(id);
            }
        });
        self.authority.update(cx, |runtime, _cx| {
            for generation in generations {
                runtime.finish_tool_session(
                    generation,
                    oxideterm_ai::RuntimeRevocationReason::ToolSessionCancelled,
                );
            }
        });
        self.background.update(cx, |tasks, _cx| {
            for id in ids {
                tasks.cancel_owner(id);
            }
        });
        self.acp.update(cx, |entity, _cx| {
            for id in ids {
                entity.close_thread(id, false);
            }
        });
        let deleted = self.state.update(cx, |ai, cx| {
            let deleted = ai.delete_conversations(ids);
            cx.notify();
            deleted
        });
        if deleted > 0
            && let Some(mut context) = oxideterm_audit::AuditContext::current_request()
                .or_else(oxideterm_audit::AuditContext::current)
        {
            if context.source == oxideterm_audit::AuditSource::Application {
                context.source = oxideterm_audit::AuditSource::User;
            }
            context.target = ids.first().map(|id| oxideterm_audit::redact(id));
            context.observe(
                oxideterm_audit::AuditCategory::Automation,
                "ai_conversation_delete",
                None,
                oxideterm_audit::AuditOutcome::Sent,
                oxideterm_audit::AuditEvidence::Dispatch,
                oxideterm_audit::AuditAuthorization::NotRequired,
            );
        }
        deleted
    }

    pub fn clear_ai_conversations(&mut self, cx: &mut App) {
        let mut ids: std::collections::HashSet<String> = match self
            .state
            .read(cx)
            .history
            .store
            .as_ref()
            .map(|store| store.conversation_ids())
            .transpose()
        {
            Ok(ids) => ids.unwrap_or_default().into_iter().collect(),
            Err(_) => {
                self.state.update(cx, |ai, _| ai.history_load_failed());
                return;
            }
        };
        ids.extend(
            self.state
                .read(cx)
                .conversation_state()
                .conversations
                .iter()
                .map(|conversation| conversation.id.clone()),
        );
        // Cancel the live generation before clearing its routing identifier.
        self.cancel_ai_chat_stream_without_notify(cx);
        self.state
            .update(cx, |ai, _| ai.reset_conversation_lists_after_clear());
        for id in ids {
            self.delete_ai_conversation(&id, cx);
        }
        self.acp.update(cx, |entity, _cx| {
            entity.close_all_threads(false);
        });
        self.background.update(cx, |tasks, _cx| {
            tasks.cancel_all();
        });
        self.state.update(cx, |ai, _cx| {
            ai.clear_conversations();
            ai.persist_chat_state();
        });
        self.state.update(cx, |ai, _cx| {
            ai.clear_chat_expansions();
        });
        self.state.update(cx, |state, cx| {
            state.close_chat_popovers();
            state.dismiss_model_selector();
            cx.notify();
        });
    }

    pub fn cancel_ai_chat_stream_without_notify(&mut self, cx: &mut App) {
        let cancelled_generations = self
            .state
            .read(cx)
            .conversation_state()
            .active_conversation_id
            .as_deref()
            .map(|id| self.state.read(cx).conversation_stream_generations(id))
            .unwrap_or_default();
        let had_active_generation = !cancelled_generations.is_empty();
        let active_conversation_id = self
            .state
            .read(cx)
            .conversation_state()
            .active_conversation_id
            .clone();
        if let Some(conversation_id) = active_conversation_id.as_deref() {
            // The ACP entity is the sole process/session owner. Route Stop to
            // it before invalidating the UI generation so the protocol cancel
            // reaches the still-live session.
            let _ = self.acp.read(cx).cancel_active_turn(conversation_id);
        }
        let (conversation_id, stopped_turns) = self.state.update(cx, |ai, _cx| {
            ai.cancel_chat_stream();
            ai.cancel_chat_conversation_state()
        });
        // An abort can leave a UI delivery queued behind the model task. Revoke
        // its lease before that delivery can reach a terminal or other owner.
        self.authority.update(cx, |runtime, _cx| {
            for generation in cancelled_generations {
                runtime.finish_tool_session(
                    generation,
                    oxideterm_ai::RuntimeRevocationReason::ToolSessionCancelled,
                );
            }
        });
        if let Some(conversation_id) = conversation_id.as_deref() {
            self.persist_ai_stopped_assistant_turns(conversation_id, &stopped_turns, cx);
        }
        if (had_active_generation || !stopped_turns.is_empty())
            && let Some(conversation_id) = active_conversation_id
        {
            if let Some(mut context) = oxideterm_audit::AuditContext::current_request()
                .or_else(oxideterm_audit::AuditContext::current)
            {
                if context.source == oxideterm_audit::AuditSource::Application {
                    context.source = oxideterm_audit::AuditSource::User;
                }
                context.target = Some(oxideterm_audit::redact(&conversation_id));
                context.observe(
                    oxideterm_audit::AuditCategory::Automation,
                    "ai_task_cancel",
                    None,
                    oxideterm_audit::AuditOutcome::CancelRequested,
                    oxideterm_audit::AuditEvidence::Dispatch,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
        }
    }

    pub fn persist_ai_stopped_assistant_turns(
        &self,
        conversation_id: &str,
        stopped_turns: &[AiStoppedAssistantTurn],
        cx: &App,
    ) {
        for stopped in stopped_turns {
            if stopped.retained {
                self.state.read(cx).persist_ai_assistant_turn_end(
                    conversation_id,
                    &stopped.message_id,
                    stopped.status,
                );
            } else {
                self.state.read(cx).persist_ai_removed_assistant_turn_end(
                    conversation_id,
                    &stopped.message_id,
                    stopped.status,
                );
            }
        }
    }
}

mod prompt;
pub use prompt::AiConversationPrompt;

pub mod context;

mod config;
pub use config::{
    AiMemoryScope, ai_model_context_window, ai_tool_use_policy_from_settings,
    build_ai_base_system_prompt, build_ai_memory_context_prompt, build_ai_turn_context_prompt,
};

impl AiWorkspaceEntity {
    pub fn dismiss_model_selector(&mut self) {
        let restore_prompt = self.model_selector_scope()
            == Some(AiModelSelectorScope::TerminalInline)
            && self.terminal_inline_panel().open;
        self.close_model_selector();
        if restore_prompt {
            self.terminal_inline_panel_mut().prompt_focused = true;
        }
    }
}
