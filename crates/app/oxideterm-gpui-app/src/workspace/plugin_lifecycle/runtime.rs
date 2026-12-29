// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceApp {
    pub(in crate::workspace) fn sync_et_plugin_availability(&self, cx: &App) {
        self.et_plugin_sessions
            .set_available(self.plugin_entity.read(cx).et_executable().is_some());
    }

    pub(in crate::workspace) fn bootstrap_native_plugin_runtime(&mut self, cx: &mut Context<Self>) {
        self.sync_acp_plugins(cx);
        self.mosh_plugin_sessions
            .set_available(self.plugin_entity.read(cx).mosh_executable().is_some());
        self.sync_et_plugin_availability(cx);
        let providers = self.plugin_entity.read(cx).remote_desktop_providers();
        self.remote_desktop
            .update(cx, |desktops, cx| desktops.sync_plugins(&providers, cx));
        let host_api_resolver = self.native_plugin_host_api_resolver(cx);
        let _started = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.start_runtime_bootstrap(host_api_resolver)
        });
        cx.notify();
    }

    pub(in crate::workspace) fn apply_native_plugin_runtime_intents(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let intents = self
            .plugin_entity
            .update(cx, |plugins, _cx| plugins.take_runtime_intents());
        let mut hooks_changed = false;
        let mut subscriptions_changed = false;
        let mut workspace_changed = false;
        // Share sanitized messages only between reads of the same synchronous
        // workspace version. Never cache across a mutation or a later UI turn.
        let mut ai_views = std::collections::HashMap::new();
        for intent in intents {
            match intent {
                plugin_entity::PluginRuntimeIntent::DiscoveryInstanceInvalidated(instance_id) => {
                    self.workspace_runtime.update(cx, |runtime, cx| {
                        runtime.cancel_discovery_reconnect(&instance_id, cx);
                    });
                }
                plugin_entity::PluginRuntimeIntent::PrepareView(request) => {
                    let view = self.native_plugin_host_view(&request, &mut ai_views, cx);
                    let _ = request.reply.send(view);
                    continue;
                }
                plugin_entity::PluginRuntimeIntent::ApplyEffects {
                    plugin_id,
                    audit_context,
                    effects,
                    refresh,
                    ..
                } => {
                    if refresh == plugin_entity::PluginRuntimeAdapterRefresh::None
                        && effects.is_empty()
                    {
                        continue;
                    }
                    let audit_context = audit_context.or_else(|| {
                        oxideterm_audit::AuditContext::current().map(|mut context| {
                            context.source = oxideterm_audit::AuditSource::Plugin;
                            context.agent_id = Some(oxideterm_audit::redact(&plugin_id));
                            context
                        })
                    });
                    for effect in effects {
                        oxideterm_audit::AuditContext::with_sync_request(
                            audit_context.as_ref(),
                            || {
                                self.handle_native_plugin_outbound_effect(&plugin_id, effect, cx);
                            },
                        );
                    }
                    use plugin_entity::PluginRuntimeAdapterRefresh as Refresh;
                    subscriptions_changed |=
                        matches!(refresh, Refresh::Subscriptions | Refresh::All);
                    hooks_changed |= matches!(refresh, Refresh::TerminalHooks | Refresh::All);
                }
                plugin_entity::PluginRuntimeIntent::StateChanged => {
                    // Activation/deactivation results land here; keep the
                    // contributed toolbar chips' availability in sync with
                    // runtime state.
                    self.sync_plugin_toolbar_state(cx);
                    self.sync_et_plugin_availability(cx);
                }
            }
            ai_views.clear();
            workspace_changed = true;
        }
        if !workspace_changed {
            return;
        }
        if subscriptions_changed {
            self.refresh_native_plugin_event_polling(cx);
        }
        if hooks_changed {
            self.refresh_native_plugin_terminal_hooks(cx);
        }
        self.start_pending_plugin_connections(cx);
        if self
            .plugin_entity
            .update(cx, |entity, _| entity.take_discovery_catalog_changed())
        {
            self.reconcile_discovery_sources(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn apply_native_plugin_oxide_import_intents(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let intents = self
            .plugin_entity
            .update(cx, |plugins, _cx| plugins.take_oxide_import_intents());
        for intent in intents {
            match intent {
                plugin_entity::PluginOxideImportIntent::Progress {
                    plugin_id,
                    registration_id,
                    value,
                } => {
                    self.update_native_plugin_progress(&plugin_id, &registration_id, value, cx);
                }
                plugin_entity::PluginOxideImportIntent::Complete {
                    plugin_id,
                    progress_registration_id,
                    request_id,
                    result,
                    options,
                    response_tx,
                } => {
                    let response =
                        self.finish_native_plugin_oxide_import(request_id, result, options, cx);
                    if let Some(registration_id) = progress_registration_id {
                        self.update_native_plugin_progress(
                            &plugin_id,
                            &registration_id,
                            native_plugin_sync_progress_value(
                                "Importing .oxide",
                                "complete",
                                1,
                                1,
                                true,
                            ),
                            cx,
                        );
                    }
                    let _ = response_tx.send(response);
                }
            }
        }
        cx.notify();
    }

    pub(in crate::workspace) fn dispatch_native_plugin_command(
        &mut self,
        plugin_id: String,
        command: String,
        cx: &mut Context<Self>,
    ) {
        let host_api_resolver = self.native_plugin_host_api_resolver(cx);
        self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.start_runtime_command(plugin_id, command, host_api_resolver);
        });
    }

    pub(in crate::workspace) fn dispatch_runtime_plugin_keybinding(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(keybinding) = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_keybindings
            .iter()
            .find(|entry| {
                crate::keybindings::plugin_binding_matches(
                    entry,
                    &event.keystroke,
                    &self.settings_store.settings().keybindings.overrides,
                )
            })
            .cloned()
        else {
            return false;
        };

        // Tauri registerKeybinding stores a handler closure; native keeps the
        // same user-visible result by routing the matched key to the command RPC
        // associated with the host-owned registration.
        self.dispatch_native_plugin_command(keybinding.plugin_id, keybinding.command, cx);
        true
    }

    pub(in crate::workspace) fn emit_native_plugin_event_to_subscribers(
        &mut self,
        event_name: &str,
        payload: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.emit_native_plugin_event_to_matching_subscribers(event_name, None, payload, cx);
    }

    fn emit_native_plugin_event_to_matching_subscribers(
        &mut self,
        event_name: &str,
        plugin_filter: Option<&str>,
        payload: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let registry = self.plugin_entity.read(cx).registry_snapshot();
        let mut resolver = None;
        Subscriptions::new(&registry, |id, name, event| {
            self.dispatch_batch_event(&mut resolver, id, name, event, cx)
        })
        .emit_to(event_name, plugin_filter, payload);
    }

    pub(in crate::workspace) fn dispatch_native_plugin_event(
        &mut self,
        plugin_id: String,
        event_name: &str,
        payload: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let resolver = if self.plugin_entity.read(cx).is_wasm_runtime(&plugin_id) {
            None
        } else {
            Some(self.native_plugin_host_api_resolver(cx))
        };
        self.dispatch_resolved_event(resolver, plugin_id, event_name, payload, cx);
    }

    pub(super) fn dispatch_batch_event(
        &mut self,
        batch: &mut Option<plugin_runtime::NativeHostApiResolver>,
        plugin_id: String,
        event_name: &str,
        payload: Value,
        cx: &mut Context<Self>,
    ) {
        let host_api_resolver = if self.plugin_entity.read(cx).is_wasm_runtime(&plugin_id) {
            None
        } else {
            Some(
                batch
                    .get_or_insert_with(|| self.native_plugin_host_api_resolver(cx))
                    .clone(),
            )
        };
        self.dispatch_resolved_event(host_api_resolver, plugin_id, event_name, payload, cx);
    }

    fn dispatch_resolved_event(
        &mut self,
        host_api_resolver: Option<plugin_runtime::NativeHostApiResolver>,
        plugin_id: String,
        event_name: &str,
        payload: Value,
        cx: &mut Context<Self>,
    ) {
        let event = plugin_runtime::PluginEvent {
            name: event_name.to_string(),
            payload,
        };
        self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.start_runtime_event(plugin_id, event, host_api_resolver);
        });
    }

    pub(in crate::workspace) fn native_plugin_host_api_resolver(
        &self,
        cx: &mut Context<Self>,
    ) -> plugin_runtime::NativeHostApiResolver {
        oxideterm_plugin_host_api::bridge::dispatch::HostServices {
            request_view: self.plugin_entity.read(cx).view_requester(),
            request_senders: self.plugin_entity.read(cx).runtime_request_senders(),
            sftp_router: self.node_router.clone(),
            forwarding_registry: self.forwarding_service.registry().clone(),
            runtime: self.forwarding_runtime.clone(),
            transfer_manager: self.sftp_transfer_manager.clone(),
            profiler_registry: self.host_tools.read(cx).profiler_registry().clone(),
            load_sync_plugin_settings: {
                let settings_path = self.settings_store.path().to_path_buf();
                Arc::new(move || {
                    oxideterm_cloud_sync::plugin_settings::load_plugin_settings(&settings_path)
                        .unwrap_or_default()
                })
            },
            plugin_secret_store: self.ai.state.read(cx).key_store().clone(),
            // The resolver outlives this call, so it carries the live registry
            // and resolves handles per BLE call instead of a frozen snapshot.
            ble_handles: self.ble_gatt_handles.clone(),
            ble_bridge: self.ble_notification_router.bridge(),
        }
        .into_resolver()
    }

    fn native_plugin_host_view(
        &self,
        request: &oxideterm_plugin_host_api::bridge::dispatch::ViewRequest,
        ai_views: &mut std::collections::HashMap<(String, Option<String>), Arc<Value>>,
        cx: &mut Context<Self>,
    ) -> oxideterm_plugin_host_api::bridge::dispatch::HostView {
        let ns = request.namespace.as_str();
        let method = request.method.as_str();
        let workspace = matches!(
            (ns, method),
            ("app", "getWorkspaceSummary") | ("ui", "openWorkspace")
        );
        let nodes = if workspace
            || matches!(
                ns,
                "sessions" | "connections" | "api" | "profiler" | "hostTools"
            ) {
            self.node_router.node_metadata_snapshots()
        } else {
            Vec::new()
        };
        let profiler_node_connection_ids = if matches!(ns, "profiler" | "hostTools") {
            native_plugin_profiler_node_connection_ids(self, &nodes)
        } else {
            Default::default()
        };
        oxideterm_plugin_host_api::bridge::dispatch::HostView {
            snapshot: native_plugin_host_api_snapshot_from_workspace(
                self,
                nodes,
                &profiler_node_connection_ids,
                request,
                cx,
            ),
            profiler_node_connection_ids,
            ide_snapshot: if ns == "ide" {
                self.native_plugin_ide_snapshot(cx)
            } else {
                Value::Null
            },
            ai_snapshot: if ns == "ai" {
                ai_views
                    .entry((request.method.clone(), request.target.clone()))
                    .or_insert_with(|| {
                        Arc::new(self.native_plugin_ai_snapshot(
                            method,
                            request.target.as_deref(),
                            cx,
                        ))
                    })
                    .clone()
            } else {
                Arc::default()
            },
            sync_connection_store: matches!(ns, "forward" | "sync")
                .then(|| self.connection_store.clone()),
        }
    }

    fn handle_native_plugin_outbound_effect(
        &mut self,
        plugin_id: &str,
        effect: plugin_runtime::PluginOutboundEffect,
        cx: &mut Context<Self>,
    ) {
        match effect {
            plugin_runtime::PluginOutboundEffect::HostCall {
                namespace,
                method,
                args,
                ..
            } => self.handle_native_plugin_host_call(
                plugin_id,
                &namespace,
                &method,
                std::sync::Arc::unwrap_or_clone(args),
                cx,
            ),
            plugin_runtime::PluginOutboundEffect::Progress {
                registration_id,
                value,
            } => self.update_native_plugin_progress(plugin_id, &registration_id, value, cx),
            _ => {}
        }
    }

    fn handle_native_plugin_host_call(
        &mut self,
        plugin_id: &str,
        namespace: &str,
        method: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let is_product_effect = matches!(
            (namespace, method),
            (
                "connections",
                "connect" | "reconnect" | "disconnect" | "openForm"
            ) | ("ui", "openWorkspace")
                | ("pluginConnection", "updateState")
                | (
                    "notifications",
                    "markRead" | "markAllRead" | "setDnd" | "remove" | "clear"
                )
                | ("quickCommands", "execute" | "upsert" | "remove")
                | ("theme", "setActive")
                | (
                    "ide",
                    "openFile"
                        | "replaceActiveText"
                        | "insertActiveText"
                        | "saveActive"
                        | "closeFile"
                        | "refreshProject"
                )
                | (
                    "ai",
                    "createConversation"
                        | "selectConversation"
                        | "sendMessage"
                        | "cancelGeneration"
                        | "deleteConversation"
                        | "clearConversations"
                )
                | (
                    "cloudSync",
                    "check" | "upload" | "pullPreview" | "applyPreview" | "setAutoUpload"
                )
        );
        if is_product_effect {
            let accepted =
                self.handle_native_plugin_product_host_call(plugin_id, namespace, method, args, cx);
            if let Some(mut context) = oxideterm_audit::AuditContext::current_request() {
                context.source = oxideterm_audit::AuditSource::Plugin;
                context.agent_id = Some(oxideterm_audit::redact(plugin_id));
                let mut audit = context.operation(
                    oxideterm_audit::AuditCategory::Automation,
                    "plugin_call",
                    Some(&format!("{namespace}.{method}")),
                );
                audit.authorization(oxideterm_audit::AuditAuthorization::NotRequired, None);
                audit.finish(
                    if accepted {
                        oxideterm_audit::AuditOutcome::Sent
                    } else {
                        oxideterm_audit::AuditOutcome::Failed
                    },
                    oxideterm_audit::AuditEvidence::Dispatch,
                    None,
                    None,
                );
            }
            return;
        }
        if matches!(
            namespace,
            "ble"
                | "connections"
                | "sessions"
                | "eventLog"
                | "notifications"
                | "cloudSync"
                | "quickCommands"
                | "theme"
                | "terminal"
                | "sftp"
                | "scp"
                | "forward"
                | "transfers"
                | "profiler"
                | "hostTools"
                | "ide"
                | "ai"
                | "secrets"
                | "sync"
        ) || (namespace == "app" && method != "refreshAfterExternalSync")
            || (namespace == "i18n" && matches!(method, "getLanguage" | "t"))
            || (namespace == "storage" && method == "get")
            || (namespace == "settings" && matches!(method, "get" | "exportSyncableSettings"))
            || (namespace == "toolbar" && method == "reportActionState")
        {
            // The synchronous resolver already completed these calls. Their
            // retained outbound effects are audit records, not a second action.
            return;
        }
        let mut audit = if namespace == "ui" && method != "showConfirm" {
            oxideterm_audit::AuditContext::current_request().map(|mut context| {
                context.source = oxideterm_audit::AuditSource::Plugin;
                context.agent_id = Some(oxideterm_audit::redact(plugin_id));
                context.operation(
                    oxideterm_audit::AuditCategory::Automation,
                    "plugin_call",
                    Some(&format!("ui.{method}")),
                )
            })
        } else {
            None
        };
        let mut outcome = oxideterm_audit::AuditOutcome::Sent;
        match (namespace, method) {
            ("ui", "showToast") => self.push_native_plugin_toast(plugin_id, args, cx),
            ("ui", "showNotification") => self.push_native_plugin_notification(plugin_id, args, cx),
            ("ui", "registerTabView") => {
                outcome = if self.register_native_plugin_ui_contribution(
                    plugin_id,
                    plugin_runtime::PluginRegistrationKind::Tab,
                    args,
                    cx,
                ) {
                    oxideterm_audit::AuditOutcome::Succeeded
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                }
            }
            ("ui", "registerSidebarPanel") => {
                outcome = if self.register_native_plugin_ui_contribution(
                    plugin_id,
                    plugin_runtime::PluginRegistrationKind::SidebarPanel,
                    args,
                    cx,
                ) {
                    oxideterm_audit::AuditOutcome::Succeeded
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                }
            }
            ("ui", "registerActivityBarItem") => {
                outcome = if self.register_native_plugin_ui_contribution(
                    plugin_id,
                    plugin_runtime::PluginRegistrationKind::ActivityBarItem,
                    args,
                    cx,
                ) {
                    oxideterm_audit::AuditOutcome::Succeeded
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                }
            }
            ("ui", "openTab") => {
                outcome = if self.open_native_plugin_tab_from_args(plugin_id, args, cx) {
                    oxideterm_audit::AuditOutcome::Succeeded
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                }
            }
            ("ui", "showConfirm") => {
                // The stdio transport still records returnable host calls as
                // outbound effects for auditing. The resolver already opened
                // the protected dialog and returned the boolean to the plugin.
            }
            ("app", "refreshAfterExternalSync") => {
                self.refresh_native_after_external_sync(plugin_id, cx)
            }
            ("events", "emit") => self.emit_native_plugin_custom_event(plugin_id, args, cx),
            ("storage", "set") => self.set_native_plugin_storage(plugin_id, args, cx),
            ("storage", "remove") => self.remove_native_plugin_storage(plugin_id, args, cx),
            ("settings", "set") => self.set_native_plugin_setting(plugin_id, args, cx),
            ("settings", "applySyncableSettings") => {
                self.apply_native_plugin_syncable_settings(plugin_id, args, cx)
            }
            _ => {
                self.plugin_entity.update(cx, |plugins, _cx| {
                    plugins.registry_mut().record_manager_error(
                        plugin_id.to_string(),
                        format!("Unsupported native plugin host call \"{namespace}.{method}\""),
                    );
                });
            }
        }
        if let Some(mut audit) = audit.take() {
            audit.authorization(oxideterm_audit::AuditAuthorization::NotRequired, None);
            audit.finish(
                outcome,
                oxideterm_audit::AuditEvidence::Dispatch,
                None,
                None,
            );
        }
    }

    fn register_native_plugin_ui_contribution(
        &mut self,
        plugin_id: &str,
        kind: plugin_runtime::PluginRegistrationKind,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) -> bool {
        let applied = match native_plugin_ui_registration_from_args(plugin_id, kind, &args) {
            Ok(registration) => {
                // Runtime protocol frames and ctx.ui calls share one mutation
                // path so manifest gates and schema validation cannot diverge.
                let registration_result = self.plugin_entity.update(cx, |plugins, _cx| {
                    plugins
                        .registry_mut()
                        .apply_runtime_registration(registration)
                });
                if let Err(error) = registration_result {
                    self.plugin_entity.update(cx, |plugins, _cx| {
                        plugins.registry_mut().record_manager_error(
                            plugin_id.to_string(),
                            format!("Native plugin UI registration failed: {error}"),
                        );
                    });
                    false
                } else {
                    true
                }
            }
            Err(error) => {
                self.plugin_entity.update(cx, |plugins, _cx| {
                    plugins.registry_mut().record_manager_error(
                        plugin_id.to_string(),
                        format!("Native plugin UI registration failed: {error}"),
                    );
                });
                false
            }
        };
        cx.notify();
        applied
    }

    fn open_native_plugin_tab_from_args(
        &mut self,
        plugin_id: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab_id) = native_plugin_ui_tab_id_arg(&args) else {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    "Native plugin ui.openTab requires args.tabId".to_string(),
                );
            });
            return false;
        };
        if let Err(error) = self.open_native_plugin_tab(plugin_id, &tab_id, cx) {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    format!("Native plugin ui.openTab failed: {error}"),
                );
            });
            return false;
        }
        true
    }

    fn push_native_plugin_toast(
        &mut self,
        plugin_id: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let title = args
            .get("title")
            .and_then(|value| value.as_str())
            .unwrap_or("Plugin")
            .to_string();
        let description = args
            .get("description")
            .and_then(|value| value.as_str())
            .map(str::to_string);
        let variant = args
            .get("variant")
            .and_then(|value| value.as_str())
            .map(native_plugin_toast_variant)
            .unwrap_or(TerminalNoticeVariant::Default);

        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::Notice {
                notice: TerminalNotice {
                    title: native_plugin_notice_title(plugin_id, title),
                    description,
                    status_text: None,
                    progress: None,
                    variant,
                },
                ttl: NATIVE_PLUGIN_TOAST_TTL,
            },
            cx,
        );
    }

    fn push_native_plugin_notification(
        &mut self,
        plugin_id: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let title = args
            .get("title")
            .and_then(|value| value.as_str())
            .unwrap_or("Plugin")
            .to_string();
        let description = args
            .get("body")
            .and_then(|value| value.as_str())
            .map(str::to_string);
        let variant = args
            .get("severity")
            .and_then(|value| value.as_str())
            .map(native_plugin_notification_variant)
            .unwrap_or(TerminalNoticeVariant::Default);

        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::Notice {
                notice: TerminalNotice {
                    title: native_plugin_notice_title(plugin_id, title),
                    description,
                    status_text: None,
                    progress: None,
                    variant,
                },
                ttl: NATIVE_PLUGIN_TOAST_TTL,
            },
            cx,
        );
    }

    fn refresh_native_after_external_sync(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        if let Err(error) = self.reload_after_external_sync(cx) {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    format!("Native plugin app.refreshAfterExternalSync failed: {error}"),
                );
            });
        }
    }

    fn emit_native_plugin_custom_event(
        &mut self,
        plugin_id: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        match native_plugin_custom_event_from_args(plugin_id, args) {
            Ok((event_key, payload)) => {
                self.emit_native_plugin_event_to_subscribers(&event_key, payload, cx);
            }
            Err(error) => {
                self.plugin_entity.update(cx, |plugins, _cx| {
                    plugins.registry_mut().record_manager_error(
                        plugin_id.to_string(),
                        format!("Native plugin events.emit failed: {error}"),
                    );
                });
            }
        }
    }

    fn set_native_plugin_storage(
        &mut self,
        plugin_id: &str,
        mut args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = args
            .get("key")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
        else {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    "Native plugin storage.set requires args.key".to_string(),
                );
            });
            return;
        };
        let value = args
            .get_mut("value")
            .map(Value::take)
            .unwrap_or(serde_json::Value::Null);
        let result = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.update_storage(plugin_id, &key, Some(value))
        });
        if let Err(error) = result {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    format!("Native plugin storage.set failed: {error}"),
                );
            });
        }
    }

    fn remove_native_plugin_storage(
        &mut self,
        plugin_id: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = args.get("key").and_then(serde_json::Value::as_str) else {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    "Native plugin storage.remove requires args.key".to_string(),
                );
            });
            return;
        };
        let result = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.update_storage(plugin_id, key, None)
        });
        if let Err(error) = result {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    format!("Native plugin storage.remove failed: {error}"),
                );
            });
        }
    }

    fn set_native_plugin_setting(
        &mut self,
        plugin_id: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = args.get("key").and_then(serde_json::Value::as_str) else {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    "Native plugin settings.set requires args.key".to_string(),
                );
            });
            return;
        };
        let value = args
            .get("value")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        if let Err(error) = self.set_native_plugin_setting_value_and_emit(plugin_id, key, value, cx)
        {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    format!("Native plugin settings.set failed: {error}"),
                );
            });
        }
    }

    pub(in crate::workspace) fn set_native_plugin_setting_value_and_emit(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let current_value = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins
                .registry_mut()
                .set_plugin_setting_value(plugin_id, key, value)?;
            Ok::<serde_json::Value, String>(
                plugins
                    .registry()
                    .plugin_setting_value(plugin_id, key)
                    .unwrap_or(serde_json::Value::Null),
            )
        })?;
        self.emit_native_plugin_event_to_matching_subscribers(
            super::plugin_host::NATIVE_PLUGIN_SETTING_CHANGED_EVENT,
            Some(plugin_id),
            serde_json::json!({
                "pluginId": plugin_id,
                "key": key,
                "value": current_value,
            }),
            cx,
        );
        Ok(())
    }

    fn apply_native_plugin_syncable_settings(
        &mut self,
        plugin_id: &str,
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let payload = native_syncable_settings_payload_arg(args);
        let normalized = native_normalize_syncable_settings_payload(&payload);
        if let Err(error) = native_apply_syncable_settings_payload(self, &normalized.payload, cx) {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    format!("Native plugin settings.applySyncableSettings failed: {error}"),
                );
            });
        }
    }

    pub(super) fn update_native_plugin_progress(
        &mut self,
        plugin_id: &str,
        registration_id: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let progress_key = native_plugin_progress_key(plugin_id, registration_id);
        if native_plugin_progress_is_done(&value) {
            self.apply_workspace_overlay_intent(
                WorkspaceOverlayIntent::DismissPluginProgress { key: progress_key },
                cx,
            );
            return;
        }

        let notice = native_plugin_progress_notice(plugin_id, registration_id, value);
        // Tauri plugin progress is host-owned and keyed by reporter id. Native
        // updates the same toast entry instead of appending one toast per event
        // burst, which keeps noisy process runtimes from flooding the overlay.
        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::PluginProgress {
                key: progress_key,
                notice,
                ttl: NATIVE_PLUGIN_TOAST_TTL,
            },
            cx,
        );
    }
}
