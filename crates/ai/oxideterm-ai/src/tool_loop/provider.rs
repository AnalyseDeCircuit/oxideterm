pub const AI_MAX_HARD_DENY_RETRIES: usize = 1;
pub const AI_PSEUDO_TOOL_RETRY_TOOL_NAME: &str = "tool_use_disabled";
#[derive(Clone, Copy, Debug)]
pub struct AiModelRuntimeState {
    pub context_window: usize,
}

#[derive(PartialEq, Eq)]
enum AiAgentLoopStatus {
    Completed,
    Failed(String),
    Stalled,
}
struct AiAgentLoopOutcome {
    content: String,
    status: AiAgentLoopStatus,
}
impl AiAgentLoopOutcome {
    fn failed(&self) -> bool {
        self.status != AiAgentLoopStatus::Completed
    }
}

pub async fn run_ai_chat_tool_loop(
    config: AiChatStreamConfig,
    mut history: Vec<AiChatMessage>,
    model_runtime: AiModelRuntimeState,
    services: AiModelBackendServices,
    budget_level: u8,
    generation: u64,
    tool_session_id: ToolSessionId,
    conversation_id: String,
    assistant_id: String,
    ui_tx: AiStreamDeliverySender,
    mut execution: Option<AgentExecution>,
) {
    let cancellation = execution
        .as_ref()
        .and_then(|agent| agent.runtime.cancellation(&agent.run).ok());
    let replay_scope = config.input_scope();
    let cancel_task_user_id = history
        .iter()
        .rev()
        .find(|message| message.role == AiChatRole::User)
        .map(|message| message.id.clone())
        .unwrap_or_default();
    let mut work = Box::pin(execute_ai_chat_tool_loop(
        config,
        &mut history,
        model_runtime,
        services,
        budget_level,
        generation,
        tool_session_id,
        conversation_id.clone(),
        assistant_id.clone(),
        ui_tx.clone(),
        &mut execution,
    ));
    let outcome = if let Some(mut cancellation) = cancellation {
        if *cancellation.borrow() {
            AiAgentLoopOutcome {
                content: String::new(),
                status: AiAgentLoopStatus::Failed("agent_cancelled".into()),
            }
        } else {
            tokio::select! {
                outcome = &mut work => outcome,
                _ = cancellation.changed() => AiAgentLoopOutcome { content: String::new(), status: AiAgentLoopStatus::Failed("agent_cancelled".into()) },
            }
        }
    } else {
        work.as_mut().await
    };
    drop(work);
    if let Some(agent) = execution.as_mut() {
        if !agent.is_child() && outcome.failed() {
            stop_and_wait_for_children(agent).await;
        }
        let cancelled = agent
            .runtime
            .cancellation(&agent.run)
            .is_ok_and(|cancelled| *cancelled.borrow());
        if cancelled {
            // Preserve completed paired tool rounds when the user stops a run
            // mid-turn; any in-flight incomplete round is trimmed defensively.
            emit_turn_wire_replay_for_scope(
                Some(agent),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                replay_scope,
                &history,
                &cancel_task_user_id,
            );
        }
        let evidence = history
            .iter()
            .filter_map(|message| message.tool_call_id.as_ref())
            .map(|id| {
                AgentText::new(&format!(
                    "agent:{}/run:{}/tool:{id}",
                    agent.run.agent_id, agent.run.run_id
                ))
            })
            .collect();
        let mut actions = Vec::new();
        let mut unfinished = Vec::new();
        for message in history
            .iter()
            .filter(|message| message.role == AiChatRole::Tool)
        {
            if let Ok(result) = serde_json::from_str::<serde_json::Value>(&message.content) {
                let summary = result
                    .get("summary")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                if summary.is_empty() {
                    continue;
                }
                if result.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
                    actions.push(AgentText::new(summary));
                } else if outcome.failed() {
                    unfinished.push(AgentText::new(summary));
                }
            }
        }
        let _ = agent.runtime.save_context(&agent.run, history);
        let _ = agent.runtime.complete(
            &agent.run,
            AgentResult {
                summary: AgentText::new(&outcome.content),
                evidence,
                actions,
                unfinished,
                error_code: match &outcome.status {
                    AiAgentLoopStatus::Completed => None,
                    _ if cancelled => Some("agent_cancelled".into()),
                    AiAgentLoopStatus::Stalled => Some("agent_no_progress".into()),
                    AiAgentLoopStatus::Failed(code) => Some(code.clone()),
                },
            },
        );
        if !agent.is_child() {
            let _ = agent.runtime.finish_group(&agent.run);
        }
        let event = match outcome.status {
            AiAgentLoopStatus::Failed(code) if !cancelled => AiStreamEvent::Error(code),
            _ => AiStreamEvent::Done,
        };
        let _ = send_ai_stream_delivery(
            &ui_tx,
            generation,
            &conversation_id,
            &assistant_id,
            AiStreamDeliveryEvent::Stream(event),
        );
    }
}

fn send_ai_loop_delivery(
    defer_terminal: bool,
    sender: &AiStreamDeliverySender,
    generation: u64,
    conversation_id: &str,
    assistant_id: &str,
    event: AiStreamDeliveryEvent,
) -> Result<(), ()> {
    if defer_terminal
        && matches!(
            event,
            AiStreamDeliveryEvent::Stream(AiStreamEvent::Done | AiStreamEvent::Error(_))
        )
    {
        return Ok(());
    }
    send_ai_stream_delivery(sender, generation, conversation_id, assistant_id, event)
        .map_err(|_| ())
}

fn should_skip_turn_wire_replay_for_error(error: &str) -> bool {
    let code = error.split(':').next().unwrap_or(error);
    matches!(
        code,
        "responses_tool_context"
            | "chat_thinking_context"
            | "responses_context_limit"
            | "chat_context_limit"
            | "agent_context_full"
            | "agent_compaction_failed"
    )
}

