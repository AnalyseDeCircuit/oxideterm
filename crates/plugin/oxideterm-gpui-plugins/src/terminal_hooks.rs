// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

use serde_json::{Value, json};

use crate::{
    plugin_host::NativePluginRuntimeTerminalHookContribution, plugin_runtime,
    plugin_runtime::PluginResponseResult,
};
use oxideterm_gpui_terminal::TerminalInputInterceptorResult;
use oxideterm_plugin_host_api::bridge::terminal::{
    native_plugin_terminal_hook_bytes_value, native_plugin_terminal_hook_text_value,
};

// Terminal hooks fail open when a plugin exceeds the foreground latency budget.
const NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT: Duration = Duration::from_millis(5);
// Terminal hook execution has a strict timeout and fail-open behavior; keeping
// it isolated makes that contract easier to audit than burying it in lifecycle.
pub fn native_plugin_apply_input_interceptors(
    bytes: &[u8],
    session_id: Option<&str>,
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    runtime_hosts: &plugin_runtime::NativePluginRuntimeHosts,
    runtime: Arc<tokio::runtime::Runtime>,
    host_api_resolver: plugin_runtime::NativeHostApiResolver,
) -> TerminalInputInterceptorResult {
    let deadline = Instant::now() + NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT;
    reduce_input(bytes, hooks, |hook, current| {
        dispatch_hook(
            hook,
            current,
            Some(session_id),
            runtime_hosts,
            &runtime,
            &host_api_resolver,
            deadline,
        )
    })
}

pub fn native_plugin_apply_output_processors(
    bytes: &[u8],
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    runtime_hosts: &plugin_runtime::NativePluginRuntimeHosts,
    runtime: Arc<tokio::runtime::Runtime>,
    host_api_resolver: plugin_runtime::NativeHostApiResolver,
) -> Vec<u8> {
    let deadline = Instant::now() + NATIVE_PLUGIN_TERMINAL_HOOK_TIMEOUT;
    reduce_output(bytes, hooks, |hook, current| {
        dispatch_hook(
            hook,
            current,
            None,
            runtime_hosts,
            &runtime,
            &host_api_resolver,
            deadline,
        )
    })
}

fn arguments(registration: &str, bytes: &[u8], input: Option<Option<&str>>) -> Value {
    let text = String::from_utf8_lossy(bytes);
    if let Some(session_id) = input {
        json!({"registrationId":registration, "terminalId":session_id, "data":text, "text":text, "bytes":bytes})
    } else {
        json!({"registrationId":registration, "data":text, "bytes":bytes})
    }
}

struct HookReply(Value);
impl Drop for HookReply {
    fn drop(&mut self) {
        oxideterm_plugin_protocol::zeroize_json_value(&mut self.0);
    }
}

fn dispatch_hook(
    hook: &NativePluginRuntimeTerminalHookContribution,
    bytes: &[u8],
    input: Option<Option<&str>>,
    runtime_hosts: &plugin_runtime::NativePluginRuntimeHosts,
    runtime: &tokio::runtime::Runtime,
    resolver: &plugin_runtime::NativeHostApiResolver,
    deadline: Instant,
) -> Option<Value> {
    if Instant::now() >= deadline {
        return None;
    }
    // Never queue keystrokes behind a busy plugin. The owned lock bounds the
    // outstanding work to one exchange even after the foreground stops waiting.
    let mut host = runtime_hosts
        .for_plugin(&hook.plugin_id)
        .try_lock_owned()
        .ok()?;
    let bytes = Zeroizing::new(bytes.to_vec());
    let hook = hook.clone();
    let input = input.map(|id| id.map(str::to_owned));
    let resolver = resolver.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    runtime.spawn(async move {
        if Instant::now() >= deadline {
            return;
        }
        let mut args = arguments(
            &hook.registration_id,
            &bytes,
            input.as_ref().map(|id| id.as_deref()),
        );
        if Instant::now() >= deadline {
            oxideterm_plugin_protocol::zeroize_json_value(&mut args);
            return;
        }
        // Finish reading an already submitted frame under the transport's
        // deadline; a late reply cannot be mistaken for the next keystroke.
        let result = host
            .dispatch_terminal_hook(
                &hook.plugin_id,
                hook.command,
                args,
                resolver,
                crate::plugin_entity::NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
            )
            .await;
        drop(host);
        if let Ok(dispatch) = result
            && let PluginResponseResult::Ok { value } = dispatch.response.result
        {
            let _ = tx.send(HookReply(value));
        }
    });
    let mut reply = rx
        .recv_timeout(deadline.checked_duration_since(Instant::now())?)
        .ok()?;
    Some(reply.0.take())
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
    reduce_input(bytes, hooks, |hook, current| {
        dispatch(
            hook,
            arguments(&hook.registration_id, current, Some(session_id)),
        )
    })
}

fn reduce_input(
    bytes: &[u8],
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    mut dispatch: impl FnMut(&NativePluginRuntimeTerminalHookContribution, &[u8]) -> Option<Value>,
) -> TerminalInputInterceptorResult {
    let mut current = Zeroizing::new(bytes.to_vec());
    let mut echo: Vec<u8> = Vec::new();
    for hook in hooks {
        let Some(value) = dispatch(hook, &current) else {
            continue;
        };
        let reply = HookReply(value);
        let value = &reply.0;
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
        if let Some(next) = native_plugin_terminal_hook_text_value(value) {
            current = Zeroizing::new(next.into_bytes());
        }
    }

    if echo.is_empty() {
        TerminalInputInterceptorResult::Continue(std::mem::take(&mut *current))
    } else {
        TerminalInputInterceptorResult::LocalEcho {
            echo,
            send: Some(std::mem::take(&mut *current)),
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
    reduce_output(bytes, hooks, |hook, current| {
        dispatch(hook, arguments(&hook.registration_id, current, None))
    })
}

fn reduce_output(
    bytes: &[u8],
    hooks: &[NativePluginRuntimeTerminalHookContribution],
    mut dispatch: impl FnMut(&NativePluginRuntimeTerminalHookContribution, &[u8]) -> Option<Value>,
) -> Vec<u8> {
    let mut current = bytes.to_vec();
    for hook in hooks {
        let Some(value) = dispatch(hook, &current) else {
            continue;
        };
        let reply = HookReply(value);
        if let Some(next) = native_plugin_terminal_hook_bytes_value(&reply.0) {
            current = next;
        }
    }
    current
}

pub fn native_plugin_terminal_hook_host_api_resolver() -> plugin_runtime::NativeHostApiResolver {
    Arc::new(|_plugin_id, _permissions, mut call, _on_waiting| {
        call.zeroize_args();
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
