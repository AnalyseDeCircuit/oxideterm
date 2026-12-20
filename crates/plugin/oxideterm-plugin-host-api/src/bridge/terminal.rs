// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Terminal actions and hook payloads, independent of pane ownership.
use crate::sync::native_plugin_u8_array;
use crate::{bridge::requests::NativePluginTerminalAction, runtime as plugin_runtime};
use serde_json::Value;

use super::requests::NativePluginTerminalRequest;
use oxideterm_workspace::delivery;
use std::{sync::mpsc, time::Duration};

// Upper bound on a terminal host call. Every `NativePluginTerminalAction`
// answers within one UI turn, so the only way the response wait blocks past
// this is a request whose owning window is gone and never drains the queue.
// An unbounded `recv` would pin this host-call worker forever (the BLE bridge
// applies the same `recv_timeout` lesson); the value is far above any real UI
// latency so it only trips on that leak.
const NATIVE_PLUGIN_TERMINAL_CALL_TIMEOUT: Duration = Duration::from_secs(10);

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
pub fn native_plugin_terminal_action_from_call(
    call: &plugin_runtime::PluginHostCall,
) -> Result<NativePluginTerminalAction, String> {
    match call.method.as_str() {
        "writeToActive" => {
            let text = call
                .args
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "terminal.writeToActive requires args.text".to_string())?;
            Ok(NativePluginTerminalAction::WriteActive {
                text: text.to_string(),
            })
        }
        "writeToNode" => {
            let node_id = call
                .args
                .get("nodeId")
                .and_then(Value::as_str)
                .ok_or_else(|| "terminal.writeToNode requires args.nodeId".to_string())?;
            let text = call
                .args
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "terminal.writeToNode requires args.text".to_string())?;
            Ok(NativePluginTerminalAction::WriteNode {
                node_id: node_id.to_string(),
                text: text.to_string(),
            })
        }
        "clearBuffer" => {
            let node_id = call
                .args
                .get("nodeId")
                .and_then(Value::as_str)
                .ok_or_else(|| "terminal.clearBuffer requires args.nodeId".to_string())?;
            Ok(NativePluginTerminalAction::ClearBuffer {
                node_id: node_id.to_string(),
            })
        }
        "openTelnet" => {
            let host = call
                .args
                .get("host")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|host| !host.is_empty())
                .ok_or_else(|| "Telnet host cannot be empty".to_string())?;
            let port = call
                .args
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port > 0)
                .unwrap_or(23);
            Ok(NativePluginTerminalAction::OpenTelnet {
                host: host.to_string(),
                port,
            })
        }
        "writeLocal" => {
            // Display-only write: the text renders on the terminal screen but
            // never crosses into the session transport or the session log.
            let text = call
                .args
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "terminal.writeLocal requires args.text".to_string())?;
            // Optional args.terminalId selects the owning terminal session (the
            // same id the input interceptor reports and ble.* calls consume);
            // BLE and serial sessions have no SSH node, so a node id could not
            // address them. Without it the write lands on the active terminal.
            let terminal_id = call
                .args
                .get("terminalId")
                .and_then(Value::as_str)
                .map(str::to_string);
            Ok(NativePluginTerminalAction::WriteLocal {
                terminal_id,
                text: text.to_string(),
            })
        }
        "notify" => {
            // Display-only feedback channel: the notice overlays the workspace
            // and never crosses into the session transport the way the write
            // actions do.
            let title = call
                .args
                .get("title")
                .and_then(Value::as_str)
                .filter(|title| !title.is_empty())
                .ok_or_else(|| "ui.notify requires args.title".to_string())?;
            let description = call
                .args
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_string);
            let variant = call
                .args
                .get("variant")
                .and_then(Value::as_str)
                .unwrap_or("default")
                .to_string();
            Ok(NativePluginTerminalAction::Notify {
                title: title.to_string(),
                description,
                variant,
            })
        }
        "reportActionState" => {
            let action_id = call
                .args
                .get("actionId")
                .and_then(Value::as_str)
                .ok_or_else(|| "toolbar.reportActionState requires args.actionId".to_string())?;
            let state_id = call
                .args
                .get("stateId")
                .and_then(Value::as_str)
                .ok_or_else(|| "toolbar.reportActionState requires args.stateId".to_string())?;
            let pane_id = call
                .args
                .get("paneId")
                .and_then(Value::as_u64)
                .ok_or_else(|| "toolbar.reportActionState requires args.paneId".to_string())?;
            Ok(NativePluginTerminalAction::ReportToolbarActionState {
                action_id: action_id.to_string(),
                state_id: state_id.to_string(),
                pane_id,
            })
        }
        method => Err(format!("Unsupported terminal host call: {method}")),
    }
}

pub fn native_plugin_terminal_hook_text_value(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_string());
    }
    value
        .get("data")
        .or_else(|| value.get("text"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

pub fn native_plugin_terminal_hook_bytes_value(value: &Value) -> Option<Vec<u8>> {
    if value.is_null() {
        return None;
    }
    if let Some(text) = value.as_str() {
        return Some(text.as_bytes().to_vec());
    }
    if let Some(bytes) = value.as_array() {
        return native_plugin_u8_array(bytes);
    }
    if let Some(bytes) = value.get("bytes").and_then(Value::as_array) {
        return native_plugin_u8_array(bytes);
    }
    value
        .get("data")
        .or_else(|| value.get("text"))
        .and_then(Value::as_str)
        .map(|text| text.as_bytes().to_vec())
}
