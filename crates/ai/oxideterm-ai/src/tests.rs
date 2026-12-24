use std::collections::HashMap;

use serde_json::Value;

use super::*;
use crate::providers::{parse_provider_context_windows, parse_provider_models};
use crate::streaming::{
    gemini_chat_body, gemini_chat_contents, openai_chat_messages, parse_anthropic_data_line,
    parse_gemini_data_line, parse_openai_data_line,
};
use crate::{AiPolicySafetyMode, AiToolChoice, AiToolUsePolicy};

fn test_stream_config(provider_type: &str) -> AiChatStreamConfig {
    AiChatStreamConfig {
        api_protocol: crate::AiApiProtocol::default(),
        image_input: Default::default(),
        omit_history_images: false,
        execution_backend: AiExecutionBackend::Provider,
        provider_id: Some("provider".to_string()),
        acp_agent_id: None,
        acp_session_id: None,
        acp_config_selection: None,
        provider_type: provider_type.to_string(),
        base_url: "https://api.example.test".to_string(),
        model: "model".to_string(),
        api_key: None,
        custom_header_names: Vec::new(),
        custom_headers: None,
        max_response_tokens: None,
        reasoning_effort: Some("auto".to_string()),
        safety_mode: AiPolicySafetyMode::Default,
        profile_id: None,
        memory_context: None,
        memory_entry_ids: Vec::new(),
        prompt_cache_key: None,
        compaction: crate::AiCompactionPolicy::default(),
        input_usage: Default::default(),
        tool_policy: AiToolUsePolicy::default(),
        tools: Vec::new(),
        tool_choice: AiToolChoice::Auto,
    }
}

fn chat_message(id: &str, role: AiChatRole, content: &str) -> AiChatMessage {
    AiChatMessage {
        id: id.to_string(),
        role,
        content: content.to_string(),
        timestamp_ms: 1,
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
    }
}

#[test]
fn measured_input_counts_only_replayed_additions_in_the_same_request_scope() {
    let config = test_stream_config("openai");
    let mut history = vec![
        chat_message("user", AiChatRole::User, "abc"),
        chat_message("task-mode", AiChatRole::System, "abc"),
    ];
    let first = ai_request_token_breakdown(&history, &config, 100);
    assert_eq!(first.prompt_tokens(), 2);
    let prefix = AiRequestPrefix::capture(&config, &history, first);
    config.input_usage.record(prefix, 799);
    history.pop();
    let mut assistant = chat_message("reply", AiChatRole::Assistant, "abc");
    assistant.thinking_content = Some("private reasoning".repeat(40));
    history.push(assistant);
    let next = ai_request_token_breakdown(&history, &config, 100);
    assert_eq!(next.prompt_tokens(), 799);
    assert!(!ai_input_needs_compaction(next.prompt_tokens(), 1000));
    history.push(chat_message("next", AiChatRole::User, "abc"));
    let next = ai_request_token_breakdown(&history, &config, 100);
    assert_eq!(next.prompt_tokens(), 800);
    assert!(ai_input_needs_compaction(next.prompt_tokens(), 1000));
    let prefix = AiRequestPrefix::capture(&config, &history, next);
    config.input_usage.record(prefix, 602);
    assert_eq!(
        ai_request_token_breakdown(&history, &config, 0).prompt_tokens(),
        602
    );
    for changed in ["model", "endpoint", "tools", "history"] {
        let mut config = config.clone();
        let mut history = history.clone();
        match changed {
            "model" => config.model.push('2'),
            "endpoint" => config.base_url.push_str("/v2"),
            "tools" => config.tools.push(AiToolDefinition {
                name: "read".into(),
                description: String::new(),
                parameters: serde_json::json!({}),
            }),
            _ => history[0].content = "xyz".into(),
        }
        assert_eq!(
            ai_request_token_breakdown(&history, &config, 0).next_input,
            None,
            "{changed}"
        );
    }
    config.input_usage.clear();
    assert_eq!(
        ai_request_token_breakdown(&history, &config, 0).prompt_tokens(),
        3
    );
}

#[test]
fn tool_images_reach_completion_protocols_after_all_tool_results() {
    let image = AiImageAttachment::new(
        "screen.png".into(),
        "image/png".into(),
        32,
        32,
        b"pixel",
        b"thumb",
    )
    .unwrap();
    let mut assistant = chat_message("assistant", AiChatRole::Assistant, "");
    assistant.tool_calls = vec![
        serde_json::json!({"id":"a","name":"screen","arguments":"{}"}),
        serde_json::json!({"id":"b","name":"state","arguments":"{}"}),
    ];
    let mut first = chat_message("first", AiChatRole::Tool, "Captured");
    first.tool_call_id = Some("a".into());
    set_message_images(&mut first, vec![image]);
    let mut second = chat_message("second", AiChatRole::Tool, "Ready");
    second.tool_call_id = Some("b".into());
    let messages = [assistant, first, second];
    let wire = openai_chat_messages(&test_stream_config("mimo"), &messages);
    assert_eq!(
        wire.iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["assistant", "tool", "tool", "user"]
    );
    assert_eq!(
        wire[3]["content"][1]["image_url"]["url"],
        "data:image/png;base64,cGl4ZWw="
    );
    assert!(
        wire[3]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("a")
    );
    let wire = crate::streaming::responses_body(&test_stream_config("openai"), &messages);
    assert_eq!(
        wire["input"][2]["output"][1]["image_url"],
        "data:image/png;base64,cGl4ZWw="
    );
    for model in ["gemini-3-flash", "gemini-2.5-flash"] {
        let contents = gemini_chat_contents(&messages, model).1;
        let parts = &contents[2]["parts"];
        let image = if model.starts_with("gemini-3") {
            &parts[0]["functionResponse"]["parts"][0]
        } else {
            &parts[2]
        };
        assert_eq!(
            image["inlineData"],
            serde_json::json!({"mimeType":"image/png","data":"cGl4ZWw="})
        );
        assert_eq!(parts[0]["functionResponse"]["name"], "screen");
        assert_eq!(
            parts[0]["functionResponse"]["response"]["output"],
            "Captured"
        );
    }
}

#[tokio::test]
async fn tool_images_do_not_disappear_when_a_text_only_model_returns_them() {
    let mut message = chat_message("result", AiChatRole::Tool, "Captured");
    message.tool_call_id = Some("a".into());
    set_message_images(
        &mut message,
        vec![
            AiImageAttachment::new(
                "screen.png".into(),
                "image/png".into(),
                32,
                32,
                b"pixel",
                b"thumb",
            )
            .unwrap(),
        ],
    );
    let mut config = test_stream_config("deepseek");
    config.model = "deepseek-chat".into();
    config.omit_history_images = true;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    stream_chat_completion(config, vec![message], tx).await;
    assert!(
        matches!(rx.recv().await, Some(AiStreamEvent::Error(error)) if error == "ai_image_model_unsupported")
    );
}

#[test]
fn mimo_preset_discovers_chat_models_and_budgets_images() {
    let template = providers::provider_template_by_type("mimo");
    assert_eq!(template.base_url, "https://api.xiaomimimo.com/v1");
    assert_eq!(
        template.initial_models,
        &["mimo-v2.6-pro", "mimo-v2.6-flash"]
    );
    assert_eq!(
        parse_provider_models(
            "mimo",
            &serde_json::json!({"data": [
                {"id": "mimo-v2.6-pro"}, {"id": "mimo-v2.5-tts"},
                {"id": "mimo-v2.6-flash"}, {"id": "mimo-v2.5-asr"}
            ]})
        ),
        ["mimo-v2.6-flash", "mimo-v2.6-pro"]
    );
    for model in [
        "mimo-v2.6-pro",
        "mimo-v2.6-flash",
        "mimo-v2.6-pro-ultraspeed",
        "mimo-v2.5",
    ] {
        assert_eq!(
            model_image_input("mimo", model, AiImageInput::Auto),
            Some(true)
        );
        assert_eq!(
            model_context_window(model, &Default::default(), None, &Default::default()),
            1_000_000
        );
        for (width, height, expected) in [
            (1024, 1024, 1024),
            (2000, 2000, 3844),
            (64, 64, 9),
            (4096, 4096, 8100),
        ] {
            let estimate = estimate_image_tokens("mimo", model, width, height);
            assert_eq!(estimate.tokens, expected, "{model}: {width}x{height}");
            assert!(estimate.known_rule);
        }
    }
    assert_eq!(
        model_image_input("mimo", "unlisted-model", AiImageInput::Auto),
        None
    );
}

#[tokio::test]
async fn unknown_image_model_reaches_the_provider_with_its_attachment() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = test_stream_config("openai_compatible");
    config.model = "custom-vision-model".into();
    config.base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            headers.push(socket.read_u8().await.unwrap());
        }
        let headers = String::from_utf8(headers).unwrap();
        assert!(headers.starts_with("POST /v1/chat/completions HTTP/1.1"));
        let length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap();
        let mut body = vec![0; length];
        socket.read_exact(&mut body).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "custom-vision-model");
        assert_eq!(
            body["messages"][0]["content"],
            serde_json::json!([
                {"type":"image_url", "image_url":{"url":"data:image/png;base64,cGl4ZWw="}}
            ])
        );
        let response = r#"{"choices":[{"message":{"role":"assistant","content":"Image received"},"finish_reason":"stop"}]}"#;
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).as_bytes()).await.unwrap();
    });
    let mut message = chat_message("image", AiChatRole::User, "");
    set_message_images(
        &mut message,
        vec![
            AiImageAttachment::new(
                "screen.png".into(),
                "image/png".into(),
                32,
                32,
                b"pixel",
                b"thumb",
            )
            .unwrap(),
        ],
    );
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        stream_chat_completion(config, vec![message], tx),
    )
    .await
    .unwrap();
    let mut events = Vec::new();
    while let Some(event) = rx.recv().await {
        events.push(event);
    }
    assert_eq!(
        events,
        vec![
            AiStreamEvent::Content("Image received".into()),
            AiStreamEvent::Done
        ]
    );
    server.await.unwrap();
}

#[test]
fn image_input_serializes_across_all_completion_protocols_and_keeps_image_only_turns() {
    use serde_json::json;
    let image = AiImageAttachment::new(
        "screen.png".into(),
        "image/png".into(),
        1024,
        1024,
        b"pixel",
        b"thumb",
    )
    .unwrap();
    let mut message = chat_message("image", AiChatRole::User, "");
    set_message_images(&mut message, vec![image]);
    let mut messages = vec![message];
    stream_state::normalize_ai_stream_history_for_provider(&mut messages);
    for provider in [
        "openai",
        "openai_compatible",
        "deepseek",
        "ollama",
        "kimi",
        "glm",
        "mimo",
        "xai",
        "custom_vendor",
    ] {
        let config = test_stream_config(provider);
        assert_eq!(
            openai_chat_messages(&config, &messages)[0]["content"],
            json!([
                {"type":"image_url", "image_url":{"url":"data:image/png;base64,cGl4ZWw="}}
            ]),
            "{provider}"
        );
    }
    assert_eq!(
        gemini_chat_contents(&messages, "gemini-2.5-flash").1[0]["parts"],
        json!([
            {"inlineData":{"mimeType":"image/png", "data":"cGl4ZWw="}}
        ])
    );
    assert_eq!(
        crate::streaming::responses_body(&test_stream_config("openai"), &messages)["input"][0]["content"],
        json!([
            {"type":"input_image", "image_url":"data:image/png;base64,cGl4ZWw=", "detail":"auto"}
        ])
    );
    messages[0].content = "Explain".into();
    assert_eq!(
        openai_chat_messages(&test_stream_config("ollama"), &messages)[0]["content"][0],
        json!({"type":"text","text":"Explain"})
    );
}

