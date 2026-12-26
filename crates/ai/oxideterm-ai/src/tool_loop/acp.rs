use super::*;

#[derive(Clone)]
pub struct AcpApplicationToolTurn {
    pub services: AiModelBackendServices,
    pub tool_policy: crate::AiToolUsePolicy,
    pub safety_mode: crate::AiPolicySafetyMode,
    pub profile_id: Option<String>,
    pub ui_tx: AiStreamDeliverySender,
    pub generation: u64,
    pub tool_session_id: ToolSessionId,
    pub conversation_id: String,
    pub assistant_id: String,
    pub cancelled: tokio::sync::watch::Sender<bool>,
}

impl AcpApplicationToolTurn {
    pub fn cancel(&self) {
        self.cancelled.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.cancelled.borrow()
    }
}

/// Executes one ACP-originated MCP call through the same application policy and
/// runtime-capability boundaries used by provider-originated tool calls.
pub async fn handle_acp_application_tool_call(
    call: oxideterm_acp_host_tools::AcpHostToolCall,
    turn: Option<AcpApplicationToolTurn>,
) {
    let Some(turn) = turn else {
        let _ = call.respond(oxideterm_acp_host_tools::AcpHostToolResponse::error(
            "The OxideTerm ACP tool turn is no longer active.",
        ));
        return;
    };
    if turn.is_cancelled() || !call.is_current() {
        respond_to_cancelled_acp_tool(call);
        return;
    }
    let canonical_arguments = match canonicalize_acp_tool_arguments(&call.name, &call.arguments) {
        Ok(arguments) => arguments,
        Err(_) => {
            let rejected = pre_execution_rejected_ai_tool_result(
                call.id.clone(),
                call.name.clone(),
                "invalid_tool_arguments",
                "The application tool arguments do not match the exposed contract.",
            );
            respond_to_acp_tool(call, rejected);
            return;
        }
    };
    let arguments =
        serde_json::to_string(&canonical_arguments).unwrap_or_else(|_| "{}".to_string());
    let status_call = AiToolCall {
        id: call.id.clone(),
        name: call.name.clone(),
        arguments,
    };

    let status_source = StatusCall::from_parsed(&status_call, &canonical_arguments);
    let mut cancellation = turn.cancelled.subscribe();
    let preflight = preflight_ai_tool(
        &turn.ui_tx,
        turn.generation,
        &turn.tool_session_id,
        &turn.conversation_id,
        &turn.assistant_id,
        call.id.clone(),
        call.name.clone(),
        &canonical_arguments,
    );
    let preflight = tokio::select! {
        biased;
        _ = cancellation.wait_for(|cancelled| *cancelled) => {
            respond_to_cancelled_acp_tool(call);
            return;
        }
        result = preflight => result,
    };
    if let Some(executed) = preflight {
        let _ = send_ai_tool_status(
            &turn.ui_tx,
            turn.generation,
            &turn.conversation_id,
            &turn.assistant_id,
            &status_source,
            "rejected",
            Some(&executed.envelope),
            None,
            Some(executed_summary(&executed)),
        );
        respond_to_acp_tool(call, executed);
        return;
    }

    let decision = resolve_ai_policy_decision(
        &call.name,
        Some(&canonical_arguments),
        &turn.tool_policy,
        turn.safety_mode,
        turn.profile_id.as_deref(),
    );
    let risk = ai_policy_risk_label(decision.risk).to_string();
    let mut executed_after_policy = false;
    let mut executed = match decision.decision {
        crate::AiPolicyDecisionKind::Deny => {
            let _ = send_ai_tool_status(
                &turn.ui_tx,
                turn.generation,
                &turn.conversation_id,
                &turn.assistant_id,
                &status_source,
                "rejected",
                None,
                Some(risk.clone()),
                Some(decision.reason_code.clone()),
            );
            pre_execution_rejected_ai_tool_result(
                call.id.clone(),
                call.name.clone(),
                decision.reason_code.clone(),
                decision.reason_code.clone(),
            )
        }
        crate::AiPolicyDecisionKind::RequireApproval => {
            let (approval_tx, approval_rx) = tokio::sync::oneshot::channel();
            if send_ai_stream_delivery(
                &turn.ui_tx,
                turn.generation,
                &turn.conversation_id,
                &turn.assistant_id,
                AiStreamDeliveryEvent::ToolApprovalRequested {
                    tool_call_id: call.id.clone(),
                    name: call.name.clone(),
                    arguments: sanitize_ai_tool_arguments_for_approval(&status_call.arguments),
                    risk: risk.clone(),
                    summary: crate::sanitize_for_ai(&decision.reason_code),
                    sender: approval_tx,
                },
            )
            .is_err()
                || !tokio::select! {
                    biased;
                    _ = cancellation.wait_for(|cancelled| *cancelled) => {
                        respond_to_cancelled_acp_tool(call);
                        return;
                    }
                    approved = approval_rx => approved.unwrap_or(false),
                }
            {
                let _ = send_ai_tool_status(
                    &turn.ui_tx,
                    turn.generation,
                    &turn.conversation_id,
                    &turn.assistant_id,
                    &status_source,
                    "rejected",
                    None,
                    Some(risk.clone()),
                    Some("Rejected by user.".to_string()),
                );
                pre_execution_rejected_ai_tool_result(
                    call.id.clone(),
                    call.name.clone(),
                    "user_rejected",
                    "Tool call rejected by user.",
                )
            } else {
                if turn.is_cancelled() || !call.is_current() {
                    respond_to_cancelled_acp_tool(call);
                    return;
                }
                let _ = send_ai_tool_status(
                    &turn.ui_tx,
                    turn.generation,
                    &turn.conversation_id,
                    &turn.assistant_id,
                    &status_source,
                    "approved",
                    None,
                    Some(risk.clone()),
                    Some("Approved by user.".to_string()),
                );
                let _ = send_ai_tool_status(
                    &turn.ui_tx,
                    turn.generation,
                    &turn.conversation_id,
                    &turn.assistant_id,
                    &status_source,
                    "running",
                    None,
                    Some(risk.clone()),
                    Some("Approved by user.".to_string()),
                );
                executed_after_policy = true;
                execute_ai_tool(
                    &turn.services,
                    &turn.ui_tx,
                    turn.generation,
                    &turn.tool_session_id,
                    &turn.conversation_id,
                    &turn.assistant_id,
                    call.id.clone(),
                    call.name.clone(),
                    canonical_arguments.clone(),
                    true,
                    call.name == "run_command" && decision.risk == crate::AiActionRisk::Destructive,
                    None,
                    None,
                )
                .await
            }
        }
        crate::AiPolicyDecisionKind::Allow => {
            if turn.is_cancelled() || !call.is_current() {
                respond_to_cancelled_acp_tool(call);
                return;
            }
            let _ = send_ai_tool_status(
                &turn.ui_tx,
                turn.generation,
                &turn.conversation_id,
                &turn.assistant_id,
                &status_source,
                "approved",
                None,
                Some(risk.clone()),
                Some(decision.reason_code.clone()),
            );
            let _ = send_ai_tool_status(
                &turn.ui_tx,
                turn.generation,
                &turn.conversation_id,
                &turn.assistant_id,
                &status_source,
                "running",
                None,
                Some(risk.clone()),
                Some(decision.reason_code.clone()),
            );
            executed_after_policy = true;
            execute_ai_tool(
                &turn.services,
                &turn.ui_tx,
                turn.generation,
                &turn.tool_session_id,
                &turn.conversation_id,
                &turn.assistant_id,
                call.id.clone(),
                call.name.clone(),
                canonical_arguments.clone(),
                false,
                call.name == "run_command" && decision.risk == crate::AiActionRisk::Destructive,
                None,
                None,
            )
            .await
        }
    };
    executed = resolve_ai_candidate_selection_if_needed(
        &turn.ui_tx,
        turn.generation,
        &turn.conversation_id,
        &turn.assistant_id,
        &status_call,
        executed,
    )
    .await;
    if executed_after_policy {
        if call.name == "run_command" {
            annotate_ai_run_command_execution_result(&mut executed, &canonical_arguments);
        }
        annotate_executed_ai_tool_result_policy(&mut executed, &decision);
    }
    let status = if executed.success {
        "completed"
    } else {
        "error"
    };
    let _ = send_ai_tool_status(
        &turn.ui_tx,
        turn.generation,
        &turn.conversation_id,
        &turn.assistant_id,
        &status_source,
        status,
        Some(&executed.envelope),
        Some(risk),
        Some(executed_summary(&executed)),
    );
    respond_to_acp_tool(call, executed);
}

