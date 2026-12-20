// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    fixtures::test_host_api_snapshot_with_terminal, native_plugin_returnable_host_api_response,
    plugin_runtime,
};
use crate::bridge::{
    requests::NativePluginTerminalAction,
    terminal::{
        native_plugin_terminal_action_from_call, native_plugin_terminal_hook_bytes_value,
        native_plugin_terminal_hook_text_value,
    },
};
use serde_json::Value;
#[test]
fn terminal_readonly_returnable_host_apis_use_node_snapshots() {
    let snapshot = test_host_api_snapshot_with_terminal();
    let active = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-active".to_string(),
            namespace: "terminal".to_string(),
            method: "getActiveTarget".to_string(),
            args: serde_json::json!({}),
        },
    )
    .unwrap();
    assert_eq!(
        active.result,
        plugin_runtime::PluginResponseResult::Ok {
            value: serde_json::json!({
                "sessionId": "term-1",
                "terminalType": "terminal",
                "nodeId": "node-1",
                "connectionId": "conn-1",
                "connectionState": "active",
                "label": "Production",
            })
        }
    );

    let buffer = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-buffer".to_string(),
            namespace: "terminal".to_string(),
            method: "getNodeBuffer".to_string(),
            args: serde_json::json!({ "nodeId": "node-1" }),
        },
    )
    .unwrap();
    assert_eq!(
        buffer.result,
        plugin_runtime::PluginResponseResult::Ok {
            value: serde_json::json!("alpha\nbeta\nAlpha")
        }
    );

    let selection = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-selection".to_string(),
            namespace: "terminal".to_string(),
            method: "getNodeSelection".to_string(),
            args: serde_json::json!({ "nodeId": "node-1" }),
        },
    )
    .unwrap();
    assert_eq!(
        selection.result,
        plugin_runtime::PluginResponseResult::Ok {
            value: serde_json::json!("beta")
        }
    );
}

#[test]
fn terminal_search_scroll_and_size_are_bounded() {
    let snapshot = test_host_api_snapshot_with_terminal();
    let search = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-search".to_string(),
            namespace: "terminal".to_string(),
            method: "search".to_string(),
            args: serde_json::json!({
                "nodeId": "node-1",
                "query": "alpha",
                "options": { "caseSensitive": false },
            }),
        },
    )
    .unwrap();
    assert_eq!(
        search.result,
        plugin_runtime::PluginResponseResult::Ok {
            value: serde_json::json!({
                "matches": [
                    {
                        "line_number": 0,
                        "column_start": 0,
                        "column_end": 5,
                        "matched_text": "alpha",
                        "line_content": "alpha",
                    },
                    {
                        "line_number": 2,
                        "column_start": 0,
                        "column_end": 5,
                        "matched_text": "Alpha",
                        "line_content": "Alpha",
                    },
                ],
                "total_matches": 2,
                "truncated": false,
                "error": null,
            })
        }
    );

    let scroll = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-scroll".to_string(),
            namespace: "terminal".to_string(),
            method: "getScrollBuffer".to_string(),
            args: serde_json::json!({
                "nodeId": "node-1",
                "startLine": 1,
                "count": 1,
            }),
        },
    )
    .unwrap();
    assert_eq!(
        scroll.result,
        plugin_runtime::PluginResponseResult::Ok {
            value: serde_json::json!([{ "text": "beta", "lineNumber": 1 }])
        }
    );

    let size = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-size".to_string(),
            namespace: "terminal".to_string(),
            method: "getBufferSize".to_string(),
            args: serde_json::json!({ "nodeId": "node-1" }),
        },
    )
    .unwrap();
    assert_eq!(
        size.result,
        plugin_runtime::PluginResponseResult::Ok {
            value: serde_json::json!({
                "currentLines": 3,
                "totalLines": 3,
                "maxLines": 3,
            })
        }
    );
}

#[test]
fn terminal_search_supports_regex_whole_word_and_invalid_regex() {
    let mut snapshot = test_host_api_snapshot_with_terminal();
    let terminal = snapshot.terminal_nodes.get_mut("node-1").unwrap();
    terminal.buffer.push_str("\nalphabet");
    terminal.current_lines = 4;
    let whole_word = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-search-whole-word".to_string(),
            namespace: "terminal".to_string(),
            method: "search".to_string(),
            args: serde_json::json!({
                "nodeId": "node-1",
                "query": "alpha",
                "options": { "wholeWord": true, "caseSensitive": false },
            }),
        },
    )
    .unwrap();
    assert_eq!(
        whole_word.result,
        plugin_runtime::PluginResponseResult::Ok {
            value: serde_json::json!({
                "matches": [
                    {
                        "line_number": 0,
                        "column_start": 0,
                        "column_end": 5,
                        "matched_text": "alpha",
                        "line_content": "alpha",
                    },
                    {
                        "line_number": 2,
                        "column_start": 0,
                        "column_end": 5,
                        "matched_text": "Alpha",
                        "line_content": "Alpha",
                    },
                ],
                "total_matches": 2,
                "truncated": false,
                "error": null,
            })
        }
    );

    let regex = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-search-regex".to_string(),
            namespace: "terminal".to_string(),
            method: "search".to_string(),
            args: serde_json::json!({
                "nodeId": "node-1",
                "query": "^b.*a$",
                "options": { "regex": true, "caseSensitive": true },
            }),
        },
    )
    .unwrap();
    if let plugin_runtime::PluginResponseResult::Ok { value } = regex.result {
        assert_eq!(value["total_matches"], 1);
        assert_eq!(value["matches"][0]["matched_text"], "beta");
    } else {
        panic!("terminal regex search returned an error response");
    }

    let invalid = native_plugin_returnable_host_api_response(
        &snapshot,
        "com.example.demo",
        plugin_runtime::PluginHostCall {
            request_id: "terminal-search-invalid".to_string(),
            namespace: "terminal".to_string(),
            method: "search".to_string(),
            args: serde_json::json!({
                "nodeId": "node-1",
                "query": "[invalid(",
                "options": { "regex": true },
            }),
        },
    )
    .unwrap();
    if let plugin_runtime::PluginResponseResult::Ok { value } = invalid.result {
        assert_eq!(value["total_matches"], 0);
        assert_eq!(value["matches"], serde_json::json!([]));
        assert!(value["error"].as_str().unwrap().contains("Invalid regex"));
    } else {
        panic!("invalid terminal regex search returned a protocol error");
    }
}