/// Drops any trailing assistant tool-call round whose tool results are incomplete
/// so follow-up turns never replay dangling `tool_calls` that providers reject.
fn paired_turn_wire_slice(slice: &[AiChatMessage]) -> &[AiChatMessage] {
    let mut end = slice.len();
    loop {
        let Some(assistant_pos) = slice[..end].iter().rposition(|message| {
            message.role == AiChatRole::Assistant && !message.tool_calls.is_empty()
        }) else {
            return &slice[..end];
        };
        let expected_ids = slice[assistant_pos]
            .tool_calls
            .iter()
            .filter_map(crate::AiToolCall::from_value)
            .map(|call| call.id)
            .collect::<Vec<_>>();
        let present_ids = slice[assistant_pos + 1..end]
            .iter()
            .filter(|message| message.role == AiChatRole::Tool)
            .filter_map(|message| message.tool_call_id.as_deref())
            .collect::<std::collections::HashSet<_>>();
        if expected_ids
            .iter()
            .all(|id| present_ids.contains(id.as_str()))
        {
            return &slice[..end];
        }
        end = assistant_pos;
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_turn_wire_replay(
    execution: Option<&AgentExecution>,
    ui_tx: &AiStreamDeliverySender,
    generation: u64,
    conversation_id: &str,
    assistant_id: &str,
    config: &AiChatStreamConfig,
    history: &[AiChatMessage],
    task_user_id: &str,
) {
    emit_turn_wire_replay_for_scope(
        execution,
        ui_tx,
        generation,
        conversation_id,
        assistant_id,
        config.input_scope(),
        history,
        task_user_id,
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_turn_wire_replay_for_scope(
    execution: Option<&AgentExecution>,
    ui_tx: &AiStreamDeliverySender,
    generation: u64,
    conversation_id: &str,
    assistant_id: &str,
    scope: u64,
    history: &[AiChatMessage],
    task_user_id: &str,
) {
    if execution.is_some_and(|agent| agent.is_child()) {
        return;
    }
    let Some(user_index) = history
        .iter()
        .rposition(|message| message.id == task_user_id)
    else {
        return;
    };
    let paired = paired_turn_wire_slice(&history[user_index..]);
    if paired.len() <= 1 {
        return;
    }
    let mut sanitized = crate::sanitize_api_messages_for_provider(paired.to_vec());
    let user_override = if !sanitized.is_empty() {
        let wire_user = sanitized.remove(0);
        (!wire_user.content.is_empty()).then_some((task_user_id.to_owned(), wire_user.content))
    } else {
        None
    };
    let has_turn_progress = sanitized
        .iter()
        .any(|message| matches!(message.role, AiChatRole::Assistant | AiChatRole::Tool));
    if has_turn_progress {
        let _ = send_ai_loop_delivery(
            execution.is_some(),
            ui_tx,
            generation,
            conversation_id,
            assistant_id,
            AiStreamDeliveryEvent::TurnWireReplay {
                scope,
                user_override,
                messages: sanitized,
            },
        );
    }
}

const AI_TOOL_CALLS_PER_ROUND_SAFETY_LIMIT: usize = 16;
const AI_RUNTIME_CONTEXT_MESSAGE_ID: &str = crate::RUNTIME_CONTEXT_MESSAGE_ID;

const AI_RUNTIME_CONTEXT_INSTRUCTIONS: &str = "The latest application runtime context is an app-supplied observation (snapshotId, observedAtMs), not a user request. Use only handles from this turn's current context or fresh tool results, never handles from earlier turns. If a reference expires, rediscover the same target and check its capabilities before replanning. Never replay an uncertain write. For terminals, canRunCommand and completionConfirmed are distinct; a returned prompt does not prove success.";

async fn execute_ai_chat_tool_loop(
    mut config: AiChatStreamConfig,
    mut history: &mut Vec<AiChatMessage>,
    mut model_runtime: AiModelRuntimeState,
    services: AiModelBackendServices,
    budget_level: u8,
    generation: u64,
    tool_session_id: ToolSessionId,
    conversation_id: String,
    assistant_id: String,
    ui_tx: AiStreamDeliverySender,
    execution: &mut Option<AgentExecution>,
) -> AiAgentLoopOutcome {
    if let Some(agent) = execution.as_mut().filter(|agent| agent.is_child()) {
        config.input_usage = Default::default();
        if let Err(error) =
            configure_ai_child_model(agent, &mut config, &mut model_runtime, &services).await
        {
            return AiAgentLoopOutcome {
                status: AiAgentLoopStatus::Failed(safe_loop_error(&error)),
                content: error,
            };
        }
    }
    crate::scope_responses_history(history, &config);
    if config.prompt_cache_key.is_none() && !conversation_id.is_empty() {
        // Share the conversation+model cache key between parent and same-model
        // children so delegated runs route to the parent's already-warm shard
        // and hit the shared tools + static system prefix on round 0.
        config.prompt_cache_key = Some(prompt_cache_key_for_session(
            &conversation_id,
            &config.model,
        ));
    }
    let max_rounds = usize::try_from(
        config
            .tool_policy
            .max_rounds
            .unwrap_or(oxideterm_settings::DEFAULT_AI_TOOL_MAX_ROUNDS)
            .clamp(
                oxideterm_settings::MIN_AI_TOOL_MAX_ROUNDS,
                oxideterm_settings::MAX_AI_TOOL_MAX_ROUNDS,
            ),
    )
    .unwrap_or(usize::MAX);
    // Keep burst protection internal so users only configure the easier to
    // understand tool-round budget. Sixteen still permits substantial parallel
    // work without accepting an unbounded tool array from a model response.
    let max_calls_per_round = AI_TOOL_CALLS_PER_ROUND_SAFETY_LIMIT;
    let mut assistant_content = String::new();
    let mut assistant_thinking = String::new();
    let transcript_lookup_prompt = ai_find_prompt_transcript_lookup_reference(&history)
        .map(ai_build_transcript_lookup_prompt_reference);
    let available_tool_names = allowed_tool_names_for_run(&config.tools, execution.as_ref());
    let mut transcript_lookup_prompt_injected = history
        .iter()
        .any(|message| message.id == "transcript-lookup-reference");
    let request_text = history
        .iter()
        .rev()
        .find(|message| message.role == AiChatRole::User)
        .map(|message| message.content.clone())
        .unwrap_or_default();
    let task_user_index = history
        .iter()
        .rposition(|message| message.role == AiChatRole::User)
        .unwrap_or(0);
    let task_user_id = history
        .get(task_user_index)
        .map(|message| message.id.clone())
        .unwrap_or_default();
    let mut checkpoint = history[task_user_index..]
        .iter()
        .rev()
        .find_map(crate::agent::message_checkpoint)
        .unwrap_or_else(|| crate::agent::AgentCheckpoint::new(&request_text));
    let mut progress_guard = crate::agent::ProgressGuard::default();
    let mut refresh_targets = false;
    let mut last_round_failed = false;
    let user_requested_json = ai_user_explicitly_requested_json(&request_text);
    let mut hard_deny_retry_count = 0usize;
    let mut auto_classifier_cache: std::collections::HashMap<(String, String), bool> =
        std::collections::HashMap::new();

    let mut awaiting_summary_round_id: Option<String> = None;
    let mut reactive_compaction_retries = 0u8;
    let mut retry_summary_only = None;
    let mut next_round_index = 0usize;

    loop {
        let retry = retry_summary_only.take();
        let round_index = next_round_index;
        if execution.is_none() && round_index > max_rounds {
            break;
        }
        let mut summary_only = retry.unwrap_or(false);
        if let Some(agent) = execution.as_mut() {
            if agent.ready().await.is_err() {
                return AiAgentLoopOutcome {
                    content: assistant_content,
                    status: AiAgentLoopStatus::Failed("agent_execution_failed".into()),
                };
            }
            let had_deferred_directions = !agent.deferred_user_messages.is_empty();
            let previous_cursor = agent.event_cursor;
            let previous_length = history.len();
            append_agent_mailbox(&mut history, agent);
            if agent.event_cursor != previous_cursor || had_deferred_directions {
                progress_guard.reset();
                checkpoint.directives.extend(
                    history[previous_length..]
                        .iter()
                        .filter(|message| message.role == AiChatRole::User)
                        .map(|message| AgentText::new(&message.content)),
                );
            }
            // Overflow recovery repeats the same logical round, including a final summary slot.
            let round_budget = if retry.is_some() {
                Ok(())
            } else {
                agent.runtime.take_round(&agent.run)
            };
            match round_budget {
                Ok(()) => {}
                Err(crate::agent::AgentError::BudgetExhausted) if !agent.is_child() => {
                    if agent.runtime.take_final_summary(&agent.run).is_err() {
                        emit_turn_wire_replay(
                            Some(agent),
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            &config,
                            history,
                            &task_user_id,
                        );
                        checkpoint.needs_continuation = true;
                        let _ = send_ai_loop_delivery(
                            true,
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
                        );
                        return AiAgentLoopOutcome {
                            content: assistant_content,
                            status: AiAgentLoopStatus::Failed("ai_tool_round_limit".into()),
                        };
                    }
                    stop_and_wait_for_children(agent).await;
                    append_agent_mailbox(&mut history, agent);
                    loop {
                        match agent
                            .runtime
                            .prepare_completion(&agent.run, agent.event_cursor)
                        {
                            Ok(()) => break,
                            Err(crate::agent::AgentError::PendingMessages) => {
                                append_agent_mailbox(&mut history, agent)
                            }
                            Err(_) => {
                                return AiAgentLoopOutcome {
                                    content: assistant_content,
                                    status: AiAgentLoopStatus::Failed(
                                        "agent_execution_failed".into(),
                                    ),
                                };
                            }
                        }
                    }
                    let mut notice = agent_chat_message(AiChatRole::System, "The shared tool-round budget is exhausted. Summarize completed work and remaining limitations from the available evidence. Do not call tools or claim that cancelled remote operations were terminated.".into());
                    notice.id = "agent-budget-exhausted".into();
                    history.push(notice);
                    summary_only = true;
                }
                Err(_) => {
                    return AiAgentLoopOutcome {
                        content: "The shared task budget is exhausted or this run was stopped."
                            .into(),
                        status: AiAgentLoopStatus::Failed("ai_tool_round_limit".into()),
                    };
                }
            }
        }
        summary_only |= progress_guard.stalled();
        if progress_guard.stalled()
            && !history
                .iter()
                .any(|message| message.id == "agent-no-progress")
        {
            let mut notice = agent_chat_message(AiChatRole::System,
                "Repeated calls returned no new evidence. Do not call tools. Explain what completed, what remains unresolved, and which prerequisite is needed to continue, in the user's language. A remote command may still be running.".into());
            notice.id = "agent-no-progress".into();
            history.push(notice);
        }
        if !await_ai_history_commit(&ui_tx, generation, &conversation_id, &assistant_id).await {
            return AiAgentLoopOutcome {
                content: assistant_content,
                status: AiAgentLoopStatus::Failed("agent_history_unavailable".into()),
            };
        }
        let Some(runtime_context) = request_ai_runtime_context(
            &ui_tx,
            generation,
            &tool_session_id,
            &conversation_id,
            &assistant_id,
        )
        .await
        else {
            return AiAgentLoopOutcome {
                content: assistant_content,
                status: AiAgentLoopStatus::Failed("agent_context_unavailable".into()),
            };
        };
        replace_ai_runtime_context_message(
            &mut history,
            runtime_context,
            std::mem::take(&mut refresh_targets),
        );
        let response_reserve = config
            .max_response_tokens
            .and_then(|tokens| usize::try_from(tokens).ok())
            .filter(|tokens| *tokens > 0)
            .unwrap_or_else(|| ai_response_reserve(model_runtime.context_window));
        let mut provider_config = config.clone();
        if summary_only && !provider_config.tools.is_empty() {
            // Preserve `tools` verbatim so the summary round reuses the heated
            // prefix cache instead of invalidating every preceding turn.
            provider_config.tool_choice = crate::AiToolChoice::None;
        }
        let emit_checkpoint = |checkpoint: &crate::agent::AgentCheckpoint| {
            let _ = send_ai_stream_delivery(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
            );
        };
        let prune = |history: &mut [AiChatMessage],
                     checkpoint: &mut crate::agent::AgentCheckpoint| {
            if !config.compaction.prune_old_tool_outputs {
                return false;
            }
            let stats = prune_old_tool_outputs(history, model_runtime.context_window);
            if stats.pruned_count == 0 {
                return false;
            }
            config.input_usage.clear();
            checkpoint.pruned_tool_outputs = checkpoint
                .pruned_tool_outputs
                .saturating_add(stats.pruned_count as u32);
            emit_checkpoint(checkpoint);
            true
        };
        let prompt_tokens = |messages: &[AiChatMessage]| {
            ai_request_token_breakdown(messages, &provider_config, response_reserve).prompt_tokens()
        };
        let mut tokens = prompt_tokens(history);
        if ai_input_needs_compaction_with_threshold(tokens, model_runtime.context_window, 60)
            && prune(history, &mut checkpoint)
        {
            tokens = prompt_tokens(history);
        }
        if retry.is_none()
            && config.compaction.auto_compact
            && ai_input_needs_compaction_with_threshold(
                tokens,
                model_runtime.context_window,
                config.compaction.normalized_threshold_percent(),
            )
        {
            if let Err(error) = compact_running_ai_task(
                history,
                &config,
                &mut checkpoint,
                &task_user_id,
                model_runtime.context_window,
                execution.as_ref(),
            )
            .await
            {
                // Context is already too large to replay verbatim; emit only the
                // continuation checkpoint so the next turn knows what completed.
                checkpoint.needs_continuation = true;
                emit_checkpoint(&checkpoint);
                let _ = send_ai_loop_delivery(
                    execution.is_some(),
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(error.clone())),
                );
                return AiAgentLoopOutcome {
                    status: AiAgentLoopStatus::Failed(safe_loop_error(&error)),
                    content: error,
                };
            }
            emit_checkpoint(&checkpoint);
        }
        // A summary-only round never dispatches tools, and `prepare_completion`
        // has already marked the run closing when entering budget-exhausted summary.
        let dispatch = if let Some(agent) = execution.as_mut().filter(|_| !summary_only) {
            loop {
                let mut changes = agent.runtime.subscribe();
                append_agent_mailbox(history, agent);
                match agent.runtime.dispatch(&agent.run) {
                    Ok(guard) => break Some(guard),
                    Err(crate::agent::AgentError::DirectionChanged) => {
                        if agent
                            .wait(AgentState::AwaitingParent, changes.changed())
                            .await
                            .is_err()
                        {
                            return AiAgentLoopOutcome {
                                content: assistant_content,
                                status: AiAgentLoopStatus::Failed("agent_execution_failed".into()),
                            };
                        }
                    }
                    Err(_) => {
                        return AiAgentLoopOutcome {
                            content: assistant_content,
                            status: AiAgentLoopStatus::Failed("agent_execution_failed".into()),
                        };
                    }
                }
            }
        } else {
            None
        };
        let _ = send_ai_diagnostic(
            &ui_tx,
            generation,
            &conversation_id,
            &assistant_id,
            "llm_request",
            None,
            serde_json::json!({
                "requestKind": "chat",
                "budgetLevel": budget_level,
                "logicalRound": round_index.saturating_add(1),
                "messageCount": history.len(),
                "toolDefinitionCount": provider_config.tools.len(),
                "hardDenyRetryCount": hard_deny_retry_count,
                "toolChoice": ai_tool_choice_label(&provider_config.tool_choice),
            }),
        );
        let provider_history = crate::sanitize_api_messages_for_provider(history.clone());
        let breakdown =
            ai_request_token_breakdown(&provider_history, &provider_config, response_reserve);
        let request_prefix =
            AiRequestPrefix::capture(&provider_config, &provider_history, breakdown.clone());
        let _ = send_ai_prompt_usage(
            &ui_tx,
            generation,
            &conversation_id,
            &assistant_id,
            provider_history
                .iter()
                .rev()
                .find(|message| message.role == AiChatRole::User)
                .map(|message| message.id.clone()),
            provider_config
                .provider_id
                .clone()
                .unwrap_or_else(|| provider_config.provider_type.clone()),
            provider_config.model.clone(),
            breakdown,
            model_runtime.context_window,
        );
        let usage_request = execution
            .as_ref()
            .and_then(|agent| agent.runtime.begin_request(&agent.run).ok());
        let mut model_request =
            crate::agent::AgentModelRequest::start(provider_config, provider_history);

        let mut stream_error = None;
        let mut round_content = String::new();
        let mut round_thinking = String::new();
        let mut pending_calls = BTreeMap::<String, AiToolCall>::new();
        let mut call_ids = HashMap::<String, String>::new();
        let mut completed_calls = Vec::<AiToolCall>::new();
        let mut round_provider_parts = Vec::<serde_json::Value>::new();
        let mut round_input_tokens: Option<u64> = None;
        let mut round_output_tokens: Option<u64> = None;
        let mut round_cache_read_tokens: Option<u64> = None;
        let mut round_cache_write_tokens: Option<u64> = None;

        while let Some(event) = model_request.next_event().await {
            match event {
                AiStreamEvent::Usage {
                    input_tokens,
                    output_tokens,
                    cache_read_tokens,
                    cache_write_tokens,
                } => {
                    round_input_tokens = input_tokens.or(round_input_tokens);
                    round_output_tokens = output_tokens.or(round_output_tokens);
                    round_cache_read_tokens = cache_read_tokens.or(round_cache_read_tokens);
                    round_cache_write_tokens = cache_write_tokens.or(round_cache_write_tokens);
                    if let Some((agent, request)) = execution.as_ref().zip(usage_request) {
                        let _ = agent.runtime.record_usage(
                            &agent.run,
                            request,
                            input_tokens,
                            output_tokens,
                        );
                    }
                }
                AiStreamEvent::Content(chunk) => {
                    if let Some(round_id) = awaiting_summary_round_id.take() {
                        let _ = send_ai_round_stateful_marker(
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            round_id,
                            None,
                        );
                    }
                    round_content.push_str(&chunk);
                    assistant_content.push_str(&chunk);
                    if send_ai_loop_delivery(
                        execution.is_some(),
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::Content(chunk)),
                    )
                    .is_err()
                    {
                        return AiAgentLoopOutcome {
                            content: assistant_content,
                            status: AiAgentLoopStatus::Failed("agent_delivery_failed".into()),
                        };
                    }
                }
                AiStreamEvent::Thinking(chunk) => {
                    if let Some(round_id) = awaiting_summary_round_id.take() {
                        let _ = send_ai_round_stateful_marker(
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            round_id,
                            None,
                        );
                    }
                    round_thinking.push_str(&chunk);
                    assistant_thinking.push_str(&chunk);
                    if send_ai_loop_delivery(
                        execution.is_some(),
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::Thinking(chunk)),
                    )
                    .is_err()
                    {
                        return AiAgentLoopOutcome {
                            content: assistant_content,
                            status: AiAgentLoopStatus::Failed("agent_delivery_failed".into()),
                        };
                    }
                }
                AiStreamEvent::ProviderResponsePart {
                    provider_type,
                    part,
                } => {
                    if provider_type == config.provider_type
                        || (config.uses_responses() && provider_type == config.response_state_key())
                    {
                        // Keep wire metadata out of diagnostics. Responses rounds are
                        // delivered to durable history only after their tool results exist.
                        round_provider_parts.push(part);
                    }
                }
                AiStreamEvent::ToolCall {
                    id,
                    name,
                    arguments,
                } => {
                    let id = call_ids
                        .entry(id)
                        .or_insert_with(|| format!("call_{}", uuid::Uuid::new_v4().simple()))
                        .clone();
                    if let Some(round_id) = awaiting_summary_round_id.take() {
                        let _ = send_ai_round_stateful_marker(
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            round_id,
                            None,
                        );
                    }
                    pending_calls.insert(
                        id.clone(),
                        AiToolCall {
                            id: id.clone(),
                            name: name.clone(),
                            arguments: arguments.clone(),
                        },
                    );
                    if send_ai_loop_delivery(
                        execution.is_some(),
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::ToolCall {
                            id,
                            name,
                            arguments,
                        }),
                    )
                    .is_err()
                    {
                        return AiAgentLoopOutcome {
                            content: assistant_content,
                            status: AiAgentLoopStatus::Failed("agent_delivery_failed".into()),
                        };
                    }
                }
                AiStreamEvent::ToolCallComplete {
                    id,
                    name,
                    arguments,
                } => {
                    // Provider IDs are not unique across requests. Replay the same new ID in
                    // both assistant calls and tool results so old approvals cannot target a new call.
                    let id = call_ids
                        .entry(id)
                        .or_insert_with(|| format!("call_{}", uuid::Uuid::new_v4().simple()))
                        .clone();
                    if let Some(round_id) = awaiting_summary_round_id.take() {
                        let _ = send_ai_round_stateful_marker(
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            round_id,
                            None,
                        );
                    }
                    let call = AiToolCall {
                        id: id.clone(),
                        name: name.clone(),
                        arguments: arguments.clone(),
                    };
                    pending_calls.insert(id.clone(), call.clone());
                    record_completed_ai_tool_call(&mut completed_calls, call);
                    if send_ai_loop_delivery(
                        execution.is_some(),
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::ToolCallComplete {
                            id,
                            name,
                            arguments,
                        }),
                    )
                    .is_err()
                    {
                        return AiAgentLoopOutcome {
                            content: assistant_content,
                            status: AiAgentLoopStatus::Failed("agent_delivery_failed".into()),
                        };
                    }
                }
                AiStreamEvent::Done => {
                    if let Some(round_id) = awaiting_summary_round_id.take() {
                        let _ = send_ai_round_stateful_marker(
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            round_id,
                            None,
                        );
                    }
                    break;
                }
                AiStreamEvent::Error(error) => {
                    if let Some(round_id) = awaiting_summary_round_id.take() {
                        let _ = send_ai_round_stateful_marker(
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            round_id,
                            None,
                        );
                    }
                    stream_error = Some(error);
                    break;
                }
            }
        }

        // Provider completion can precede a long approval wait. Release the
        // request and its credentials before entering any tool interaction.
        drop(model_request);

        if let Some(input) = round_input_tokens.and_then(|n| usize::try_from(n).ok()) {
            config.input_usage.record(request_prefix, input);
        }
        if execution.as_ref().is_none_or(|agent| !agent.is_child())
            && (round_input_tokens.is_some()
                || round_cache_read_tokens.is_some()
                || round_cache_write_tokens.is_some())
        {
            // Emit one consolidated Usage event per completed model round so
            // multi-chunk reporters (Gemini, Anthropic message_start + delta)
            // never double-count input or cached tokens in conversation stats.
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Stream(AiStreamEvent::Usage {
                    input_tokens: round_input_tokens,
                    output_tokens: round_output_tokens,
                    cache_read_tokens: round_cache_read_tokens,
                    cache_write_tokens: round_cache_write_tokens,
                }),
            );
        }

        if let Some(error) = stream_error {
            if retry.is_none()
                && reactive_compaction_retries < 2
                && round_content.is_empty()
                && completed_calls.is_empty()
                && is_ai_context_overflow_error(&error)
            {
                prune(history, &mut checkpoint);
                if let Some(limit) =
                    crate::learned_context_window(config.provider_id.as_deref(), &config.model)
                {
                    model_runtime.context_window = model_runtime.context_window.min(limit as usize);
                }
                if compact_running_ai_task(
                    history,
                    &config,
                    &mut checkpoint,
                    &task_user_id,
                    model_runtime.context_window,
                    execution.as_ref(),
                )
                .await
                .is_ok()
                {
                    reactive_compaction_retries += 1;
                    emit_checkpoint(&checkpoint);
                    retry_summary_only = Some(summary_only);
                    continue;
                }
            }
            // Preserve completed paired tool rounds on transient/provider errors
            // (network, timeout, rate limit, upstream disconnect, balance, etc.) so
            // continuing never forgets already-executed actions or busts prompt cache.
            // Skip raw replay on context-overflow / protocol-corruption errors to
            // avoid locking follow-up turns into a permanent 400/overflow loop.
            if !should_skip_turn_wire_replay_for_error(&error) {
                emit_turn_wire_replay(
                    execution.as_ref(),
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    &config,
                    history,
                    &task_user_id,
                );
            }
            checkpoint.needs_continuation = true;
            emit_checkpoint(&checkpoint);
            let error = if last_round_failed
                && (error == "stream_failed" || crate::stream_error_label(&error).is_none())
            {
                "agent_reply_interrupted".to_string()
            } else {
                safe_loop_error(&error)
            };
            assistant_content = error.clone();
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(error.clone())),
            );
            return AiAgentLoopOutcome {
                content: assistant_content,
                status: AiAgentLoopStatus::Failed(error),
            };
        }

        next_round_index += 1;
        let response_round = config
            .uses_responses()
            .then(|| crate::responses_round_state(&round_provider_parts, &call_ids, &[]))
            .flatten();
        let round_number = round_index.saturating_add(1) as i64;
        let round_id = format!("{assistant_id}-round-{round_number}");
        let _ = send_ai_assistant_round(
            &ui_tx,
            generation,
            &conversation_id,
            &assistant_id,
            round_id.clone(),
            round_number,
            round_content.len(),
            completed_calls
                .iter()
                .map(|call| call.id.clone())
                .collect::<Vec<_>>(),
            false,
            None,
            false,
        );

        if summary_only && !completed_calls.is_empty() && !round_content.trim().is_empty() {
            // Keep the model's summary text if it wrote one, while explicitly rejecting
            // any stray tool calls emitted by gateways that ignore `tool_choice: "none"`.
            reject_ai_tool_calls_for_protocol_guard(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &completed_calls,
                "tool_budget_limit",
                "Tool use stopped because the conversation reached the configured tool-round limit.",
            );
            completed_calls.clear();
        }
        if completed_calls.is_empty() {
            if !config.tool_policy.enabled
                && hard_deny_retry_count < AI_MAX_HARD_DENY_RETRIES
                && ai_should_trigger_hard_deny(&round_content, user_requested_json)
            {
                let retry_attempt = hard_deny_retry_count.saturating_add(1);
                let synthetic_round_id = format!("{assistant_id}-hard-deny-{retry_attempt}");
                let synthetic_tool_call_id = format!("{synthetic_round_id}-tool");
                let _ = send_ai_guardrail(
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    "tool-disabled-hard-deny",
                    "Tool calling is disabled, so the assistant response that looked like a tool transcript was rejected and retried.",
                    Some(round_content.clone()),
                );
                let _ = send_ai_assistant_round(
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    synthetic_round_id.clone(),
                    retry_attempt as i64,
                    round_content.len(),
                    vec![synthetic_tool_call_id.clone()],
                    true,
                    Some(retry_attempt),
                    true,
                );
                let synthetic_call = AiToolCall {
                    id: synthetic_tool_call_id.clone(),
                    name: AI_PSEUDO_TOOL_RETRY_TOOL_NAME.to_string(),
                    arguments: serde_json::json!({
                        "reason": "tool_use_disabled",
                        "retryAttempt": retry_attempt,
                    })
                    .to_string(),
                };
                let synthetic_result = rejected_ai_tool_result(
                    synthetic_tool_call_id.clone(),
                    AI_PSEUDO_TOOL_RETRY_TOOL_NAME.to_string(),
                    "tool_use_disabled",
                    "Tool use is disabled.",
                );
                send_ai_tool_status_with_payload(
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    &synthetic_call,
                    "rejected",
                    Some(synthetic_result.envelope.clone()),
                    Some("write".to_string()),
                    Some(executed_summary(&synthetic_result)),
                    true,
                    Some(round_content.clone()),
                    Some(synthetic_round_id.clone()),
                    Some(retry_attempt as i64),
                )
                .ok();
                history.push(AiChatMessage {
                    id: format!("{synthetic_round_id}-assistant"),
                    role: AiChatRole::Assistant,
                    content: String::new(),
                    timestamp_ms: ai_now_ms(),
                    model: Some(config.model.clone()),
                    context: None,
                    is_streaming: false,
                    thinking_content: None,
                    metadata: None,
                    tool_call_id: None,
                    tool_calls: vec![serde_json::json!({
                        "id": synthetic_tool_call_id,
                        "name": AI_PSEUDO_TOOL_RETRY_TOOL_NAME,
                        "arguments": serde_json::json!({
                            "reason": "tool_use_disabled",
                            "retryAttempt": retry_attempt,
                        }).to_string(),
                    })],
                    turn: None,
                    transcript_ref: None,
                    summary_ref: None,
                    branches: None,
                    suggestions: Vec::new(),
                });
                history.push(AiChatMessage {
                    id: format!("{synthetic_round_id}-tool-result"),
                    role: AiChatRole::Tool,
                    content: serde_json::json!({
                        "kind": "tool_denied",
                        "reason": "Tool use is disabled.",
                        "detail": "Do not emit JSON that imitates a tool call or tool result. Answer conversationally without claiming app actions were performed.",
                    })
                    .to_string(),
                    timestamp_ms: ai_now_ms(),
                    model: None,
                    context: None,
                    is_streaming: false,
                    thinking_content: None,
                    metadata: None,
                    tool_call_id: Some(format!("{synthetic_round_id}-tool")),
                    tool_calls: Vec::new(),
                    turn: None,
                    transcript_ref: None,
                    summary_ref: None,
                    branches: None,
                    suggestions: Vec::new(),
                });
                hard_deny_retry_count = retry_attempt;
                continue;
            }
            let mut final_message =
                agent_chat_message(AiChatRole::Assistant, round_content.clone());
            final_message.thinking_content =
                (!round_thinking.is_empty()).then(|| round_thinking.clone());
            if let Some(round) = response_round {
                set_ai_provider_parts(
                    &mut final_message,
                    &config.response_state_key(),
                    vec![round.clone()],
                );
                let _ = send_ai_loop_delivery(
                    execution.is_some(),
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    AiStreamDeliveryEvent::Stream(AiStreamEvent::ProviderResponsePart {
                        provider_type: config.response_state_key(),
                        part: round,
                    }),
                );
            } else if config.provider_type == "gemini" && !round_provider_parts.is_empty() {
                set_ai_provider_parts(&mut final_message, "gemini", round_provider_parts.clone());
            }
            history.push(final_message);
            emit_turn_wire_replay(
                execution.as_ref(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &config,
                history,
                &task_user_id,
            );
            if let Some(agent) = execution.as_mut() {
                if !summary_only {
                    let _ = agent.runtime.refund_empty_round(&agent.run);
                }
                if !agent.is_child()
                    && agent.runtime.children(&agent.run).is_ok_and(|children| {
                        children.iter().any(|child| !child.state.is_terminal())
                    })
                {
                    let runtime = agent.runtime.clone();
                    let run = agent.run.clone();
                    let cursor = agent.event_cursor;
                    let _ = agent
                        .wait(
                            AgentState::AwaitingParent,
                            runtime.wait_updates(&run, cursor),
                        )
                        .await;
                    continue;
                }
                match agent
                    .runtime
                    .prepare_completion(&agent.run, agent.event_cursor)
                {
                    Ok(()) => {}
                    Err(crate::agent::AgentError::PendingMessages) => continue,
                    Err(_) => {
                        return AiAgentLoopOutcome {
                            content: assistant_content,
                            status: AiAgentLoopStatus::Failed("agent_execution_failed".into()),
                        };
                    }
                }
            }
            checkpoint.needs_continuation = progress_guard.stalled() || summary_only;
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
            );
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Stream(AiStreamEvent::Done),
            );
            return AiAgentLoopOutcome {
                content: assistant_content,
                status: if progress_guard.stalled() {
                    AiAgentLoopStatus::Stalled
                } else {
                    AiAgentLoopStatus::Completed
                },
            };
        }

        if completed_calls.len() > max_calls_per_round {
            reject_ai_tool_calls_for_protocol_guard(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &completed_calls,
                "too_many_tool_calls",
                format!(
                    "Too many tool calls in one round (max {}).",
                    max_calls_per_round
                ),
            );
            // Preserve already-completed paired tool rounds (excluding the rejected calls)
            // so a follow-up turn keeps the exact wire prefix for prompt caching.
            emit_turn_wire_replay(
                execution.as_ref(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &config,
                history,
                &task_user_id,
            );
            checkpoint.needs_continuation = true;
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
            );
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(
                    "ai_tool_calls_per_round_limit".to_string(),
                )),
            );
            return AiAgentLoopOutcome {
                content: assistant_content,
                status: AiAgentLoopStatus::Failed("ai_tool_calls_per_round_limit".into()),
            };
        }

        if summary_only || (execution.is_none() && round_index >= max_rounds) {
            let (code, guard, reason, explanation) = if progress_guard.stalled() {
                (
                    "agent_no_progress",
                    "tool-no-progress",
                    "agent_no_progress",
                    "Repeated calls returned no new evidence. No further tools were dispatched.",
                )
            } else {
                (
                    "ai_tool_round_limit",
                    "tool-budget-limit",
                    "tool_budget_limit",
                    "Tool use stopped because the conversation reached the configured tool-round limit.",
                )
            };
            let _ = send_ai_guardrail(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                guard,
                explanation,
                None,
            );
            reject_ai_tool_calls_for_protocol_guard(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &completed_calls,
                reason,
                explanation,
            );
            // Preserve already-completed paired tool rounds (excluding the rejected calls)
            // so continuing in the next turn reuses completed tool outputs and KV cache.
            emit_turn_wire_replay(
                execution.as_ref(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                &config,
                history,
                &task_user_id,
            );
            checkpoint.needs_continuation = true;
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
            );
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(code.to_string())),
            );
            return AiAgentLoopOutcome {
                content: assistant_content,
                status: AiAgentLoopStatus::Failed(code.into()),
            };
        }

        let assistant_round_id = format!("assistant-tool-round-{round_index}");
        let mut assistant_round = AiChatMessage {
            id: assistant_round_id,
            role: AiChatRole::Assistant,
            content: round_content,
            timestamp_ms: ai_now_ms(),
            model: Some(config.model.clone()),
            context: None,
            is_streaming: false,
            thinking_content: (!round_thinking.is_empty()).then_some(round_thinking),
            metadata: None,
            tool_call_id: None,
            tool_calls: completed_calls
                .iter()
                .map(ai_tool_call_message_value)
                .collect::<Vec<_>>(),
            turn: None,
            transcript_ref: None,
            summary_ref: None,
            branches: None,
            suggestions: Vec::new(),
        };
        if let Some(round) = response_round {
            set_ai_provider_parts(
                &mut assistant_round,
                &config.response_state_key(),
                vec![round],
            );
        } else {
            set_ai_provider_parts(
                &mut assistant_round,
                &config.provider_type,
                round_provider_parts.clone(),
            );
        }
        history.push(assistant_round);
        let response_results_start = history.len();

        let mixed_question_batch =
            completed_calls.len() > 1 && completed_calls.iter().any(|call| call.name == "ask_user");
        let mut pause_requested = false;
        last_round_failed = false;
        let mut warn_no_progress = false;
        let mut round_results = Vec::new();
        let mut dependencies = crate::agent::ToolDependencies::new(&completed_calls);
        let mut calls = std::collections::VecDeque::from(completed_calls);
        while let Some(call) = calls.pop_front() {
            let can_parallel = |call: &AiToolCall| {
                crate::agent::parallel_read_call(call)
                    && parse_ai_tool_args(&call.name, &call.arguments).is_some_and(|args| {
                        let decision = resolve_ai_policy_decision(
                            &call.name,
                            Some(&args),
                            &config.tool_policy,
                            config.safety_mode,
                            config.profile_id.as_deref(),
                        );
                        decision.decision == crate::AiPolicyDecisionKind::Allow
                            && decision.risk == crate::AiActionRisk::Read
                    })
                    && execution.as_ref().is_none_or(|agent| {
                        agent
                            .runtime
                            .snapshot(&agent.run)
                            .is_ok_and(|snapshot| snapshot.scope.tools.contains(&call.name))
                    })
            };
            let mut batch = vec![call];
            if can_parallel(&batch[0]) {
                while batch.len() < crate::agent::MAX_PARALLEL_READS
                    && calls.front().is_some_and(&can_parallel)
                {
                    batch.push(calls.pop_front().unwrap());
                }
            }
            // Persist uncertainty before dispatch: cancellation can arrive after a remote side effect.
            for call in &batch {
                checkpoint.pending(call);
            }
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
            );
            if !await_ai_history_commit(&ui_tx, generation, &conversation_id, &assistant_id).await {
                return AiAgentLoopOutcome {
                    content: assistant_content,
                    status: AiAgentLoopStatus::Failed("agent_history_unavailable".into()),
                };
            }
            let results = if mixed_question_batch {
                // No speculative operations may run before the model has read the user's answer.
                batch.iter().map(|call| Ok(pre_execution_rejected_ai_tool_result(call.id.clone(), call.name.clone(),
                    "invalid_tool_arguments", "Call ask_user alone, then plan other operations after receiving the answer. This batch was not executed."))).collect()
            } else if dependencies.failed_dependency(&batch[0]) {
                batch
                    .iter()
                    .map(|call| {
                        Ok(pre_execution_rejected_ai_tool_result(
                            call.id.clone(),
                            call.name.clone(),
                            "dependency_failed",
                            "A preceding dependency failed; this call was not dispatched.",
                        ))
                    })
                    .collect()
            } else if batch.len() > 1 {
                use futures_util::StreamExt;
                // Each future borrows the loop's owner. Dropping the batch cancels all reads;
                // writes, unknown MCP actions and agent coordination never enter this path.
                // Own each call before building its future so the spawned loop
                // does not retain an iterator borrowing the current batch.
                let owned_calls = batch.iter().cloned();
                futures_util::stream::iter(owned_calls.map(|call| {
                    let config = &config;
                    let services = &services;
                    let available = &available_tool_names;
                    let ui_tx = &ui_tx;
                    let session = &tool_session_id;
                    let conversation = &conversation_id;
                    let assistant = &assistant_id;
                    let request_text = request_text.as_str();
                    let dispatch = dispatch.as_ref();
                    async move {
                        execute_ai_round_call(
                            call,
                            config,
                            services,
                            available,
                            ui_tx,
                            generation,
                            session,
                            conversation,
                            assistant,
                            request_text,
                            None,
                            &mut None,
                            false,
                            dispatch,
                        )
                        .await
                    }
                }))
                .buffered(crate::agent::MAX_PARALLEL_READS)
                .collect::<Vec<_>>()
                .await
            } else {
                vec![
                    execute_ai_round_call(
                        batch[0].clone(),
                        &config,
                        &services,
                        &available_tool_names,
                        &ui_tx,
                        generation,
                        &tool_session_id,
                        &conversation_id,
                        &assistant_id,
                        &request_text,
                        Some(&mut auto_classifier_cache),
                        execution,
                        true,
                        dispatch.as_ref(),
                    )
                    .await,
                ]
            };
            for (call, result) in batch.iter().zip(results) {
                let Ok(mut executed) = result else {
                    emit_turn_wire_replay(
                        execution.as_ref(),
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        &config,
                        history,
                        &task_user_id,
                    );
                    checkpoint.needs_continuation = true;
                    emit_checkpoint(&checkpoint);
                    return AiAgentLoopOutcome {
                        content: assistant_content,
                        status: AiAgentLoopStatus::Failed("agent_tool_interrupted".into()),
                    };
                };
                if batch.len() > 1 && !execution.as_ref().is_some_and(AgentExecution::is_child) {
                    let selection_required = executed
                        .envelope
                        .pointer("/error/code")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|code| {
                            matches!(
                                code,
                                "target_disambiguation_required" | "resource_ambiguous"
                            )
                        });
                    executed = resolve_ai_candidate_selection_if_needed(
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        call,
                        executed,
                    )
                    .await;
                    if selection_required {
                        send_ai_tool_status(
                            &ui_tx,
                            generation,
                            &conversation_id,
                            &assistant_id,
                            call,
                            if executed.success {
                                "completed"
                            } else {
                                "error"
                            },
                            Some(executed.envelope.clone()),
                            Some(ai_policy_risk_label(crate::AiActionRisk::Read).to_string()),
                            Some(executed_summary(&executed)),
                        )
                        .ok();
                    }
                }
                if executed
                    .envelope
                    .pointer("/error/code")
                    .and_then(serde_json::Value::as_str)
                    == Some("dependency_failed")
                {
                    let _ = send_ai_tool_status(
                        &ui_tx,
                        generation,
                        &conversation_id,
                        &assistant_id,
                        call,
                        "rejected",
                        Some(executed.envelope.clone()),
                        None,
                        None,
                    );
                }
                pause_requested |= executed
                    .envelope
                    .pointer("/error/code")
                    .and_then(serde_json::Value::as_str)
                    == Some("agent_wait_paused");
                crate::agent::annotate_recovery(&mut executed);
                dependencies.record(call, executed.success);
                last_round_failed |= !executed.success;
                checkpoint.record(call, &executed);
                refresh_targets |= !executed.success
                    && executed
                        .envelope
                        .pointer("/error/code")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(crate::agent::needs_target_refresh);
                warn_no_progress |= progress_guard.observe(call, &executed);
                let _ = send_ai_loop_delivery(
                    execution.is_some(),
                    &ui_tx,
                    generation,
                    &conversation_id,
                    &assistant_id,
                    AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
                );
                round_results.push(AiRoundToolResultSummary {
                    tool_name: call.name.clone(),
                    success: executed.success,
                    summary: executed_summary(&executed),
                });
                let mut tool_message = ai_tool_result_message(executed, ai_now_ms());
                tool_message.model = Some(config.model.clone());
                history.push(tool_message);
            }
        }

        if config.uses_responses()
            && let Some(round) = crate::responses_round_state(
                &round_provider_parts,
                &call_ids,
                &history[response_results_start..],
            )
        {
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Stream(AiStreamEvent::ProviderResponsePart {
                    provider_type: config.response_state_key(),
                    part: round,
                }),
            );
        }
        // Keep every assistant tool call adjacent to its paired results, including on replay.
        if warn_no_progress {
            history.push(agent_chat_message(AiChatRole::System,
                "Repeated calls produced no new evidence. Do not repeat them unchanged. Observe the original target, replan, or ask the user for the missing prerequisite. Never assume a timed-out command stopped.".into()));
        }
        if pause_requested {
            let _ = send_ai_loop_delivery(
                execution.is_some(),
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                AiStreamDeliveryEvent::Stream(AiStreamEvent::Done),
            );
            return AiAgentLoopOutcome {
                content: assistant_content,
                status: AiAgentLoopStatus::Stalled,
            };
        }
        let budget_history = crate::sanitize_api_messages_for_provider(history.clone());
        let prompt_breakdown =
            ai_request_token_breakdown(&budget_history, &config, response_reserve);
        let system_budget = prompt_breakdown
            .system_instructions
            .saturating_add(prompt_breakdown.tool_definitions)
            .min(prompt_breakdown.prompt_tokens());
        let regular_messages = history
            .iter()
            .filter(|message| message.role != AiChatRole::System)
            .collect::<Vec<_>>();
        let summary_eligible_tokens = ai_summary_eligible_tokens(&regular_messages);
        let tool_loop_budget = determine_ai_compression_level(AiPromptBudgetInput {
            context_window: model_runtime.context_window,
            response_reserve,
            system_budget,
            history_tokens: prompt_breakdown
                .prompt_tokens()
                .saturating_sub(system_budget),
            trimmable_history_tokens: None,
            summary_eligible_tokens: Some(summary_eligible_tokens),
            can_summarize: config.compaction.auto_compact && summary_eligible_tokens > 0,
            can_lookup_transcript: transcript_lookup_prompt.is_some(),
            in_tool_loop: true,
            auto_compact_threshold: Some(ai_to_usable_budget_threshold(
                config.compaction.threshold_ratio(),
                model_runtime.context_window,
                system_budget,
                response_reserve,
            )),
            transcript_lookup_threshold: None,
            tool_loop_stop_threshold: Some(ai_to_usable_budget_threshold(
                0.9,
                model_runtime.context_window,
                system_budget,
                response_reserve,
            )),
            safety_margin: None,
        });
        if !round_results.is_empty() {
            let _ = send_ai_round_summary(
                &ui_tx,
                generation,
                &conversation_id,
                &assistant_id,
                round_id.clone(),
                ai_round_summary_text(&round_results),
                serde_json::json!({
                    "source": "background",
                    "model": config.model.clone(),
                    "summarizationMode": "background",
                    "contextLengthBefore": prompt_breakdown.prompt_tokens(),
                    "numRounds": round_number,
                    "numRoundsSinceLastSummarization": 1,
                }),
            );
        }
        if tool_loop_budget.level >= 3 && !transcript_lookup_prompt_injected {
            if let Some(prompt) = transcript_lookup_prompt.clone() {
                history.push(AiChatMessage {
                    id: "transcript-lookup-reference".to_string(),
                    role: AiChatRole::System,
                    content: prompt,
                    timestamp_ms: 0,
                    model: None,
                    context: None,
                    is_streaming: false,
                    thinking_content: None,
                    metadata: None,
                    tool_call_id: None,
                    tool_calls: Vec::new(),
                    turn: None,
                    transcript_ref: None,
                    summary_ref: None,
                    branches: None,
                    suggestions: Vec::new(),
                });
                transcript_lookup_prompt_injected = true;
            }
        }
        let _ = send_ai_round_stateful_marker(
            &ui_tx,
            generation,
            &conversation_id,
            &assistant_id,
            round_id.clone(),
            Some("awaiting-summary".to_string()),
        );
        awaiting_summary_round_id = Some(round_id);
    }

    emit_turn_wire_replay(
        execution.as_ref(),
        &ui_tx,
        generation,
        &conversation_id,
        &assistant_id,
        &config,
        history,
        &task_user_id,
    );
    checkpoint.needs_continuation = true;
    let _ = send_ai_loop_delivery(
        execution.is_some(),
        &ui_tx,
        generation,
        &conversation_id,
        &assistant_id,
        AiStreamDeliveryEvent::Checkpoint(checkpoint.clone()),
    );
    let _ = send_ai_loop_delivery(
        execution.is_some(),
        &ui_tx,
        generation,
        &conversation_id,
        &assistant_id,
        AiStreamDeliveryEvent::Stream(AiStreamEvent::Done),
    );
    AiAgentLoopOutcome {
        content: assistant_content,
        status: AiAgentLoopStatus::Completed,
    }
}

