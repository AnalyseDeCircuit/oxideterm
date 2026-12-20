// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

use serde_json::{Value, json};

use crate::{
    delivery, plugin_host::NativePluginRuntimeTerminalHookContribution, plugin_runtime,
    plugin_runtime::PluginResponseResult,
};
use oxideterm_gpui_terminal::TerminalInputInterceptorResult;
use oxideterm_plugin_host_api::bridge::{
    requests::NativePluginTerminalRequest,
    terminal::{
        native_plugin_terminal_action_from_call, native_plugin_terminal_hook_bytes_value,
        native_plugin_terminal_hook_text_value,
    },
};

// Terminal hooks fail open when a plugin exceeds the foreground latency budget.
const NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT: Duration = Duration::from_millis(5);

// Upper bound on a terminal host call. Every `NativePluginTerminalAction`
// answers within one UI turn, so the only way the response wait blocks past
// this is a request whose owning window is gone and never drains the queue.
// An unbounded `recv` would pin this host-call worker forever (the BLE bridge
// applies the same `recv_timeout` lesson); the value is far above any real UI
// latency so it only trips on that leak.
const NATIVE_PLUGIN_TERMINAL_CALL_TIMEOUT: Duration = Duration::from_secs(10);

// Terminal hook execution has a strict timeout and fail-open behavior; keeping
// it isolated makes that contract easier to audit than burying it in lifecycle.
pub fn native_plugin_terminal_response(
    plugin_id: &str,
    call: plugin_runtime::PluginHostCall,
    terminal_tx: &delivery::ActiveDeliverySender<NativePluginTerminalRequest>,
) -> plugin_runtime::PluginResponse {
    let request_id = call.request_id.clone();
    let action = match native_plugin_terminal_action_from_call(&call) {
        Ok(action) => action,
        Err(error) => {
            return plugin_runtime::PluginResponse::error(
                request_id,
                plugin_runtime::PluginError::protocol("invalid_terminal_args", error),
            );
        }
    };
    let (response_tx, response_rx) = mpsc::channel();
    if terminal_tx
        .send(NativePluginTerminalRequest {
            plugin_id: plugin_id.to_string(),
            request_id: request_id.clone(),
            action,
            response_tx,
        })
        .is_err()
    {
        return plugin_runtime::PluginResponse::error(
            request_id,
            plugin_runtime::PluginError::runtime(
                "terminal_host_unavailable",
                "Native plugin terminal host is unavailable",
            ),
        );
    }
    response_rx
        .recv_timeout(NATIVE_PLUGIN_TERMINAL_CALL_TIMEOUT)
        .unwrap_or_else(|_| {
            plugin_runtime::PluginResponse::error(
                request_id,
                plugin_runtime::PluginError::runtime(
                    "terminal_response_unavailable",
                    "Native plugin terminal host closed before answering",
                ),
            )
        })
}
pub fn native_plugin_apply_input_interceptors(
    bytes: &[u8],
    session_id: Option<&str>,
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    runtime_hosts: &plugin_runtime::NativePluginRuntimeHosts,
    runtime: Arc<tokio::runtime::Runtime>,
    host_api_resolver: plugin_runtime::NativeHostApiResolver,
) -> TerminalInputInterceptorResult {
    native_plugin_reduce_input_interceptors(bytes, session_id, hooks, |hook, args| {
        // The UI thread waits only for the hook budget. A busy runtime, timeout,
        // transport error, or malformed response falls through to fail-open.
        let dispatch = runtime.block_on(async {
            tokio::time::timeout(NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT, async {
                let host = runtime_hosts.for_plugin(&hook.plugin_id);
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver.clone());
                host.dispatch_command(
                    &hook.plugin_id,
                    hook.command.clone(),
                    args.clone(),
                    NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT,
                )
                .await
            })
            .await
        });
        let Ok(Ok(dispatch)) = dispatch else {
            return None;
        };
        match dispatch.response.result {
            PluginResponseResult::Ok { value } => Some(value),
            PluginResponseResult::Error { .. } => None,
        }
    })
}

