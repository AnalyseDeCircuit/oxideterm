// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceApp {
    pub(super) fn start_native_plugin_local_import(&mut self, cx: &mut Context<Self>) {
        if self.plugin_entity.read(cx).manager_operation_in_flight() {
            return;
        }
        let prompt = self.i18n.t("plugin.local_import");
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |workspace, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(mut paths))) => paths.pop().map(Ok),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(Err(error.to_string())),
                Err(_) => None,
            };
            let Some(selected) = selected else {
                return;
            };
            let _ = workspace.update(cx, |this, cx| match selected {
                Ok(path) => {
                    let message = this.i18n.t("plugin.local_import_inspecting");
                    this.update_plugin_manager_state(cx, |manager| {
                        manager.operation_status =
                            NativePluginManagerOperationStatus::Busy(message);
                    });
                    let started = this
                        .plugin_entity
                        .update(cx, |plugins, _| plugins.start_local_package_inspect(path));
                    if !started {
                        this.update_plugin_manager_state(cx, |manager| {
                            manager.operation_status = NativePluginManagerOperationStatus::Idle;
                        });
                    }
                    cx.notify();
                }
                Err(error) => {
                    let message = this
                        .i18n
                        .t("plugin.local_import_error")
                        .replace("{{error}}", &error);
                    this.update_plugin_manager_state(cx, |manager| {
                        manager.operation_status =
                            NativePluginManagerOperationStatus::Error(message);
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn confirm_native_plugin_local_install(&mut self, cx: &mut Context<Self>) {
        if self.plugin_entity.read(cx).manager_operation_in_flight() {
            return;
        }
        let pending =
            self.update_plugin_manager_state(cx, |manager| manager.pending_local_install.take());
        let Some(pending) = pending else {
            return;
        };
        let plugin_id = pending.preview.manifest.id.clone();
        let plugin_name = pending.preview.manifest.name.clone();
        let sha256 = pending.preview.sha256.clone();
        let overwrite = pending.installed_version.is_some();

        if overwrite {
            self.stop_acp_plugin(Some(&plugin_id), cx);
            self.ai.acp.update(cx, |entity, _cx| {
                entity.begin_plugin_update(Some(&plugin_id))
            });
        }
        let mut retired_desktops = if overwrite {
            self.remote_desktop.update(cx, |desktops, cx| {
                desktops.stop_plugins(Some(&plugin_id), cx)
            })
        } else {
            Vec::new()
        };
        if overwrite && plugin_id == "com.oxideterm.terminal.mosh" {
            retired_desktops.push(self.mosh_plugin_sessions.stop());
        }
        if overwrite && plugin_id == "com.oxideterm.terminal.et" {
            retired_desktops.push(self.et_plugin_sessions.stop());
        }
        if overwrite {
            if let Some(worker) = self.plugin_entity.update(cx, |plugins, _| {
                plugins.retire_security_key(Some(&plugin_id))
            }) {
                retired_desktops.push(worker);
            }
        }
        let settings_path = self.settings_store.path().to_path_buf();
        let message = self.i18n.t("plugin.installing");
        self.update_plugin_manager_state(cx, |manager| {
            manager.active_install = Some(NativePluginInstallTarget {
                expected_id: Some(plugin_id.clone()),
                name: Some(plugin_name),
            });
            manager.operation_status = NativePluginManagerOperationStatus::Busy(message);
            manager.section_list_state.splice(0..1, 1);
        });
        let started = self.plugin_entity.update(cx, |plugins, _| {
            plugins.start_local_package_install(
                settings_path,
                plugin_id,
                sha256,
                pending.package_bytes,
                overwrite,
                retired_desktops,
            )
        });
        debug_assert!(started, "manager operation gate changed before start");
        cx.notify();
    }

    pub(super) fn start_native_plugin_package_install(
        &mut self,
        expected_id: Option<String>,
        download_url: Zeroizing<String>,
        checksum: Option<String>,
        overwrite: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_offline_mode() {
            let message = self.i18n.t("settings_view.general.offline_mode_blocked");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        if download_url.trim().is_empty() {
            let message = self.i18n.t("plugin.url_invalid");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        self.update_plugin_manager_state(cx, |manager| {
            manager.enqueue_install(NativePluginInstallRequest {
                expected_id,
                download_url,
                checksum,
                overwrite,
            });
        });
        self.process_native_plugin_install_queue(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn process_native_plugin_install_queue(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self
            .plugin_entity
            .update(cx, |plugins, _| plugins.take_next_package_install())
        else {
            return;
        };
        let NativePluginInstallRequest {
            expected_id,
            download_url,
            checksum,
            overwrite,
        } = request;

        if overwrite {
            self.stop_acp_plugin(expected_id.as_deref(), cx);
            self.ai.acp.update(cx, |entity, _cx| {
                entity.begin_plugin_update(expected_id.as_deref())
            });
        }
        let mut retired_desktops = if overwrite {
            self.remote_desktop.update(cx, |desktops, cx| {
                desktops.stop_plugins(expected_id.as_deref(), cx)
            })
        } else {
            Vec::new()
        };
        if overwrite
            && expected_id
                .as_deref()
                .is_none_or(|id| id == "com.oxideterm.terminal.mosh")
        {
            retired_desktops.push(self.mosh_plugin_sessions.stop());
        }
        if overwrite
            && expected_id
                .as_deref()
                .is_none_or(|id| id == "com.oxideterm.terminal.et")
        {
            retired_desktops.push(self.et_plugin_sessions.stop());
        }
        let settings_path = self.settings_store.path().to_path_buf();
        let message = self.i18n.t("plugin.installing");
        if overwrite {
            if let Some(worker) = self.plugin_entity.update(cx, |plugins, _| {
                plugins.retire_security_key(expected_id.as_deref())
            }) {
                retired_desktops.push(worker);
            }
        }
        self.update_plugin_manager_state(cx, |manager| {
            manager.operation_status = NativePluginManagerOperationStatus::Busy(message);
            if overwrite {
                manager.pending_overwrite = None;
            }
        });
        let started = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.start_package_install(
                settings_path,
                expected_id,
                download_url,
                checksum,
                overwrite,
                retired_desktops,
            )
        });
        debug_assert!(started, "manager operation gate changed before start");
    }

    pub(super) fn start_native_plugin_update_check(&mut self, cx: &mut Context<Self>) {
        if self.is_offline_mode() {
            let message = self.i18n.t("settings_view.general.offline_mode_blocked");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        let registry_url = self.update_plugin_manager_state(cx, |manager| {
            Zeroizing::new(std::mem::take(&mut manager.registry_url_draft))
        });
        if registry_url.trim().is_empty() {
            let message = self.i18n.t("plugin.registry_error");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        if self.plugin_entity.read(cx).manager_operation_in_flight() {
            let message = self.i18n.t("plugin.loading_registry");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Busy(message);
            });
            cx.notify();
            return;
        }

        let installed = self
            .plugin_entity
            .read(cx)
            .registry()
            .plugins()
            .iter()
            .map(|plugin| plugin_host::NativePluginInstalledInfo {
                id: plugin.manifest.id.clone(),
                version: plugin.manifest.version.clone(),
            })
            .collect::<Vec<_>>();
        let message = self.i18n.t("plugin.loading_registry");
        self.update_plugin_manager_state(cx, |manager| {
            manager.operation_status = NativePluginManagerOperationStatus::Busy(message);
        });
        let started = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.start_update_check(registry_url, installed)
        });
        debug_assert!(started, "manager operation gate changed before start");
    }

    pub(super) fn start_native_plugin_marketplace_load(&mut self, cx: &mut Context<Self>) {
        if self.is_offline_mode() {
            return;
        }
        if self.plugin_manager_state(cx).marketplace_load_state
            == NativePluginMarketplaceLoadState::Loading
        {
            return;
        }
        let message = self.i18n.t("plugin.loading_marketplace");
        self.update_plugin_manager_state(cx, |manager| {
            manager.operation_status = NativePluginManagerOperationStatus::Busy(message);
        });
        let started = self
            .plugin_entity
            .update(cx, |plugins, _cx| plugins.start_marketplace_load());
        debug_assert!(started, "manager operation gate changed before start");
        cx.notify();
    }

    pub(in crate::workspace) fn handle_plugin_workspace_event(
        &mut self,
        event: &plugin_entity::PluginWorkspaceEvent,
        window_handle: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        match event {
            plugin_entity::PluginWorkspaceEvent::ManagerDeliveryReady => {
                let was_installing = self.plugin_manager_state(cx).active_install.is_some();
                let settings_path = self.settings_store.path();
                let i18n = &self.i18n;
                let (bootstrap_runtime, imported_backgrounds) =
                    self.plugin_entity.update(cx, |plugins, _cx| {
                        plugins.apply_manager_deliveries(settings_path, i18n, _cx)
                    });
                self.settings_workspace.update(cx, |settings, cx| {
                    settings.add_background_pack_images(&imported_backgrounds, cx);
                });
                if was_installing && self.plugin_manager_state(cx).active_install.is_none() {
                    self.ai
                        .acp
                        .update(cx, |entity, _| entity.finish_plugin_update());
                }
                if bootstrap_runtime {
                    self.bootstrap_native_plugin_runtime(cx);
                } else if was_installing {
                    // A failed package upgrade can leave the previous helper installed.
                    self.sync_et_plugin_availability(cx);
                }
                self.process_native_plugin_install_queue(cx);
                cx.notify();
            }
            plugin_entity::PluginWorkspaceEvent::RuntimeRequestsReady => {
                self.schedule_native_plugin_runtime_request_apply(window_handle, cx);
            }
            plugin_entity::PluginWorkspaceEvent::RuntimeSubscriptionSampleDue => {
                self.sample_native_plugin_subscriptions(cx);
            }
            plugin_entity::PluginWorkspaceEvent::RuntimeIntentsReady => {
                self.apply_native_plugin_runtime_intents(cx);
            }
            plugin_entity::PluginWorkspaceEvent::OxideImportIntentsReady => {
                self.apply_native_plugin_oxide_import_intents(cx);
            }
        }
    }
}