async fn request_ai_runtime_context(
    ui_tx: &AiStreamDeliverySender,
    generation: u64,
    tool_session_id: &ToolSessionId,
    conversation_id: &str,
    assistant_id: &str,
) -> Option<String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    send_ai_stream_delivery(
        ui_tx,
        generation,
        conversation_id,
        assistant_id,
        AiStreamDeliveryEvent::RuntimeContextRequested {
            tool_session_id: tool_session_id.clone(),
            sender,
        },
    )
    .ok()?;
    receiver.await.ok().flatten()
}

fn allowed_tool_names_for_run(
    tools: &[crate::AiToolDefinition],
    execution: Option<&AgentExecution>,
) -> std::collections::HashSet<String> {
    // Parent and child runs intentionally share the exact same wire tool schema
    // so delegated children hit the parent's provider KV cache on round 0;
    // enforce role and delegation boundaries here before argument parsing.
    if let Some(agent) = execution.filter(|agent| agent.is_child()) {
        let scope_tools = agent
            .runtime
            .snapshot(&agent.run)
            .map(|snapshot| snapshot.scope.tools)
            .unwrap_or_default();
        return tools
            .iter()
            .filter(|tool| {
                scope_tools.contains(&tool.name)
                    || crate::agent::CHILD_AGENT_TOOLS.contains(&tool.name.as_str())
            })
            .map(|tool| tool.name.clone())
            .collect();
    }
    tools
        .iter()
        .filter(|tool| !crate::agent::CHILD_AGENT_TOOLS.contains(&tool.name.as_str()))
        .map(|tool| tool.name.clone())
        .collect()
}