#[test]
fn image_input_model_switch_preserves_history_and_budgets_the_target_model() {
    let mut message = chat_message("image", AiChatRole::User, "Describe");
    set_message_images(
        &mut message,
        vec![
            AiImageAttachment::new(
                "screen.png".into(),
                "image/png".into(),
                1024,
                1024,
                b"pixel",
                b"thumb",
            )
            .unwrap(),
        ],
    );
    let original = vec![message];
    for summary in [
        stream_state::ai_compaction_summary_messages(&original),
        stream_state::ai_conversation_summary_messages(&original),
    ] {
        assert_eq!(message_images(&summary[1]), message_images(&original[0]));
        assert!(
            summary[1]
                .content
                .contains("Image 1 belongs to conversation message 1.")
        );
    }
    assert_eq!(
        message_images(&stream_state::ai_compaction_anchor_snapshot(&original)[0]),
        message_images(&original[0])
    );
    let mut config = test_stream_config("openai");
    for (model, expected) in [("gpt-4o", 765), ("gpt-4o-mini", 25501), ("gpt-5.4", 1229)] {
        config.model = model.into();
        let mut request = original.clone();
        prepare_image_history(&mut request, &config);
        assert_eq!(
            stream_state::ai_message_payload_estimated_tokens(&request[0], "openai")
                - stream_state::ai_message_estimated_tokens(&request[0]),
            expected,
            "{model}"
        );
    }
    config.omit_history_images = true;
    let mut request = original.clone();
    prepare_image_history(&mut request, &config);
    assert!(message_images(&request[0]).is_empty());
    assert_eq!(
        request[0].content,
        "Describe\n[Image 1 omitted: text-only conversation mode.]"
    );
    assert_eq!(
        message_images(&original[0])[0].data.as_deref(),
        Some("cGl4ZWw=")
    );
    assert_eq!(
        model_image_input("deepseek", "deepseek-chat", AiImageInput::Auto),
        Some(false)
    );
    assert_eq!(
        model_image_input("openai_compatible", "custom", AiImageInput::Auto),
        None
    );
    assert_eq!(
        model_image_input("openai_compatible", "custom", AiImageInput::Enabled),
        Some(true)
    );
    let unknown = estimate_image_tokens("openai_compatible", "custom", 1024, 1024);
    assert_eq!(
        unknown,
        AiImageTokenEstimate {
            tokens: 1369,
            known_rule: false
        }
    );
    assert_eq!(
        estimate_image_tokens("openai", "gpt-5.4", 2048, 2048).tokens,
        3000
    );
    assert_eq!(
        estimate_image_tokens("openai", "gpt-6-astra", 2048, 2048).tokens,
        4916
    );
}

#[test]
fn orchestrator_skill_tools_are_bounded_read_actions() {
    let loaded = canonicalize_orchestrator_tool_arguments(
        "load_skill",
        serde_json::json!({ "id": "release-review" }),
    )
    .expect("valid skill load");
    assert_eq!(loaded["id"], "release-review");
    assert!(
        canonicalize_orchestrator_tool_arguments(
            "read_skill_resource",
            serde_json::json!({
                "id": "release-review",
                "path": "references/checklist.md",
                "unexpected": true
            }),
        )
        .is_err()
    );
    assert_eq!(
        orchestrator_risk_for_tool("load_skill", None),
        AiActionRisk::Read
    );
    assert_eq!(
        orchestrator_risk_for_tool("read_skill_resource", None),
        AiActionRisk::Read
    );
}

#[test]
fn orchestrator_v2_authority_inventory_covers_every_tool() {
    let mut inventory = serde_json::json!({
        "list_targets": { "authority": "discovery", "fields": [] },
        "select_target": { "authority": "discovery", "fields": [] },
        "connect_target": { "authority": "stable_resource", "fields": ["resource_ref"] },
        "run_command": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "observe_terminal": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "send_terminal_input": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "wait_terminal_output": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "get_terminal_command_status": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "read_resource": { "authority": "discriminated", "fields": ["resource_ref", "handle_id"] },
        "write_resource": { "authority": "discriminated", "fields": ["resource_ref", "handle_id"] },
        "transfer_resource": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "open_app_surface": { "authority": "discriminated", "fields": ["resource_ref", "handle_id"] },
        "get_state": { "authority": "discriminated", "fields": ["resource_ref", "handle_id"] },
        "remember_preference": { "authority": "memory_store", "fields": [] },
        "recall_preferences": { "authority": "memory_store", "fields": [] },
        "create_background_task": { "authority": "stable_resource_only", "fields": [] },
        "list_background_tasks": { "authority": "conversation_owner", "fields": [] },
        "get_background_task": { "authority": "conversation_owner", "fields": [] },
        "cancel_background_task": { "authority": "conversation_owner", "fields": [] },
        "inspect_host_tools": { "authority": "discriminated", "fields": ["resource_ref", "handle_id"] },
        "control_host_tool": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "list_forwards": { "authority": "discriminated", "fields": ["resource_ref", "handle_id"] },
        "manage_forward": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "list_plugins": { "authority": "plugin_registry", "fields": [] },
        "manage_plugin": { "authority": "plugin_registry", "fields": [] },
        "list_transport_profiles": { "authority": "profile_store", "fields": [] },
        "open_transport_profile": { "authority": "profile_store", "fields": [] },
        "get_transport_session_state": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "manage_serial_session": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "manage_telnet_session": { "authority": "runtime_handle", "fields": ["handle_id"] },
        "list_remote_desktop_sessions": { "authority": "remote_desktop_owner", "fields": [] },
        "manage_remote_desktop_session": { "authority": "remote_desktop_owner", "fields": [] },
        "get_cloud_sync_state": { "authority": "cloud_sync_owner", "fields": [] },
        "manage_cloud_sync": { "authority": "cloud_sync_owner", "fields": [] },
        "list_credentials": { "authority": "credential_metadata_store", "fields": [] },
        "manage_credential": { "authority": "credential_store", "fields": [] },
        "list_memory_entries": { "authority": "memory_store", "fields": [] },
        "manage_memory_entry": { "authority": "memory_store", "fields": [] }
    });
    for name in ["search_web", "read_web_page"] {
        inventory.as_object_mut().unwrap().insert(
            name.into(),
            serde_json::json!({"authority":"global_search_configuration", "fields":[]}),
        );
    }
    for (name, fields) in [
        ("read_conversation_transcript", &[][..]),
        ("read_other_conversation", &["conversation_id"][..]),
        (
            "send_conversation_message",
            &["conversation_id", "create_title"][..],
        ),
    ] {
        inventory[name] =
            serde_json::json!({ "authority": "conversation_owner", "fields": fields });
    }
    inventory
        .as_object_mut()
        .expect("the contract inventory is an object")
        .insert(
            "configure_cloud_sync".to_string(),
            serde_json::json!({ "authority": "cloud_sync_owner", "fields": [] }),
        );
    inventory
        .as_object_mut()
        .expect("the contract inventory is an object")
        .insert(
            "load_skill".to_string(),
            serde_json::json!({ "authority": "skill_registry", "fields": [] }),
        );
    inventory
        .as_object_mut()
        .expect("the contract inventory is an object")
        .insert(
            "read_skill_resource".to_string(),
            serde_json::json!({ "authority": "loaded_skill", "fields": [] }),
        );
    let tools = orchestrator_tool_definitions();
    let inventory = inventory
        .as_object()
        .expect("the contract inventory is an object");

    assert_eq!(tools.len(), inventory.len());
    for tool in &tools {
        let contract = inventory
            .get(&tool.name)
            .unwrap_or_else(|| panic!("{} is missing from the v2 inventory", tool.name));
        assert_eq!(
            tool.parameters.get("additionalProperties"),
            Some(&serde_json::json!(false)),
            "{} must reject unknown authority fields",
            tool.name
        );
        let properties = tool
            .parameters
            .get("properties")
            .and_then(serde_json::Value::as_object)
            .expect("tool properties");
        for field in contract
            .get("fields")
            .and_then(serde_json::Value::as_array)
            .expect("authority field inventory")
        {
            let field = field.as_str().expect("authority field name");
            assert!(
                properties.contains_key(field),
                "{} must expose its declared {field} authority field",
                tool.name
            );
        }
        assert!(
            !properties.contains_key("target_id"),
            "{} must never restore v1 raw target authority",
            tool.name
        );
        if tool.name == "connect_target" {
            assert_eq!(
                tool.parameters.pointer("/properties/resource_ref/required"),
                Some(&serde_json::json!(["kind", "id"]))
            );
        }
    }
}

#[test]
fn canonical_v2_arguments_reject_unknown_and_legacy_authority_fields() {
    for arguments in [
        serde_json::json!({
            "handle_id": "rt_current",
            "command": "pwd",
            "target_id": "terminal-session:42",
        }),
        serde_json::json!({
            "handle_id": "rt_current",
            "command": "pwd",
            "capabilities": ["terminal.run_command"],
        }),
    ] {
        assert_eq!(
            canonicalize_orchestrator_tool_arguments("run_command", arguments),
            Err(OrchestratorArgumentError::InvalidArguments)
        );
    }
}

#[test]
fn canonical_v2_arguments_enforce_discriminated_resource_authority() {
    let settings_with_live_handle = serde_json::json!({
        "resource": "settings",
        "handle_id": "rt_current",
    });
    let file_with_stable_reference = serde_json::json!({
        "resource": "file",
        "resource_ref": {
            "kind": "settings_scope",
            "id": "app",
        },
        "path": "/tmp/example.txt",
    });

    assert!(
        canonicalize_orchestrator_tool_arguments("read_resource", settings_with_live_handle)
            .is_err()
    );
    assert!(
        canonicalize_orchestrator_tool_arguments("read_resource", file_with_stable_reference)
            .is_err()
    );
}

#[test]
fn canonical_v2_file_write_preserves_the_approved_argument_object() {
    let arguments = serde_json::json!({
        "resource": "file",
        "handle_id": "rt_current",
        "path": "/tmp/example.txt",
        "content": "replacement text",
        "expected_hash": "sha256:example",
        "dry_run": true,
    });

    let canonical = canonicalize_orchestrator_tool_arguments("write_resource", arguments.clone())
        .expect("valid v2 file write");

    assert_eq!(canonical, arguments);
}

