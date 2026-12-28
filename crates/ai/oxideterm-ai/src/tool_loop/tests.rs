mod agent_loop_tests {
    use super::*;
    use crate::agent::AgentModel;
    use serde_json::{Value, json};
    use std::{sync::Arc, time::Duration};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn services(path: &std::path::Path) -> AiModelBackendServices {
        let keys = crate::AiProviderKeyStore::new();
        AiModelBackendServices {
            turn_safety: None,
            rag_store: Arc::new(crate::RagStore::new(path).unwrap()),
            ai_mcp_registry: crate::McpRegistry::new(keys.clone()),
            ai_key_store: keys,
            ai_providers: vec![],
            ai_embedding_config: None,
            agent_model_limits: HashMap::new(),
        }
    }

    #[tokio::test]
    async fn child_provider_switch_drops_parent_headers() {
        let temp = tempfile::tempdir().unwrap();
        let mut services = services(temp.path());
        services.ai_key_store = crate::key_store::tests::cached_provider_store("child");
        services.ai_providers.push(json!({
            "id":"child", "type":"ollama", "models":["queued-model"]
        }));
        let mut config = loop_test_chat_config();
        config.custom_header_names = vec!["X-Tenant-Id".into()];
        config.custom_headers = Some(crate::SharedAiProviderHeaders::new(vec![(
            "X-Tenant-Id".into(),
            zeroize::Zeroizing::new("parent-only".into()),
        )]));
        services.agent_model_limits.insert(
            ("child".into(), config.model.clone()),
            (8192, None, "auto".into()),
        );
        let runtime = crate::agent::AgentRuntime::new(2);
        let parent = runtime.create_group(
            "conversation".into(),
            AgentModel {
                provider_id: config.provider_id.clone().unwrap(),
                model: config.model.clone(),
            },
            Default::default(),
            8,
        );
        let child = runtime
            .delegate(
                &parent,
                crate::agent::AgentText::new("Inspect"),
                crate::agent::AgentText::new("Review the configuration"),
                Default::default(),
                Some(AgentModel {
                    provider_id: "child".into(),
                    model: config.model.clone(),
                }),
            )
            .unwrap();
        let mut agent = AgentExecution::new(runtime, child, Default::default()).unwrap();
        let mut state = AiModelRuntimeState {
            context_window: 4096,
        };
        configure_ai_child_model(&mut agent, &mut config, &mut state, &services)
            .await
            .unwrap();
        assert_eq!(config.provider_id.as_deref(), Some("child"));
        assert!(config.custom_header_names.is_empty());
        assert!(config.custom_headers.is_none());
    }

    async fn model_server(
        responses: Vec<(u16, Value)>,
    ) -> (String, tokio::task::JoinHandle<Vec<Value>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, response) in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    headers.push(socket.read_u8().await.unwrap());
                }
                let headers = String::from_utf8(headers).unwrap();
                assert_eq!(headers.lines().next(), Some("POST /v1/responses HTTP/1.1"));
                let length: usize = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|value| value.trim().parse().unwrap())
                    })
                    .unwrap();
                let mut body = vec![0; length];
                socket.read_exact(&mut body).await.unwrap();
                requests.push(serde_json::from_slice(&body).unwrap());
                let body = response.to_string();
                socket.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            }
            requests
        });
        (url, task)
    }

    fn call(id: &str, name: &str, args: Value) -> Value {
        json!({"type":"function_call","id":format!("fc_{id}"),"call_id":id,"name":name,"arguments":args.to_string()})
    }

    fn completed(output: Value) -> Value {
        json!({"status":"completed","output":output})
    }

    fn executed(id: String, name: String, summary: &str) -> AiExecutedToolResult {
        AiExecutedToolResult {
            images: Vec::new(),
            tool_call_id: id,
            tool_name: name.clone(),
            success: true,
            output: summary.into(),
            error: None,
            duration_ms: 1,
            envelope: json!({"ok":true,"summary":summary,"output":summary,"meta":{"toolName":name}}),
        }
    }

    #[tokio::test]
    async fn ui_tool_delivery_preserves_audit_request_identity() {
        use oxideterm_audit::{AuditContext, AuditKeyProvider, AuditService, AuditSource};
        use zeroize::Zeroizing;

        struct Keys;
        impl AuditKeyProvider for Keys {
            fn load(&self, _: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                Ok(Zeroizing::new(vec![31; 32]))
            }
            fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                self.load(id)
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let audit =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let mut context = AuditContext::new(audit.client(), AuditSource::Ai);
        context.parent_id = Some("originating-tool-operation".into());
        context.agent_id = Some(Zeroizing::new("request-agent".into()));
        let (sender, receiver) = AiStreamDeliverySender::channel();
        let host = std::thread::spawn(move || {
            let delivery = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            let AiStreamDeliveryEvent::ToolExecutionRequested {
                audit_context,
                tool_call_id,
                name,
                sender,
                ..
            } = delivery.event
            else {
                panic!("expected a UI tool request");
            };
            let delivered =
                audit_context.expect("request lost its audit context at the UI boundary");
            assert_eq!(delivered.source, AuditSource::Ai);
            assert_eq!(
                delivered.parent_id.as_deref(),
                Some("originating-tool-operation")
            );
            assert_eq!(
                delivered.agent_id.as_deref().map(String::as_str),
                Some("request-agent")
            );
            sender
                .send(executed(tool_call_id, name, "accepted"))
                .unwrap();
        });
        let result = context
            .scope(execute_ai_tool_uncoordinated(
                &services(directory.path()),
                &sender,
                1,
                &ToolSessionId::new(),
                "conversation",
                "assistant",
                "background-create".into(),
                "create_background_task".into(),
                json!({}),
                ToolDispatchSafety {
                    turn: None,
                    mode: crate::AiPolicySafetyMode::Bypass,
                    risk: crate::AiActionRisk::Write,
                    manual: false,
                },
                vec![],
                None,
            ))
            .await;
        host.join().unwrap();
        assert_eq!(result.tool_call_id, "background-create");
        assert_eq!(result.output, "accepted");
    }

    #[tokio::test]
    async fn user_question_resumes_the_same_responses_call_with_the_answer() {
        let (url, server) = model_server(vec![
            (200, completed(json!([call("mixed-question", "ask_user", json!({"question":"Which environment?"})),
                call("premature-command","run_command",json!({"command":"exit 0"}))]))),
            (200, completed(json!([call("question-wire", "ask_user", json!({"question":"Which environment?","options":["Staging","Production"]}))]))),
            (200, completed(json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Using staging."}]}]))),
        ]).await;
        let mut config = loop_test_chat_config();
        config.api_protocol = crate::AiApiProtocol::Responses;
        config.base_url = url;
        config.tool_policy.enabled = true;
        config.tools = crate::agent::agent_tool_definitions(false)
            .into_iter()
            .filter(|tool| tool.name == "ask_user")
            .collect();
        config.tools.extend(
            crate::orchestrator_tool_definitions()
                .into_iter()
                .filter(|tool| tool.name == "run_command"),
        );
        let runtime = crate::agent::AgentRuntime::new(1);
        let run = runtime.create_group(
            "conversation".into(),
            AgentModel {
                provider_id: "provider".into(),
                model: config.model.clone(),
            },
            crate::agent::AgentScope::default(),
            8,
        );
        let execution = AgentExecution::new(
            runtime,
            run,
            crate::agent::AgentResourceCoordinator::default(),
        )
        .unwrap();
        let (sender, receiver) = AiStreamDeliverySender::channel();
        let host = std::thread::spawn(move || {
            let mut asked = false;
            let mut final_text = String::new();
            while let Ok(delivery) = receiver.recv_timeout(Duration::from_secs(5)) {
                match delivery.event {
                    AiStreamDeliveryEvent::HistoryBarrier(sender) => {
                        let _ = sender.send(true);
                    }
                    AiStreamDeliveryEvent::RuntimeContextRequested { sender, .. } => {
                        sender.send(Some("Test runtime".into())).unwrap();
                    }
                    AiStreamDeliveryEvent::UserQuestionRequested { call, sender, .. } => {
                        assert!(!asked, "a pending question must not poll or repeat");
                        asked = true;
                        assert_eq!(
                            serde_json::from_str::<Value>(&call.arguments).unwrap()["question"],
                            "Which environment?"
                        );
                        sender
                            .send(zeroize::Zeroizing::new("Staging, read only".into()))
                            .unwrap();
                    }
                    AiStreamDeliveryEvent::ToolExecutionRequested { .. } => {
                        panic!("question reached a side-effect executor")
                    }
                    AiStreamDeliveryEvent::Stream(AiStreamEvent::Content(text)) => {
                        final_text.push_str(&text)
                    }
                    _ => {}
                }
            }
            assert!(asked);
            assert_eq!(final_text, "Using staging.");
        });
        let temp = tempfile::tempdir().unwrap();
        tokio::time::timeout(
            Duration::from_secs(10),
            run_ai_chat_tool_loop(
                config,
                vec![agent_chat_message(
                    AiChatRole::User,
                    "Inspect the deployment".into(),
                )],
                AiModelRuntimeState {
                    context_window: 128000,
                },
                services(temp.path()),
                1,
                1,
                ToolSessionId::new(),
                "conversation".into(),
                "assistant".into(),
                sender,
                Some(execution),
            ),
        )
        .await
        .unwrap();
        host.join().unwrap();
        let requests = server.await.unwrap();
        let output = requests[2]["input"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| {
                item["type"] == "function_call_output" && item["call_id"] == "question-wire"
            })
            .unwrap();
        assert_eq!(output["call_id"], "question-wire");
        let answer: Value = serde_json::from_str(output["output"].as_str().unwrap()).unwrap();
        let response: Value = serde_json::from_str(answer["output"].as_str().unwrap()).unwrap();
        assert_eq!(response["answer"], "Staging, read only");
    }

    #[tokio::test]
    async fn user_question_wait_is_cancelled_by_steering_or_stopping() {
        for steer in [true, false] {
            let runtime = crate::agent::AgentRuntime::new(1);
            let run = runtime.create_group(
                "conversation".into(),
                AgentModel {
                    provider_id: "provider".into(),
                    model: "model".into(),
                },
                crate::agent::AgentScope::default(),
                8,
            );
            let dispatch = runtime.dispatch(&run).unwrap();
            let agent = AgentExecution::new(
                runtime.clone(),
                run.clone(),
                crate::agent::AgentResourceCoordinator::default(),
            )
            .unwrap();
            let (ui, receiver) = AiStreamDeliverySender::channel();
            let (question_tx, question_rx) = tokio::sync::oneshot::channel();
            let host = std::thread::spawn(move || {
                while let Ok(delivery) = receiver.recv_timeout(Duration::from_secs(5)) {
                    if let AiStreamDeliveryEvent::UserQuestionRequested { sender, .. } =
                        delivery.event
                    {
                        question_tx.send(sender).unwrap();
                        break;
                    }
                }
            });
            let task = tokio::spawn(async move {
                let mut execution = Some(agent);
                execute_ai_agent_coordination(
                    &mut execution,
                    &ui,
                    1,
                    &ToolSessionId::new(),
                    "conversation",
                    "assistant",
                    &RoundCall::new(AiToolCall {
                        id: "question".into(),
                        name: "ask_user".into(),
                        arguments: json!({"question":"Which host?"}).to_string(),
                    }),
                    Some(&dispatch),
                )
                .await
            });
            let answer_sender = question_rx.await.unwrap();
            assert_eq!(
                runtime.snapshot(&run).unwrap().state,
                AgentState::AwaitingUser
            );
            assert!(!task.is_finished());
            if steer {
                runtime
                    .send(
                        &run,
                        &run,
                        AgentMessageKind::UserSupplement,
                        AgentText::new("Cancel this approach"),
                    )
                    .unwrap();
            } else {
                runtime.cancel_group(&run).unwrap();
            }
            let result = tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                result
                    .envelope
                    .pointer("/error/code")
                    .and_then(Value::as_str),
                Some(if steer {
                    "agent_direction_changed"
                } else {
                    "operation_cancelled"
                })
            );
            assert!(
                answer_sender
                    .send(zeroize::Zeroizing::new("Late answer".into()))
                    .is_err()
            );
            host.join().unwrap();
        }
    }

    #[tokio::test]
    async fn agent_wait_preserves_user_direction_as_user_history() {
        let runtime = crate::agent::AgentRuntime::new(2);
        let run = runtime.create_group(
            "conversation".into(),
            crate::agent::AgentModel {
                provider_id: "provider".into(),
                model: "model".into(),
            },
            crate::agent::AgentScope::default(),
            8,
        );
        let mut execution = Some(
            AgentExecution::new(
                runtime.clone(),
                run.clone(),
                crate::agent::AgentResourceCoordinator::default(),
            )
            .unwrap(),
        );
        runtime
            .send(
                &run,
                &run,
                AgentMessageKind::UserSupplement,
                AgentText::new("Only inspect; do not modify files"),
            )
            .unwrap();
        let (sender, _receiver) = AiStreamDeliverySender::channel();
        let result = execute_ai_agent_coordination(
            &mut execution,
            &sender,
            1,
            &ToolSessionId::new(),
            "conversation",
            "assistant",
            &RoundCall::new(AiToolCall {
                id: "wait".into(),
                name: "wait_agents".into(),
                arguments: "{}".into(),
            }),
            None,
        )
        .await;
        assert!(result.success, "{}", result.output);
        let mut history = Vec::new();
        append_agent_mailbox(&mut history, execution.as_mut().unwrap());
        assert_eq!(
            history
                .iter()
                .map(|message| (message.role, message.content.as_str()))
                .collect::<Vec<_>>(),
            vec![(AiChatRole::User, "Only inspect; do not modify files")]
        );
        append_agent_mailbox(&mut history, execution.as_mut().unwrap());
        assert_eq!(
            history
                .iter()
                .map(|message| message.content.as_str())
                .collect::<Vec<_>>(),
            vec!["Only inspect; do not modify files"]
        );
    }

    #[tokio::test]
    async fn steering_revokes_pending_approval_before_a_command_can_dispatch() {
        let runtime = crate::agent::AgentRuntime::new(2);
        let run = runtime.create_group(
            "conversation".into(),
            crate::agent::AgentModel {
                provider_id: "provider".into(),
                model: "model".into(),
            },
            crate::agent::AgentScope::default(),
            8,
        );
        let dispatch = runtime.dispatch(&run).unwrap();
        let (sender, receiver) = AiStreamDeliverySender::channel();
        let runtime_sender = runtime.clone();
        let target = run.clone();
        let host = std::thread::spawn(move || {
            loop {
                match receiver.recv_timeout(Duration::from_secs(5)).unwrap().event {
                    AiStreamDeliveryEvent::ToolPreflightRequested { sender, .. } => {
                        sender.send(None).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolApprovalRequested { sender, .. } => {
                        runtime_sender
                            .send(
                                &target,
                                &target,
                                AgentMessageKind::UserSupplement,
                                AgentText::new("Only inspect; do not change files"),
                            )
                            .unwrap();
                        let _ = sender.send(true);
                    }
                    AiStreamDeliveryEvent::ToolExecutionRequested { .. } => {
                        panic!("old command dispatched after steering")
                    }
                    AiStreamDeliveryEvent::ToolStatus { status, .. } if status == "rejected" => {
                        break;
                    }
                    _ => {}
                }
            }
        });
        let mut config = loop_test_chat_config();
        config.tool_policy.enabled = true;
        let call=AiToolCall { id:"write".into(),name:"run_command".into(),arguments:serde_json::json!({"command":"touch /tmp/result","handle_id":"rt_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}).to_string() };
        let temp = tempfile::tempdir().unwrap();
        let result = execute_ai_round_call(
            &mut RoundCall::new(call),
            &config,
            &services(temp.path()),
            &std::collections::HashSet::from(["run_command".into()]),
            &sender,
            1,
            &ToolSessionId::new(),
            "conversation",
            "assistant",
            "",
            None,
            &mut None,
            true,
            Some(&dispatch),
        )
        .await
        .unwrap();
        assert_eq!(
            result
                .envelope
                .pointer("/error/code")
                .and_then(serde_json::Value::as_str),
            Some("agent_direction_changed")
        );
        host.join().unwrap();
    }

    #[tokio::test]
    async fn safety_mode_changes_apply_between_calls_and_before_dispatch() {
        use crate::AiPolicySafetyMode::{Auto, Default, ReadOnly};
        let temp = tempfile::tempdir().unwrap();
        let mut services = services(temp.path());
        let control = TurnSafetyControl::new(Default);
        services.turn_safety = Some(control.subscribe());
        let (tx, rx) = AiStreamDeliverySender::channel();
        let host = std::thread::spawn(move || {
            let mut approvals = Vec::new();
            let mut dispatched = Vec::new();
            let mut barriers = 0;
            while let Ok(delivery) = rx.recv_timeout(Duration::from_secs(5)) {
                match delivery.event {
                    AiStreamDeliveryEvent::ToolPreflightRequested { sender, .. } => {
                        sender.send(None).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolApprovalRequested {
                        tool_call_id,
                        sender,
                        ..
                    } => {
                        match tool_call_id.as_str() {
                            "first" => control.set(Auto),
                            "pending" => control.set(ReadOnly),
                            _ => panic!("unexpected approval for {tool_call_id}"),
                        }
                        approvals.push(tool_call_id);
                        sender.send(true).unwrap();
                    }
                    AiStreamDeliveryEvent::HistoryBarrier(sender) => {
                        barriers += 1;
                        if barriers == 3 {
                            control.set(ReadOnly);
                        }
                        sender.send(true).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolExecutionRequested {
                        tool_call_id,
                        name,
                        safety,
                        sender,
                        ..
                    } => {
                        assert_eq!(safety.manually_approved(), tool_call_id == "first");
                        if tool_call_id == "auto" {
                            control.set(Default);
                        }
                        dispatched.push(tool_call_id.clone());
                        sender.send(executed(tool_call_id, name, "ok")).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolStatus {
                        tool_call_id,
                        status,
                        ..
                    } if tool_call_id == "pending" && status == "rejected" => control.set(Auto),
                    _ => {}
                }
            }
            assert_eq!(approvals, ["first", "pending"]);
            assert_eq!(dispatched, ["first", "auto"]);
            assert_eq!(barriers, 3);
        });
        let mut config = loop_test_chat_config();
        config.tool_policy.enabled = true;
        let session = ToolSessionId::new();
        for id in ["first", "auto", "pending", "waiting"] {
            let command = if id == "pending" {
                "touch example"
            } else {
                "ls -la"
            };
            let call = AiToolCall {
                id: id.into(),
                name: "run_command".into(),
                arguments:
                    json!({"command":command,"handle_id":"rt_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"})
                        .to_string(),
            };
            let result = execute_ai_round_call(
                &mut RoundCall::new(call),
                &config,
                &services,
                &std::collections::HashSet::from(["run_command".into()]),
                &tx,
                1,
                &session,
                "conversation",
                "assistant",
                "",
                None,
                &mut None,
                true,
                None,
            )
            .await
            .unwrap();
            if matches!(id, "first" | "auto") {
                assert!(result.success, "{id}");
            } else {
                assert_eq!(
                    result.envelope["error"]["code"], "read_only_mode_denied",
                    "{id}"
                );
            }
        }
        drop(tx);
        host.join().unwrap();
    }

    #[tokio::test]
    async fn parallel_reads_preserve_write_order_and_retry_never_reexecutes_tools() {
        let handle = "rt_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let first = completed(json!([
            call(
                "wire-a",
                "read_resource",
                json!({"resource":"file","path":"/a","handle_id":handle})
            ),
            call(
                "wire-b",
                "read_resource",
                json!({"resource":"file","path":"/b","handle_id":handle})
            ),
            call(
                "wire-write",
                "run_command",
                json!({"command":"touch /tmp/result","handle_id":handle})
            )
        ]));
        let last = completed(
            json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Finished"}]}]),
        );
        let notes = completed(
            json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Files read; result created."}]}]),
        );
        let (url, server) = model_server(vec![
            (200, first),
            (413, json!({})),
            (200, notes),
            (503, json!({})),
            (200, last),
        ])
        .await;
        let mut config = loop_test_chat_config();
        config.api_protocol = crate::AiApiProtocol::Responses;
        config.base_url = url;
        config.tool_policy.enabled = true;
        config.tool_policy.max_rounds = Some(1);
        config.tools = crate::orchestrator_tool_definitions()
            .into_iter()
            .filter(|tool| matches!(tool.name.as_str(), "read_resource" | "run_command"))
            .collect();
        let temp = tempfile::tempdir().unwrap();
        let (sender, receiver) = AiStreamDeliverySender::channel();
        let host = std::thread::spawn(move || {
            let mut pending = Vec::new();
            let mut reads_completed = 0;
            let mut writes = 0;
            let mut checkpoint = None;
            let mut answer = String::new();
            loop {
                let event = receiver.recv_timeout(Duration::from_secs(5)).unwrap().event;
                match event {
                    AiStreamDeliveryEvent::RuntimeContextRequested { sender, .. } => {
                        sender.send(Some("Test runtime".into())).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolPreflightRequested { sender, .. } => {
                        sender.send(None).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolExecutionRequested {
                        sender,
                        tool_call_id,
                        name,
                        args,
                        ..
                    } if name == "read_resource" => {
                        pending.push((
                            sender,
                            tool_call_id,
                            name,
                            args["path"].as_str().unwrap().to_owned(),
                        ));
                        // Neither request can complete until both have reached the real loop's executor boundary.
                        if pending.len() == 2 {
                            // Preflight awaits may reorder arrivals; complete in reverse model order deliberately.
                            pending.sort_by(|left, right| left.3.cmp(&right.3));
                            assert_eq!(
                                pending
                                    .iter()
                                    .map(|item| item.3.as_str())
                                    .collect::<Vec<_>>(),
                                vec!["/a", "/b"]
                            );
                            for (sender, id, name, path) in pending.drain(..).rev() {
                                sender
                                    .send(executed(id, name, &format!("Read {path}")))
                                    .unwrap();
                                reads_completed += 1;
                            }
                        }
                    }
                    AiStreamDeliveryEvent::ToolApprovalRequested { sender, .. } => {
                        assert_eq!(reads_completed, 2);
                        sender.send(true).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolExecutionRequested {
                        sender,
                        tool_call_id,
                        name,
                        ..
                    } => {
                        assert_eq!(name, "run_command");
                        assert_eq!(reads_completed, 2);
                        writes += 1;
                        sender
                            .send(executed(tool_call_id, name, "Created result"))
                            .unwrap();
                    }
                    AiStreamDeliveryEvent::HistoryBarrier(sender) => {
                        let _ = sender.send(true);
                    }
                    AiStreamDeliveryEvent::Checkpoint(value) => checkpoint = Some(value),
                    AiStreamDeliveryEvent::Stream(AiStreamEvent::Content(text)) => {
                        answer.push_str(&text)
                    }
                    AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(error)) => {
                        panic!("unexpected error {error}")
                    }
                    AiStreamDeliveryEvent::Stream(AiStreamEvent::Done) => break,
                    _ => {}
                }
            }
            let checkpoint = checkpoint.unwrap();
            assert_eq!(checkpoint.compaction_count, 1);
            assert!(
                checkpoint.last_compacted_after_tokens.unwrap()
                    < checkpoint.last_compacted_before_tokens.unwrap()
            );
            assert_eq!(
                checkpoint
                    .actions
                    .iter()
                    .map(|action| action.summary.as_str())
                    .collect::<Vec<_>>(),
                vec!["Read /a", "Read /b", "Created result"]
            );
            assert!(!checkpoint.needs_continuation);
            assert_eq!(writes, 1);
            assert_eq!(answer, "Finished");
        });
        let history = vec![
            agent_chat_message(AiChatRole::User, "Earlier investigation".into()),
            agent_chat_message(AiChatRole::Assistant, "older evidence ".repeat(1000)),
            agent_chat_message(
                AiChatRole::User,
                "Read both files, then create the result".into(),
            ),
        ];
        tokio::time::timeout(
            Duration::from_secs(10),
            run_ai_chat_tool_loop(
                config,
                history,
                AiModelRuntimeState {
                    context_window: 128000,
                },
                services(temp.path()),
                1,
                1,
                ToolSessionId::new(),
                "conversation".into(),
                "assistant".into(),
                sender,
                None,
            ),
        )
        .await
        .unwrap();
        host.join().unwrap();
        let requests = server.await.unwrap();
        let outputs=requests[3]["input"].as_array().unwrap().iter().filter(|item|item["type"]=="function_call_output")
            .map(|item|(item["call_id"].as_str().unwrap(),serde_json::from_str::<Value>(item["output"].as_str().unwrap()).unwrap()["summary"].as_str().unwrap().to_owned())).collect::<Vec<_>>();
        assert_eq!(
            outputs,
            vec![
                ("wire-a", "Read /a".into()),
                ("wire-b", "Read /b".into()),
                ("wire-write", "Created result".into())
            ]
        );
        assert_eq!(requests[3], requests[4]);
    }
    #[tokio::test]
    async fn rolling_summary_carries_the_first_finding_and_sends_images_only_at_the_end() {
        let replies = ["Port 9000 is occupied.", "Check the service on port 9000."]
            .map(|text| (200, completed(json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}]))));
        let (url, server) = model_server(replies.into()).await;
        let mut config = loop_test_chat_config();
        config.api_protocol = crate::AiApiProtocol::Responses;
        config.base_url = url;
        config.tools = crate::orchestrator_tool_definitions();
        config.tool_choice = crate::AiToolChoice::Required;
        let mut source =
            agent_chat_message(AiChatRole::User, format!("{}最后一步", "界".repeat(550)));
        let image = crate::AiImageAttachment::new(
            "port.png".into(),
            "image/png".into(),
            8,
            8,
            b"image",
            b"thumb",
        )
        .unwrap();
        crate::set_message_images(&mut source, vec![image]);
        let outcome =
            run_ai_compaction_summary(config, vec![source], 1400, Some("Keep port numbers".into()))
                .await;
        assert_eq!(outcome, ("Check the service on port 9000.".into(), false));
        let requests = server.await.unwrap();
        let first = requests[0]["input"][1]["content"].as_str().unwrap();
        assert!(first.contains("Focus instructions: Keep port numbers"));
        let last = &requests[1]["input"][1]["content"];
        let text = last[0]["text"].as_str().unwrap();
        assert!(text.contains("[Previous Summary]: Port 9000 is occupied."));
        assert!(text.contains("最后一步"));
        assert_eq!(last[1]["type"], "input_image");
        for request in requests {
            assert_eq!(request["max_output_tokens"], 512);
            assert_eq!(request.get("tools"), None);
        }
    }

    #[tokio::test]
    async fn running_compaction_keeps_middle_evidence_and_does_not_replace_history_on_failure() {
        for success in [true, false] {
            let mut response = completed(
                json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Verified: port 9000 is occupied. Pending: choose another port; do not restart the database."}]}]),
            );
            if !success {
                response["status"] = json!("incomplete");
                response["incomplete_details"] = json!({"reason":"max_output_tokens"});
            }
            let (url, server) = model_server(vec![(200, response)]).await;
            let mut config = loop_test_chat_config();
            config.api_protocol = crate::AiApiProtocol::Responses;
            config.base_url = url;
            let mut task = agent_chat_message(
                AiChatRole::User,
                "Fix deployment without restarting the database".into(),
            );
            task.id = "task".into();
            let mut old = agent_chat_message(
                AiChatRole::Assistant,
                format!(
                    "{}\nMIDDLE EVIDENCE: port 9000 is occupied\n{}",
                    "x".repeat(8000),
                    "z".repeat(8000)
                ),
            );
            old.id = "old".into();
            let mut live = agent_chat_message(AiChatRole::Assistant, String::new());
            live.id = "live".into();
            live.tool_calls = vec![json!({"id":"call","name":"read_resource","arguments":"{}"})];
            let mut result =
                agent_chat_message(AiChatRole::Tool, "Read current configuration".into());
            result.id = "result".into();
            result.tool_call_id = Some("call".into());
            let mut history = vec![task, old, live, result];
            let mut checkpoint = crate::agent::AgentCheckpoint::new("Fix deployment");
            checkpoint.working_notes = AgentText::new("previous notes");
            let outcome =
                compact_running_ai_task(&mut history, &config, &mut checkpoint, "task", 8000, None)
                    .await;
            if success {
                outcome.unwrap();
                assert_eq!(
                    history
                        .iter()
                        .map(|message| message.id.as_str())
                        .collect::<Vec<_>>(),
                    vec!["agent-checkpoint", "task", "live", "result"]
                );
                assert!(history[0].content.contains("port 9000 is occupied"));
                assert_eq!(
                    history[1].content,
                    "Fix deployment without restarting the database"
                );
                assert_eq!(history[3].tool_call_id.as_deref(), Some("call"));
            } else {
                assert_eq!(outcome, Err("agent_compaction_failed".into()));
                assert_eq!(
                    history
                        .iter()
                        .map(|message| message.id.as_str())
                        .collect::<Vec<_>>(),
                    vec!["task", "old", "live", "result"]
                );
                assert_eq!(checkpoint.working_notes.as_str(), "previous notes");
            }
            let requests = server.await.unwrap();
            assert!(
                requests[0]["input"][0]["content"]
                    .as_str()
                    .unwrap()
                    .contains("MIDDLE EVIDENCE: port 9000 is occupied")
            );
            assert_eq!(requests[0].get("tools"), None);
            assert_eq!(requests[0]["max_output_tokens"], 250);
        }
    }

    #[tokio::test]
    async fn cancelling_the_loop_drops_all_pending_read_replies() {
        let first = completed(json!([
            call(
                "a",
                "read_resource",
                json!({"resource":"file","path":"/a","handle_id":"rt_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"})
            ),
            call(
                "b",
                "read_resource",
                json!({"resource":"file","path":"/b","handle_id":"rt_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"})
            )
        ]));
        let (url, server) = model_server(vec![(200, first)]).await;
        let mut config = loop_test_chat_config();
        config.api_protocol = crate::AiApiProtocol::Responses;
        config.base_url = url;
        config.tool_policy.enabled = true;
        config.tools = crate::orchestrator_tool_definitions()
            .into_iter()
            .filter(|tool| tool.name == "read_resource")
            .collect();
        let temp = tempfile::tempdir().unwrap();
        let backend = services(temp.path());
        let (sender, receiver) = AiStreamDeliverySender::channel();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (released, release) = std::sync::mpsc::channel();
        let host = std::thread::spawn(move || {
            let mut pending = Vec::new();
            let mut checkpoint = None;
            while pending.len() < 2 {
                match receiver.recv_timeout(Duration::from_secs(5)).unwrap().event {
                    AiStreamDeliveryEvent::RuntimeContextRequested { sender, .. } => {
                        sender.send(Some("runtime".into())).unwrap();
                    }
                    AiStreamDeliveryEvent::HistoryBarrier(sender) => {
                        let _ = sender.send(true);
                    }
                    AiStreamDeliveryEvent::Checkpoint(value) => checkpoint = Some(value),
                    AiStreamDeliveryEvent::ToolPreflightRequested { sender, .. } => {
                        sender.send(None).unwrap();
                    }
                    AiStreamDeliveryEvent::ToolExecutionRequested { sender, name, .. } => {
                        assert_eq!(name, "read_resource");
                        pending.push(sender);
                    }
                    AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(error)) => {
                        panic!("unexpected {error}")
                    }
                    _ => {}
                }
            }
            let checkpoint = checkpoint.expect("checkpoint precedes tool dispatch");
            assert_eq!(
                checkpoint
                    .actions
                    .iter()
                    .map(|action| (action.tool.as_str(), action.error_code.as_deref()))
                    .collect::<Vec<_>>(),
                vec![
                    ("read_resource", Some("outcome_unknown")),
                    ("read_resource", Some("outcome_unknown"))
                ]
            );
            assert!(checkpoint.needs_continuation);
            started.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(pending.iter().all(tokio::sync::oneshot::Sender::is_closed));
        });
        let task = tokio::spawn(run_ai_chat_tool_loop(
            config,
            vec![agent_chat_message(
                AiChatRole::User,
                "Read both files".into(),
            )],
            AiModelRuntimeState {
                context_window: 128000,
            },
            backend,
            1,
            1,
            ToolSessionId::new(),
            "conversation".into(),
            "assistant".into(),
            sender,
            None,
        ));
        tokio::time::timeout(Duration::from_secs(5), ready)
            .await
            .unwrap()
            .unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        released.send(()).unwrap();
        host.join().unwrap();
        assert_eq!(server.await.unwrap().len(), 1);
    }

    #[test]
    fn shared_agent_prefix_enforces_role_tools_and_keeps_mailbox_out_of_system() {
        let runtime = crate::agent::AgentRuntime::new(2);
        let parent_scope = crate::agent::AgentScope {
            targets: std::collections::HashSet::new(),
            tools: ["run_command", "read_resource"]
                .into_iter()
                .map(str::to_owned)
                .collect::<std::collections::BTreeSet<_>>(),
        };
        let parent_run = runtime.create_group(
            "conv-cache".into(),
            AgentModel {
                provider_id: "provider".into(),
                model: "gpt-6".into(),
            },
            parent_scope,
            8,
        );
        let child_scope = crate::agent::AgentScope {
            targets: std::collections::HashSet::new(),
            tools: ["read_resource"]
                .into_iter()
                .map(str::to_owned)
                .collect::<std::collections::BTreeSet<_>>(),
        };
        let child_run = runtime
            .delegate(
                &parent_run,
                crate::agent::AgentText::new("Inspect config"),
                crate::agent::AgentText::new("Read /etc/hosts"),
                child_scope,
                None,
            )
            .unwrap();
        let resources = crate::agent::AgentResourceCoordinator::default();
        let mut parent_exec =
            AgentExecution::new(runtime.clone(), parent_run.clone(), resources.clone()).unwrap();
        let child_exec =
            AgentExecution::new(runtime.clone(), child_run.clone(), resources).unwrap();

        let mut shared_tools = crate::orchestrator_tool_definitions()
            .into_iter()
            .filter(|tool| matches!(tool.name.as_str(), "run_command" | "read_resource"))
            .collect::<Vec<_>>();
        shared_tools.extend(crate::agent::agent_tool_definitions(false));
        shared_tools.extend(crate::agent::agent_tool_definitions(true));

        let parent_allowed = allowed_tool_names_for_run(&shared_tools, Some(&parent_exec));
        assert!(parent_allowed.contains("run_command"));
        assert!(parent_allowed.contains("delegate_task"));
        assert!(!parent_allowed.contains("report_progress"));
        assert!(!parent_allowed.contains("ask_parent"));

        let child_allowed = allowed_tool_names_for_run(&shared_tools, Some(&child_exec));
        assert!(child_allowed.contains("read_resource"));
        assert!(child_allowed.contains("report_progress"));
        assert!(child_allowed.contains("ask_parent"));
        assert!(!child_allowed.contains("run_command"));
        assert!(!child_allowed.contains("delegate_task"));
        assert!(!child_allowed.contains("ask_user"));

        let mut base = agent_chat_message(AiChatRole::System, "Static base rules".into());
        base.id = "base-system".into();
        base.timestamp_ms = 0;
        let mut history = vec![
            base,
            agent_chat_message(AiChatRole::User, "Check nodes".into()),
        ];
        let mut config = loop_test_chat_config();
        config.model = "gemini-4".into();
        config.tools = shared_tools;

        let initial_gemini_system =
            crate::streaming::gemini_chat_body(&config, &history)["system_instruction"].clone();
        let initial_openai_system =
            crate::streaming::openai_chat_messages(&config, &history)[0].clone();

        let _res1 = runtime
            .register_resource(
                &parent_run,
                crate::agent::OwnedResourceKind::TerminalCommand,
                crate::agent::AgentText::new("job-1"),
            )
            .unwrap();
        runtime
            .send(
                &child_run,
                &parent_run,
                AgentMessageKind::Question,
                crate::agent::AgentText::new("Need path?"),
            )
            .unwrap();
        runtime
            .complete(
                &child_run,
                crate::agent::AgentResult {
                    summary: crate::agent::AgentText::new("Done"),
                    evidence: Vec::new(),
                    actions: Vec::new(),
                    unfinished: Vec::new(),
                    error_code: None,
                },
            )
            .unwrap();
        append_agent_mailbox(&mut history, &mut parent_exec);
        let first_len = history.len();
        // Repeated poll with unchanged resources must not append duplicate observations.
        append_agent_mailbox(&mut history, &mut parent_exec);
        assert_eq!(history.len(), first_len);

        // New resource appends rather than deleting prior observations.
        let _res2 = runtime
            .register_resource(
                &parent_run,
                crate::agent::OwnedResourceKind::TerminalCommand,
                crate::agent::AgentText::new("job-2"),
            )
            .unwrap();
        append_agent_mailbox(&mut history, &mut parent_exec);
        assert_eq!(
            history
                .iter()
                .filter(|message| message.id == "agent-owned-resources")
                .count(),
            2
        );
        assert!(history.iter().any(|m| m.id == "agent-communication"));
        assert!(history.iter().any(|m| m.id == "agent-child-result"));

        let updated_gemini = crate::streaming::gemini_chat_body(&config, &history);
        let updated_openai = crate::streaming::openai_chat_messages(&config, &history);
        assert_eq!(updated_gemini["system_instruction"], initial_gemini_system);
        assert_eq!(updated_openai[0], initial_openai_system);
        assert!(
            updated_openai[1..]
                .iter()
                .all(|msg| msg["role"] != "system")
        );
    }

    #[tokio::test]
    async fn tool_round_limit_emits_allowlisted_error_and_preserves_replay_prefix() {
        assert_eq!(
            crate::stream_error_label("ai_tool_round_limit"),
            Some("settings_view.ai.tool_round_limit")
        );
        assert_eq!(
            crate::stream_error_label("ai_tool_calls_per_round_limit"),
            Some("settings_view.ai.tool_calls_per_round_limit")
        );

        let handle = "rt_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        for with_agent_execution in [false, true] {
            let round0 = completed(json!([call(
                "c1",
                "read_resource",
                json!({"resource":"file","path":"/a","handle_id":handle})
            )]));
            // Model requests another tool even after hitting the configured round budget.
            let round1 = completed(json!([call(
                "c2",
                "read_resource",
                json!({"resource":"file","path":"/b","handle_id":handle})
            )]));
            let (url, server) = model_server(vec![(200, round0), (200, round1)]).await;

            let mut config = loop_test_chat_config();
            config.api_protocol = crate::AiApiProtocol::Responses;
            config.base_url = url;
            config.tool_policy.enabled = true;
            config.tool_policy.max_rounds = Some(1);
            config
                .tool_policy
                .auto_approve_tools
                .insert("read_resource".into(), true);
            config.tools = crate::orchestrator_tool_definitions()
                .into_iter()
                .filter(|tool| tool.name == "read_resource")
                .collect();

            let execution = if with_agent_execution {
                let runtime = crate::agent::AgentRuntime::new(2);
                let scope = crate::agent::AgentScope {
                    targets: std::collections::HashSet::new(),
                    tools: ["read_resource"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<std::collections::BTreeSet<_>>(),
                };
                let run = runtime.create_group(
                    "conv-limit".into(),
                    AgentModel {
                        provider_id: "provider".into(),
                        model: config.model.clone(),
                    },
                    scope,
                    1,
                );
                let resources = crate::agent::AgentResourceCoordinator::default();
                Some(AgentExecution::new(runtime, run, resources).unwrap())
            } else {
                None
            };

            let temp = tempfile::tempdir().unwrap();
            let (sender, receiver) = AiStreamDeliverySender::channel();
            let host = std::thread::spawn(move || {
                let mut replay = None;
                let mut checkpoint = None;
                let mut executed_paths = Vec::new();
                let terminal_error = loop {
                    let event = receiver.recv_timeout(Duration::from_secs(5)).unwrap().event;
                    match event {
                        AiStreamDeliveryEvent::RuntimeContextRequested { sender, .. } => {
                            sender.send(Some("Test runtime".into())).unwrap();
                        }
                        AiStreamDeliveryEvent::ToolPreflightRequested { sender, .. } => {
                            sender.send(None).unwrap();
                        }
                        AiStreamDeliveryEvent::ToolResourcesRequested { sender, .. } => {
                            sender.send(Ok(Vec::new())).unwrap();
                        }
                        AiStreamDeliveryEvent::ToolApprovalRequested { sender, .. } => {
                            sender.send(true).unwrap();
                        }
                        AiStreamDeliveryEvent::ToolExecutionRequested {
                            sender,
                            tool_call_id,
                            name,
                            args,
                            ..
                        } => {
                            let path = args["path"].as_str().unwrap().to_owned();
                            executed_paths.push(path.clone());
                            sender
                                .send(executed(tool_call_id, name, &format!("Read {path}")))
                                .unwrap();
                        }
                        AiStreamDeliveryEvent::HistoryBarrier(sender) => {
                            let _ = sender.send(true);
                        }
                        AiStreamDeliveryEvent::TurnWireReplay {
                            user_override,
                            messages,
                            ..
                        } => {
                            replay = Some(crate::AiLiveTurnReplay {
                                user_override,
                                messages,
                            });
                        }
                        AiStreamDeliveryEvent::Checkpoint(value) => checkpoint = Some(value),
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(error)) => {
                            break error;
                        }
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::Done) => {
                            panic!("expected ai_tool_round_limit error, got Done");
                        }
                        _ => {}
                    }
                };
                assert_eq!(executed_paths, vec!["/a"]);
                (replay, checkpoint, terminal_error)
            });

            let mut base = agent_chat_message(AiChatRole::System, "Static base rules".into());
            base.id = "base-system".into();
            base.timestamp_ms = 0;
            let mut user_msg = agent_chat_message(AiChatRole::User, "Inspect files".into());
            user_msg.id = "user-1".into();
            let history = vec![base.clone(), user_msg.clone()];

            tokio::time::timeout(
                Duration::from_secs(10),
                run_ai_chat_tool_loop(
                    config.clone(),
                    history,
                    AiModelRuntimeState {
                        context_window: 128000,
                    },
                    services(temp.path()),
                    1,
                    1,
                    ToolSessionId::new(),
                    "conv-limit".into(),
                    "assistant-1".into(),
                    sender,
                    execution,
                ),
            )
            .await
            .unwrap();
            let (replay, checkpoint, terminal_error) = host.join().unwrap();
            assert_eq!(
                terminal_error, "ai_tool_round_limit",
                "with_agent_execution={with_agent_execution}"
            );
            let _requests = tokio::time::timeout(Duration::from_secs(5), server)
                .await
                .unwrap_or_else(|_| {
                    panic!(
                        "mock model server timed out (with_agent_execution={with_agent_execution})"
                    )
                })
                .unwrap();
            let checkpoint = checkpoint.expect("checkpoint emitted on tool-round limit");
            assert!(
                checkpoint.needs_continuation,
                "with_agent_execution={with_agent_execution}"
            );

            let replay = replay.expect("TurnWireReplay emitted on tool-round limit");
            let has_completed_tool_call = replay.messages.iter().any(|message| {
                message.role == AiChatRole::Assistant && !message.tool_calls.is_empty()
            });
            let has_completed_tool_result = replay.messages.iter().any(|message| {
                message.role == AiChatRole::Tool && message.content.contains("Read /a")
            });
            let has_rejected_call = replay.messages.iter().any(|message| {
                message
                    .tool_calls
                    .iter()
                    .any(|call| call.to_string().contains("/b"))
            });
            assert!(
                has_completed_tool_call && has_completed_tool_result,
                "replay must preserve completed tool round (with_agent_execution={with_agent_execution})"
            );
            assert!(
                !has_rejected_call,
                "replay must exclude rejected calls from the stopped round (with_agent_execution={with_agent_execution})"
            );

            // Expanding the emitted replay into Turn 2 ("继续") must preserve Turn 1's
            // exact OpenAI Chat wire prefix so KV/prompt caching stays intact.
            let mut turn1_wire = vec![base.clone(), user_msg.clone()];
            turn1_wire.extend(replay.messages.iter().cloned());
            let mut turn2_assistant =
                agent_chat_message(AiChatRole::Assistant, "Tool limit reached".into());
            turn2_assistant.id = "assistant-1".into();
            let mut turn2_user = agent_chat_message(AiChatRole::User, "继续".into());
            turn2_user.id = "user-2".into();
            let mut turn2_history = vec![base, user_msg, turn2_assistant, turn2_user];
            let replays = std::collections::HashMap::from([("assistant-1".to_string(), replay)]);
            crate::stream_state::expand_ai_live_turn_replays(&mut turn2_history, &replays);

            let mut chat_cfg = config;
            chat_cfg.api_protocol = crate::AiApiProtocol::ChatCompletions;
            let t1_wire_msgs = crate::streaming::openai_chat_messages(&chat_cfg, &turn1_wire);
            let t2_wire_msgs = crate::streaming::openai_chat_messages(&chat_cfg, &turn2_history);
            assert_eq!(
                &t2_wire_msgs[..t1_wire_msgs.len()],
                t1_wire_msgs.as_slice(),
                "Turn 2 lost exact OpenAI Chat wire prefix (with_agent_execution={with_agent_execution})"
            );
            assert_eq!(t2_wire_msgs.last().unwrap()["role"], "user");
            assert_eq!(t2_wire_msgs.last().unwrap()["content"], "继续");
        }
    }

    #[tokio::test]
    async fn stream_errors_preserve_paired_tool_replay_except_protocol_or_context_failures() {
        let handle = "rt_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        for (error_status, error_body, expect_replay) in [
            // Transient upstream failure after round 0 must preserve completed tool history.
            (
                503,
                json!({"error": {"message": "upstream unavailable"}}),
                true,
            ),
            // Protocol tool-context mismatch must not replay poisoned wire history into Turn 2.
            (
                400,
                json!({"error": {"code": "invalid_request_error", "message": "No tool output found for function call fc_1"}}),
                false,
            ),
        ] {
            let round0 = completed(json!([call(
                "c1",
                "read_resource",
                json!({"resource":"file","path":"/a","handle_id":handle})
            )]));
            // Retryable 503 retries once in Responses stream; supply enough responses so the
            // round terminates cleanly with an error instead of exhausting the mock server.
            let responses = if error_status == 503 {
                vec![
                    (200, round0),
                    (error_status, error_body.clone()),
                    (error_status, error_body.clone()),
                    (error_status, error_body),
                ]
            } else {
                vec![(200, round0), (error_status, error_body)]
            };
            let (url, server) = model_server(responses).await;

            let mut config = loop_test_chat_config();
            config.api_protocol = crate::AiApiProtocol::Responses;
            config.base_url = url;
            config.tool_policy.enabled = true;
            config.tool_policy.max_rounds = Some(4);
            config
                .tool_policy
                .auto_approve_tools
                .insert("read_resource".into(), true);
            config.tools = crate::orchestrator_tool_definitions()
                .into_iter()
                .filter(|tool| tool.name == "read_resource")
                .collect();

            let temp = tempfile::tempdir().unwrap();
            let (sender, receiver) = AiStreamDeliverySender::channel();
            let host = std::thread::spawn(move || {
                let mut replay = None;
                let mut checkpoint = None;
                let terminal_error = loop {
                    let event = receiver.recv_timeout(Duration::from_secs(5)).unwrap().event;
                    match event {
                        AiStreamDeliveryEvent::RuntimeContextRequested { sender, .. } => {
                            sender.send(Some("Test runtime".into())).unwrap();
                        }
                        AiStreamDeliveryEvent::ToolPreflightRequested { sender, .. } => {
                            sender.send(None).unwrap();
                        }
                        AiStreamDeliveryEvent::ToolApprovalRequested { sender, .. } => {
                            sender.send(true).unwrap();
                        }
                        AiStreamDeliveryEvent::ToolExecutionRequested {
                            sender,
                            tool_call_id,
                            name,
                            args,
                            ..
                        } => {
                            let path = args["path"].as_str().unwrap().to_owned();
                            sender
                                .send(executed(tool_call_id, name, &format!("Read {path}")))
                                .unwrap();
                        }
                        AiStreamDeliveryEvent::HistoryBarrier(sender) => {
                            let _ = sender.send(true);
                        }
                        AiStreamDeliveryEvent::TurnWireReplay {
                            user_override,
                            messages,
                            ..
                        } => {
                            replay = Some(crate::AiLiveTurnReplay {
                                user_override,
                                messages,
                            });
                        }
                        AiStreamDeliveryEvent::Checkpoint(value) => checkpoint = Some(value),
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::Error(error)) => {
                            break error;
                        }
                        AiStreamDeliveryEvent::Stream(AiStreamEvent::Done) => {
                            panic!("expected stream error, got Done");
                        }
                        _ => {}
                    }
                };
                (replay, checkpoint, terminal_error)
            });

            let mut base = agent_chat_message(AiChatRole::System, "Static base rules".into());
            base.id = "base-system".into();
            base.timestamp_ms = 0;
            let mut user_msg = agent_chat_message(AiChatRole::User, "Run diagnostics".into());
            user_msg.id = "user-1".into();

            tokio::time::timeout(
                Duration::from_secs(10),
                run_ai_chat_tool_loop(
                    config.clone(),
                    vec![base.clone(), user_msg.clone()],
                    AiModelRuntimeState {
                        context_window: 128000,
                    },
                    services(temp.path()),
                    1,
                    1,
                    ToolSessionId::new(),
                    "conv-err".into(),
                    "assistant-1".into(),
                    sender,
                    None,
                ),
            )
            .await
            .unwrap();
            let (replay, checkpoint, terminal_error) = host.join().unwrap();
            server.abort();

            let checkpoint = checkpoint.expect("checkpoint emitted on stream error");
            assert!(checkpoint.needs_continuation);
            if expect_replay {
                assert!(
                    terminal_error.starts_with("responses_unavailable"),
                    "unexpected error {terminal_error}"
                );
                let replay = replay.expect("transient error must emit TurnWireReplay");
                assert!(
                    replay
                        .messages
                        .iter()
                        .any(|m| m.role == AiChatRole::Tool && m.content.contains("Read /a")),
                    "replay must keep completed round 0 tool result"
                );
            } else {
                assert!(
                    terminal_error.starts_with("responses_tool_context"),
                    "unexpected error {terminal_error}"
                );
                assert!(
                    replay.is_none(),
                    "protocol-poisoning error must not emit TurnWireReplay"
                );
            }
        }

        // Defensively verify dangling trailing tool rounds are trimmed while keeping
        // earlier completed rounds intact.
        let mut user = agent_chat_message(AiChatRole::User, "Check".into());
        user.id = "u1".into();
        let mut r0_assistant = agent_chat_message(AiChatRole::Assistant, String::new());
        r0_assistant.tool_calls = vec![ai_tool_call_message_value(&AiToolCall {
            id: "call-1".into(),
            name: "read_resource".into(),
            arguments: "{}".into(),
        })];
        let mut r0_tool = agent_chat_message(AiChatRole::Tool, "ok-1".into());
        r0_tool.tool_call_id = Some("call-1".into());
        let mut r1_assistant = agent_chat_message(AiChatRole::Assistant, String::new());
        r1_assistant.tool_calls = vec![
            ai_tool_call_message_value(&AiToolCall {
                id: "call-2".into(),
                name: "read_resource".into(),
                arguments: "{}".into(),
            }),
            ai_tool_call_message_value(&AiToolCall {
                id: "call-3".into(),
                name: "read_resource".into(),
                arguments: "{}".into(),
            }),
        ];
        let mut r1_partial_tool = agent_chat_message(AiChatRole::Tool, "ok-2".into());
        r1_partial_tool.tool_call_id = Some("call-2".into());
        let slice = vec![user, r0_assistant, r0_tool, r1_assistant, r1_partial_tool];
        let trimmed = paired_turn_wire_slice(&slice);
        assert_eq!(trimmed.len(), 3);
        assert_eq!(trimmed[2].tool_call_id.as_deref(), Some("call-1"));
    }
}

#[cfg(test)]
fn loop_test_chat_config() -> crate::AiChatStreamConfig {
    crate::AiChatStreamConfig {
        api_protocol: crate::AiApiProtocol::default(),
        image_input: Default::default(),
        omit_history_images: false,
        execution_backend: Default::default(),
        provider_id: Some("provider".into()),
        acp_agent_id: None,
        acp_session_id: None,
        acp_config_selection: None,
        provider_type: "openai".into(),
        base_url: String::new(),
        model: "queued-model".into(),
        api_key: None,
        custom_header_names: Vec::new(),
        custom_headers: None,
        max_response_tokens: None,
        reasoning_effort: None,
        safety_mode: Default::default(),
        profile_id: None,
        memory_context: None,
        memory_entry_ids: Vec::new(),
        prompt_cache_key: None,
        compaction: crate::AiCompactionPolicy::default(),
        input_usage: Default::default(),
        tool_policy: Default::default(),
        tools: Vec::new(),
        tool_choice: crate::AiToolChoice::Auto,
    }
}
