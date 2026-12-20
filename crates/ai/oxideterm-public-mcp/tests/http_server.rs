// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{net::Ipv4Addr, sync::Arc};

use oxideterm_public_mcp::{
    ApprovalStore, AuditStore, ClientApprovalMode, ClientRegistry, DomainBroker, DomainMessage,
    PublicMcpState, ToolEnvelope, ToolGroup, start_http_server,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeroize::Zeroizing;

#[tokio::test]
async fn loopback_endpoint_rejects_missing_credentials_and_accepts_registered_client() {
    let clients = Arc::new(ClientRegistry::default());
    let registered = clients
        .register(
            "HTTP boundary",
            ClientApprovalMode::Standard,
            false,
            [ToolGroup::Basic],
        )
        .expect("register client");
    let (broker, _receiver) = DomainBroker::channel(1);
    let state = Arc::new(PublicMcpState {
        clients,
        approvals: Arc::new(ApprovalStore::default()),
        audit: Arc::new(AuditStore::new(8)),
        artifacts: Arc::default(),
        broker,
    });
    let server = start_http_server(&tokio::runtime::Handle::current(), state, 0)
        .expect("start loopback server");

    let unauthorized = send_request(server.port(), None, initialize_body(), None).await;
    assert!(unauthorized.starts_with("HTTP/1.1 401"));

    let authorization = Zeroizing::new(format!("Bearer {}", registered.credential.expose()));
    let authorized =
        send_request(server.port(), Some(&authorization), initialize_body(), None).await;
    assert!(authorized.starts_with("HTTP/1.1 200"), "{authorized}");
    assert!(authorized.contains("oxideterm-public-mcp"));

    let tools = send_request(
        server.port(),
        Some(&authorization),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        Some("2025-06-18"),
    )
    .await;
    assert!(tools.starts_with("HTTP/1.1 200"), "{tools}");
    assert!(tools.contains("mcp_overview"));
    assert!(!tools.contains("connections_browse"));
}

#[tokio::test]
async fn tool_dispatch_survives_notifications_business_errors_and_malformed_calls() {
    let clients = Arc::new(ClientRegistry::default());
    let registered = clients
        .register(
            "Dispatch boundary",
            ClientApprovalMode::Unattended,
            false,
            [ToolGroup::Basic, ToolGroup::NodeSession],
        )
        .expect("register client");
    let authorization = Zeroizing::new(format!("Bearer {}", registered.credential.expose()));
    let (broker, mut receiver) = DomainBroker::channel(1);
    let state = Arc::new(PublicMcpState {
        clients,
        approvals: Arc::new(ApprovalStore::default()),
        audit: Arc::new(AuditStore::new(8)),
        artifacts: Arc::default(),
        broker,
    });
    let server = start_http_server(&tokio::runtime::Handle::current(), state, 0)
        .expect("start loopback server");

    for protocol in [None, Some("2025-06-18")] {
        let response = send_request(
            server.port(),
            Some(&authorization),
            initialize_body(),
            protocol,
        )
        .await;
        assert_eq!(
            response_json(&response)["result"]["protocolVersion"],
            "2025-06-18"
        );
        assert_overview(server.port(), &authorization, protocol).await;
        for initialized in [false, true] {
            if initialized {
                let response = send_request(
                    server.port(),
                    Some(&authorization),
                    r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                    protocol,
                )
                .await;
                assert!(response.starts_with("HTTP/1.1 202"), "{response}");
                assert_overview(server.port(), &authorization, protocol).await;
            }

            // The real HTTP/broker boundary receives a domain failure without needing a private SSH host.
            let failure = send_request(
                server.port(),
                Some(&authorization),
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nodes_connect","arguments":{"connection_ref":"connection_00000000000000000000000000000000"}}}"#,
                protocol,
            );
            let finish = async {
                let Some(DomainMessage::Request(request)) = receiver.recv().await else {
                    panic!("expected a domain request");
                };
                assert!(matches!(
                    request.call,
                    oxideterm_public_mcp::PublicToolCall::ConnectNode(_)
                ));
                request.finish(ToolEnvelope::failed("The connection handle is unavailable"));
            };
            let (response, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(failure, finish)
            })
            .await
            .expect("tool call completed");
            let result = &response_json(&response)["result"];
            assert_eq!(result["isError"], true);
            assert_eq!(
                result["structuredContent"],
                json!({"outcome":"failed","error":"The connection handle is unavailable"})
            );
            assert_overview(server.port(), &authorization, protocol).await;
        }

        for (params, field, expected, actual) in [
            (
                json!({"name":"mcp_overview","arguments":[]}),
                "params.arguments",
                "object",
                "array",
            ),
            (
                json!({"name":"mcp_overview","arguments":"secret-diagnostic-fixture"}),
                "params.arguments",
                "object",
                "string",
            ),
            (
                json!({"arguments":{"password":"secret-diagnostic-fixture"}}),
                "params.name",
                "string",
                "missing",
            ),
            (
                json!({"name":42,"arguments":{}}),
                "params.name",
                "string",
                "number",
            ),
            (
                json!({"name":"mcp_overview","requestState":false}),
                "params.requestState",
                "string",
                "boolean",
            ),
            (
                json!({"name":"mcp_overview","inputResponses":[]}),
                "params.inputResponses",
                "object",
                "array",
            ),
        ] {
            let body = Zeroizing::new(
                json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":params}).to_string(),
            );
            let response = send_request(server.port(), Some(&authorization), &body, protocol).await;
            let error = &response_json(&response)["error"];
            assert_eq!(
                error,
                &json!({
                    "code": -32602,
                    "message": "Invalid tools/call parameters",
                    "data": {
                        "stage": "tools_call_dispatch", "reason": "parameter_type_mismatch",
                        "field": field, "expected": expected, "actual": actual,
                    }
                })
            );
            assert_overview(server.port(), &authorization, protocol).await;
        }
        let response = send_request(
            server.port(),
            Some(&authorization),
            r#"{"jsonrpc":"2.0","id":5,"method":"unknown/method","params":{}}"#,
            protocol,
        )
        .await;
        assert_eq!(
            response_json(&response)["error"],
            json!({"code":-32601,"message":"unknown/method"})
        );
    }
    server.shutdown().await;
}