#[test]
fn settings_provider_mutations_preserve_selection_and_exclude_secret_material() {
    let openai = provider_template_by_type("openai");
    let ollama = provider_template_by_type("ollama");
    let mut providers = Vec::new();
    let mut active_provider_id = None;
    let mut active_model = None;

    add_provider_from_template(
        &mut providers,
        &mut active_provider_id,
        &mut active_model,
        openai,
        "custom-openai-1".into(),
        "OpenAI".into(),
        1,
    );
    assert_eq!(
        provider_string(&providers[0], "type").as_deref(),
        Some("openai")
    );
    assert!(providers[0].get("defaultModel").is_none());
    assert!(providers[0].get("apiKey").is_none());
    assert!(providers[0].get("secret").is_none());
    assert_eq!(providers[0]["models"], serde_json::json!(["gpt-4o-mini"]));
    add_provider_from_template(
        &mut providers,
        &mut active_provider_id,
        &mut active_model,
        ollama,
        "custom-ollama-2".into(),
        "Ollama".into(),
        2,
    );

    assert_eq!(active_provider_id.as_deref(), Some("custom-openai-1"));
    assert_eq!(active_model, None);

    active_model = None;
    add_provider_from_template(
        &mut providers,
        &mut active_provider_id,
        &mut active_model,
        openai,
        "custom-openai-3".into(),
        "OpenAI 3".into(),
        3,
    );
    assert_eq!(active_provider_id.as_deref(), Some("custom-openai-1"));
    assert_eq!(active_model, None);

    select_provider_model(
        &mut active_provider_id,
        &mut active_model,
        "custom-ollama-2",
        "llama3.2".into(),
    );
    assert_eq!(active_provider_id.as_deref(), Some("custom-ollama-2"));
    assert_eq!(active_model.as_deref(), Some("llama3.2"));
    assert!(providers[1].get("defaultModel").is_none());

    let empty_default_provider = AiProviderView {
        api_protocol: crate::AiApiProtocol::default(),
        id: "custom-empty".into(),
        custom_header_names: vec![],
        provider_type: "openai_compatible".into(),
        name: "Empty".into(),
        base_url: "https://".into(),
        models: Vec::new(),
        enabled: true,
        custom: true,
    };
    set_active_provider_selection(
        &mut active_provider_id,
        &mut active_model,
        &empty_default_provider,
    );
    assert_eq!(active_provider_id.as_deref(), Some("custom-empty"));
    assert_eq!(active_model, None);

    let mut context_windows = serde_json::Map::new();
    assert!(!apply_provider_model_refresh(
        &mut providers,
        &mut context_windows,
        1,
        "stale-provider",
        ProviderModelRefresh {
            models: vec!["stale".into()],
            context_windows: HashMap::new(),
        },
    ));
    assert!(apply_provider_model_refresh(
        &mut providers,
        &mut context_windows,
        1,
        "custom-ollama-2",
        ProviderModelRefresh {
            models: vec!["llama3.2".into(), "qwen2.5".into()],
            context_windows: HashMap::from([("llama3.2".into(), 131_072)]),
        },
    ));
    assert_eq!(
        providers[1]["models"],
        serde_json::json!(["llama3.2", "qwen2.5"])
    );
    assert_eq!(
        context_windows["custom-ollama-2"]["llama3.2"].as_i64(),
        Some(131_072)
    );

    let mut reasoning_provider_overrides =
        serde_json::Map::from_iter([("custom-ollama-2".into(), serde_json::json!("high"))]);
    let mut reasoning_model_overrides =
        serde_json::Map::from_iter([("custom-ollama-2".into(), serde_json::json!({}))]);
    let mut user_context_windows =
        serde_json::Map::from_iter([("custom-ollama-2".into(), serde_json::json!({}))]);

    active_provider_id = Some("custom-ollama-2".into());
    let removed = remove_provider_at_with_scoped_settings(
        &mut providers,
        &mut active_provider_id,
        &mut active_model,
        &mut reasoning_provider_overrides,
        &mut reasoning_model_overrides,
        &mut user_context_windows,
        1,
    );
    assert_eq!(removed.as_deref(), Some("custom-ollama-2"));
    assert_eq!(active_provider_id.as_deref(), Some("custom-openai-1"));
    assert_eq!(active_model, None);
    assert!(reasoning_provider_overrides.is_empty());
    assert!(reasoning_model_overrides.is_empty());
    assert!(user_context_windows.is_empty());
}

#[test]
fn parses_provider_model_payloads() {
    assert_eq!(
        parse_provider_models(
            "openai",
            &serde_json::json!({
                "data": [{"id": "gpt-4o-mini"}, {"id": "gpt-4o-mini"}, {"id": "gpt-4o"}]
            })
        ),
        vec!["gpt-4o", "gpt-4o-mini", "gpt-4o-mini"]
    );
    assert_eq!(
        parse_provider_models(
            "gemini",
            &serde_json::json!({
                "models": [
                    {"name": "models/embedding-001", "supportedGenerationMethods": ["embedContent"]},
                    {"name": "models/gemini-2.0-flash", "supportedGenerationMethods": ["generateContent"]}
                ]
            })
        ),
        vec!["gemini-2.0-flash"]
    );
    assert_eq!(
        parse_provider_models(
            "ollama",
            &serde_json::json!({
                "models": [{"name": "llama3.2"}]
            })
        ),
        vec!["llama3.2"]
    );
    assert_eq!(
        parse_provider_models(
            "openai_compatible",
            &serde_json::json!({
                "models": [{"key": "model-b"}, {"id": "model-a"}, {"id": ""}, {"id": "  spaced"}]
            })
        ),
        vec!["  spaced", "model-a", "model-b"]
    );
}

#[test]
fn parses_provider_context_windows() {
    assert_eq!(
        parse_provider_context_windows(
            "openai_compatible",
            &serde_json::json!({
                "data": [
                    {"id": "model-a", "context_window": 32768},
                    {"id": "model-b", "context_length": 8192},
                    {"id": "model-zero", "context_window": 0},
                    {"id": "model-negative", "context_length": -1}
                ]
            })
        ),
        HashMap::from([
            ("model-a".to_string(), 32768),
            ("model-b".to_string(), 8192)
        ])
    );
    for field in [
        "inputTokenLimit",
        "input_token_limit",
        "max_model_len",
        "max_context_length",
        "max_input_tokens",
        "n_ctx",
    ] {
        let payload = serde_json::json!({"models": [{"key": "alias", (field): 65536}]});
        assert_eq!(
            parse_provider_context_windows("openai_compatible", &payload)["alias"],
            65_536,
            "{field}"
        );
    }
    for (parent, field) in [
        ("top_provider", "context_length"),
        ("limit", "context"),
        ("limits", "context"),
        ("limits", "max_input_tokens"),
    ] {
        let payload = serde_json::json!({"data": [{
            "id": "nested", "context_window": 0, (parent): {(field): 32768}
        }]});
        assert_eq!(
            parse_provider_context_windows("anthropic", &payload)["nested"],
            32_768,
            "{parent}.{field}"
        );
    }
    let gemini =
        serde_json::json!({"models": [{"name": "models/example", "inputTokenLimit": 1048576}]});
    assert_eq!(
        parse_provider_context_windows("gemini", &gemini)["example"],
        1_048_576
    );
}

#[test]
fn conversation_tools_respect_chat_privacy_and_read_only_mode() {
    use AiPolicyDecisionKind::{Allow, Deny, RequireApproval};
    use AiPolicySafetyMode::{Auto, Bypass, Default, ReadOnly};

    for (mode, approved, decisions) in [
        (Default, None, [Allow, RequireApproval, RequireApproval]),
        (Auto, Some(false), [Allow, RequireApproval, RequireApproval]),
        (ReadOnly, None, [Allow, RequireApproval, Deny]),
        (Bypass, None, [Allow, Allow, Allow]),
        (Default, Some(true), [Allow, Allow, RequireApproval]),
        (ReadOnly, Some(true), [Allow, Allow, Deny]),
    ] {
        let mut policy = AiToolUsePolicy::default();
        if let Some(approved) = approved {
            policy.auto_approve_tools = HashMap::from([
                ("read_other_conversation".into(), approved),
                ("send_conversation_message".into(), approved),
            ]);
        }
        for ((tool, risk), expected) in [
            ("read_conversation_transcript", AiActionRisk::Read),
            ("read_other_conversation", AiActionRisk::Read),
            ("send_conversation_message", AiActionRisk::Write),
        ]
        .into_iter()
        .zip(decisions)
        {
            let actual = resolve_ai_policy_decision(tool, None, &policy, mode, None);
            assert_eq!(
                (actual.risk, actual.decision),
                (risk, expected),
                "{tool} {mode:?}"
            );
        }
    }
}

#[test]
fn conversation_arguments_bind_the_destination_to_the_requested_action() {
    use serde_json::json;

    for (name, args) in [
        (
            "read_conversation_transcript",
            json!({"conversation_id": "other"}),
        ),
        (
            "read_other_conversation",
            json!({"action": "list", "conversation_id": "other"}),
        ),
        (
            "read_other_conversation",
            json!({"action": "read", "conversation_id": " "}),
        ),
        ("read_conversation_transcript", json!({"limit": 51})),
        ("send_conversation_message", json!({"message": "hello"})),
        (
            "send_conversation_message",
            json!({"conversation_id": "other", "create_title": "new", "message": "hello"}),
        ),
        (
            "send_conversation_message",
            json!({"conversation_id": "other", "message": "  "}),
        ),
        (
            "send_conversation_message",
            json!({"conversation_id": "other", "message": "hello", "mode": "run"}),
        ),
    ] {
        assert_eq!(
            canonicalize_orchestrator_tool_arguments(name, args),
            Err(OrchestratorArgumentError::InvalidArguments),
            "{name}"
        );
    }
    let read = json!({"action": "read", "conversation_id": "other", "include_archived": true});
    assert_eq!(
        canonicalize_orchestrator_tool_arguments("read_other_conversation", read.clone()),
        Ok(read)
    );
}

#[test]
fn transcript_pages_search_nested_originals_before_their_summaries() {
    use serde_json::json;
    use tool_resources::ai_format_conversation_transcript_page;

    let compact = |summary: &str, originals: Vec<AiChatMessage>| {
        let mut marker = chat_message("anchor", AiChatRole::System, summary);
        marker.metadata = Some(
            serde_json::from_value(json!({
                "type": "compaction-anchor", "originalMessages": originals
            }))
            .unwrap(),
        );
        marker
    };
    let user = chat_message("old", AiChatRole::User, "Find PORT");
    let mut reply = chat_message("reply", AiChatRole::Assistant, "");
    reply.tool_calls.push(json!({
        "name": "inspect", "arguments": "hidden-argument",
        "result": { "summary": "Port busy", "error": {"message": "password=fake-password"}, "output": "hidden-output" }
    }));
    let history = [
        compact(
            "Outer summary",
            vec![compact("Inner summary", vec![user]), reply],
        ),
        chat_message("boilerplate", AiChatRole::System, " "),
        chat_message("now", AiChatRole::User, "Retry port"),
    ];
    let page = |query, archives, offset, limit| {
        ai_format_conversation_transcript_page("a", "A", &history, query, archives, offset, limit)
    };
    let all = page(None, true, 0, 50);
    assert_eq!(
        all["messages"],
        json!([
            {"role":"user", "content":"Find PORT", "archived":true},
            {"role":"summary", "content":"Inner summary", "archived":true},
            {"role":"assistant", "content":"inspect\nPort busy\npassword=[REDACTED]", "archived":true},
            {"role":"summary", "content":"Outer summary", "archived":false},
            {"role":"user", "content":"Retry port", "archived":false}
        ])
    );
    assert_eq!(
        page(None, false, 0, 50)["messages"],
        json!([all["messages"][3], all["messages"][4]])
    );
    let hit = page(Some("pOrT"), true, 1, 1);
    assert_eq!(hit["messages"], json!([all["messages"][2]]));
    assert_eq!(hit["totalMatches"], 3);
    assert_eq!(hit["nextOffset"], 2);
    assert_eq!(hit["truncated"], true);
}

#[test]
fn transcript_budget_counts_json_escapes_and_resumes_at_the_first_omitted_message() {
    use tool_resources::{AI_CONVERSATION_READ_MAX_CHARS, ai_format_conversation_transcript_page};

    let history: Vec<_> = (0..6)
        .map(|i| {
            chat_message(
                "entry",
                AiChatRole::User,
                &format!("{i}{}", "\"".repeat(2000)),
            )
        })
        .collect();
    let page =
        |offset| ai_format_conversation_transcript_page("a", "A", &history, None, true, offset, 50);
    let first = page(0);
    assert!(first.to_string().chars().count() <= AI_CONVERSATION_READ_MAX_CHARS);
    assert_eq!(first["returned"], 3);
    assert_eq!(first["nextOffset"], 3);
    assert_eq!(first["hasMore"], true);
    let next = page(first["nextOffset"].as_u64().unwrap() as usize);
    assert_eq!(
        next["messages"][0]["content"],
        format!("3{}", "\"".repeat(1499))
    );
    assert_eq!(next["nextOffset"], Value::Null);
}