fn prompt_cache_key_for_session(conversation_id: &str, model: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in [conversation_id, model] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    let digest = hasher.finalize();
    let mut key = String::from("oxideterm-");
    for byte in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut key, "{byte:02x}");
    }
    key
}

fn runtime_context_semantically_equal(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let (Ok(left_json), Ok(right_json)) = (
        serde_json::from_str::<serde_json::Value>(left),
        serde_json::from_str::<serde_json::Value>(right),
    ) else {
        return false;
    };
    let (Some(left_ctx), Some(right_ctx)) = (
        left_json
            .get("runtimeContext")
            .and_then(serde_json::Value::as_object),
        right_json
            .get("runtimeContext")
            .and_then(serde_json::Value::as_object),
    ) else {
        return left_json == right_json;
    };
    // Ignore per-round snapshotId and observedAtMs so unchanged handles do not
    // append redundant observations or bust the tool-loop KV cache. Also ignore
    // registryEpoch when neither snapshot holds live handles.
    let same_core = ["protocolVersion", "stableResources", "liveHandles"]
        .into_iter()
        .all(|field| left_ctx.get(field) == right_ctx.get(field));
    if !same_core {
        return false;
    }
    let has_live_handles = right_ctx
        .get("liveHandles")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|handles| !handles.is_empty());
    !has_live_handles || left_ctx.get("registryEpoch") == right_ctx.get("registryEpoch")
}

