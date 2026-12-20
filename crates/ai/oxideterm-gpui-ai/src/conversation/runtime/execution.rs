// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{AiToolHost, history::HistoryExecution, terminal::TerminalExecution};
use crate::{conversation::terminal_tools::AiTerminalTool, state::local_command::AiToolRunContext};
use gpui::{App, Context, Window};
use oxideterm_ai::{
    AiExecutedToolResult, ToolSessionId,
    tool_resources::{
        AiActionResultLite, AiApplicationTool, AiAuthorizedExecutionRoute, AiLiveFileOwner,
        AiOrchestratorRuntimeSnapshot, AiStableResourceOperation, ai_authorized_execution_route,
        ai_live_resource_operation, ai_stable_resource_operation, dispatch_ai_application_tool,
    },
    tool_result_protocol::rejected_ai_tool_result,
};

/// Only the admitted tool route constructs host effects. The turn, arguments
/// and snapshot travel together and cannot be substituted by a window caller.
pub struct WorkspaceToolRequest<'a> {
    operation: AiApplicationTool,
    session: &'a ToolSessionId,
    args: &'a serde_json::Value,
    snapshot: &'a AiOrchestratorRuntimeSnapshot,
}

impl<'a> WorkspaceToolRequest<'a> {
    pub fn into_parts(
        self,
    ) -> (
        AiApplicationTool,
        &'a ToolSessionId,
        &'a serde_json::Value,
        &'a AiOrchestratorRuntimeSnapshot,
    ) {
        (self.operation, self.session, self.args, self.snapshot)
    }
}

impl<T: AiToolHost> ToolExecution for T {}