#[test]
fn other_chat_lookup_excludes_current_and_archived_chats_and_returns_matching_evidence() {
    use serde_json::json;
    use tool_resources::ai_list_other_conversations_from_store;

    let dir = tempfile::tempdir().unwrap();
    let store = ConversationStore::open(dir.path().join("chats.redb")).unwrap();
    let mut state = AiChatState::default();
    let mut changes = Vec::new();
    for (id, title, text, archived) in [
        ("current", "Port", "", false),
        ("old", "Port", "", true),
        ("topic", "Port settings", "", false),
        (
            "log",
            "Diagnostics",
            "Check PORT password=fake-password",
            false,
        ),
        ("other", "Unrelated", "All clear", false),
    ] {
        state.create_conversation(id.into(), Some(title.into()), 1, None);
        let mut chat = state.conversations.remove(0);
        chat.archived = archived;
        changes.push(HistoryMutation::Create {
            conversation: chat,
            revision: 1,
        });
        if !text.is_empty() {
            changes.push(HistoryMutation::PutMessage {
                conversation_id: id.into(),
                branch_id: "main".into(),
                message: chat_message("user", AiChatRole::User, text),
                revision: 2,
            });
        }
    }
    store.apply(changes).unwrap();
    let page = ai_list_other_conversations_from_store(&store, "current", &json!({"query":"port"}))
        .unwrap();
    let evidence: HashMap<_, _> = page["conversations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["conversationId"].as_str().unwrap(),
                row["snippet"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        evidence,
        HashMap::from([
            ("topic", None),
            ("log", Some("Check PORT password=[REDACTED]"))
        ])
    );
}

#[test]
fn cross_conversation_send_rejects_self_and_depth_resets_at_the_next_user_turn() {
    use serde_json::json;
    use tool_resources::*;

    let mut args = json!({ "conversation_id": " source ", "message": " password=fake-password " });
    assert_eq!(
        ai_parse_send_conversation_message_args("source", &args)
            .err()
            .as_deref(),
        Some("Cannot send a message to the current conversation.")
    );
    args["conversation_id"] = json!("dest");
    let send = ai_parse_send_conversation_message_args("source", &args).unwrap();
    assert_eq!(send.target_conversation_id.as_deref(), Some("dest"));
    assert_eq!(send.message, "password=[REDACTED]");
    assert!(send.enqueue);
    let mut inbound = chat_message("in", AiChatRole::User, &send.message);
    inbound.turn = Some(json!({"rounds": []}));
    set_message_cross_conversation_meta(
        &mut inbound,
        &AiCrossConversationMeta {
            source_conversation_id: "source".into(),
            source_title: "Source".into(),
            depth: 1,
            mode: "enqueue".into(),
        },
    );
    assert_eq!(
        inbound.turn,
        Some(json!({
            "rounds": [],
            "crossConversation": {
                "sourceConversationId": "source", "sourceTitle": "Source", "depth": 1, "mode": "enqueue"
            }
        }))
    );
    let mut history = vec![
        inbound,
        chat_message("reply", AiChatRole::Assistant, "Received"),
    ];
    assert!(conversation_turn_cross_depth(&history) >= AI_CROSS_CONVERSATION_MAX_DEPTH);
    history.push(chat_message("local", AiChatRole::User, "New request"));
    assert_eq!(conversation_turn_cross_depth(&history), 0);

    let note = json!({"create_title": " Notes ", "message": "save this", "mode": "note"});
    let send = ai_parse_send_conversation_message_args("source", &note).unwrap();
    assert_eq!(send.create_title.as_deref(), Some("Notes"));
    assert!(!send.enqueue);
}

#[test]
fn ai_policy_read_only_mode_allows_reads_and_denies_every_mutation_class() {
    let mut auto_approve_tools = HashMap::new();
    for key in ["write_resource:file", "run_command", "send_terminal_input"] {
        auto_approve_tools.insert(key.to_string(), true);
    }
    let policy = AiToolUsePolicy {
        enabled: true,
        auto_approve_tools,
        disabled_tools: Vec::new(),
        max_rounds: Some(10),
        max_calls_per_round: Some(8),
    };

    let read_decision = resolve_ai_policy_decision(
        "observe_terminal",
        None,
        &policy,
        AiPolicySafetyMode::ReadOnly,
        None,
    );
    assert_eq!(read_decision.decision, AiPolicyDecisionKind::Allow);

    let mutation_cases = [
        (
            "write_resource",
            serde_json::json!({ "resource": "file" }),
            AiActionRisk::Write,
        ),
        (
            "run_command",
            serde_json::json!({ "command": "pwd" }),
            AiActionRisk::Execute,
        ),
        (
            "send_terminal_input",
            serde_json::json!({ "input": "q" }),
            AiActionRisk::Interactive,
        ),
        (
            "run_command",
            serde_json::json!({ "command": "sudo reboot" }),
            AiActionRisk::Destructive,
        ),
    ];
    for (tool_name, args, expected_risk) in mutation_cases {
        let decision = resolve_ai_policy_decision(
            tool_name,
            Some(&args),
            &policy,
            AiPolicySafetyMode::ReadOnly,
            None,
        );
        assert_eq!(decision.risk, expected_risk);
        assert_eq!(decision.decision, AiPolicyDecisionKind::Deny);
        assert_eq!(decision.reason_code, "read_only_mode_denied");
    }

    assert_eq!(
        serde_json::to_value(AiPolicySafetyMode::ReadOnly).unwrap(),
        serde_json::json!("read_only")
    );
}

#[test]
fn ai_policy_default_requires_approval_bypass_allows_enabled_and_disabled_stays_denied() {
    let mut legacy_auto = HashMap::new();
    legacy_auto.insert("run_command".to_string(), true);
    legacy_auto.insert("write_resource:file".to_string(), true);
    let policy = AiToolUsePolicy {
        enabled: true,
        auto_approve_tools: legacy_auto,
        disabled_tools: vec![
            "transfer_resource".to_string(),
            "write_resource:settings".to_string(),
        ],
        max_rounds: Some(10),
        max_calls_per_round: Some(8),
    };

    // Default mode always requires approval for enabled mutating/execute/destructive tools,
    // even if a legacy persisted settings file had `autoApproveTools` entries set to true.
    let default_run = resolve_ai_policy_decision(
        "run_command",
        Some(&serde_json::json!({ "command": "ls -la" })),
        &policy,
        AiPolicySafetyMode::Default,
        None,
    );
    assert_eq!(default_run.decision, AiPolicyDecisionKind::RequireApproval);
    assert_eq!(default_run.reason_code, "policy_requires_approval");

    let default_write = resolve_ai_policy_decision(
        "write_resource",
        Some(&serde_json::json!({ "resource": "file" })),
        &policy,
        AiPolicySafetyMode::Default,
        None,
    );
    assert_eq!(
        default_write.decision,
        AiPolicyDecisionKind::RequireApproval
    );

    // Bypass mode skips approval for all enabled non-credential tools (execute, write,
    // interactive, and destructive), not only destructive commands.
    for (tool, args, expected_reason) in [
        (
            "run_command",
            serde_json::json!({ "command": "ls -la" }),
            "bypass_allowed",
        ),
        (
            "write_resource",
            serde_json::json!({ "resource": "file" }),
            "bypass_allowed",
        ),
        (
            "send_terminal_input",
            serde_json::json!({ "input": "y\n" }),
            "bypass_allowed",
        ),
        (
            "run_command",
            serde_json::json!({ "command": "rm -rf /tmp/demo" }),
            "bypass_destructive_allowed",
        ),
    ] {
        let decision = resolve_ai_policy_decision(
            tool,
            Some(&args),
            &policy,
            AiPolicySafetyMode::Bypass,
            None,
        );
        assert_eq!(decision.decision, AiPolicyDecisionKind::Allow, "{tool}");
        assert_eq!(decision.reason_code, expected_reason, "{tool}");
    }

    // Disabled tools remain denied even in Bypass mode (both whole-tool and scoped keys).
    let disabled_transfer = resolve_ai_policy_decision(
        "transfer_resource",
        None,
        &policy,
        AiPolicySafetyMode::Bypass,
        None,
    );
    assert_eq!(disabled_transfer.decision, AiPolicyDecisionKind::Deny);
    assert_eq!(disabled_transfer.reason_code, "tool_disabled");

    let disabled_settings = resolve_ai_policy_decision(
        "write_resource",
        Some(&serde_json::json!({ "resource": "settings" })),
        &policy,
        AiPolicySafetyMode::Bypass,
        None,
    );
    assert_eq!(disabled_settings.decision, AiPolicyDecisionKind::Deny);
    assert_eq!(disabled_settings.reason_code, "tool_disabled");

    // Auto mode fast-paths unambiguously read-only shell commands locally, keeps
    // destructive and grey-area actions requiring approval at the policy layer,
    // and still denies disabled tools.
    let auto_readonly_cmd = resolve_ai_policy_decision(
        "run_command",
        Some(&serde_json::json!({ "command": "ls -la | head -n 10" })),
        &policy,
        AiPolicySafetyMode::Auto,
        None,
    );
    assert_eq!(auto_readonly_cmd.decision, AiPolicyDecisionKind::Allow);
    assert_eq!(
        auto_readonly_cmd.reason_code,
        "auto_read_only_command_allowed"
    );

    let auto_grey_cmd = resolve_ai_policy_decision(
        "run_command",
        Some(&serde_json::json!({ "command": "systemctl restart nginx" })),
        &policy,
        AiPolicySafetyMode::Auto,
        None,
    );
    assert_eq!(
        auto_grey_cmd.decision,
        AiPolicyDecisionKind::RequireApproval
    );

    let auto_destructive = resolve_ai_policy_decision(
        "run_command",
        Some(&serde_json::json!({ "command": "rm -rf /tmp/demo" })),
        &policy,
        AiPolicySafetyMode::Auto,
        None,
    );
    assert_eq!(
        auto_destructive.decision,
        AiPolicyDecisionKind::RequireApproval
    );
    assert_eq!(
        auto_destructive.reason_code,
        "destructive_requires_approval"
    );

    let auto_disabled = resolve_ai_policy_decision(
        "transfer_resource",
        None,
        &policy,
        AiPolicySafetyMode::Auto,
        None,
    );
    assert_eq!(auto_disabled.decision, AiPolicyDecisionKind::Deny);
    assert_eq!(auto_disabled.reason_code, "tool_disabled");
}

#[test]
fn application_tool_policy_classifies_mutations_by_action() {
    assert_eq!(
        orchestrator_risk_for_tool(
            "control_host_tool",
            Some(&serde_json::json!({ "action": "kill_session" })),
        ),
        AiActionRisk::Destructive
    );
    assert_eq!(
        orchestrator_risk_for_tool(
            "control_host_tool",
            Some(&serde_json::json!({ "action": "restart" })),
        ),
        AiActionRisk::Execute
    );
    assert_eq!(
        orchestrator_risk_for_tool(
            "manage_forward",
            Some(&serde_json::json!({ "action": "delete" })),
        ),
        AiActionRisk::Destructive
    );
    assert_eq!(
        orchestrator_risk_for_tool(
            "manage_plugin",
            Some(&serde_json::json!({ "action": "uninstall" })),
        ),
        AiActionRisk::Destructive
    );
    assert_eq!(
        orchestrator_risk_for_tool("create_background_task", None),
        AiActionRisk::Write
    );
    assert_eq!(
        orchestrator_risk_for_tool("inspect_host_tools", None),
        AiActionRisk::Read
    );
    assert_eq!(
        orchestrator_risk_for_tool("configure_cloud_sync", None),
        AiActionRisk::Write
    );
}

#[test]
fn cloud_sync_configuration_tool_accepts_non_secret_patch_and_rejects_secret_fields() {
    let patch = serde_json::json!({
        "backend_type": "http-json",
        "endpoint": "https://sync.example.test",
        "auto_upload_interval_mins": 15.0,
        "scope": {
            "sync_connections": true,
            "sync_sensitive_credentials": true,
            "app_settings_sections": ["general", "network"]
        }
    });
    assert_eq!(
        canonicalize_orchestrator_tool_arguments("configure_cloud_sync", patch.clone()),
        Ok(patch)
    );
    assert!(
        canonicalize_orchestrator_tool_arguments(
            "configure_cloud_sync",
            serde_json::json!({ "token": "must-not-cross-the-ai-boundary" })
        )
        .is_err()
    );
    assert!(
        canonicalize_orchestrator_tool_arguments(
            "configure_cloud_sync",
            serde_json::json!({ "scope": {} })
        )
        .is_err()
    );
}

#[test]
fn reasoning_effort_resolution_preserves_priority_and_exact_levels() {
    let provider_overrides = serde_json::json!({
        "provider-1": "high",
        "provider-legacy": "xhigh"
    })
    .as_object()
    .cloned()
    .unwrap();
    let model_overrides = serde_json::json!({
        "provider-1": {
            "model-a": "max"
        },
        "provider-legacy": {
            "model-old": "none"
        }
    })
    .as_object()
    .cloned()
    .unwrap();

    assert_eq!(
        resolve_ai_reasoning_effort(
            Some("off"),
            &provider_overrides,
            &model_overrides,
            Some("provider-1"),
            Some("model-a"),
        ),
        "max"
    );
    assert_eq!(
        resolve_ai_reasoning_effort(
            Some("off"),
            &provider_overrides,
            &model_overrides,
            Some("provider-1"),
            Some("model-b"),
        ),
        "high"
    );
    assert_eq!(
        resolve_ai_reasoning_effort(
            Some("medium"),
            &provider_overrides,
            &model_overrides,
            Some("provider-2"),
            Some("model-a"),
        ),
        "medium"
    );
    assert_eq!(
        resolve_ai_reasoning_effort(
            Some("minimal"),
            &provider_overrides,
            &model_overrides,
            Some("provider-3"),
            Some("model-z"),
        ),
        "minimal"
    );
    assert_eq!(
        resolve_ai_reasoning_effort(
            Some("auto"),
            &provider_overrides,
            &model_overrides,
            Some("provider-legacy"),
            Some("model-old"),
        ),
        "none"
    );
}

#[test]
fn sanitize_json_for_ai_uses_keys_to_redact_short_or_unstructured_secrets() {
    let input = serde_json::json!({
        "apiKey": "short",
        "nested": {
            "Authorization": "opaque credential",
            "output": "export TOKEN=long-secret-value",
        },
        "key": "visible-key-name",
        "usage": {
            "inputTokens": 42,
            "maxToken": 8192,
        },
        "safe": ["visible", 3],
    });

    let sanitized = sanitize_json_for_ai(&input);

    assert_eq!(sanitized["apiKey"], "[REDACTED]");
    assert_eq!(sanitized["nested"]["Authorization"], "[REDACTED]");
    assert_eq!(sanitized["nested"]["output"], "export TOKEN=[REDACTED]");
    assert_eq!(sanitized["key"], "visible-key-name");
    assert_eq!(sanitized["usage"]["inputTokens"], 42);
    assert_eq!(sanitized["usage"]["maxToken"], 8192);
    assert_eq!(sanitized["safe"], serde_json::json!(["visible", 3]));
    assert!(!sanitized.to_string().contains("opaque credential"));
}

#[test]
fn sanitize_api_messages_redacts_provider_content_without_touching_tool_calls() {
    let original = vec![
        chat_message(
            "system-1",
            AiChatRole::System,
            "Custom prompt with API_KEY=secretvalue123456789",
        ),
        AiChatMessage {
            tool_calls: vec![serde_json::json!({
                "id": "call-1",
                "name": "write_resource",
                "arguments": "{\"token\":\"secretvalue123456789\"}",
            })],
            ..chat_message("assistant-1", AiChatRole::Assistant, "")
        },
        AiChatMessage {
            tool_call_id: Some("call-1".to_string()),
            ..chat_message(
                "tool-1",
                AiChatRole::Tool,
                "{\"output\":\"AUTH_TOKEN=secretvalue123456789\"}",
            )
        },
    ];

    let sanitized = crate::context_sanitizer::sanitize_api_messages_for_provider(original.clone());

    assert_eq!(
        original[0].content,
        "Custom prompt with API_KEY=secretvalue123456789"
    );
    assert!(sanitized[0].content.contains("API_KEY=[REDACTED]"));
    assert!(!sanitized[2].content.contains("secretvalue123456789"));
    assert_eq!(sanitized[1].tool_calls, original[1].tool_calls);
}

#[test]
fn shared_provider_key_debug_is_redacted() {
    let key =
        SharedAiProviderKey::new(zeroize::Zeroizing::new("provider-secret-value".to_string()));

    let debug = format!("{key:?}");

    assert_eq!(debug, "SharedAiProviderKey(<redacted>)");
}

#[test]
fn parses_and_sanitizes_follow_up_suggestions() {
    let parsed = parse_ai_suggestions(
        "Answer\n<suggestions>\n<s icon=\"Zap\">Run deploy</s>\n<s icon=\"Search\">Show logs</s>\n</suggestions>",
    );
    assert_eq!(parsed.clean_content, "Answer");
    assert!(parsed.has_suggestions_block);
    assert_eq!(parsed.suggestions.len(), 2);
    assert_eq!(parsed.suggestions[0].icon, "Zap");
    assert_eq!(parsed.suggestions[0].text, "Run deploy");

    assert_eq!(
        ai_visible_suggestion_content("Answer\n<suggestions>\n<s icon=\"Zap\">..."),
        "Answer"
    );

    let parsed = parse_ai_suggestions(
        "Answer\n<suggestions>\n<s icon=\"Search\"></s>\n<s icon=\"Bug\">   </s>\n</suggestions>",
    );

    assert!(parsed.has_suggestions_block);
    assert_eq!(parsed.clean_content, "Answer");
    assert!(parsed.suggestions.is_empty());
    assert_eq!(
        ai_visible_suggestion_content(
            "Answer\n<suggestions>\n<s icon=\"Search\"></s>\n</suggestions>"
        ),
        "Answer"
    );

    let localized_text = "检查连接状态".repeat(25);
    let parsed = parse_ai_suggestions(&format!(
        "Answer\n<suggestions>\n<s icon=\"Search\">{localized_text}</s>\n</suggestions>",
    ));

    assert!(parsed.has_suggestions_block);
    assert_eq!(parsed.clean_content, "Answer");
    assert_eq!(parsed.suggestions.len(), 1);
    assert_eq!(parsed.suggestions[0].text, localized_text);
}

#[test]
fn chat_persistence_save_state_rejects_stale_projection_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    assert_eq!(store.load_state().unwrap(), AiChatState::default());
    let mut state = AiChatState::default();
    let conversation_id =
        state.create_conversation("conversation-stale".into(), Some("Stale".into()), 42, None);
    state.add_message(
        &conversation_id,
        AiChatMessage {
            timestamp_ms: 43,
            turn: Some(serde_json::json!({
                "id": "assistant-1",
                "status": "complete",
                "parts": [{ "type": "text", "text": "fresh projection" }],
                "toolRounds": [],
                "plainTextSummary": "fresh projection",
            })),
            ..chat_message("assistant-1", AiChatRole::Assistant, "fresh projection")
        },
    );

    store
        .save_state_with_projection_updated_at(state.clone(), 2_000)
        .unwrap();

    let mut stale_state = state.clone();
    stale_state.update_message(&conversation_id, "assistant-1", |message| {
        message.content = "stale projection".into();
        message.turn = Some(serde_json::json!({
            "id": "assistant-1",
            "status": "complete",
            "parts": [{ "type": "text", "text": "stale projection" }],
            "toolRounds": [],
            "plainTextSummary": "stale projection",
        }));
    });
    store
        .save_state_with_projection_updated_at(stale_state.clone(), 1_500)
        .unwrap();

    let loaded = store.load_state().unwrap();
    let message = loaded.conversations[0].messages[0].clone();
    assert_eq!(message.content, "fresh projection");
    assert_eq!(
        message
            .turn
            .as_ref()
            .and_then(|turn| turn.get("parts"))
            .and_then(serde_json::Value::as_array)
            .and_then(|parts| parts.first())
            .and_then(|part| part.get("text"))
            .and_then(serde_json::Value::as_str),
        Some("fresh projection")
    );

    stale_state.update_message(&conversation_id, "assistant-1", |message| {
        message.content = "newer projection".into();
    });
    store
        .save_state_with_projection_updated_at(stale_state.clone(), 2_500)
        .unwrap();
    let loaded = store.load_state().unwrap();
    assert_eq!(
        loaded.conversations[0].messages[0].content,
        "newer projection"
    );
}