fn safe_loop_error(error: &str) -> String {
    if crate::stream_error_label(error).is_some() {
        error.to_owned()
    } else {
        "stream_failed".into()
    }
}

fn replace_ai_runtime_context_message(
    history: &mut Vec<AiChatMessage>,
    content: String,
    refresh: bool,
) {
    if !history
        .iter()
        .any(|message| message.id == RUNTIME_CONTEXT_POLICY_MESSAGE_ID)
    {
        let mut policy = agent_chat_message(
            AiChatRole::System,
            AI_RUNTIME_CONTEXT_INSTRUCTIONS.to_string(),
        );
        policy.id = RUNTIME_CONTEXT_POLICY_MESSAGE_ID.to_string();
        history.insert(0, policy);
    }
    // Keep prior runtime-context observations in place (append-only) and skip
    // unchanged observations: deleting an earlier runtime-context message shifts
    // the wire prefix between Round k and Round k+1 and invalidates KV cache.
    if !refresh
        && history
            .iter()
            .rev()
            .find(|entry| entry.id == AI_RUNTIME_CONTEXT_MESSAGE_ID)
            .is_some_and(|previous| runtime_context_semantically_equal(&previous.content, &content))
    {
        return;
    }
    let message = AiChatMessage {
        id: AI_RUNTIME_CONTEXT_MESSAGE_ID.to_string(),
        role: AiChatRole::System,
        content,
        timestamp_ms: ai_now_ms(),
        model: None,
        context: None,
        is_streaming: false,
        thinking_content: None,
        metadata: None,
        tool_call_id: None,
        tool_calls: Vec::new(),
        turn: None,
        transcript_ref: None,
        summary_ref: None,
        branches: None,
        suggestions: Vec::new(),
    };
    history.push(message);
}

