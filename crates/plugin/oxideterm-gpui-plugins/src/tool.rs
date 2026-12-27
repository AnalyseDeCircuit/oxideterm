// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{plugin_entity::PluginWorkspaceEntity, plugin_runtime::NativeHostApiResolver};
use gpui::{Context, Entity, Window};
use oxideterm_ai::tool_resources::{AiPluginAction, ai_plugin_action, ai_plugin_action_accepted};
use std::{path::PathBuf, thread::JoinHandle};

// The workspace authorizes the tool request and owns the live consumers.
// Plugin operations must retire those consumers before replacing packages.
pub trait PluginToolHost: Sized + 'static {
    fn tool_plugins(&self) -> &Entity<PluginWorkspaceEntity>;
    fn plugin_settings_path(&self) -> PathBuf;
    fn open_manager(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn retire_consumers(
        &mut self,
        plugin: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Vec<JoinHandle<()>>;
    fn reload_plugins(&mut self, cx: &mut Context<Self>);
    fn stop_et(&mut self);
    fn tool_resolver(&self, cx: &mut Context<Self>) -> NativeHostApiResolver;

    fn execute_ai_manage_plugin(
        &mut self,
        arguments: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<serde_json::Value, String> {
        let (action, operation) = ai_plugin_action(arguments)?;
        let plugin_id = operation.plugin_id();
        match operation {
            AiPluginAction::OpenManager => {
                self.open_manager(window, cx);
            }
            AiPluginAction::Install {
                package_url,
                checksum,
                overwrite,
            } => {
                let settings_path = self.plugin_settings_path();
                if self.tool_plugins().read(cx).manager_operation_in_flight() {
                    return Err("Another plugin operation is already running.".to_string());
                }
                let accepted = self.tool_plugins().update(cx, |plugins, _cx| {
                    let queued = plugins.manager_state_mut().enqueue_install(
                        crate::plugin_manager::NativePluginInstallRequest {
                            expected_id: None,
                            release: None,
                            preparation: None,
                            download_url: package_url,
                            checksum,
                            overwrite,
                        },
                    );
                    if queued {
                        plugins.prepare_install_queue(&settings_path);
                    }
                    queued
                });
                if !accepted {
                    return Err("Another plugin operation is already running.".to_string());
                }
                cx.notify();
            }
            AiPluginAction::Enable { plugin_id, enabled } => {
                self.tool_plugins()
                    .update(cx, |plugins, _cx| {
                        plugins.set_plugin_enabled(plugin_id, enabled, _cx)
                    })
                    .map(|_| {
                        if !enabled && plugin_id == "com.oxideterm.terminal.et" {
                            self.stop_et();
                        }
                        self.reload_plugins(cx);
                    })?;
            }
            AiPluginAction::Uninstall {
                plugin_id,
                remove_storage,
            } => {
                if self.tool_plugins().read(cx).manager_operation_in_flight() {
                    return Err("Another plugin operation is already running.".to_string());
                }
                self.tool_plugins().update(cx, |plugins, cx| {
                    plugins.set_plugin_enabled(plugin_id, false, cx)?;
                    plugins.begin_remote_desktop_removal(plugin_id);
                    Ok::<_, String>(())
                })?;
                let workers = self.retire_consumers(Some(plugin_id), cx);
                let plugin_id = plugin_id.to_string();
                let receiver = self.tool_plugins().update(cx, |plugins, cx| {
                    plugins.start_plugin_uninstall(plugin_id.clone(), remove_storage, workers, cx)
                });
                cx.spawn(async move |workspace, cx| {
                    let result = receiver.await;
                    let _ = workspace.update(cx, |workspace, cx| {
                        if let Ok(Err(error)) = result {
                            workspace.tool_plugins().update(cx, |plugins, _cx| {
                                plugins
                                    .registry_mut()
                                    .record_manager_error(plugin_id, error)
                            });
                        }
                        workspace.reload_plugins(cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            AiPluginAction::Invoke {
                plugin_id,
                command_id,
                arguments: command_arguments,
            } => {
                let host_api_resolver = self.tool_resolver(cx);
                let accepted = self.tool_plugins().update(cx, |plugins, _cx| {
                    plugins.start_runtime_command_with_arguments(
                        plugin_id.to_string(),
                        command_id.to_string(),
                        command_arguments,
                        host_api_resolver,
                    )
                });
                if !accepted {
                    return Err(
                        crate::plugin_entity::NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.into(),
                    );
                }
            }
            AiPluginAction::Configure {
                plugin_id,
                setting_id,
                value,
            } => {
                self.tool_plugins().update(cx, |plugins, _cx| {
                    plugins.set_plugin_setting_value(plugin_id, setting_id, value)
                })?;
            }
        }
        if !matches!(action, "open_manager" | "install") {
            cx.notify();
        }
        Ok(ai_plugin_action_accepted(action, plugin_id))
    }
}