#[test]
fn chat_persistence_hydrates_interrupted_stream_as_closed_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    let mut state = AiChatState::default();
    let conversation_id = state.create_conversation(
        "conversation-interrupted".into(),
        Some("Interrupted".into()),
        1,
        None,
    );
    state.add_message(
        &conversation_id,
        AiChatMessage {
            timestamp_ms: 2,
            model: Some("deepseek-v4-pro".into()),
            is_streaming: true,
            thinking_content: Some("working".into()),
            tool_calls: vec![serde_json::json!({
                "id": "call-1",
                "name": "get_state",
                "arguments": "{}",
                "status": "running",
                "result": serde_json::Value::Null,
            }), serde_json::json!({
                "id": "question-1", "name": "ask_user", "arguments": "{}",
                "status": "waiting_user", "approvalGeneration": 42,
                "result": {"question":"Which environment?","options":["Staging","Production"]}
            })],
            turn: Some(serde_json::json!({
                "id": "assistant-1",
                "status": "streaming",
                "parts": [
                    { "type": "thinking", "text": "working", "streaming": true },
                    { "type": "tool_call", "id": "call-1", "name": "get_state", "argumentsText": "{}", "status": "complete" },
                    { "type": "text", "text": "Partial answer" }
                ],
                "toolRounds": [{
                    "id": "assistant-1-round-1",
                    "round": 1,
                    "toolCalls": [{
                        "id": "call-1",
                        "name": "get_state",
                        "argumentsText": "{}",
                        "executionState": "running"
                    }]
                }],
                "plainTextSummary": "Partial answer",
            })),
            ..chat_message("assistant-1", AiChatRole::Assistant, "Partial answer")
        },
    );

    store.save_state(state.clone()).unwrap();

    let loaded = store.load_state().unwrap();
    let message = &loaded.conversations[0].messages[0];
    assert!(!message.is_streaming);
    assert_eq!(message.tool_calls[1]["status"], "rejected");
    let turn = message.turn.as_ref().expect("turn");
    assert_eq!(
        turn.get("status").and_then(serde_json::Value::as_str),
        Some("complete")
    );
    assert_eq!(
        turn.pointer("/parts/0/streaming")
            .and_then(serde_json::Value::as_bool),
        Some(false)
    );
    assert_eq!(
        message.tool_calls[0]
            .get("status")
            .and_then(serde_json::Value::as_str),
        Some("rejected")
    );
    assert_eq!(
        turn.pointer("/toolRounds/0/toolCalls/0/approvalState")
            .and_then(serde_json::Value::as_str),
        Some("rejected")
    );
}

