// Only immutable parsing and classification survive a retry. Approval,
// dispatch identity and resource access are checked on every attempt.
struct RoundCall {
    call: AiToolCall,
    description: crate::agent::ToolExecutionDescription,
    arguments: Option<serde_json::Value>,
    status: StatusCall,
}

impl RoundCall {
    fn new(call: AiToolCall) -> Self {
        let raw = serde_json::from_str::<serde_json::Value>(&call.arguments).ok();
        let description = crate::agent::ToolExecutionDescription::from_args(
            &call,
            raw.as_ref().unwrap_or(&serde_json::Value::Null),
        );
        let status = match raw.as_ref() {
            Some(args) => StatusCall::from_parsed(&call, args),
            None => StatusCall::new(&call),
        };
        let arguments = if crate::agent::is_agent_tool(&call.name) {
            raw
        } else {
            raw.and_then(|value| validate_ai_tool_args(&call.name, value))
        };
        Self {
            call,
            description,
            arguments,
            status,
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_ai_round_call(
    prepared: &mut RoundCall,
    config: &AiChatStreamConfig,
    services: &AiModelBackendServices,
    available_tool_names: &std::collections::HashSet<String>,
    ui_tx: &AiStreamDeliverySender,
    generation: u64,
    tool_session_id: &ToolSessionId,
    conversation_id: &str,
    assistant_id: &str,
    user_goal: &str,
    mut auto_classifier_cache: Option<&mut std::collections::HashMap<(String, String), bool>>,
    execution: &mut Option<AgentExecution>,
    allow_selection: bool,
    dispatch: Option<&crate::agent::AgentDispatch>,
) -> Result<AiExecutedToolResult, ()> {
    for attempt in 0.. {
        let mut result = execute_ai_round_call_once(
            prepared,
            config,
            services,
            available_tool_names,
            ui_tx,
            generation,
            tool_session_id,
            conversation_id,
            assistant_id,
            user_goal,
            auto_classifier_cache.as_deref_mut(),
            execution,
            allow_selection,
            dispatch,
        )
        .await?;
        crate::agent::annotate_recovery(&mut result);
        if result
            .envelope
            .pointer("/error/code")
            .and_then(serde_json::Value::as_str)
            == Some("agent_direction_changed")
        {
            let _ = send_ai_tool_status(
                ui_tx,
                generation,
                conversation_id,
                assistant_id,
                &prepared.status,
                "rejected",
                Some(&result.envelope),
                None,
                None,
            );
        }
        let Some(delay) = prepared.description.retry_delay(&result, attempt) else {
            return Ok(result);
        };
        if ai_pending_dispatch(dispatch, tokio::time::sleep(delay))
            .await
            .is_err()
        {
            return Ok(ai_direction_changed_result(&prepared.call));
        }
    }
    unreachable!()
}

#[allow(clippy::too_many_arguments)]
async fn execute_ai_round_call_once(
    prepared: &mut RoundCall,
    config: &AiChatStreamConfig,
    services: &AiModelBackendServices,
    available_tool_names: &std::collections::HashSet<String>,
    ui_tx: &AiStreamDeliverySender,
    generation: u64,
    tool_session_id: &ToolSessionId,
    conversation_id: &str,
    assistant_id: &str,
    user_goal: &str,
    auto_classifier_cache: Option<&mut std::collections::HashMap<(String, String), bool>>,
    execution: &mut Option<AgentExecution>,
    allow_selection: bool,
    dispatch: Option<&crate::agent::AgentDispatch>,
) -> Result<AiExecutedToolResult, ()> {
    let audit_context = oxideterm_audit::AuditContext::current_request()
        .or_else(oxideterm_audit::AuditContext::current)
        .map(|mut context| {
            context.source = oxideterm_audit::AuditSource::Ai;
            context.agent_id = Some(oxideterm_audit::redact(&format!(
                "{conversation_id}:{}",
                prepared.call.id
            )));
            context
        });
    let mut audit = audit_context.as_ref().map(|context| {
        context.operation(
            oxideterm_audit::AuditCategory::Automation,
            "ai_tool_call",
            Some(&prepared.call.name),
        )
    });
    let request_context = audit_context.map(|mut context| {
        context.parent_id = audit
            .as_ref()
            .and_then(|operation| operation.id().map(str::to_owned));
        context
    });
    let execute = async {
        let call = &prepared.call;
        if dispatch.is_some_and(|guard| guard.check().is_err()) {
            return Ok(ai_direction_changed_result(call));
        }
        if !available_tool_names.contains(&call.name) {
            // Classification never grants access to tools outside this run.
            let executed = unavailable_ai_tool_result(call.id.clone(), call.name.clone());
            send_ai_tool_status(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &prepared.status,
                "rejected",
                Some(&executed.envelope),
                None,
                Some(executed_summary(&executed)),
            )
            .ok();
            return Ok(executed);
        }
        if crate::agent::is_agent_tool(&call.name) {
            let executed = execute_ai_agent_coordination(
                execution,
                &ui_tx,
                generation,
                &tool_session_id,
                &conversation_id,
                &assistant_id,
                prepared,
                dispatch,
            )
            .await;
            let _ = send_ai_tool_status(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &prepared.status,
                if executed.success {
                    "completed"
                } else {
                    "error"
                },
                Some(&executed.envelope),
                Some("read".into()),
                Some(executed_summary(&executed)),
            );
            return Ok(executed);
        }
        let Some(parsed_args) = prepared.arguments.as_ref() else {
            let executed = pre_execution_rejected_ai_tool_result(
                call.id.clone(),
                call.name.clone(),
                "invalid_tool_arguments",
                "The application tool arguments do not match the v2 contract.",
            );
            send_ai_tool_status(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &prepared.status,
                "rejected",
                Some(&executed.envelope),
                None,
                Some(executed_summary(&executed)),
            )
            .ok();
            return Ok(executed);
        };
        if let Some(executed) = ai_pending_dispatch(
            dispatch,
            preflight_ai_tool(
                &ui_tx,
                generation,
                &tool_session_id,
                &conversation_id,
                &assistant_id,
                call.id.clone(),
                call.name.clone(),
                parsed_args,
            ),
        )
        .await
        .unwrap_or_else(|_| Some(ai_direction_changed_result(call)))
        {
            send_ai_tool_status(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &prepared.status,
                "rejected",
                Some(&executed.envelope),
                None,
                Some(executed_summary(&executed)),
            )
            .ok();
            return Ok(executed);
        }
        let mut decision = resolve_ai_policy_decision(
            &call.name,
            Some(parsed_args),
            &config.tool_policy,
            config.safety_mode,
            config.profile_id.as_deref(),
        );
        if config.safety_mode == crate::AiPolicySafetyMode::Auto
            && decision.decision == crate::AiPolicyDecisionKind::RequireApproval
            && matches!(
                decision.risk,
                crate::AiActionRisk::Execute
                    | crate::AiActionRisk::Write
                    | crate::AiActionRisk::Interactive
            )
        {
            // Destructive and credential-sensitive actions never enter the LLM
            // classifier; grey-area actions are evaluated in an isolated request
            // with its own prompt_cache_key so main chat caching stays untouched.
            let sanitized_args = sanitize_ai_tool_arguments_for_approval(&call.arguments);
            let cache_key = (call.name.clone(), sanitized_args.clone());
            let cached = auto_classifier_cache
                .as_deref()
                .and_then(|cache| cache.get(&cache_key).copied());
            let auto_allowed = match cached {
                Some(allowed) => allowed,
                None => {
                    let verdict = match crate::auto_policy::classify_auto_mode_action(
                        config,
                        user_goal,
                        &call.name,
                        decision.risk,
                        &sanitized_args,
                        dispatch,
                    )
                    .await
                    {
                        Ok(verdict) => verdict,
                        Err(()) => return Ok(ai_direction_changed_result(call)),
                    };
                    if let (Some(cache), Some(allowed)) = (auto_classifier_cache, verdict) {
                        cache.insert(cache_key, allowed);
                    }
                    verdict.unwrap_or(false)
                }
            };
            if auto_allowed {
                decision.decision = crate::AiPolicyDecisionKind::Allow;
                decision.reason_code = "auto_classifier_allowed".to_string();
                decision.reason_text_key = "ai.tool_use.policy_reason_auto_allowed".to_string();
            }
        }
        let risk = ai_policy_risk_label(decision.risk).to_string();
        let summary = decision.reason_code.clone();
        let policy_ref = decision.reason_code.as_str();
        let rejection = match decision.decision {
            crate::AiPolicyDecisionKind::Deny => {
                if let Some(audit) = audit.as_mut() {
                    audit.authorization(
                        oxideterm_audit::AuditAuthorization::Denied,
                        Some(policy_ref),
                    );
                }
                send_ai_tool_status(
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    &prepared.status,
                    "rejected",
                    None,
                    Some(risk.clone()),
                    Some(summary.clone()),
                )
                .ok();
                Some(pre_execution_rejected_ai_tool_result(
                    call.id.clone(),
                    call.name.clone(),
                    decision.reason_code.clone(),
                    decision.reason_code.clone(),
                ))
            }
            crate::AiPolicyDecisionKind::RequireApproval => {
                if let Some(audit) = audit.as_mut() {
                    audit.authorization(
                        oxideterm_audit::AuditAuthorization::Pending,
                        Some(policy_ref),
                    );
                }
                let (approval_tx, approval_rx) = tokio::sync::oneshot::channel();
                if send_ai_loop_delivery(
                    execution.is_some(),
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    AiStreamDeliveryEvent::ToolApprovalRequested {
                        tool_call_id: call.id.clone(),
                        name: call.name.clone(),
                        arguments: sanitize_ai_tool_arguments_for_approval(&call.arguments),
                        risk: risk.clone(),
                        summary: crate::sanitize_for_ai(&summary),
                        sender: approval_tx,
                    },
                )
                .is_err()
                {
                    if let Some(audit) = audit.as_mut() {
                        audit.authorization(
                            oxideterm_audit::AuditAuthorization::Cancelled,
                            Some(policy_ref),
                        );
                    }
                    return Err(());
                }
                let approved = ai_pending_dispatch(dispatch, async {
                    if let Some(agent) = execution.as_mut() {
                        agent
                            .wait(AgentState::AwaitingApproval, approval_rx)
                            .await
                            .ok()
                            .and_then(Result::ok)
                    } else {
                        approval_rx.await.ok()
                    }
                })
                .await;
                let Ok(Some(approved)) = approved else {
                    if let Some(audit) = audit.as_mut() {
                        audit.authorization(
                            oxideterm_audit::AuditAuthorization::Cancelled,
                            Some(policy_ref),
                        );
                    }
                    return Ok(ai_direction_changed_result(call));
                };
                if !approved {
                    if let Some(audit) = audit.as_mut() {
                        audit.authorization(
                            oxideterm_audit::AuditAuthorization::Denied,
                            Some(policy_ref),
                        );
                    }
                    send_ai_tool_status(
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        &prepared.status,
                        "rejected",
                        None,
                        Some(risk.clone()),
                        Some("Rejected by user.".to_string()),
                    )
                    .ok();
                    Some(pre_execution_rejected_ai_tool_result(
                        call.id.clone(),
                        call.name.clone(),
                        "user_rejected",
                        "Tool call rejected by user.",
                    ))
                } else {
                    None
                }
            }
            crate::AiPolicyDecisionKind::Allow => None,
        };
        let executed_after_policy = rejection.is_none();
        let mut command_summary = None;
        let mut executed = if let Some(rejected) = rejection {
            rejected
        } else {
            let manual = decision.decision == crate::AiPolicyDecisionKind::RequireApproval;
            if let Some(audit) = audit.as_mut() {
                audit.authorization(
                    oxideterm_audit::AuditAuthorization::Approved,
                    Some(policy_ref),
                );
            }
            let reason = if manual {
                "Approved by user."
            } else {
                summary.as_str()
            };
            for status in ["approved", "running"] {
                let _ = send_ai_tool_status(
                    ui_tx,
                    generation,
                    conversation_id,
                    assistant_id,
                    &prepared.status,
                    status,
                    None,
                    Some(risk.clone()),
                    Some(reason.to_owned()),
                );
            }
            // Approval provenance is backend state, never part of model arguments.
            let dangerous_command_approved =
                call.name == "run_command" && decision.risk == crate::AiActionRisk::Destructive;
            if call.name == "run_command" {
                command_summary = Some(serde_json::json!({
                    "command": parsed_args.get("command"),
                    "cwd": parsed_args.get("cwd"),
                }));
            }
            // Only replay-safe reads retain canonical arguments for a retry.
            let execution_args = if prepared.description.retry_safe {
                parsed_args.clone()
            } else {
                prepared.arguments.take().expect("validated tool arguments")
            };
            execute_ai_tool(
                services,
                ui_tx,
                generation,
                tool_session_id,
                conversation_id,
                assistant_id,
                call.id.clone(),
                call.name.clone(),
                execution_args,
                manual,
                dangerous_command_approved,
                execution.as_mut(),
                dispatch.cloned(),
            )
            .await
        };
        if allow_selection && !execution.as_ref().is_some_and(AgentExecution::is_child) {
            executed = resolve_ai_candidate_selection_if_needed(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                call,
                executed,
            )
            .await;
        }
        if executed_after_policy {
            if let Some(args) = command_summary {
                annotate_ai_run_command_execution_result(&mut executed, &args);
            }
            annotate_executed_ai_tool_result_policy(&mut executed, &decision);
        }

        let status = if executed.success {
            "completed"
        } else {
            "error"
        };
        send_ai_tool_status(
            &ui_tx,
            generation,
            &conversation_id,
            &assistant_id,
            &prepared.status,
            status,
            Some(&executed.envelope),
            Some(risk),
            Some(executed_summary(&executed)),
        )
        .ok();
        Ok(executed)
    };
    let audit_result = match request_context {
        Some(context) => context.scope(execute).await,
        None => execute.await,
    };
    if let Some(audit) = audit {
        use oxideterm_audit::{AuditEvidence, AuditOutcome};
        let outcome = match &audit_result {
            Ok(result) if result.success => AuditOutcome::Succeeded,
            Ok(result)
                if matches!(
                    result
                        .envelope
                        .pointer("/error/code")
                        .and_then(serde_json::Value::as_str),
                    Some(
                        "permission_denied"
                            | "approval_rejected"
                            | "agent_scope_denied"
                            | "tool_not_available"
                    )
                ) =>
            {
                AuditOutcome::Denied
            }
            Ok(_) => AuditOutcome::Failed,
            Err(_) => AuditOutcome::Interrupted,
        };
        audit.finish(outcome, AuditEvidence::Protocol, None, None);
    }
    audit_result
}

pub fn ai_direction_changed_result(call: &AiToolCall) -> AiExecutedToolResult {
    pre_execution_rejected_ai_tool_result(
        call.id.clone(),
        call.name.clone(),
        "agent_direction_changed",
        "Task direction changed. This call was not dispatched; reconsider it using the latest user instructions.",
    )
}

pub async fn ai_pending_dispatch<F: std::future::Future>(
    dispatch: Option<&crate::agent::AgentDispatch>,
    future: F,
) -> Result<F::Output, ()> {
    if let Some(guard) = dispatch {
        tokio::select! {
            biased;
            _ = guard.invalidated() => Err(()),
            value = future => Ok(value),
        }
    } else {
        Ok(future.await)
    }
}
