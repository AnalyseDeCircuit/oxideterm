// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    plugin_host,
    terminal_hooks::*,
    ui_helpers::{native_plugin_progress_is_done, native_plugin_progress_notice},
};
use oxideterm_gpui_terminal::TerminalInputInterceptorResult;
use serde_json::{Value, json};
fn test_terminal_hook(
    registration_id: &str,
    command: &str,
) -> plugin_host::NativePluginRuntimeTerminalHookContribution {
    plugin_host::NativePluginRuntimeTerminalHookContribution {
        plugin_id: "com.example.demo".to_string(),
        plugin_name: "Demo".to_string(),
        registration_id: registration_id.to_string(),
        command: command.to_string(),
    }
}

#[test]
fn progress_effect_updates_host_owned_toast_payload() {
    let notice = native_plugin_progress_notice(
        "com.example.demo",
        "progress-1",
        serde_json::json!({
            "title": "Indexing",
            "value": 2,
            "total": 4,
            "message": "Half done",
        }),
    );

    assert_eq!(notice.title, "Indexing (com.example.demo)");
    assert_eq!(notice.description.as_deref(), Some("Half done"));
    assert_eq!(notice.status_text.as_deref(), Some("50%"));
    assert_eq!(notice.progress, Some(50.0));
    assert!(native_plugin_progress_is_done(
        &serde_json::json!({"done": true})
    ));
}

#[test]
fn terminal_input_interceptors_run_in_order_and_fail_open() {
    let hooks = vec![
        test_terminal_hook("first", "demo.first"),
        test_terminal_hook("timeout", "demo.timeout"),
        test_terminal_hook("second", "demo.second"),
    ];
    let result =
        native_plugin_reduce_input_interceptors(b"ls", Some("42"), &hooks, |hook, args| match hook
            .registration_id
            .as_str()
        {
            "first" => {
                assert_eq!(args["data"], "ls");
                assert_eq!(args["terminalId"], "42");
                Some(json!({ "data": "sudo ls" }))
            }
            "timeout" => None,
            "second" => {
                assert_eq!(args["data"], "sudo ls");
                Some(json!("sudo ls -la"))
            }
            _ => unreachable!(),
        });

    match result {
        TerminalInputInterceptorResult::Continue(bytes) => {
            assert_eq!(bytes, b"sudo ls -la");
        }
        TerminalInputInterceptorResult::Suppress => panic!("input should not be suppressed"),
        TerminalInputInterceptorResult::LocalEcho { .. } => {
            panic!("input should not carry a local echo")
        }
    }
    let raw = [0xff, 0x80, b'A'];
    let result = native_plugin_reduce_input_interceptors(&raw, None, &hooks, |_, args| {
        assert_eq!(args["bytes"], json!([255, 128, 65]));
        None
    });
    assert!(matches!(result, TerminalInputInterceptorResult::Continue(bytes) if bytes == raw));
}

#[test]
fn terminal_input_interceptor_null_suppresses_input() {
    let hooks = vec![test_terminal_hook("suppress", "demo.suppress")];
    let result =
        native_plugin_reduce_input_interceptors(b"rm -rf /tmp/demo", None, &hooks, |_, _| {
            Some(Value::Null)
        });
    assert!(matches!(result, TerminalInputInterceptorResult::Suppress));
}

#[test]
fn terminal_input_interceptor_echo_holds_and_releases() {
    let hooks = vec![test_terminal_hook("echo", "demo.echo")];
    // Local echo with suppress: bytes render on the screen only.
    let held = native_plugin_reduce_input_interceptors(b"a", None, &hooks, |_, _| {
        Some(json!({ "echo": "a", "suppress": true }))
    });
    match held {
        TerminalInputInterceptorResult::LocalEcho { echo, send } => {
            assert_eq!(echo, b"a");
            assert!(send.is_none());
        }
        TerminalInputInterceptorResult::Continue(_) => {
            panic!("echoed input should not be forwarded")
        }
        TerminalInputInterceptorResult::Suppress => panic!("echoed input should not vanish"),
    }
    // Release: erase bytes are displayed locally while the full line goes out.
    let released = native_plugin_reduce_input_interceptors(b"x", None, &hooks, |_, _| {
        Some(json!({ "echo": "\u{8} \u{8}", "text": "/mx" }))
    });
    match released {
        TerminalInputInterceptorResult::LocalEcho { echo, send } => {
            assert_eq!(echo, b"\x08 \x08");
            assert_eq!(send.unwrap(), b"/mx");
        }
        TerminalInputInterceptorResult::Continue(_) => {
            panic!("release should keep its local erase echo")
        }
        TerminalInputInterceptorResult::Suppress => panic!("release should still forward"),
    }
}

#[test]
fn terminal_output_processors_preserve_bytes_on_failure() {
    let hooks = vec![
        test_terminal_hook("first", "demo.first"),
        test_terminal_hook("error", "demo.error"),
        test_terminal_hook("second", "demo.second"),
    ];
    let output = native_plugin_reduce_output_processors(b"abc", &hooks, |hook, args| {
        match hook.registration_id.as_str() {
            "first" => {
                assert_eq!(args["bytes"], json!([97, 98, 99]));
                Some(json!({ "bytes": [65, 66, 67] }))
            }
            "error" => None,
            "second" => {
                assert_eq!(args["bytes"], json!([65, 66, 67]));
                Some(json!("done"))
            }
            _ => unreachable!(),
        }
    });
    assert_eq!(output, b"done");
}