#[test]
fn chat_persistence_replays_completed_stream_turn_and_transcript_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    let mut state = AiChatState::default();
    let conversation_id =
        state.create_conversation("conversation-replay".into(), Some("Replay".into()), 1, None);
    state.add_message(
        &conversation_id,
        AiChatMessage {
            timestamp_ms: 2,
            ..chat_message("user-1", AiChatRole::User, "open terminal")
        },
    );
    state.add_message(
        &conversation_id,
        AiChatMessage {
            timestamp_ms: 3,
            model: Some("deepseek-v4-pro".into()),
            thinking_content: Some("Need a terminal".into()),
            turn: Some(serde_json::json!({
                "id": "assistant-1",
                "status": "complete",
                "parts": [
                    { "type": "thinking", "text": "Need a terminal", "streaming": false },
                    { "type": "tool_call", "id": "call-1", "name": "open_app_surface", "argumentsText": "{\"surface\":\"local_terminal\"}", "status": "complete" },
                    { "type": "tool_result", "toolCallId": "call-1", "toolName": "open_app_surface", "success": true, "output": "opened", "durationMs": 12 },
                    { "type": "text", "text": "Opened." }
                ],
                "toolRounds": [{
                    "id": "assistant-1-round-1",
                    "round": 1,
                    "toolCalls": [{
                        "id": "call-1",
                        "name": "open_app_surface",
                        "argumentsText": "{\"surface\":\"local_terminal\"}",
                        "executionState": "completed"
                    }]
                }],
                "plainTextSummary": "Opened.",
            })),
            transcript_ref: Some(serde_json::json!({
                "conversationId": "conversation-replay",
                "startEntryId": "transcript-user-user-1",
                "endEntryId": "assistant-1",
            })),
            ..chat_message("assistant-1", AiChatRole::Assistant, "Opened.")
        },
    );

    store.save_state(state.clone()).unwrap();
    store
        .append_transcript_entries(
            &conversation_id,
            vec![
                PersistedTranscriptEntry {
                    id: "transcript-user-user-1".into(),
                    conversation_id: conversation_id.clone(),
                    turn_id: None,
                    parent_id: None,
                    timestamp: 2,
                    kind: "user_message".into(),
                    payload: serde_json::json!({ "messageId": "user-1", "role": "user", "content": "open terminal" }),
                },
                PersistedTranscriptEntry {
                    id: "transcript-assistant-start-assistant-1".into(),
                    conversation_id: conversation_id.clone(),
                    turn_id: Some("assistant-1".into()),
                    parent_id: Some("user-1".into()),
                    timestamp: 3,
                    kind: "assistant_turn_start".into(),
                    payload: serde_json::json!({ "messageId": "assistant-1", "requestMessageId": "user-1" }),
                },
                PersistedTranscriptEntry {
                    id: "transcript-tool-call-call-1".into(),
                    conversation_id: conversation_id.clone(),
                    turn_id: Some("assistant-1".into()),
                    parent_id: Some("assistant-1-round-1".into()),
                    timestamp: 4,
                    kind: "tool_call".into(),
                    payload: serde_json::json!({ "id": "call-1", "name": "open_app_surface", "argumentsText": "{\"surface\":\"local_terminal\"}", "roundId": "assistant-1-round-1" }),
                },
                PersistedTranscriptEntry {
                    id: "transcript-tool-result-call-1".into(),
                    conversation_id: conversation_id.clone(),
                    turn_id: Some("assistant-1".into()),
                    parent_id: Some("call-1".into()),
                    timestamp: 5,
                    kind: "tool_result".into(),
                    payload: serde_json::json!({ "toolCallId": "call-1", "toolName": "open_app_surface", "success": true, "output": "opened", "roundId": "assistant-1-round-1" }),
                },
                PersistedTranscriptEntry {
                    id: "transcript-assistant-parts-assistant-1".into(),
                    conversation_id: conversation_id.clone(),
                    turn_id: Some("assistant-1".into()),
                    parent_id: Some("assistant-1".into()),
                    timestamp: 6,
                    kind: "assistant_part".into(),
                    payload: serde_json::json!({ "completeTurnParts": true }),
                },
                PersistedTranscriptEntry {
                    id: "transcript-assistant-end-assistant-1".into(),
                    conversation_id: conversation_id.clone(),
                    turn_id: Some("assistant-1".into()),
                    parent_id: Some("assistant-1".into()),
                    timestamp: 7,
                    kind: "assistant_turn_end".into(),
                    payload: serde_json::json!({ "messageId": "assistant-1", "status": "complete", "plainTextSummary": "Opened.", "toolRoundCount": 1 }),
                },
            ],
        )
        .unwrap();

    let loaded = store.load_state().unwrap();
    let assistant = &loaded.conversations[0].messages[1];
    let part_types = assistant
        .turn
        .as_ref()
        .and_then(|turn| turn.get("parts"))
        .and_then(serde_json::Value::as_array)
        .expect("parts")
        .iter()
        .map(|part| {
            part.get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        part_types,
        vec!["thinking", "tool_call", "tool_result", "text"]
    );

    drop(store);
    let db = redb::Database::create(&path).unwrap();
    let read = db.begin_read().unwrap();
    let transcript_index = read
        .open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "conversation_transcript",
        ))
        .unwrap();
    let transcript_table = read
        .open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "ai_chat_transcript",
        ))
        .unwrap();
    let ids: Vec<String> = rmp_serde::from_slice(
        transcript_index
            .get("conversation-replay")
            .unwrap()
            .unwrap()
            .value(),
    )
    .unwrap();
    let kinds = ids
        .iter()
        .map(|id| {
            let entry: PersistedTranscriptEntry =
                rmp_serde::from_slice(transcript_table.get(id.as_str()).unwrap().unwrap().value())
                    .unwrap();
            entry.kind
        })
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        vec![
            "user_message",
            "assistant_turn_start",
            "tool_call",
            "tool_result",
            "assistant_part",
            "assistant_turn_end",
        ]
    );
}

#[test]
fn chat_persistence_appends_transcript_and_diagnostic_events() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    let transcript = PersistedTranscriptEntry {
        id: "tr-1".into(),
        conversation_id: "conversation-1".into(),
        turn_id: Some("assistant-1".into()),
        parent_id: Some("message-1".into()),
        timestamp: 44,
        kind: "assistant_turn_start".into(),
        payload: serde_json::json!({ "messageId": "assistant-1" }),
    };
    let diagnostic = PersistedDiagnosticEvent {
        id: "diag-1".into(),
        conversation_id: "conversation-1".into(),
        turn_id: Some("assistant-1".into()),
        round_id: None,
        timestamp: 45,
        event_type: "budget_level_changed".into(),
        data: serde_json::json!({ "source": "sidebar", "nextLevel": 2 }),
    };

    store
        .append_transcript_entries("conversation-1", vec![transcript])
        .unwrap();
    store
        .append_diagnostic_events("conversation-1", vec![diagnostic.clone()])
        .unwrap();
    store
        .append_diagnostic_events("conversation-1", vec![diagnostic.clone()])
        .unwrap();

    let tail = store.diagnostic_tail("conversation-1", 10).unwrap();
    assert_eq!(tail, vec![diagnostic]);

    drop(store);
    let db = redb::Database::create(&path).unwrap();
    let read = db.begin_read().unwrap();
    let transcript_index = read
        .open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "conversation_transcript",
        ))
        .unwrap();
    let transcript_ids: Vec<String> = rmp_serde::from_slice(
        transcript_index
            .get("conversation-1")
            .unwrap()
            .unwrap()
            .value(),
    )
    .unwrap();
    assert_eq!(transcript_ids, vec!["tr-1"]);
    let diagnostic_index = read
        .open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "conversation_diagnostic_events",
        ))
        .unwrap();
    let diagnostic_ids: Vec<String> = rmp_serde::from_slice(
        diagnostic_index
            .get("conversation-1")
            .unwrap()
            .unwrap()
            .value(),
    )
    .unwrap();
    assert_eq!(diagnostic_ids, vec!["diag-1"]);
}

#[test]
fn chat_persistence_redacts_transcript_and_diagnostic_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    store
        .append_transcript_entries(
            "conversation-secret",
            vec![PersistedTranscriptEntry {
                id: "tr-secret".into(),
                conversation_id: "conversation-secret".into(),
                turn_id: Some("assistant-secret".into()),
                parent_id: None,
                timestamp: 44,
                kind: "tool_result".into(),
                payload: serde_json::json!({
                    "apiKey": "short-secret",
                    "output": "export TOKEN=transcript-secret-value",
                }),
            }],
        )
        .unwrap();
    store
        .append_diagnostic_events(
            "conversation-secret",
            vec![PersistedDiagnosticEvent {
                id: "diag-secret".into(),
                conversation_id: "conversation-secret".into(),
                turn_id: Some("assistant-secret".into()),
                round_id: None,
                timestamp: 45,
                event_type: "tool_result".into(),
                data: serde_json::json!({
                    "Authorization": "Bearer diagnostic-secret-value",
                }),
            }],
        )
        .unwrap();

    let diagnostic = store
        .diagnostic_tail("conversation-secret", 1)
        .unwrap()
        .pop()
        .expect("diagnostic");
    assert_eq!(diagnostic.data["Authorization"], "[REDACTED]");
    assert!(
        !diagnostic
            .data
            .to_string()
            .contains("diagnostic-secret-value")
    );

    drop(store);
    let db = redb::Database::create(&path).unwrap();
    let read = db.begin_read().unwrap();
    // Inspect the durable row rather than only the caller-owned input.
    let transcript_table = read
        .open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "ai_chat_transcript",
        ))
        .unwrap();
    let stored = transcript_table.get("tr-secret").unwrap().unwrap();
    let transcript: PersistedTranscriptEntry = rmp_serde::from_slice(stored.value()).unwrap();
    assert_eq!(transcript.payload["apiKey"], "[REDACTED]");
    assert!(!transcript.payload.to_string().contains("short-secret"));
    assert!(
        !transcript
            .payload
            .to_string()
            .contains("transcript-secret-value")
    );
}

#[test]
fn chat_persistence_redacts_conversation_projection_before_storage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    let mut state = AiChatState::default();
    let conversation_id = state.create_conversation(
        "conversation-secret".into(),
        Some("API_KEY=title-secret-value".into()),
        42,
        None,
    );
    let mut message = chat_message(
        "assistant-secret",
        AiChatRole::Assistant,
        "export TOKEN=content-secret-value",
    );
    message.context = Some("Authorization: Bearer context-secret-value".into());
    message.thinking_content = Some("password=thinking-secret-value".into());
    message.tool_calls = vec![serde_json::json!({
        "id": "tool-secret",
        "arguments": "{\"apiKey\":\"short\"}",
    })];
    message.turn = Some(serde_json::json!({
        "parts": [{
            "type": "guardrail",
            "rawText": "PRIVATE_KEY=turn-secret-value",
        }],
    }));
    state.add_message(&conversation_id, message);
    state.conversations[0].session_metadata = Some(serde_json::json!({
        "authToken": "metadata-secret-value",
    }));

    store.save_state(state).unwrap();

    let loaded = store.load_state().unwrap();
    let retained = format!("{loaded:?}");
    for secret in [
        "title-secret-value",
        "content-secret-value",
        "context-secret-value",
        "thinking-secret-value",
        "\"short\"",
        "turn-secret-value",
        "metadata-secret-value",
    ] {
        assert!(!retained.contains(secret));
    }
    assert!(retained.contains("[REDACTED]"));
}