fn response_json(response: &str) -> Value {
    let (_, body) = response.split_once("\r\n\r\n").expect("HTTP response body");
    serde_json::from_str(body).expect("JSON response")
}

#[tokio::test]
async fn approval_returns_the_domain_result_on_the_original_http_call() {
    use oxideterm_public_mcp::{ApprovalStatus, PublicToolCall};
    let clients = Arc::new(ClientRegistry::default());
    let (broker, mut receiver) = DomainBroker::channel(8);
    let state = Arc::new(PublicMcpState {
        clients: clients.clone(),
        approvals: Arc::default(),
        audit: Arc::new(AuditStore::new(16)),
        artifacts: Arc::default(),
        broker,
    });
    let server = start_http_server(&tokio::runtime::Handle::current(), state.clone(), 0).unwrap();
    let port = server.port();
    for (mode, command, decision) in [
        (ClientApprovalMode::Standard, "ls -la", None),
        (
            ClientApprovalMode::Standard,
            "touch example",
            Some(ApprovalStatus::Approved),
        ),
        (
            ClientApprovalMode::Standard,
            "touch example",
            Some(ApprovalStatus::Rejected),
        ),
        (ClientApprovalMode::Unattended, "touch example", None),
    ] {
        let registered = clients
            .register("test", mode, false, [ToolGroup::CommandExecute])
            .unwrap();
        let auth = Zeroizing::new(format!("Bearer {}", registered.credential.expose()));
        let body = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"commands_start","arguments":{"node_ref":"node_00000000000000000000000000000000","command":command}
        }}).to_string();
        let execute = send_request(port, Some(&auth), &body, Some("2025-06-18"));
        let command_ref = oxideterm_public_mcp::CommandRef::new();
        let user_and_host = async {
            if let Some(decision) = decision {
                loop {
                    assert!(matches!(
                        receiver.recv().await,
                        Some(DomainMessage::StateChanged)
                    ));
                    if let Some(entry) = state
                        .approvals
                        .list()
                        .into_iter()
                        .find(|entry| entry.client_ref == registered.projection.client_ref)
                    {
                        assert_eq!(entry.review.command(), Some(command));
                        state
                            .approvals
                            .set_status(&entry.approval_ref, decision)
                            .unwrap();
                        break;
                    }
                }
                if decision == ApprovalStatus::Rejected {
                    return;
                }
            }
            loop {
                if let DomainMessage::Request(request) = receiver.recv().await.unwrap() {
                    assert_eq!(request.client_ref, registered.projection.client_ref);
                    assert!(
                        matches!(&request.call, PublicToolCall::StartCommand(args) if args.command.as_str() == command)
                    );
                    request.finish(
                        ToolEnvelope::completed(json!({"command_ref":command_ref})).unwrap(),
                    );
                    break;
                }
            }
        };
        let (response, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(execute, user_and_host)
        })
        .await
        .expect("the original call must finish without a commit request");
        let result = &response_json(&response)["result"];
        if decision == Some(ApprovalStatus::Rejected) {
            assert_eq!(result["isError"], true);
        } else {
            assert_eq!(
                result["structuredContent"]["data"]["command_ref"],
                command_ref.as_str()
            );
        }
        if mode == ClientApprovalMode::Unattended {
            let response = send_request(port, Some(&auth),
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"mcp_request_access","arguments":{"groups":["credential_manage"]}}}"#,
                Some("2025-06-18")).await;
            assert_eq!(
                response_json(&response)["result"]["structuredContent"]["error_code"],
                "tool_group_disabled"
            );
            assert!(state.approvals.list().is_empty());
        }
    }
    let owner = clients
        .register(
            "disconnect",
            ClientApprovalMode::Standard,
            false,
            [ToolGroup::NodeSession],
        )
        .unwrap();
    let auth = Zeroizing::new(format!("Bearer {}", owner.credential.expose()));
    let mut waiting = Box::pin(send_request(
        port,
        Some(&auth),
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nodes_connect","arguments":{"connection_ref":"connection_00000000000000000000000000000000"}}}"#,
        Some("2025-06-18"),
    ));
    tokio::select! {
        _ = &mut waiting => panic!("the pending call returned before the user decided"),
        update = receiver.recv() => assert!(matches!(update, Some(DomainMessage::StateChanged))),
    }
    let pending = state.approvals.list().pop().unwrap();
    drop(waiting);
    let update = tokio::time::timeout(std::time::Duration::from_secs(3), receiver.recv())
        .await
        .expect("disconnect must withdraw the pending action");
    assert!(matches!(update, Some(DomainMessage::StateChanged)));
    assert_eq!(
        state
            .approvals
            .set_status(&pending.approval_ref, ApprovalStatus::Approved),
        Err(oxideterm_public_mcp::ApprovalError::NotFound)
    );
    server.shutdown().await;
}