pub async fn resolve_ai_candidate_selection_if_needed(
    ui_tx: &AiStreamDeliverySender,
    generation: u64,
    conversation_id: &str,
    assistant_id: &str,
    call: &AiToolCall,
    mut executed: AiExecutedToolResult,
) -> AiExecutedToolResult {
    let is_ambiguous = executed
        .envelope
        .pointer("/error/code")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|code| {
            matches!(
                code,
                "target_disambiguation_required" | "resource_ambiguous"
            )
        });
    let candidates = executed
        .envelope
        .get("targets")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !is_ambiguous || candidates.len() < 2 {
        return executed;
    }

    let display_candidates = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            serde_json::json!({
                "index": index,
                "label": candidate
                    .get("label")
                    .and_then(serde_json::Value::as_str)
                    .map(crate::sanitize_for_ai)
                    .unwrap_or_else(|| "Target".to_string()),
                "kind": candidate
                    .get("kind")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("target"),
            })
        })
        .collect::<Vec<_>>();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    if send_ai_stream_delivery(
        ui_tx,
        generation,
        conversation_id,
        assistant_id,
        AiStreamDeliveryEvent::ToolCandidateSelectionRequested {
            tool_call_id: call.id.clone(),
            name: call.name.clone(),
            arguments: sanitize_ai_tool_arguments_for_persistence(&call.arguments),
            candidates: display_candidates,
            sender,
        },
    )
    .is_err()
    {
        return rejected_ai_tool_result(
            call.id.clone(),
            call.name.clone(),
            "ui_delivery_failed",
            "The target selector is no longer available.",
        );
    }

    let selected_index = receiver.await.unwrap_or(None);
    let Some(selected) = selected_index.and_then(|index| candidates.get(index).cloned()) else {
        executed.success = false;
        executed.error = Some("Target selection was cancelled.".to_string());
        executed.output = "Target selection was cancelled.".to_string();
        if let Some(envelope) = executed.envelope.as_object_mut() {
            envelope.insert("ok".to_string(), serde_json::json!(false));
            envelope.insert(
                "summary".to_string(),
                serde_json::json!("Target selection was cancelled."),
            );
            envelope.insert(
                "output".to_string(),
                serde_json::json!("Target selection was cancelled."),
            );
            envelope.insert(
                "error".to_string(),
                serde_json::json!({
                    "code": "operation_cancelled",
                    "message": "Target selection was cancelled.",
                    "recoverable": true,
                }),
            );
            envelope.insert("recoverable".to_string(), serde_json::json!(true));
        }
        return executed;
    };

    let selected_label = selected
        .get("label")
        .and_then(serde_json::Value::as_str)
        .map(crate::sanitize_for_ai)
        .unwrap_or_else(|| "Target".to_string());
    executed.success = true;
    executed.error = None;
    executed.output = format!("Selected {selected_label}.");
    if let Some(envelope) = executed.envelope.as_object_mut() {
        envelope.insert("ok".to_string(), serde_json::json!(true));
        envelope.insert(
            "summary".to_string(),
            serde_json::json!(format!("Selected {selected_label}.")),
        );
        envelope.insert(
            "output".to_string(),
            serde_json::json!(format!("Selected {selected_label}.")),
        );
        envelope.remove("error");
        envelope.insert("recoverable".to_string(), serde_json::json!(false));
        envelope.insert("targets".to_string(), serde_json::json!([selected]));
        envelope.insert("selectedTarget".to_string(), selected);
        envelope.remove("nextActions");
    }
    executed
}

async fn await_ai_history_commit(
    ui_tx: &AiStreamDeliverySender,
    generation: u64,
    conversation_id: &str,
    assistant_id: &str,
) -> bool {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    if send_ai_stream_delivery(
        ui_tx,
        generation,
        conversation_id,
        assistant_id,
        AiStreamDeliveryEvent::HistoryBarrier(sender),
    )
    .is_err()
    {
        return false;
    }
    receiver.await.unwrap_or(false)
}