#[test]
fn legacy_runtime_history_fixture_is_readable_and_non_actionable() {
    const LEGACY_HANDLE: &str = "rt_0123456789abcdef0123456789abcdef";
    const FIXTURE_SECRET: &str = "fixture-secret-value";
    let state: AiChatState =
        serde_json::from_str(include_str!("testdata/legacy_conversation_2_0_13.json"))
            .expect("the checked-in legacy fixture is valid");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);

    store.save_state(state).unwrap();
    let loaded = store.load_state().unwrap();
    let conversation = &loaded.conversations[0];
    assert_eq!(conversation.title, "Legacy runtime history");
    assert!(
        conversation.messages[1]
            .content
            .contains("completed successfully"),
        "legacy visible history remains readable"
    );
    let tool_call = conversation.messages[1].tool_calls[0]
        .as_object()
        .expect("persisted tool call");
    assert_eq!(tool_call.get("historical"), Some(&serde_json::json!(true)));
    assert_eq!(tool_call.get("actionable"), Some(&serde_json::json!(false)));

    let projection = serde_json::to_string(&loaded).unwrap();
    for forbidden in [
        LEGACY_HANDLE,
        FIXTURE_SECRET,
        "\"target_id\"",
        "\"targetId\"",
        "\"sessionId\"",
        "\"node_id\"",
        "\"nodeId\"",
        "\"tab_id\"",
        "\"tabId\"",
        "\"pane_id\"",
        "\"paneId\"",
        "\"runtimeEpoch\"",
    ] {
        assert!(
            !projection.contains(forbidden),
            "persisted projection retained forbidden runtime authority: {forbidden}"
        );
    }

    store.save_state(loaded.clone()).unwrap();
    assert_eq!(
        store.load_state().unwrap(),
        loaded,
        "projection-time migration must be idempotent"
    );
    drop(store);
    let stored_bytes = std::fs::read(path).unwrap();
    assert!(
        !stored_bytes
            .windows(LEGACY_HANDLE.len())
            .any(|window| window == LEGACY_HANDLE.as_bytes())
    );
    assert!(
        !stored_bytes
            .windows(FIXTURE_SECRET.len())
            .any(|window| window == FIXTURE_SECRET.as_bytes())
    );
}

#[test]
fn chat_persistence_hydrates_round_summaries_from_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    let mut state = AiChatState::default();
    let conversation_id =
        state.create_conversation("conversation-1".into(), Some("Hello".into()), 42, None);
    let mut assistant = chat_message("assistant-1", AiChatRole::Assistant, "answer");
    assistant.turn = Some(serde_json::json!({
        "id": "assistant-1",
        "status": "complete",
        "plainTextSummary": "answer",
        "parts": [],
        "toolRounds": [{
            "id": "assistant-1-round-1",
            "round": 1,
            "toolCalls": [],
        }],
        "pendingSummaries": [],
    }));
    state.add_message(
        &conversation_id,
        chat_message("user-1", AiChatRole::User, "hello"),
    );
    state.add_message(&conversation_id, assistant);
    store.save_state(state.clone()).unwrap();
    store
        .append_transcript_entries(
            &conversation_id,
            vec![PersistedTranscriptEntry {
                id: "summary-1".into(),
                conversation_id: conversation_id.clone(),
                turn_id: Some("assistant-1".into()),
                parent_id: Some("assistant-1-round-1".into()),
                timestamp: 45,
                kind: "summary_created".into(),
                payload: serde_json::json!({
                    "messageId": "assistant-1",
                    "summaryText": "run_command: ok - printed cwd",
                    "summaryKind": "round",
                    "roundId": "assistant-1-round-1",
                    "source": "background",
                    "summarizationMode": "background",
                    "contextLengthBefore": 256,
                }),
            }],
        )
        .unwrap();

    let loaded = store.load_conversation(&conversation_id).unwrap().unwrap();
    let assistant = loaded
        .messages
        .iter()
        .find(|message| message.id == "assistant-1")
        .expect("assistant message");
    let turn = assistant.turn.as_ref().expect("assistant turn");
    let round = &turn
        .get("toolRounds")
        .and_then(serde_json::Value::as_array)
        .expect("tool rounds")[0];
    assert_eq!(round["summary"], "run_command: ok - printed cwd");
    assert_eq!(round["summaryMetadata"]["contextLengthBefore"], 256);
    assert_eq!(
        turn.get("pendingSummaries")
            .and_then(serde_json::Value::as_array)
            .map(Vec::len),
        Some(0)
    );
}

#[test]
fn chat_persistence_loads_metadata_before_suggestions_and_message_branches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat_history.redb");
    let store = AiChatPersistenceStore::new(&path);
    let mut state = AiChatState::default();
    let older = state.create_conversation("older".into(), Some("Older".into()), 1, None);
    let mut older_message = chat_message("older-message", AiChatRole::User, "old");
    older_message.branches = Some(AiMessageBranches {
        refs: Default::default(),
        total: 2,
        active_index: 1,
        tails: HashMap::from([(
            0,
            vec![
                chat_message("message-old", AiChatRole::User, "old prompt"),
                chat_message("reply-old", AiChatRole::Assistant, "old reply"),
            ],
        )]),
    });
    state.add_message(&older, older_message);
    let newer = state.create_conversation("newer".into(), Some("Newer".into()), 3, None);
    let mut reply = chat_message("newer-message", AiChatRole::Assistant, "new");
    reply.suggestions = vec![AiFollowUpSuggestion {
        icon: "Zap".into(),
        text: "Run deploy".into(),
    }];
    state.add_message(&newer, reply);
    store.save_state(state).unwrap();

    let reloaded = store.load_state().unwrap();
    assert_eq!(reloaded.active_conversation_id.as_deref(), Some("newer"));
    assert!(reloaded.conversations[0].messages_loaded);
    assert_eq!(reloaded.conversations[0].messages[0].content, "new");
    let suggestions = &reloaded.conversations[0].messages[0].suggestions;
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0].icon, "Zap");
    assert_eq!(suggestions[0].text, "Run deploy");
    assert!(!reloaded.conversations[1].messages_loaded);
    assert!(reloaded.conversations[1].messages.is_empty());
    assert_eq!(reloaded.conversations[1].message_count, 1);

    let older_full = store.load_conversation("older").unwrap().unwrap();
    assert!(older_full.messages_loaded);
    assert_eq!(older_full.messages[0].content, "old");
    let branches = older_full.messages[0].branches.as_ref().unwrap();
    assert_eq!(branches.total, 2);
    assert_eq!(branches.active_index, 1);
    assert_eq!(branches.tails[&0][0].content, "old prompt");
    assert_eq!(branches.tails[&0][1].content, "old reply");
}

#[test]
fn chat_persistence_keeps_all_conversations_and_long_histories_across_repeated_saves() {
    let dir = tempfile::tempdir().unwrap();
    let store = AiChatPersistenceStore::new(&dir.path().join("chat_history.redb"));
    let mut state = AiChatState::default();
    for index in 0..125 {
        state.create_conversation(
            format!("conversation-{index}"),
            Some(format!("Conversation {index}")),
            index,
            None,
        );
    }
    let conversation_id =
        state.create_conversation("long-conversation".into(), Some("Long".into()), 1000, None);
    for index in 0..2_105 {
        let mut message = chat_message(
            &format!("message-{index}"),
            AiChatRole::User,
            &format!("content-{index}"),
        );
        // Equal timestamps preserve the insertion-order contract; the active history is newer.
        message.timestamp_ms = 1000;
        state.add_message(&conversation_id, message);
    }
    store.save_state(state).unwrap();

    for _ in 0..2 {
        let reloaded = store.load_state().unwrap();
        assert_eq!(
            reloaded
                .conversations
                .iter()
                .map(|conversation| conversation.id.clone())
                .collect::<std::collections::BTreeSet<_>>(),
            (0..125)
                .map(|index| format!("conversation-{index}"))
                .chain(std::iter::once("long-conversation".to_string()))
                .collect::<std::collections::BTreeSet<_>>()
        );
        let messages = &reloaded
            .conversations
            .iter()
            .find(|conversation| conversation.id == "long-conversation")
            .unwrap()
            .messages;
        assert_eq!(
            messages
                .iter()
                .map(|message| (message.id.clone(), message.content.clone()))
                .collect::<Vec<_>>(),
            (0..2_105)
                .map(|index| (format!("message-{index}"), format!("content-{index}")))
                .collect::<Vec<_>>()
        );
        store.save_state(reloaded).unwrap();
        assert_eq!(
            store
                .load_conversation("conversation-0")
                .unwrap()
                .unwrap()
                .title,
            "Conversation 0"
        );
    }
}

#[test]
fn openai_stream_parser_extracts_content_and_done() {
    let parsed = parse_openai_data_line(
        r#"data: {"choices":[{"delta":{"content":"hello"},"finish_reason":null}]}"#,
    );
    assert!(parsed.saw_frame);
    assert_eq!(parsed.events, vec![AiStreamEvent::Content("hello".into())]);

    let done = parse_openai_data_line("data: [DONE]");
    assert_eq!(done.events, vec![AiStreamEvent::Done]);
}

fn assistant_tool_call_message(
    id: &str,
    content: &str,
    thinking_content: Option<&str>,
    tool_call_id: &str,
) -> AiChatMessage {
    let mut message = chat_message(id, AiChatRole::Assistant, content);
    message.timestamp_ms = 2;
    message.thinking_content = thinking_content.map(str::to_string);
    message.tool_calls = vec![serde_json::json!({
        "id": tool_call_id,
        "name": "open_app_surface",
        "arguments": "{\"surface\":\"local_terminal\"}"
    })];
    message
}

fn tool_result_message(id: &str, tool_call_id: &str) -> AiChatMessage {
    let mut message = chat_message(id, AiChatRole::Tool, "{\"ok\":true}");
    message.timestamp_ms = 3;
    message.tool_call_id = Some(tool_call_id.into());
    message
}

#[test]
fn deepseek_tool_requests_replay_thinking_across_turns() {
    let mut previous_answer = chat_message("a0", AiChatRole::Assistant, "previous answer");
    previous_answer.thinking_content = Some("prior reasoning without tools".into());
    let messages = vec![
        chat_message("u0", AiChatRole::User, "first request"),
        previous_answer,
        chat_message("u1", AiChatRole::User, "old request"),
        assistant_tool_call_message("a1", "", Some("old reasoning"), "old-call"),
        tool_result_message("t1", "old-call"),
        chat_message("u2", AiChatRole::User, "please open a terminal"),
        assistant_tool_call_message("a2", "", None, "current-call"),
        tool_result_message("t2", "current-call"),
    ];

    let mut config = test_stream_config("deepseek");
    config.model = "deepseek-flash".into();
    config.tools.push(AiToolDefinition {
        name: "open_app_surface".into(),
        description: "Open a workspace surface".into(),
        parameters: serde_json::json!({"type": "object"}),
    });
    let converted = openai_chat_messages(&config, &messages);
    assert_eq!(
        converted[1]["reasoning_content"],
        "prior reasoning without tools"
    );
    assert_eq!(converted[3]["reasoning_content"], "old reasoning");
    assert_eq!(converted[6]["reasoning_content"], "");
    assert_eq!(converted[7]["tool_call_id"], "current-call");

    config.reasoning_effort = Some("none".into());
    let converted = openai_chat_messages(&config, &messages);
    assert!(
        converted
            .iter()
            .all(|message| message.get("reasoning_content").is_none())
    );
}

