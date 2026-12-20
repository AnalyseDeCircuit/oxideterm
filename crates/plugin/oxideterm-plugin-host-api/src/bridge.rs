// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Request ownership and dispatch for native plugin host calls.
pub mod dispatch;
pub mod notifications;
pub mod requests;
pub mod secrets;
pub mod snapshots;
pub mod subscriptions;
pub mod sync;
pub mod terminal;
#[cfg(test)]
mod tests;
pub mod ui_host_calls;
use crate::{
    catalog::{allowed_host_apis_for_capabilities, is_supported_host_api_capability},
    runtime as plugin_runtime,
};
use oxideterm_plugin_registry as plugin_host;

pub fn native_plugin_permissions(
    manifest: &plugin_host::NativePluginManifest,
    trusted_process: bool,
) -> Result<plugin_runtime::PluginPermissionSet, plugin_runtime::PluginError> {
    let mut capabilities =
        plugin_host::normalize_native_plugin_capabilities(&manifest.permissions.capabilities)
            .map_err(|error| {
                plugin_runtime::PluginError::protocol("invalid_plugin_capability", error)
            })?;
    for capability in &capabilities {
        if !is_supported_host_api_capability(capability) {
            return Err(plugin_runtime::PluginError::protocol(
                "unsupported_plugin_capability",
                format!("Native plugin capability \"{capability}\" is not supported"),
            ));
        }
    }
    if trusted_process {
        // This capability records the user's trust decision; it does not grant
        // another host API because an unsandboxed process can access the OS directly.
        capabilities.push(plugin_host::NATIVE_PLUGIN_TRUSTED_PROCESS_CAPABILITY.to_string());
        capabilities.sort_unstable();
    }
    let allowed_host_apis = allowed_host_apis_for_capabilities(&capabilities);
    Ok(plugin_runtime::PluginPermissionSet {
        capabilities,
        allowed_host_apis,
    })
}