async fn assert_overview(port: u16, authorization: &str, protocol: Option<&str>) {
    let response = send_request(port, Some(authorization),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"mcp_overview","arguments":{}}}"#, protocol).await;
    let result = &response_json(&response)["result"]["structuredContent"];
    assert_eq!(result["server"], "OxideTerm Public MCP", "{response}");
    assert_eq!(result["approval_policy"], "unattended_for_enabled_groups");
}

fn initialize_body() -> &'static str {
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"boundary-test","version":"1"}}}"#
}

async fn send_request(
    port: u16,
    authorization: Option<&str>,
    body: &str,
    protocol_version: Option<&str>,
) -> String {
    let authorization_header = Zeroizing::new(
        authorization
            .map(|value| format!("Authorization: {value}\r\n"))
            .unwrap_or_default(),
    );
    let protocol_header = protocol_version
        .map(|value| format!("MCP-Protocol-Version: {value}\r\n"))
        .unwrap_or_default();
    let request = Zeroizing::new(format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{}{protocol_header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        authorization_header.as_str(),
        body.len()
    ));
    let mut stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .expect("connect to loopback server");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write HTTP request");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .await
        .expect("read HTTP response");
    String::from_utf8_lossy(&response).into_owned()
}

#[tokio::test]
async fn terminal_history_http_preserves_scope_schema_and_domain_errors() {
    use oxideterm_public_mcp::history::{
        HistoryBuffer, HistoryError, HistoryRequest, HistorySelection,
    };
    use oxideterm_public_mcp::{PublicToolCall, TerminalRef};
    let clients = Arc::new(ClientRegistry::default());
    let client = clients
        .register(
            "History reader",
            ClientApprovalMode::Standard,
            false,
            [ToolGroup::Basic, ToolGroup::TerminalObserve],
        )
        .unwrap();
    let denied = clients
        .register(
            "No terminal content",
            ClientApprovalMode::Standard,
            false,
            [ToolGroup::Basic],
        )
        .unwrap();
    let auth = Zeroizing::new(format!("Bearer {}", client.credential.expose()));
    let denied_auth = Zeroizing::new(format!("Bearer {}", denied.credential.expose()));
    let (broker, mut receiver) = DomainBroker::channel(2);
    let state = Arc::new(PublicMcpState {
        clients,
        approvals: Arc::default(),
        audit: Arc::new(AuditStore::new(8)),
        artifacts: Arc::default(),
        broker,
    });
    let server = start_http_server(&tokio::runtime::Handle::current(), state, 0).unwrap();
    let terminal = TerminalRef::new();
    let body=json!({"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"terminals_history","arguments":{"request":{"kind":"snapshot","terminal_ref":terminal,"buffer":"primary","selection":{"kind":"screen"}}}}}).to_string();
    let response = send_request(server.port(), Some(&denied_auth), &body, None).await;
    assert_eq!(response_json(&response)["result"]["isError"], true);
    tokio::select! { biased; _ = receiver.recv() => panic!("unauthorized or malformed request reached broker"), _ = std::future::ready(()) => {} }
    let finish = async {
        let Some(DomainMessage::Request(request)) = receiver.recv().await else {
            panic!("missing history request")
        };
        assert_eq!(request.client_ref, client.projection.client_ref);
        let PublicToolCall::TerminalHistory(args) = &request.call else {
            panic!("wrong domain call")
        };
        assert!(
            matches!(&args.request,HistoryRequest::Snapshot {terminal_ref,buffer:HistoryBuffer::Primary,selection:HistorySelection::Screen {},slot:0,..} if terminal_ref==&terminal)
        );
        request.finish(HistoryError::SnapshotTooLarge.envelope());
    };
    let (response, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(
            send_request(server.port(), Some(&auth), &body, None),
            finish
        )
    })
    .await
    .unwrap();
    let result = &response_json(&response)["result"];
    assert_eq!(
        result["structuredContent"]["data"]["reason"],
        "snapshot_too_large"
    );
    assert_eq!(result["isError"], true);
    let malformed=json!({"jsonrpc":"2.0","id":22,"method":"tools/call","params":{"name":"terminals_history","arguments":{"request":{"kind":"page","cursor":"history_unknown","terminal_ref":terminal}}}}).to_string();
    let response = send_request(server.port(), Some(&auth), &malformed, None).await;
    assert_eq!(response_json(&response)["result"]["isError"], true);
    tokio::select! { biased; _ = receiver.recv() => panic!("unauthorized or malformed request reached broker"), _ = std::future::ready(()) => {} }
    server.shutdown().await;
}