pub(super) trait ToolExecution: AiToolHost {
    fn execute_ai_ui_orchestrator_tool(
        &mut self,
        conversation_id: &str,
        tool_session_id: &ToolSessionId,
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AiExecutedToolResult {
        let started = std::time::Instant::now();
        let current_snapshot =
            self.ai_orchestrator_snapshot_for_tool_session(Some(tool_session_id), cx);
        let result =
            dispatch_ai_application_tool(&current_snapshot, &tool_name, &args, |request| {
                self.invoke_ai_application_tool(
                    request,
                    conversation_id,
                    tool_session_id,
                    &args,
                    &current_snapshot,
                    window,
                    cx,
                )
            });
        self.ai_orchestrator_snapshot_for_tool_session(Some(tool_session_id), cx)
            .to_executed_tool_result(
                tool_call_id,
                tool_name,
                result,
                started.elapsed().as_millis(),
            )
    }

    fn invoke_ai_application_tool(
        &mut self,
        request: AiApplicationTool,
        conversation_id: &str,
        tool_session_id: &ToolSessionId,
        args: &serde_json::Value,
        snapshot: &AiOrchestratorRuntimeSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        use AiApplicationTool::*;
        let result = match request {
            ObserveTerminal => {
                return self.execute_ai_terminal_tool(
                    AiTerminalTool::Observe,
                    tool_session_id,
                    args,
                    cx,
                );
            }
            SendTerminalInput => {
                return self.execute_ai_terminal_tool(
                    AiTerminalTool::Input,
                    tool_session_id,
                    args,
                    cx,
                );
            }
            GetTerminalCommandStatus => {
                return self.execute_ai_terminal_tool(
                    AiTerminalTool::Status,
                    tool_session_id,
                    args,
                    cx,
                );
            }
            GetTransportSessionState | ManageSerialSession | ManageTelnetSession => {
                self.execute_ai_terminal_transport_tool(&request, tool_session_id, args, cx)
            }
            ReadConversationTranscript | ReadOtherConversation => Err(
                "Conversation transcript reads require the asynchronous history reader."
                    .to_string(),
            ),
            SendConversationMessage => {
                self.execute_ai_send_conversation_message(conversation_id, args, cx)
            }
            CreateBackgroundTask => self
                .conversations()
                .background
                .read(cx)
                .execute_ai_create_background_task(conversation_id, args),
            ListBackgroundTasks => Ok(self
                .conversations()
                .background
                .read(cx)
                .execute_ai_list_background_tasks(conversation_id)),
            GetBackgroundTask => self
                .conversations()
                .background
                .read(cx)
                .execute_ai_get_background_task(conversation_id, args),
            CancelBackgroundTask => self
                .conversations()
                .background
                .read(cx)
                .execute_ai_cancel_background_task(conversation_id, args),
            ConnectTarget
            | ReadResource
            | WriteResource
            | OpenAppSurface
            | GetState
            | InspectHostTools
            | ControlHostTool
            | ListForwards
            | ManageForward
            | ListPlugins
            | ManagePlugin
            | ListTransportProfiles
            | OpenTransportProfile
            | ListRemoteDesktopSessions
            | ManageRemoteDesktopSession
            | GetCloudSyncState
            | ConfigureCloudSync
            | ManageCloudSync
            | ListCredentials
            | ManageCredential
            | ListMemoryEntries
            | ManageMemoryEntry
            | RememberPreference => {
                return self.invoke_workspace_tool(
                    WorkspaceToolRequest {
                        operation: request,
                        session: tool_session_id,
                        args,
                        snapshot,
                    },
                    window,
                    cx,
                );
            }
            LoadSkill => {
                return {
                    self.chat_state().update(cx, |state, _| {
                        state.execute_ai_load_skill(
                            conversation_id,
                            args,
                            snapshot,
                            self.chat_skills(),
                            self.chat_settings().skills.enabled,
                        )
                    })
                };
            }
            ReadSkillResource => {
                return {
                    self.chat_state().read(cx).execute_ai_read_skill_resource(
                        conversation_id,
                        args,
                        snapshot,
                        self.chat_skills(),
                        self.chat_settings().skills.enabled,
                    )
                };
            }
        };
        request.result(snapshot, result)
    }
    fn start_ai_ui_orchestrator_tool_execution(
        &mut self,
        owner: AiToolRunContext,
        tool_session_id: ToolSessionId,
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
        post_user_approval: bool,
        dangerous_command_approved: bool,
        sender: tokio::sync::oneshot::Sender<AiExecutedToolResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let conversation_id = owner.conversation_id.clone();
        if oxideterm_ai::web::is_web_tool(&tool_name) {
            self.start_ai_web_execution(owner, tool_call_id, tool_name, args, sender, cx);
            return;
        }
        if let Err(error) =
            self.validate_ai_runtime_authority(&tool_session_id, &tool_name, &args, cx)
        {
            let snapshot =
                self.ai_orchestrator_snapshot_for_tool_session(Some(&tool_session_id), cx);
            let _ = sender.send(snapshot.tool_owner_rejected(
                tool_call_id,
                tool_name,
                &error,
                post_user_approval,
                0,
                false,
            ));
            return;
        }
        if matches!(
            tool_name.as_str(),
            "read_conversation_transcript" | "read_other_conversation"
        ) {
            self.start_ai_conversation_read_execution(
                &conversation_id,
                tool_session_id,
                tool_call_id,
                tool_name,
                args,
                sender,
                cx,
            );
            return;
        }
        match ai_authorized_execution_route(&tool_name, &args) {
            AiAuthorizedExecutionRoute::Connect => self.start_ai_connect_target_execution(
                &conversation_id,
                tool_session_id,
                tool_call_id,
                tool_name,
                args,
                sender,
                window,
                cx,
            ),
            AiAuthorizedExecutionRoute::LiveFile => self.start_ai_live_resource_execution(
                tool_session_id,
                tool_call_id,
                tool_name,
                args,
                post_user_approval,
                sender,
                cx,
            ),
            kind @ (AiAuthorizedExecutionRoute::RunCommand
            | AiAuthorizedExecutionRoute::WaitOutput) => {
                self.start_ai_terminal_execution(
                    matches!(kind, AiAuthorizedExecutionRoute::RunCommand),
                    owner,
                    tool_session_id,
                    tool_call_id,
                    tool_name,
                    args,
                    post_user_approval,
                    dangerous_command_approved,
                    sender,
                    cx,
                );
            }
            AiAuthorizedExecutionRoute::Application => {
                let result = self.execute_ai_ui_orchestrator_tool(
                    &conversation_id,
                    &tool_session_id,
                    tool_call_id,
                    tool_name,
                    args,
                    window,
                    cx,
                );
                let _ = sender.send(result);
            }
        }
    }
    /// Validates a live resource handle once more after approval, then hands
    /// the real owner adapter to the backend task without exposing internals.
    fn start_ai_live_resource_execution(
        &mut self,
        tool_session_id: ToolSessionId,
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
        post_user_approval: bool,
        sender: tokio::sync::oneshot::Sender<AiExecutedToolResult>,
        cx: &mut Context<Self>,
    ) {
        let started = std::time::Instant::now();
        let owners = (|| {
            let operation = ai_live_resource_operation(&tool_name, &args)?;
            let raw_handle_id = args.get("handle_id").and_then(serde_json::Value::as_str);
            let authority = self.conversations().authority.read(cx);
            if operation.requires_ide_owner() {
                let (tab_id, node_id) = authority.validate_ide_handle(
                    &tool_session_id,
                    raw_handle_id,
                    operation.capability(),
                )?;
                let fs = self.ide_owner(&node_id, tab_id, cx).ok_or_else(|| {
                    oxideterm_ai::RuntimeValidationError::new(
                        oxideterm_ai::RuntimeValidationFailure::OwnerClosed,
                    )
                })?;
                Ok((
                    operation,
                    AiLiveFileOwner::Ide {
                        node_id,
                        file_system: fs,
                    },
                ))
            } else {
                let owner = authority.validate_sftp_handle(
                    &tool_session_id,
                    raw_handle_id,
                    operation.capability(),
                )?;
                if !self.sftp_allowed(&owner.node_id) {
                    return Err(oxideterm_ai::RuntimeValidationError::new(
                        oxideterm_ai::RuntimeValidationFailure::OwnerClosed,
                    ));
                }
                Ok((operation, AiLiveFileOwner::Sftp(owner)))
            }
        })();
        let (operation, owner) = match owners {
            Ok(owners) => owners,
            Err(error) => {
                let snapshot =
                    self.ai_orchestrator_snapshot_for_tool_session(Some(&tool_session_id), cx);
                let _ = sender.send(snapshot.tool_owner_rejected(
                    tool_call_id,
                    tool_name,
                    &error,
                    post_user_approval,
                    started.elapsed().as_millis(),
                    true,
                ));
                return;
            }
        };
        let snapshot = self.ai_orchestrator_snapshot_for_tool_session(Some(&tool_session_id), cx);
        self.live_tool_services().start(
            owner,
            operation,
            snapshot,
            args,
            post_user_approval,
            tool_call_id,
            tool_name,
            started,
            sender,
        );
    }

    fn validate_ai_runtime_authority(
        &self,
        tool_session_id: &ToolSessionId,
        tool_name: &str,
        args: &serde_json::Value,
        cx: &App,
    ) -> Result<(), oxideterm_ai::RuntimeValidationError> {
        self.conversations()
            .authority
            .read(cx)
            .validate_tool_authority(
                tool_session_id,
                tool_name,
                args,
                |id| self.saved_connection_name(id).is_some(),
                |id| self.saved_connection_node(id).is_some(),
            )
    }

    fn start_ai_connect_target_execution(
        &mut self,
        conversation_id: &str,
        tool_session_id: ToolSessionId,
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
        sender: tokio::sync::oneshot::Sender<AiExecutedToolResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = std::time::Instant::now();
        let base = self.execute_ai_ui_orchestrator_tool(
            conversation_id,
            &tool_session_id,
            tool_call_id.clone(),
            tool_name.clone(),
            args.clone(),
            window,
            cx,
        );
        let initial = crate::conversation::terminal_watch::connection_needs_wait(&base)
            .then(|| {
                self.ai_connect_target_ready_result(
                    &tool_session_id,
                    &tool_call_id,
                    &tool_name,
                    &args,
                    started.elapsed().as_millis(),
                    cx,
                )
            })
            .flatten();
        let weak = cx.weak_entity();
        crate::conversation::terminal_watch::wait_for_connected_target(
            base,
            initial,
            sender,
            started,
            cx,
            move |base, elapsed, cx| {
                weak.update(cx, |app, cx| {
                    if base.is_some() {
                        let snapshot = app
                            .ai_orchestrator_snapshot_for_tool_session(Some(&tool_session_id), cx);
                        Some(snapshot.connect_target_timeout_result(
                            &tool_call_id,
                            &tool_name,
                            &args,
                            elapsed,
                        ))
                    } else {
                        app.ai_connect_target_ready_result(
                            &tool_session_id,
                            &tool_call_id,
                            &tool_name,
                            &args,
                            elapsed,
                            cx,
                        )
                    }
                })
                .ok()
            },
        );
    }

    fn ai_connect_target_ready_result(
        &mut self,
        tool_session_id: &ToolSessionId,
        tool_call_id: &str,
        tool_name: &str,
        args: &serde_json::Value,
        duration_ms: u128,
        cx: &mut Context<Self>,
    ) -> Option<AiExecutedToolResult> {
        let AiStableResourceOperation::SavedConnection(resource_ref) =
            ai_stable_resource_operation("connect_target", args).ok()?
        else {
            return None;
        };
        let snapshot = self.ai_orchestrator_snapshot_for_tool_session(Some(tool_session_id), cx);
        snapshot.connect_target_ready_result(
            &resource_ref,
            self.saved_connection_name(resource_ref.id()),
            tool_call_id,
            tool_name,
            duration_ms,
        )
    }
    fn execute_ai_send_conversation_message(
        &mut self,
        source_conversation_id: &str,
        arguments: &serde_json::Value,
        cx: &mut Context<Self>,
    ) -> Result<serde_json::Value, String> {
        let parsed = oxideterm_ai::tool_resources::ai_parse_send_conversation_message_args(
            source_conversation_id,
            arguments,
        )?;
        let config = self.resolve_ai_stream_config(cx)?;
        if parsed.enqueue && config.execution_backend == oxideterm_ai::AiExecutionBackend::Acp {
            return Err(
                "Cross-conversation replies (`mode: \"enqueue\"`) are not supported when using an external ACP backend; use `mode: \"note\"` instead."
                    .to_string(),
            );
        }
        let enqueue = parsed.enqueue;
        let (target_id, target_title, status, pending) =
            self.chat_state().update(cx, |ai, cx| {
                ai.deliver_cross_conversation_message(source_conversation_id, parsed, config, cx)
            })?;
        if let Some(pending) = pending {
            self.launch_prepared_queued_turn(pending, cx);
        }
        Ok(serde_json::json!({
            "conversationId": target_id,
            "title": target_title,
            "mode": if enqueue { "enqueue" } else { "note" },
            "status": status,
        }))
    }
    fn start_ai_web_execution(
        &mut self,
        owner: AiToolRunContext,
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
        sender: tokio::sync::oneshot::Sender<AiExecutedToolResult>,
        cx: &mut Context<Self>,
    ) {
        let settings = self.chat_settings();
        let provider = if !settings.enabled
            || !settings.tool_use.enabled
            || settings.tool_use.disabled_tools.contains(&tool_name)
        {
            Err(oxideterm_ai::web::WebError::Disabled)
        } else {
            oxideterm_ai::web::configured_provider_id(settings)
        };
        let provider_id = match provider {
            Ok(id) => id,
            Err(error) => {
                let _ = sender.send(rejected_ai_tool_result(
                    tool_call_id,
                    tool_name,
                    error.code(),
                    error.to_string(),
                ));
                return;
            }
        };
        let key_store = self.chat_state().read(cx).key_store().clone();
        let audit = oxideterm_audit::AuditContext::current_request();
        // The pending tool call owns the HTTP request and its temporary key.
        self.backend_runtime()
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit,
                oxideterm_ai::web::complete_authorized_request(
                    tool_call_id,
                    tool_name,
                    args,
                    provider_id,
                    key_store,
                    owner.dispatch,
                    sender,
                ),
            ));
    }
}