pub fn native_plugin_apply_output_processors(
    bytes: &[u8],
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    runtime_hosts: &plugin_runtime::NativePluginRuntimeHosts,
    runtime: Arc<tokio::runtime::Runtime>,
    host_api_resolver: plugin_runtime::NativeHostApiResolver,
) -> Vec<u8> {
    native_plugin_reduce_output_processors(bytes, hooks, |hook, args| {
        // Output processors are allowed to transform display bytes, but timeout
        // and error semantics preserve the current byte stream to avoid terminal
        // corruption.
        let dispatch = runtime.block_on(async {
            tokio::time::timeout(NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT, async {
                let host = runtime_hosts.for_plugin(&hook.plugin_id);
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver.clone());
                host.dispatch_command(
                    &hook.plugin_id,
                    hook.command.clone(),
                    args.clone(),
                    NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT,
                )
                .await
            })
            .await
        });
        let Ok(Ok(dispatch)) = dispatch else {
            return None;
        };
        match dispatch.response.result {
            PluginResponseResult::Ok { value } => Some(value),
            PluginResponseResult::Error { .. } => None,
        }
    })
}

pub fn native_plugin_reduce_input_interceptors<F>(
    bytes: &[u8],
    session_id: Option<&str>,
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    mut dispatch: F,
) -> TerminalInputInterceptorResult
where
    F: FnMut(&NativePluginRuntimeTerminalHookContribution, Value) -> Option<Value>,
{
    let mut current = String::from_utf8_lossy(bytes).to_string();
    let mut echo: Vec<u8> = Vec::new();
    for hook in hooks {
        // terminalId carries the owning session so plugins can attribute the
        // keystrokes to a concrete terminal (it matches the sessionId exposed
        // by ble.sessions and other session projections).
        let args = json!({
            "registrationId": hook.registration_id.clone(),
            "terminalId": session_id,
            "data": current.clone(),
            "text": current.clone(),
            "bytes": current.as_bytes().to_vec(),
        });
        let Some(value) = dispatch(hook, args) else {
            continue;
        };
        if value.is_null() {
            return TerminalInputInterceptorResult::Suppress;
        }
        // {"echo": "..."} accumulates screen-only display bytes. Together with
        // "suppress": true the payload is held back entirely (local echo); on
        // its own the echo still renders while the text keeps flowing.
        if let Some(echo_text) = value.get("echo").and_then(Value::as_str) {
            echo.extend_from_slice(echo_text.as_bytes());
        }
        if value.get("suppress").and_then(Value::as_bool) == Some(true) {
            return if echo.is_empty() {
                TerminalInputInterceptorResult::Suppress
            } else {
                TerminalInputInterceptorResult::LocalEcho { echo, send: None }
            };
        }
        if let Some(next) = native_plugin_terminal_hook_text_value(&value) {
            current = next;
        }
    }

    if echo.is_empty() {
        TerminalInputInterceptorResult::Continue(current.into_bytes())
    } else {
        TerminalInputInterceptorResult::LocalEcho {
            echo,
            send: Some(current.into_bytes()),
        }
    }
}

pub fn native_plugin_reduce_output_processors<F>(
    bytes: &[u8],
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    mut dispatch: F,
) -> Vec<u8>
where
    F: FnMut(&NativePluginRuntimeTerminalHookContribution, Value) -> Option<Value>,
{
    let mut current = bytes.to_vec();
    for hook in hooks {
        let args = json!({
            "registrationId": hook.registration_id.clone(),
            "bytes": current.clone(),
            "data": String::from_utf8_lossy(&current).to_string(),
        });
        let Some(value) = dispatch(hook, args) else {
            continue;
        };
        if let Some(next) = native_plugin_terminal_hook_bytes_value(&value) {
            current = next;
        }
    }
    current
}

pub fn native_plugin_terminal_hook_host_api_resolver() -> plugin_runtime::NativeHostApiResolver {
    Arc::new(|_plugin_id, _permissions, call, _on_waiting| {
        // Terminal hooks run on the input budget; host APIs that bounce through
        // Workspace UI queues would make the timeout unenforceable.
        Some(plugin_runtime::PluginResponse::error(
            call.request_id,
            plugin_runtime::PluginError::runtime(
                "terminal_hook_host_api_unavailable",
                "Host APIs are unavailable while a terminal input hook is running",
            ),
        ))
    })
}
