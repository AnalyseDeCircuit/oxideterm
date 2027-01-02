#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt, duplex},
        net::TcpListener,
    };

    #[test]
    fn mcp_output_keeps_distinct_text_and_limits_unicode_without_repeating_json() {
        let mut result: McpCallToolResult = serde_json::from_value(serde_json::json!({
            "content": [{"type":"text","text":"Status"}, {"type":"text","text":"{\"ok\":true}"}],
            "structuredContent": {"ok": true}
        }))
        .unwrap();
        assert_eq!(
            mcp_tool_output(&result),
            (true, "Status\n{\"ok\":true}".into(), false)
        );
        result.content.pop();
        assert_eq!(
            mcp_tool_output(&result),
            (true, "Status\n{\n  \"ok\": true\n}".into(), false)
        );
        result.content.clear();
        result.structured_content = Some(Value::String("界".repeat(8192)));
        assert_eq!(
            mcp_tool_output(&result),
            (true, format!("\"{}", "界".repeat(8191)), true)
        );

        let mut resource = McpResourceContent {
            uri: "test://body".into(),
            mime_type: None,
            text: Some("界".repeat(8192)),
            blob: None,
        };
        assert_eq!(
            mcp_resource_output(std::slice::from_ref(&resource)),
            ("界".repeat(8192), false)
        );
        resource.text.as_mut().unwrap().push('!');
        assert_eq!(mcp_resource_output(&[resource]), ("界".repeat(8192), true));
    }

    #[test]
    fn tool_images_decode_mcp_blocks_without_leaking_binary_into_text() {
        let pixels = image::RgbImage::from_pixel(2400, 1200, image::Rgb([210, 100, 40]));
        let mut png = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(png.get_ref());
        let payload = serde_json::json!({"content":[
            {"type":"text","text":"Captured"},
            {"type":"image","mimeType":"image/png","data":data}
        ]});
        let mut result: McpCallToolResult = serde_json::from_value(payload.clone()).unwrap();
        assert!(!format!("{result:?}").contains(&data));
        let images = result.take_images().unwrap();
        assert_eq!(
            images
                .iter()
                .map(|image| (image.width, image.height))
                .collect::<Vec<_>>(),
            [(2000, 1000)]
        );
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(images[0].data.as_deref().unwrap())
            .unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(decoded.get_pixel(1000, 500).0, [210, 100, 40]);
        assert_eq!(mcp_tool_output(&result), (true, "Captured".into(), false));
        assert!(!serde_json::to_string(&result).unwrap().contains(&data));
        for (mime, data) in [
            ("image/png", "not base64!"),
            ("image/png", "bm90IGFuIGltYWdl"),
            ("image/svg+xml", "cGl4ZWw="),
        ] {
            let mut bad: McpCallToolResult = serde_json::from_value(serde_json::json!({"content":[
                {"type":"image","mimeType":mime,"data":data}
            ]}))
            .unwrap();
            assert!(bad.take_images().is_err(), "{mime}");
        }
        let mut too_many: McpCallToolResult = serde_json::from_value(serde_json::json!({
            "content":vec![payload["content"][1].clone(); crate::AI_IMAGE_MAX_ATTACHMENTS + 1]
        }))
        .unwrap();
        assert!(too_many.take_images().is_err());
    }

    #[tokio::test]
    async fn stdout_reader_dispatches_supported_framing_and_header_orders() {
        let body = r#"{"jsonrpc":"2.0","id":7,"result":{"ok":true}}"#;
        for (name, message) in [
            (
                "content-length",
                format!("Content-Length: {}\r\n\r\n{body}", body.len()),
            ),
            ("line-json", format!("{body}\n")),
            (
                "header-order",
                format!(
                    "Content-Type: application/json\r\nContent-length: {}\r\n\r\n{body}",
                    body.len()
                ),
            ),
        ] {
            let (client, mut server) = duplex(1024);
            let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
            let (tx, rx) = oneshot::channel();
            pending.lock().await.insert(7, tx);
            let task = tokio::spawn(stdout_reader_loop(
                BufReader::new(client),
                pending,
                broadcast::channel(1).0,
                name.to_string(),
            ));
            server.write_all(message.as_bytes()).await.unwrap();
            assert_eq!(
                rx.await.unwrap().unwrap(),
                serde_json::json!({"ok": true}),
                "{name}"
            );
            drop(server);
            task.await.unwrap();
        }
    }

    #[tokio::test]
    async fn stdout_reader_rejects_pending_requests_on_close_and_invalid_frames() {
        let body = r#"{"jsonrpc":"2.0","id":11}"#;
        for (case, id, message, expected) in [
            ("close", 1, None, "MCP server closed stdout"),
            (
                "invalid-length",
                9,
                Some("Content-Length: 999999999\r\n\r\n{}".to_string()),
                "MCP server closed stdout",
            ),
            (
                "missing-result",
                11,
                Some(format!("Content-Length: {}\r\n\r\n{body}", body.len())),
                "MCP response missing result",
            ),
        ] {
            let (client, server) = duplex(1024);
            let mut server = Some(server);
            let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
            let (tx, rx) = oneshot::channel();
            pending.lock().await.insert(id, tx);
            let task = tokio::spawn(stdout_reader_loop(
                BufReader::new(client),
                pending,
                broadcast::channel(1).0,
                case.to_string(),
            ));
            if let Some(message) = message {
                server
                    .as_mut()
                    .unwrap()
                    .write_all(message.as_bytes())
                    .await
                    .unwrap();
            } else {
                drop(server.take());
            }
            // Invalid frames must reject the pending request before the peer closes.
            let error = tokio::time::timeout(Duration::from_secs(2), rx)
                .await
                .unwrap_or_else(|_| panic!("{case}: pending request was not rejected"))
                .unwrap()
                .unwrap_err();
            assert_eq!(error.to_string(), expected, "{case}");
            drop(server);
            task.await.unwrap();
        }
    }

    #[tokio::test]
    async fn dropping_registry_clone_does_not_stop_shared_processes() {
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        let ordinary_clone = registry.clone();

        drop(ordinary_clone);
        // Give cleanup tasks a deterministic opportunity to run on the test runtime.
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }

        assert_eq!(
            registry
                .processes
                .stop_all_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            0
        );

        registry.shutdown().await;
        assert_eq!(
            registry
                .processes
                .stop_all_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[test]
    fn validate_mcp_env_blocks_injection_variables() {
        let mut env = HashMap::new();
        env.insert("LD_PRELOAD".to_string(), "evil.so".to_string());
        assert!(validate_mcp_env(&env).is_err());
        env.clear();
        env.insert(
            "Node_Options".to_string(),
            "--require ./evil.js".to_string(),
        );
        assert!(validate_mcp_env(&env).is_err());
        env.clear();
        env.insert("PYTHONPATH".to_string(), "/tmp/evil".to_string());
        assert!(validate_mcp_env(&env).is_err());
        env.clear();
        env.insert("PYTHONSTARTUP".to_string(), "/tmp/startup.py".to_string());
        assert!(validate_mcp_env(&env).is_err());
        env.clear();
        env.insert("SAFE".to_string(), "1".to_string());
        assert!(validate_mcp_env(&env).is_ok());
    }

    #[test]
    fn modern_rpc_errors_never_trigger_legacy_http_fallback() {
        for code in [
            MCP_HEADER_MISMATCH,
            MCP_MISSING_REQUIRED_CLIENT_CAPABILITY,
            MCP_UNSUPPORTED_PROTOCOL_VERSION,
        ] {
            let error = McpError::Rpc {
                code,
                message: "modern error".to_string(),
                data: None,
                status: Some(StatusCode::BAD_REQUEST),
            };
            assert!(is_recognized_modern_http_error(&error));
            assert!(!is_legacy_http_probe_error(&error));
        }
        let method_not_found = McpError::Rpc {
            code: JSON_RPC_METHOD_NOT_FOUND,
            message: "method not found".to_string(),
            data: None,
            status: Some(StatusCode::NOT_FOUND),
        };
        assert!(is_recognized_modern_http_error(&method_not_found));
    }

    #[test]
    fn subscription_notifications_are_correlated_by_request_id() {
        let expected_id = serde_json::json!(7);
        let matching = serde_json::json!({
            "params": {
                "_meta": {
                    "io.modelcontextprotocol/subscriptionId": 7
                }
            }
        });
        let stale = serde_json::json!({
            "params": {
                "_meta": {
                    "io.modelcontextprotocol/subscriptionId": 6
                }
            }
        });
        assert!(notification_matches_subscription(&matching, &expected_id));
        assert!(!notification_matches_subscription(&stale, &expected_id));
    }

    #[test]
    fn subscription_acknowledgment_limits_delivered_notifications() {
        let acknowledgment = serde_json::json!({
            "params": {
                "notifications": {
                    "toolsListChanged": true,
                    "resourceSubscriptions": ["test://allowed"]
                }
            }
        });
        let filter = acknowledged_subscription_filter(&acknowledgment).unwrap();
        assert!(subscription_filter_allows_notification(
            &filter,
            &serde_json::json!({ "method": "notifications/tools/list_changed" }),
        ));
        assert!(!subscription_filter_allows_notification(
            &filter,
            &serde_json::json!({ "method": "notifications/resources/list_changed" }),
        ));
        assert!(subscription_filter_allows_notification(
            &filter,
            &serde_json::json!({
                "method": "notifications/resources/updated",
                "params": { "uri": "test://allowed" }
            }),
        ));
        assert!(!subscription_filter_allows_notification(
            &filter,
            &serde_json::json!({
                "method": "notifications/resources/updated",
                "params": { "uri": "test://other" }
            }),
        ));
    }

    #[test]
    fn duplicate_server_names_are_disambiguated() {
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        {
            let mut state = registry.state.write();
            state.server_order = vec!["a".into(), "b".into()];
            for id in ["a", "b"] {
                let mut config =
                    http_test_config(id, McpTransport::StreamableHttp, "http://127.0.0.1");
                config.name = "shared".into();
                state
                    .servers
                    .insert(id.into(), connected_http_state(config, 1, "ping"));
            }
        }
        let names = registry
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .filter(|name| name.starts_with("mcp::"))
            .collect::<Vec<_>>();
        assert_eq!(names, ["mcp::shared#a::ping", "mcp::shared#b::ping"]);
    }

    #[tokio::test]
    async fn mcp_tools_and_resources_follow_config_order() {
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        let names = registry
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect::<Vec<_>>();
        assert!(names.contains(&"list_mcp_resources".to_string()));
        assert!(names.contains(&"read_mcp_resource".to_string()));
        {
            let mut state = registry.state.write();
            state.server_order = vec!["b".to_string(), "a".to_string()];
            let mut server_a = connected_http_state(
                http_test_config("a", McpTransport::StreamableHttp, "http://127.0.0.1/a"),
                1,
                "tool-a",
            );
            server_a.resources.value = vec![McpResource {
                uri: "test://a".to_string(),
                name: "A".to_string(),
                description: None,
                mime_type: None,
            }];
            let mut server_b = connected_http_state(
                http_test_config("b", McpTransport::StreamableHttp, "http://127.0.0.1/b"),
                1,
                "tool-b",
            );
            server_b.resources.value = vec![McpResource {
                uri: "test://b".to_string(),
                name: "B".to_string(),
                description: None,
                mime_type: None,
            }];
            state.servers.insert("a".to_string(), server_a);
            state.servers.insert("b".to_string(), server_b);
        }

        let tool_names = registry
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect::<Vec<_>>();
        let dynamic_names = tool_names
            .into_iter()
            .filter(|name| name.starts_with("mcp::"))
            .collect::<Vec<_>>();
        assert_eq!(dynamic_names, vec!["mcp::b::tool-b", "mcp::a::tool-a"]);

        let resource_uris = registry
            .resources()
            .await
            .into_iter()
            .map(|(resource, _, _)| resource.uri)
            .collect::<Vec<_>>();
        assert_eq!(resource_uris, vec!["test://b", "test://a"]);
    }

    #[tokio::test]
    async fn concurrent_mcp_calls_share_target_refresh_and_discover_new_tools() {
        let (url, requests, task) = spawn_http_probe_server(None).await;
        let (other_url, other_requests, other_task) = spawn_http_probe_server(None).await;
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        {
            let mut state = registry.state.write();
            for (id, endpoint) in [("target", url), ("other", other_url)] {
                let config = http_test_config(id, McpTransport::StreamableHttp, &endpoint);
                let mut server = connected_http_state(config, 1, "ping");
                server.rpc.protocol = Some(McpProtocol::modern_preferred());
                state.servers.insert(id.into(), server);
            }
            rebuild_tool_index(&mut state);
        }
        let (known, new) = tokio::join!(
            registry.call_prefixed_tool("mcp::target::ping", serde_json::json!({})),
            registry.call_prefixed_tool("mcp::target::multi", serde_json::json!({})),
        );
        assert_eq!(known.unwrap().content[0].text.as_deref(), Some("pong"));
        assert_eq!(new.unwrap().content[0].text.as_deref(), Some("continued"));
        assert!(
            other_requests.lock().await.is_empty(),
            "unrelated server was contacted"
        );
        assert_eq!(
            requests
                .lock()
                .await
                .iter()
                .filter(|(_, request)| request["method"] == "tools/list")
                .count(),
            1
        );
        stop_streamable_http_mcp_server(task).await;
        stop_streamable_http_mcp_server(other_task).await;
    }

    #[tokio::test]
    async fn modern_http_discovers_without_initialize_and_sends_routing_headers() {
        let (url, requests, task) = spawn_http_probe_server(None).await;
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        registry
            .connect_config(http_test_config(
                "modern",
                McpTransport::StreamableHttp,
                &url,
            ))
            .await;

        let snapshot = registry
            .snapshots()
            .into_iter()
            .find(|server| server.config.id == "modern")
            .unwrap();
        assert_eq!(snapshot.status, "connected");
        assert_eq!(snapshot.protocol_era.as_deref(), Some("modern"));
        assert_eq!(
            snapshot.protocol_version.as_deref(),
            Some(MODERN_PROTOCOL_VERSION)
        );
        assert!(snapshot.session_id.is_none());
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let requests = requests.lock().await;
                let tool_list_calls = requests
                    .iter()
                    .filter(|(_, request)| {
                        request.get("method").and_then(Value::as_str) == Some("tools/list")
                    })
                    .count();
                drop(requests);
                if tool_list_calls >= 2 {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        let result = registry
            .call_prefixed_tool("mcp::modern::ping", serde_json::json!({ "region": "华东" }))
            .await
            .unwrap();
        assert_eq!(
            result.structured_content,
            Some(serde_json::json!({ "ok": true }))
        );
        let multi_round = registry
            .call_prefixed_tool("mcp::modern::multi", serde_json::json!({}))
            .await
            .unwrap();
        assert_eq!(
            multi_round
                .content
                .first()
                .and_then(|content| content.text.as_deref()),
            Some("continued")
        );
        let task_result = registry
            .call_prefixed_tool("mcp::modern::task", serde_json::json!({}))
            .await
            .unwrap();
        assert_eq!(
            task_result
                .content
                .first()
                .and_then(|content| content.text.as_deref()),
            Some("task complete")
        );
        let resource = registry
            .read_resource("modern", "test://resource")
            .await
            .unwrap();
        assert_eq!(
            resource.first().and_then(|content| content.text.as_deref()),
            Some("resource body")
        );
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let requests = requests.lock().await;
                let subscribed = requests.iter().any(|(_, request)| {
                    request
                        .pointer("/params/notifications/resourceSubscriptions/0")
                        .and_then(Value::as_str)
                        == Some("test://resource")
                });
                drop(requests);
                if subscribed {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        let requests = requests.lock().await;
        assert!(requests.iter().all(
            |(_, request)| request.get("method").and_then(Value::as_str) != Some("initialize")
        ));
        let (headers, tool_request) = requests
            .iter()
            .find(|(_, request)| {
                request.get("method").and_then(Value::as_str) == Some("tools/call")
            })
            .unwrap();
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("mcp-method: tools/call")
        );
        assert!(headers.to_ascii_lowercase().contains("mcp-name: ping"));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("mcp-param-region: =?base64?")
        );
        assert_eq!(
            tool_request
                .pointer("/params/_meta/io.modelcontextprotocol~1protocolVersion")
                .and_then(Value::as_str),
            Some(MODERN_PROTOCOL_VERSION)
        );
        let retry = requests
            .iter()
            .find(|(_, request)| {
                request
                    .pointer("/params/requestState")
                    .and_then(Value::as_str)
                    == Some("state-1")
            })
            .map(|(_, request)| request)
            .unwrap();
        assert!(retry.pointer("/params/inputResponses").is_none());
        assert!(requests.iter().any(|(_, request)| {
            request.get("method").and_then(Value::as_str) == Some("tasks/get")
        }));

        stop_streamable_http_mcp_server(task).await;
    }

    #[tokio::test]
    async fn connect_all_values_waits_for_enabled_connections() {
        let (url, task) = spawn_streamable_http_mcp_server(false).await;
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        let config =
            serde_json::to_value(http_test_config("http", McpTransport::StreamableHttp, &url))
                .unwrap();

        registry.connect_all_values(&[config]).await;

        let snapshot = registry
            .snapshots()
            .into_iter()
            .find(|server| server.config.id == "http")
            .unwrap();
        assert_eq!(snapshot.status, "connected");
        assert_eq!(
            snapshot.resolved_transport.as_deref(),
            Some("streamable-http")
        );
        assert_eq!(snapshot.session_id.as_deref(), Some("resources-session"));
        assert_eq!(snapshot.tools[0].name, "ping");
        assert!(
            registry
                .tool_definitions()
                .iter()
                .any(|tool| tool.name == "mcp::http::ping")
        );
        stop_streamable_http_mcp_server(task).await;
    }

    #[tokio::test]
    async fn http_method_not_found_negotiates_legacy_version_without_switching_to_sse() {
        let (url, requests, task) = spawn_http_probe_server(Some("2024-11-05")).await;
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        registry
            .connect_config(http_test_config(
                "gateway",
                McpTransport::StreamableHttp,
                &url,
            ))
            .await;
        let snapshot = registry.snapshots().pop().unwrap();
        assert_eq!(snapshot.status, "connected");
        assert_eq!(snapshot.protocol_era.as_deref(), Some("legacy"));
        assert_eq!(snapshot.protocol_version.as_deref(), Some("2024-11-05"));
        assert_eq!(
            snapshot.resolved_transport.as_deref(),
            Some("streamable-http")
        );
        assert_eq!(snapshot.tools[0].name, "ping");
        let reply = registry
            .call_prefixed_tool("mcp::gateway::ping", serde_json::json!({}))
            .await
            .unwrap();
        stop_streamable_http_mcp_server(task).await;
        assert_eq!(reply.content[0].text.as_deref(), Some("pong"));

        let requests = requests.lock().await;
        let methods: Vec<_> = requests
            .iter()
            .map(|(_, r)| r["method"].as_str().unwrap())
            .collect();
        assert_eq!(
            methods,
            [
                "server/discover",
                "initialize",
                "notifications/initialized",
                "tools/list",
                "resources/list",
                "tools/call"
            ]
        );
        assert_eq!(requests[1].1["params"]["protocolVersion"], "2025-11-25");
        for (headers, request) in &requests[2..] {
            assert!(
                headers
                    .to_ascii_lowercase()
                    .lines()
                    .any(|line| line == "mcp-protocol-version: 2024-11-05")
            );
            assert!(
                request
                    .pointer("/params/_meta/io.modelcontextprotocol~1protocolVersion")
                    .is_none()
            );
        }
    }

    #[tokio::test]
    async fn http_legacy_initialize_rejects_modern_and_unknown_revisions() {
        for version in [MODERN_PROTOCOL_VERSION, "1999-01-01", ""] {
            let (url, requests, task) = spawn_http_probe_server(Some(version)).await;
            let registry = McpRegistry::new(AiProviderKeyStore::new());
            let result = registry
                .connect_http(
                    http_test_config("gateway", McpTransport::StreamableHttp, &url),
                    1,
                )
                .await;
            stop_streamable_http_mcp_server(task).await;
            assert!(matches!(result, Err(McpError::Message(message))
                if message == format!("Legacy MCP server selected unsupported protocol version {version}")));
            assert_eq!(
                requests.lock().await.last().unwrap().1["method"],
                "initialize"
            );
        }
    }

    #[tokio::test]
    async fn streamable_http_falls_back_to_legacy_sse() {
        let (url, task) = spawn_streamable_http_mcp_server(true).await;
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        registry
            .connect_config(http_test_config("http", McpTransport::StreamableHttp, &url))
            .await;
        let snapshots = registry.snapshots();
        let snapshot = snapshots
            .iter()
            .find(|server| server.config.id == "http")
            .unwrap();
        assert_eq!(snapshot.status, "connected");
        assert_eq!(snapshot.resolved_transport.as_deref(), Some("legacy-sse"));
        assert!(
            snapshot
                .endpoint_url
                .as_deref()
                .unwrap()
                .ends_with("/message")
        );
        stop_streamable_http_mcp_server(task).await;
    }

    #[tokio::test]
    async fn synchronize_disconnects_removed_servers() {
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        let config = http_test_config("old", McpTransport::StreamableHttp, "http://127.0.0.1");
        registry
            .state
            .write()
            .servers
            .insert("old".into(), connected_http_state(config, 1, "ping"));
        registry.synchronize_configs(Vec::new()).await;
        assert!(registry.snapshots().is_empty());
    }

    #[tokio::test]
    async fn runtime_errors_respect_generation_and_preserve_http_metadata() {
        let registry = McpRegistry::new(AiProviderKeyStore::new());
        {
            let mut state = registry.state.write();
            state.generations.insert("srv".to_string(), 2);
            let mut server = connected_http_state(
                http_test_config("srv", McpTransport::StreamableHttp, "http://127.0.0.1"),
                2,
                "new-tool",
            );
            server.rpc.endpoint_url = Some("http://127.0.0.1/message".to_string());
            server.rpc.session_id = Some("session-1".to_string());
            server.rpc.resolved_transport = Some(McpEffectiveTransport::LegacySse);
            state.servers.insert("srv".to_string(), server);
        }

        registry
            .apply_runtime_error("srv", 1, "old socket closed".to_string())
            .await;

        let snapshot = registry.snapshots().pop().unwrap();
        assert_eq!(snapshot.status, "connected");
        assert_eq!(snapshot.tools[0].name, "new-tool");
        assert!(snapshot.error.is_none());
        registry
            .apply_runtime_error("srv", 2, "socket closed".to_string())
            .await;

        let snapshot = registry.snapshots().pop().unwrap();
        assert_eq!(snapshot.status, "error");
        assert_eq!(
            snapshot.endpoint_url.as_deref(),
            Some("http://127.0.0.1/message")
        );
        assert_eq!(snapshot.session_id.as_deref(), Some("session-1"));
        assert_eq!(snapshot.resolved_transport.as_deref(), Some("legacy-sse"));
        assert!(snapshot.tools.is_empty());
    }

    #[test]
    fn validate_http_url_rejects_non_http_transports() {
        assert!(validate_mcp_http_url("http://localhost:3000").is_ok());
        assert!(validate_mcp_http_url("https://example.com/mcp").is_ok());
        assert!(validate_mcp_http_url("file:///tmp/mcp").is_err());
    }

    #[test]
    fn mcp_timeout_is_not_connection_failure_and_config_clamps_request_timeout() {
        let err = McpError::Timeout("grok-search".to_string(), 180);
        assert!(!err.is_connection_failure());
        assert_eq!(err.recovery(), crate::agent::Recovery::Transient);
        assert_eq!(err.to_string(), "MCP server grok-search timed out (180s)");

        let mut cfg = http_test_config("srv", McpTransport::Stdio, "");
        assert_eq!(
            cfg.request_timeout(),
            Duration::from_secs(DEFAULT_MCP_REQUEST_TIMEOUT_SECS)
        );
        cfg.request_timeout_secs = Some(1);
        assert_eq!(
            cfg.request_timeout(),
            Duration::from_secs(MIN_MCP_REQUEST_TIMEOUT_SECS)
        );
        cfg.request_timeout_secs = Some(180);
        assert_eq!(cfg.request_timeout(), Duration::from_secs(180));
        cfg.request_timeout_secs = Some(999);
        assert_eq!(
            cfg.request_timeout(),
            Duration::from_secs(MAX_MCP_REQUEST_TIMEOUT_SECS)
        );
    }

    fn http_test_config(id: &str, transport: McpTransport, url: &str) -> McpServerConfig {
        McpServerConfig {
            id: id.to_string(),
            name: id.to_string(),
            transport,
            url: Some(url.to_string()),
            command: None,
            args: Vec::new(),
            env: HashMap::new(),
            auth_header_name: None,
            auth_header_mode: Some(McpAuthHeaderMode::None),
            headers: HashMap::new(),
            enabled: true,
            retry_on_disconnect: false,
            request_timeout_secs: None,
            auth_token: None,
        }
    }

    fn connected_http_state(
        config: McpServerConfig,
        generation: u64,
        tool_name: &str,
    ) -> McpServerState {
        let mut server = McpServerState::disconnected(config, generation);
        server.status = McpServerStatus::Connected;
        server.rpc.capabilities = Some(Arc::new(McpServerCapabilities {
            tools: Some(serde_json::json!({})),
            resources: None,
            prompts: None,
            extensions: None,
        }));
        server.tools.value.push(McpToolSchema {
            name: tool_name.to_string(),
            description: None,
            input_schema: serde_json::json!({ "type": "object" }),
            output_schema: None,
        });
        server.rpc.endpoint_url = server.rpc.config.url.clone();
        server.rpc.resolved_transport = Some(McpEffectiveTransport::StreamableHttp);
        server.rpc.protocol = Some(McpProtocol::legacy_streamable_http());
        server
    }

    async fn spawn_streamable_http_mcp_server(
        force_legacy: bool,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let header_end = loop {
                        let mut chunk = [0_u8; 1024];
                        let Ok(read) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if read == 0 {
                            return;
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                        if let Some(index) = find_header_end(&buffer) {
                            break index;
                        }
                    };
                    let headers = String::from_utf8_lossy(&buffer[..header_end]);
                    let content_length = headers
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length:")
                                .or_else(|| line.strip_prefix("Content-Length:"))
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or_default();
                    let mut body = buffer[(header_end + 4)..].to_vec();
                    while body.len() < content_length {
                        let mut chunk = vec![0_u8; content_length - body.len()];
                        let Ok(read) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if read == 0 {
                            return;
                        }
                        body.extend_from_slice(&chunk[..read]);
                    }
                    let request_line = headers.lines().next().unwrap_or_default();
                    if request_line.starts_with("GET ") {
                        let body = "event: endpoint\ndata: /message\n\n";
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        return;
                    }
                    if force_legacy && request_line.starts_with("POST / ") {
                        let response = "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
                        let _ = stream.write_all(response.as_bytes()).await;
                        return;
                    }
                    let request: Value = serde_json::from_slice(&body).unwrap_or_default();
                    if request.get("method").and_then(Value::as_str) == Some("server/discover") {
                        let body = "legacy server";
                        let response = format!(
                            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        return;
                    }
                    let session_id = match request.get("method").and_then(Value::as_str) {
                        Some("tools/list") => "tools-session",
                        Some("resources/list") => "resources-session",
                        _ => "test-session",
                    };
                    let version = if force_legacy {
                        LEGACY_SSE_PROTOCOL_VERSION
                    } else {
                        LEGACY_STREAMABLE_HTTP_PROTOCOL_VERSION
                    };
                    let response_body = mcp_http_response_body(&request, version);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nMCP-Session-Id: {}\r\nContent-Length: {}\r\n\r\n{}",
                        session_id,
                        response_body.len(),
                        response_body
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), task)
    }

    async fn stop_streamable_http_mcp_server(task: tokio::task::JoinHandle<()>) {
        task.abort();
        let _ = task.await;
    }

    fn mcp_http_response_body(request: &Value, version: &str) -> String {
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let result =
            match request
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or_default()
            {
                "server/discover" => return serde_json::json!({
                    "jsonrpc":"2.0", "id":id, "error":{"code":-32601,"message":"Method not found"}
                })
                .to_string(),
                "initialize" => serde_json::json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {}, "resources": {} }
                }),
                "tools/call" if request["params"]["name"] == "ping" => serde_json::json!({
                    "content": [{"type":"text","text":"pong"}]
                }),
                "tools/list" => serde_json::json!({
                    "tools": [{
                        "name": "ping",
                        "description": "Ping test tool",
                        "inputSchema": { "type": "object", "properties": {} }
                    }]
                }),
                "resources/list" => serde_json::json!({
                    "resources": [{
                        "uri": "test://resource",
                        "name": "resource",
                        "description": "Test resource",
                        "mimeType": "text/plain"
                    }]
                }),
                _ => serde_json::json!({}),
            };
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
    }

    async fn spawn_http_probe_server(
        legacy_version: Option<&'static str>,
    ) -> (
        String,
        Arc<Mutex<Vec<(String, Value)>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let captured = captured.clone();
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let header_end = loop {
                        let mut chunk = [0_u8; 1024];
                        let Ok(read) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if read == 0 {
                            return;
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                        if let Some(index) = find_header_end(&buffer) {
                            break index;
                        }
                    };
                    let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
                    let content_length = headers
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or_default();
                    let mut body = buffer[(header_end + 4)..].to_vec();
                    while body.len() < content_length {
                        let mut chunk = vec![0_u8; content_length - body.len()];
                        let Ok(read) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if read == 0 {
                            return;
                        }
                        body.extend_from_slice(&chunk[..read]);
                    }
                    let request: Value = serde_json::from_slice(&body).unwrap();
                    captured
                        .lock()
                        .await
                        .push((headers.clone(), request.clone()));
                    if let Some(version) = legacy_version {
                        let body = mcp_http_response_body(&request, version);
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        return;
                    }
                    if request.get("method").and_then(Value::as_str) == Some("subscriptions/listen")
                    {
                        let subscription_id = request.get("id").cloned().unwrap_or(Value::Null);
                        let acknowledged_notifications = request
                            .pointer("/params/notifications")
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({}));
                        let acknowledged = serde_json::json!({
                            "jsonrpc": "2.0",
                            "method": "notifications/subscriptions/acknowledged",
                            "params": {
                                "_meta": {
                                    "io.modelcontextprotocol/subscriptionId": subscription_id
                                },
                                "notifications": acknowledged_notifications
                            }
                        });
                        let changed = serde_json::json!({
                            "jsonrpc": "2.0",
                            "method": "notifications/tools/list_changed",
                            "params": {
                                "_meta": {
                                    "io.modelcontextprotocol/subscriptionId": subscription_id
                                }
                            }
                        });
                        let complete = serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": subscription_id,
                            "result": { "resultType": "complete" }
                        });
                        let response_body = format!(
                            "data: {acknowledged}\n\ndata: {changed}\n\ndata: {complete}\n\n"
                        );
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                            response_body.len(),
                            response_body
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        return;
                    }
                    let result = match request
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                    {
                        "server/discover" => serde_json::json!({
                            "resultType": "complete",
                            "supportedVersions": [MODERN_PROTOCOL_VERSION],
                            "capabilities": {
                                "tools": { "listChanged": true },
                                "resources": { "subscribe": true },
                                "extensions": {
                                    MCP_TASKS_EXTENSION: {}
                                }
                            },
                            "ttlMs": 60_000,
                            "cacheScope": "private"
                        }),
                        "tools/list" => serde_json::json!({
                            "resultType": "complete",
                            "tools": [{
                                "name": "ping",
                                "description": "Ping test tool",
                                "inputSchema": {
                                    "type": "object",
                                    "properties": {
                                        "region": {
                                            "type": "string",
                                            "x-mcp-header": "Region"
                                        }
                                    }
                                }
                            }, {
                                "name": "multi",
                                "inputSchema": { "type": "object", "properties": {} }
                            }, {
                                "name": "task",
                                "inputSchema": { "type": "object", "properties": {} }
                            }],
                            "ttlMs": 60_000,
                            "cacheScope": "private"
                        }),
                        "resources/list" => serde_json::json!({
                            "resultType": "complete",
                            "resources": [{
                                "uri": "test://resource",
                                "name": "resource",
                                "mimeType": "text/plain"
                            }],
                            "ttlMs": 60_000,
                            "cacheScope": "private"
                        }),
                        "resources/read" => serde_json::json!({
                            "resultType": "complete",
                            "contents": [{
                                "uri": "test://resource",
                                "mimeType": "text/plain",
                                "text": "resource body"
                            }],
                            "ttlMs": 60_000,
                            "cacheScope": "private"
                        }),
                        "tools/call" => {
                            let name = request
                                .pointer("/params/name")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            match name {
                                "multi" if request.pointer("/params/requestState").is_none() => {
                                    serde_json::json!({
                                        "resultType": "input_required",
                                        "requestState": "state-1"
                                    })
                                }
                                "multi" => serde_json::json!({
                                    "resultType": "complete",
                                    "content": [{ "type": "text", "text": "continued" }]
                                }),
                                "task" => serde_json::json!({
                                    "resultType": "task",
                                    "taskId": "task-1",
                                    "status": "working",
                                    "ttlMs": 60_000,
                                    "pollIntervalMs": 1
                                }),
                                _ => serde_json::json!({
                                    "resultType": "complete",
                                    "content": [{ "type": "text", "text": "pong" }],
                                    "structuredContent": { "ok": true }
                                }),
                            }
                        }
                        "tasks/get" => serde_json::json!({
                            "resultType": "complete",
                            "taskId": "task-1",
                            "status": "completed",
                            "ttlMs": 60_000,
                            "result": {
                                "resultType": "complete",
                                "content": [{ "type": "text", "text": "task complete" }]
                            }
                        }),
                        _ => serde_json::json!({ "resultType": "complete" }),
                    };
                    let response_body = serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": request.get("id").cloned().unwrap_or(Value::Null),
                        "result": result
                    })
                    .to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                        response_body.len(),
                        response_body
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), requests, task)
    }

    #[test]
    fn windows_mcp_command_resolution_prefers_pathext_over_extensionless_shim() {
        let root = tempfile::tempdir().unwrap();
        let shadowed_dir = root.path().join("shadowed");
        let npm_dir = root.path().join("npm");
        std::fs::create_dir_all(shadowed_dir.join("mcp-server.cmd")).unwrap();
        std::fs::create_dir_all(&npm_dir).unwrap();

        // Simulate an npm global shim directory with extensionless POSIX script,
        // PowerShell shim, and Windows batch shim side by side.
        std::fs::write(npm_dir.join("mcp-server"), "#!/bin/sh\n").unwrap();
        std::fs::write(npm_dir.join("mcp-server.ps1"), "# ps1\n").unwrap();
        std::fs::write(npm_dir.join("mcp-server.cmd"), "@echo off\r\n").unwrap();
        std::fs::write(npm_dir.join("python3.12.exe"), "mz").unwrap();
        std::fs::write(npm_dir.join("dual.exe"), "mz").unwrap();
        std::fs::write(npm_dir.join("dual.cmd"), "@echo off\r\n").unwrap();

        let paths = vec![shadowed_dir, npm_dir.clone()];
        let default_pathext = std::ffi::OsStr::new(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.PS1");

        // Directory named `mcp-server.cmd` in earlier PATH entry must be skipped,
        // and `mcp-server.cmd` must beat the extensionless POSIX shim and `.ps1`.
        assert_eq!(
            resolve_windows_command_in_paths("mcp-server", &paths, Some(default_pathext)),
            npm_dir.join("mcp-server.cmd")
        );
        // Dotted command name without a Windows executable suffix still appends PATHEXT.
        assert_eq!(
            resolve_windows_command_in_paths("python3.12", &paths, Some(default_pathext)),
            npm_dir.join("python3.12.exe")
        );
        // Custom PATHEXT order is respected among launchable extensions.
        assert_eq!(
            resolve_windows_command_in_paths(
                "dual",
                &paths,
                Some(std::ffi::OsStr::new(".PS1;.CMD;.EXE"))
            ),
            npm_dir.join("dual.cmd")
        );
        // Path-qualified extensionless npm shim also resolves to `.cmd`.
        let qualified = npm_dir.join("mcp-server");
        assert_eq!(
            resolve_windows_command_in_paths(
                qualified.to_str().unwrap(),
                &[],
                Some(default_pathext)
            ),
            npm_dir.join("mcp-server.cmd")
        );
    }

    #[test]
    fn mcp_stdio_env_preserves_windows_system_vars_filters_secrets_and_respects_user_overrides() {
        let host_windows = vec![
            (
                std::ffi::OsString::from("SystemRoot"),
                std::ffi::OsString::from(r"C:\Windows"),
            ),
            (
                std::ffi::OsString::from("ComSpec"),
                std::ffi::OsString::from(r"C:\Windows\System32\cmd.exe"),
            ),
            (
                std::ffi::OsString::from("APPDATA"),
                std::ffi::OsString::from(r"C:\Users\dev\AppData\Roaming"),
            ),
            (
                std::ffi::OsString::from("TEMP"),
                std::ffi::OsString::from(r"C:\Users\dev\AppData\Local\Temp"),
            ),
            (
                std::ffi::OsString::from("Path"),
                std::ffi::OsString::from(r"C:\Windows\System32"),
            ),
            (
                std::ffi::OsString::from("PATHEXT"),
                std::ffi::OsString::from(".COM;.EXE;.BAT;.CMD"),
            ),
            (
                std::ffi::OsString::from("HTTPS_PROXY"),
                std::ffi::OsString::from("http://127.0.0.1:7890"),
            ),
            (
                std::ffi::OsString::from("OXIDETERM_SECRET_TOKEN"),
                std::ffi::OsString::from("must-not-leak"),
            ),
            (
                std::ffi::OsString::from("NODE_OPTIONS"),
                std::ffi::OsString::from("--require evil.js"),
            ),
        ];
        let user_env = HashMap::from([
            (
                "PATH".to_string(),
                r"C:\custom\node;C:\Windows\System32".to_string(),
            ),
            ("MCP_CUSTOM_KEY".to_string(), "custom-value".to_string()),
        ]);

        let merged = build_mcp_stdio_env_from(host_windows, &user_env, true);
        assert_eq!(
            lookup_stdio_env(&merged, "SystemRoot", true),
            Some(std::ffi::OsStr::new(r"C:\Windows"))
        );
        assert_eq!(
            lookup_stdio_env(&merged, "COMSPEC", true),
            Some(std::ffi::OsStr::new(r"C:\Windows\System32\cmd.exe"))
        );
        assert_eq!(
            lookup_stdio_env(&merged, "APPDATA", true),
            Some(std::ffi::OsStr::new(r"C:\Users\dev\AppData\Roaming"))
        );
        assert_eq!(
            lookup_stdio_env(&merged, "TEMP", true),
            Some(std::ffi::OsStr::new(r"C:\Users\dev\AppData\Local\Temp"))
        );
        assert_eq!(
            lookup_stdio_env(&merged, "HTTPS_PROXY", true),
            Some(std::ffi::OsStr::new("http://127.0.0.1:7890"))
        );
        assert_eq!(
            lookup_stdio_env(&merged, "MCP_CUSTOM_KEY", true),
            Some(std::ffi::OsStr::new("custom-value"))
        );
        // User PATH replaces host `Path` without leaving a duplicate case variant.
        let path_entries: Vec<_> = merged
            .iter()
            .filter(|(k, _)| k.to_str().is_some_and(|s| s.eq_ignore_ascii_case("PATH")))
            .collect();
        assert_eq!(path_entries.len(), 1);
        assert_eq!(
            path_entries[0].1,
            std::ffi::OsStr::new(r"C:\custom\node;C:\Windows\System32")
        );
        assert!(lookup_stdio_env(&merged, "OXIDETERM_SECRET_TOKEN", true).is_none());
        assert!(lookup_stdio_env(&merged, "NODE_OPTIONS", true).is_none());

        // Unix path: keeps standard runtime vars, drops unrelated secrets, and
        // lets user overrides replace inherited HOME.
        let host_unix = vec![
            (
                std::ffi::OsString::from("HOME"),
                std::ffi::OsString::from("/Users/dev"),
            ),
            (
                std::ffi::OsString::from("TMPDIR"),
                std::ffi::OsString::from("/tmp/dev"),
            ),
            (
                std::ffi::OsString::from("OXIDETERM_SECRET_TOKEN"),
                std::ffi::OsString::from("must-not-leak"),
            ),
        ];
        let unix_user = HashMap::from([("HOME".to_string(), "/custom/home".to_string())]);
        let unix_merged = build_mcp_stdio_env_from(host_unix, &unix_user, false);
        assert_eq!(
            lookup_stdio_env(&unix_merged, "HOME", false),
            Some(std::ffi::OsStr::new("/custom/home"))
        );
        assert_eq!(
            lookup_stdio_env(&unix_merged, "TMPDIR", false),
            Some(std::ffi::OsStr::new("/tmp/dev"))
        );
        assert!(lookup_stdio_env(&unix_merged, "OXIDETERM_SECRET_TOKEN", false).is_none());
    }

    fn find_header_end(buffer: &[u8]) -> Option<usize> {
        buffer.windows(4).position(|window| window == b"\r\n\r\n")
    }
}