fn canonicalize_acp_tool_arguments(
    tool_name: &str,
    arguments: &serde_json::Value,
) -> Result<serde_json::Value, crate::OrchestratorArgumentError> {
    if crate::is_mcp_tool_name(tool_name)
        || matches!(tool_name, "list_mcp_resources" | "read_mcp_resource")
    {
        return arguments
            .is_object()
            .then(|| arguments.clone())
            .ok_or(crate::OrchestratorArgumentError::InvalidArguments);
    }
    crate::canonicalize_orchestrator_tool_arguments(tool_name, arguments.clone())
}

fn respond_to_cancelled_acp_tool(call: oxideterm_acp_host_tools::AcpHostToolCall) {
    let _ = call.respond(oxideterm_acp_host_tools::AcpHostToolResponse::error(
        "The OxideTerm ACP tool turn was cancelled.",
    ));
}

fn respond_to_acp_tool(
    call: oxideterm_acp_host_tools::AcpHostToolCall,
    executed: AiExecutedToolResult,
) {
    // MCP tool results bypass provider-message sanitation, so redact here.
    let model_content = crate::sanitize_for_ai(&crate::ai_tool_result_model_content(&executed));
    let mut response = if executed.success {
        oxideterm_acp_host_tools::AcpHostToolResponse::success(model_content)
    } else {
        oxideterm_acp_host_tools::AcpHostToolResponse::error(model_content)
    };
    for image in executed.images {
        let Some(data) = image.data else {
            let _ = call.respond(oxideterm_acp_host_tools::AcpHostToolResponse::error(
                "Tool image data is unavailable.",
            ));
            return;
        };
        response.add_image(data.to_string(), image.mime_type);
    }
    let _ = call.respond(response);
}

/// Resolves the same local ACP session directory for prompts and pre-prompt discovery.
pub fn acp_session_cwd_from_agent(
    agent: &oxideterm_settings::AcpAgentConfig,
) -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_else(|_| {
        agent
            .cwd
            .as_deref()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    })
}