#[test]
fn terminal_write_host_calls_parse_text_and_node_id() {
    let active = native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
        request_id: "terminal-write-active".to_string(),
        namespace: "terminal".to_string(),
        method: "writeToActive".to_string(),
        args: serde_json::json!({ "text": "ls\n" }),
    })
    .unwrap();
    assert!(matches!(
        active,
        NativePluginTerminalAction::WriteActive { ref text } if text == "ls\n"
    ));

    let node = native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
        request_id: "terminal-write-node".to_string(),
        namespace: "terminal".to_string(),
        method: "writeToNode".to_string(),
        args: serde_json::json!({ "nodeId": "node-1", "text": "pwd\n" }),
    })
    .unwrap();
    assert!(matches!(
        node,
        NativePluginTerminalAction::WriteNode { ref node_id, ref text }
            if node_id == "node-1" && text == "pwd\n"
    ));

    let local = native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
        request_id: "terminal-write-local".to_string(),
        namespace: "terminal".to_string(),
        method: "writeLocal".to_string(),
        args: serde_json::json!({ "terminalId": "session-7", "text": "help\r\n" }),
    })
    .unwrap();
    assert!(matches!(
        local,
        NativePluginTerminalAction::WriteLocal { ref terminal_id, ref text }
            if terminal_id.as_deref() == Some("session-7") && text == "help\r\n"
    ));

    // A node id must not address a local write; only terminalId selects the
    // session, otherwise the write falls back to the active terminal.
    let local_without_session =
        native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
            request_id: "terminal-write-local-active".to_string(),
            namespace: "terminal".to_string(),
            method: "writeLocal".to_string(),
            args: serde_json::json!({ "nodeId": "node-1", "text": "help\r\n" }),
        })
        .unwrap();
    assert!(matches!(
        local_without_session,
        NativePluginTerminalAction::WriteLocal { ref terminal_id, .. }
            if terminal_id.is_none()
    ));

    let clear = native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
        request_id: "terminal-clear-buffer".to_string(),
        namespace: "terminal".to_string(),
        method: "clearBuffer".to_string(),
        args: serde_json::json!({ "nodeId": "node-1" }),
    })
    .unwrap();
    assert!(matches!(
        clear,
        NativePluginTerminalAction::ClearBuffer { ref node_id } if node_id == "node-1"
    ));

    let telnet = native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
        request_id: "terminal-open-telnet".to_string(),
        namespace: "terminal".to_string(),
        method: "openTelnet".to_string(),
        args: serde_json::json!({ "host": " example.com ", "port": 2323 }),
    })
    .unwrap();
    assert!(matches!(
        telnet,
        NativePluginTerminalAction::OpenTelnet { ref host, port }
            if host == "example.com" && port == 2323
    ));

    let report = native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
        request_id: "toolbar-report-1".to_string(),
        namespace: "toolbar".to_string(),
        method: "reportActionState".to_string(),
        args: serde_json::json!({
            "actionId": "demo-mode",
            "stateId": "inline",
            "paneId": 42,
        }),
    })
    .unwrap();
    assert!(matches!(
        report,
        NativePluginTerminalAction::ReportToolbarActionState { ref action_id, ref state_id, pane_id }
            if action_id == "demo-mode" && state_id == "inline" && pane_id == 42
    ));

    // A report without the pane identity must be rejected: the host may not
    // apply a state it cannot attribute to an open pane.
    match native_plugin_terminal_action_from_call(&plugin_runtime::PluginHostCall {
        request_id: "toolbar-report-2".to_string(),
        namespace: "toolbar".to_string(),
        method: "reportActionState".to_string(),
        args: serde_json::json!({ "actionId": "demo-mode", "stateId": "inline" }),
    }) {
        Ok(_) => panic!("a report without paneId must be rejected"),
        Err(error) => assert!(error.contains("paneId"), "{error}"),
    }
}

#[test]
fn terminal_hook_response_values_parse_text_and_bytes() {
    assert_eq!(
        native_plugin_terminal_hook_text_value(&serde_json::json!({ "data": "cd /tmp\n" })),
        Some("cd /tmp\n".to_string())
    );
    assert_eq!(
        native_plugin_terminal_hook_bytes_value(&serde_json::json!([65, 66, 10])),
        Some(b"AB\n".to_vec())
    );
    assert_eq!(
        native_plugin_terminal_hook_bytes_value(&serde_json::json!({ "bytes": [120, 121] })),
        Some(b"xy".to_vec())
    );
    assert_eq!(
        native_plugin_terminal_hook_bytes_value(&serde_json::json!({ "bytes": [256] })),
        None
    );
    assert_eq!(native_plugin_terminal_hook_bytes_value(&Value::Null), None);
}