#[tokio::test]
async fn chat_completions_tool_followup_reports_safe_provider_errors() {
    for (status, content_type, body, expected, http_status) in [
        (
            "400 Bad Request",
            "application/json",
            r#"{"error":{"message":"maximum context length is 65536 tokens; private-fixture"}}"#,
            "chat_context_limit:400",
            Some(400),
        ),
        (
            "400 Bad Request",
            "application/json",
            r#"{"error":{"message":"The `reasoning_content` in the thinking mode must be passed back to the API. Bearer private-fixture"}}"#,
            "chat_thinking_context:400",
            Some(400),
        ),
        (
            "402 Payment Required",
            "application/json",
            r#"{"error":{"message":"Insufficient Balance: private-fixture"}}"#,
            "chat_balance:402",
            Some(402),
        ),
        (
            "200 OK",
            "text/event-stream",
            "data: {\"error\":{\"code\":\"server_error\",\"message\":\"terminal-private-output\"}}\n\ndata: [DONE]\n\n",
            "chat_unavailable",
            None,
        ),
    ] {
        let (url, server) = responses::mock_response(status, body.to_owned(), content_type).await;
        let mut config = test_stream_config("deepseek");
        config.model = "deepseek-flash".into();
        config.provider_id = Some("fixture-overflow".into());
        config.base_url = url;
        let messages = vec![
            chat_message("user", AiChatRole::User, "check"),
            assistant_tool_call_message("assistant", "", Some("think"), "call-1"),
            tool_result_message("tool", "call-1"),
        ];
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        stream_chat_completion(config, messages, tx).await;
        assert_eq!(rx.recv().await, Some(AiStreamEvent::Error(expected.into())));
        assert_eq!(rx.recv().await, None);
        assert_eq!(stream_error_http_status(expected), http_status);
        if expected == "chat_context_limit:400" {
            assert_eq!(
                learned_context_window(Some("fixture-overflow"), "deepseek-flash"),
                Some(65_536)
            );
        }
        assert!(stream_error_label(expected).is_some());
        let (headers, request) = server.await.unwrap();
        assert_eq!(
            headers.lines().next(),
            Some("POST /v1/chat/completions HTTP/1.1")
        );
        assert_eq!(request["messages"][2]["tool_call_id"], "call-1");
    }
}

#[test]
fn openai_compatible_tool_subturn_preserves_reasoning_for_kimi_style_models() {
    let messages = vec![
        chat_message("u1", AiChatRole::User, "old request"),
        assistant_tool_call_message("a1", "", Some("kimi reasoning"), "call-1"),
        tool_result_message("t1", "call-1"),
        chat_message("u2", AiChatRole::User, "next request"),
    ];

    let converted = openai_chat_messages(&test_stream_config("openai_compatible"), &messages);
    assert_eq!(
        converted[1]["reasoning_content"].as_str(),
        Some("kimi reasoning")
    );
}

#[test]
fn kimi_preserves_reasoning_for_assistant_turns_without_tools() {
    let mut assistant = chat_message("a1", AiChatRole::Assistant, "answer");
    assistant.thinking_content = Some("kimi reasoning".to_string());

    let mut config = test_stream_config("kimi");
    config.model = "kimi-k3".to_string();
    let converted = openai_chat_messages(&config, &[assistant]);
    assert_eq!(
        converted[0]["reasoning_content"].as_str(),
        Some("kimi reasoning")
    );
}

#[test]
fn gemini_messages_merge_roles_and_system_instruction() {
    let messages = vec![
        chat_message("1", AiChatRole::System, "sys"),
        chat_message("2", AiChatRole::User, "one"),
        chat_message("3", AiChatRole::User, "two"),
        chat_message("4", AiChatRole::Assistant, "answer"),
    ];
    let (system, contents) = gemini_chat_contents(&messages, "gemini-2.5-flash");
    assert_eq!(system.as_deref(), Some("sys"));
    assert_eq!(contents[0]["role"], "user");
    assert_eq!(contents[0]["parts"][0]["text"], "one");
    assert_eq!(contents[0]["parts"][1]["text"], "two");
    assert_eq!(contents[1]["role"], "model");

    let messages = vec![
        chat_message("1", AiChatRole::System, "sys"),
        chat_message("2", AiChatRole::System, ""),
        chat_message("3", AiChatRole::User, "one"),
    ];
    let (system, _) = gemini_chat_contents(&messages, "gemini-2.5-flash");
    assert_eq!(system.as_deref(), Some("sys\n\n"));

    let messages = vec![
        chat_message("1", AiChatRole::System, ""),
        chat_message("2", AiChatRole::System, "sys"),
        chat_message("3", AiChatRole::User, "one"),
    ];
    let (system, _) = gemini_chat_contents(&messages, "gemini-2.5-flash");
    assert_eq!(system.as_deref(), Some("sys"));

    let body = gemini_chat_body(
        &test_stream_config("gemini"),
        &[chat_message("1", AiChatRole::System, "")],
    );
    assert!(body.get("system_instruction").is_none());
}

#[test]
fn anthropic_and_gemini_stream_parsers_extract_content() {
    let anthropic = parse_anthropic_data_line(
        r#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}"#,
    );
    assert_eq!(anthropic.events, vec![AiStreamEvent::Content("hi".into())]);

    let gemini = parse_gemini_data_line(
        r#"data: {"candidates":[{"content":{"parts":[{"text":"hello"}]}}]}"#,
    );
    assert_eq!(
        gemini.events,
        vec![
            AiStreamEvent::ProviderResponsePart {
                provider_type: "gemini".to_string(),
                part: serde_json::json!({"text": "hello"}),
            },
            AiStreamEvent::Content("hello".into()),
        ]
    );

    let gemini_tool = parse_gemini_data_line(
        r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"name":"get_state","args":{"scope":"active"}}}]}}]}"#,
    );
    assert_eq!(gemini_tool.events.len(), 2);
    match &gemini_tool.events[1] {
        AiStreamEvent::ToolCallComplete {
            name, arguments, ..
        } => {
            assert_eq!(name, "get_state");
            assert_eq!(arguments, "{\"scope\":\"active\"}");
        }
        other => panic!("expected Gemini tool call, got {other:?}"),
    }

    let gemini_array_tool = parse_gemini_data_line(
        r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"name":"get_state","args":["scope","active"]}}]}}]}"#,
    );
    match &gemini_array_tool.events[1] {
        AiStreamEvent::ToolCallComplete { arguments, .. } => {
            assert_eq!(arguments, "[\"scope\",\"active\"]");
        }
        other => panic!("expected Gemini tool call, got {other:?}"),
    }

    let gemini_empty_string_tool = parse_gemini_data_line(
        r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"name":"get_state","args":""}}]}}]}"#,
    );
    match &gemini_empty_string_tool.events[1] {
        AiStreamEvent::ToolCallComplete { arguments, .. } => {
            assert_eq!(arguments, "{}");
        }
        other => panic!("expected Gemini tool call, got {other:?}"),
    }
}

#[test]
fn gemini_signed_parts_round_trip_without_rebuilding() {
    let line = r#"data: {"candidates":[{"content":{"parts":[{"text":"checking","thoughtSignature":"text-signature"},{"functionCall":{"name":"get_state","args":{"scope":"active"}},"thoughtSignature":"call-signature"}]}}]}"#;
    let parsed = parse_gemini_data_line(line);
    let mut assistant = chat_message("assistant", AiChatRole::Assistant, "checking");
    let mut provider_parts = Vec::new();

    for event in parsed.events {
        match event {
            AiStreamEvent::ProviderResponsePart {
                provider_type,
                part,
            } if provider_type == "gemini" => provider_parts.push(part),
            AiStreamEvent::ToolCallComplete {
                id,
                name,
                arguments,
            } => upsert_ai_tool_call(&mut assistant, &id, &name, &arguments, "completed"),
            _ => {}
        }
    }
    set_ai_provider_parts(&mut assistant, "gemini", provider_parts);

    let (_, contents) = gemini_chat_contents(&[assistant], "gemini-2.5-flash");

    assert_eq!(
        contents[1]["parts"],
        serde_json::json!([
            {
                "text": "checking",
                "thoughtSignature": "text-signature",
            },
            {
                "functionCall": {
                    "name": "get_state",
                    "args": { "scope": "active" },
                },
                "thoughtSignature": "call-signature",
            },
        ])
    );
}

#[path = "responses_tests.rs"]
mod responses;

#[test]
fn provider_token_limits_are_not_reported_as_completed_turns() {
    assert_eq!(
        parse_openai_data_line(
            r#"data: {"choices":[{"delta":{"content":"partial"},"finish_reason":"length"}]}"#
        )
        .events,
        vec![
            AiStreamEvent::Content("partial".into()),
            AiStreamEvent::Error("ai_output_incomplete".into())
        ]
    );
    let events=parse_gemini_data_line(r#"data: {"candidates":[{"content":{"parts":[{"text":"partial"}]},"finishReason":"MAX_TOKENS"}]}"#).events;
    assert_eq!(
        events.last(),
        Some(&AiStreamEvent::Error("ai_output_incomplete".into()))
    );
    assert_eq!(
        parse_anthropic_data_line(
            r#"data: {"type":"message_delta","delta":{"stop_reason":"max_tokens"}}"#
        )
        .events,
        vec![AiStreamEvent::Error("ai_output_incomplete".into())]
    );
}

#[tokio::test]
async fn xai_template_discovers_language_models_with_the_stored_key() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut provider = new_provider_from_template(
        provider_template_by_type("xai"),
        "grok-provider".into(),
        "xAI (Grok)".into(),
        1,
    );
    assert_eq!(provider["baseUrl"], "https://api.x.ai/v1");
    assert_eq!(provider["apiProtocol"], "responses");
    assert_eq!(provider["models"], serde_json::json!(["grok-4.6"]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    provider["baseUrl"] =
        serde_json::json!(format!("http://{}/v1", listener.local_addr().unwrap()));
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            headers.push(stream.read_u8().await.unwrap());
        }
        let headers = String::from_utf8(headers).unwrap();
        assert!(headers.starts_with("GET /v1/language-models HTTP/1.1"));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("\r\nx-custom-routing: route-a\r\n")
        );
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-key")
        );
        let body = serde_json::json!({"models":[{"id":"grok-4.6","input_modalities":["text","image"],"output_modalities":["text"]},{"id":"grok-4.5","output_modalities":["text"]}]}).to_string();
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    });
    let view = provider_views(&[provider])[0].clone();
    assert_eq!(view.api_protocol, AiApiProtocol::Responses);
    let headers = SharedAiProviderHeaders::new(vec![(
        "X-Custom-Routing".into(),
        zeroize::Zeroizing::new("route-a".into()),
    )]);
    let protected = SharedAiProviderHeaders::new(vec![(
        "Authorization".into(),
        zeroize::Zeroizing::new("override".into()),
    )]);
    assert!(
        fetch_provider_models(
            view.clone(),
            Some(zeroize::Zeroizing::new("fixture-key".into())),
            Some(&protected),
        )
        .await
        .is_err()
    );
    let refresh = fetch_provider_models(
        view,
        Some(zeroize::Zeroizing::new("fixture-key".into())),
        Some(&headers),
    )
    .await
    .unwrap();
    assert_eq!(refresh.models, vec!["grok-4.5", "grok-4.6"]);
    server.await.unwrap();
    assert_eq!(
        model_context_window(
            "grok-4.6",
            &serde_json::Map::new(),
            None,
            &serde_json::Map::new()
        ),
        500_000
    );
}
