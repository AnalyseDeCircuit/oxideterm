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
        for intent in intents {
            match intent {
                plugin_entity::PluginRuntimeIntent::DiscoveryInstanceInvalidated(instance_id) => {
                    self.workspace_runtime.update(cx, |runtime, cx| {
                        runtime.cancel_discovery_reconnect(&instance_id, cx);
                    });
                }
                plugin_entity::PluginRuntimeIntent::PreparePush { resolver } => {
                    let _ = resolver.send(self.native_plugin_host_api_resolver(cx));
                }
                plugin_entity::PluginRuntimeIntent::ApplyEffects {
                    plugin_id,
                    audit_context,
                    effects,
                    refresh,
                    ..
                } => {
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
                    if refresh != plugin_entity::PluginRuntimeAdapterRefresh::None {
                        self.refresh_native_plugin_event_polling(cx);
                    }
                    match refresh {
                        plugin_entity::PluginRuntimeAdapterRefresh::None => {}
                        plugin_entity::PluginRuntimeAdapterRefresh::TerminalHooks => {
                            self.refresh_native_plugin_terminal_hooks(cx)
                        }
                        plugin_entity::PluginRuntimeAdapterRefresh::TerminalInputInterceptors => {
                            self.refresh_native_plugin_terminal_input_interceptors(cx)
                        }
                        plugin_entity::PluginRuntimeAdapterRefresh::All => {
                            self.refresh_native_plugin_terminal_hooks(cx);
                            self.refresh_native_plugin_terminal_input_interceptors(cx);
                        }
                    }
                }
                plugin_entity::PluginRuntimeIntent::StateChanged => {
                    // Activation/deactivation results land here; keep the
                    // contributed toolbar chips' availability in sync with
                    // runtime state.
                    self.sync_plugin_toolbar_state(cx);
                    self.sync_et_plugin_availability(cx);
                }
            }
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
        let subscriptions = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_event_subscriptions_for(event_name);
        // The immutable host view belongs to this emission only. Permissions,
        // audit scopes and authorization callbacks are supplied per request.
        let mut resolver = None;
        for subscription in subscriptions {
            if plugin_filter.is_some_and(|plugin_id| subscription.plugin_id != plugin_id) {
                continue;
            }
            let mut event_payload = payload.clone();
            if let serde_json::Value::Object(fields) = &mut event_payload {
                fields.insert(
                    "registrationId".to_string(),
                    serde_json::Value::String(subscription.registration_id.clone()),
                );
            }
            // Native event subscriptions replace Tauri callback closures with a
            // PluginEvent frame so process runtimes never execute code on the
            // GPUI render stack.
            self.dispatch_batch_event(
                &mut resolver,
                subscription.plugin_id,
                event_name,
                event_payload,
                cx,
            );
        }
    }

    pub(in crate::workspace) fn dispatch_native_plugin_event(
        &mut self,
        plugin_id: String,
        event_name: &str,
        payload: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let resolver = self.native_plugin_host_api_resolver(cx);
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
        let host_api_resolver = batch
            .get_or_insert_with(|| self.native_plugin_host_api_resolver(cx))
            .clone();
        self.dispatch_resolved_event(host_api_resolver, plugin_id, event_name, payload, cx);
    }

    fn dispatch_resolved_event(
        &mut self,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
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
        let snapshot = native_plugin_host_api_snapshot_from_workspace(self, cx);
        let request_senders = self.plugin_entity.read(cx).runtime_request_senders();
        let sftp_router = self.node_router.clone();
        let sftp_runtime = self.forwarding_runtime.clone();
        let forwarding_registry = self.forwarding_service.registry().clone();
        let forwarding_runtime = self.forwarding_runtime.clone();
        let transfer_manager = self.sftp_transfer_manager.clone();
        let profiler_registry = self.host_tools.read(cx).profiler_registry().clone();
        let profiler_node_connection_ids = native_plugin_profiler_node_connection_ids(self);
        let ide_snapshot = self.native_plugin_ide_snapshot(cx);
        let ai_snapshot = self.native_plugin_ai_snapshot(cx);
        let forward_valid_owner_connection_ids = self
            .connection_store
            .connections()
            .iter()
            .map(|connection| connection.id.clone())
            .collect::<HashSet<_>>();
        let sync_saved_connections = json!(self.connection_store.connection_infos());
        let sync_connection_store = self.connection_store.clone();
        let sync_saved_connections_snapshot =
            self.connection_store.export_saved_connections_snapshot();
        let sync_local_metadata = self.connection_store.local_sync_metadata();
        let sync_saved_forwards_revision = self
            .forwarding_service
            .registry()
            .export_saved_forwards_snapshot()
            .ok()
            .map(|snapshot| snapshot.revision);
        let sync_plugin_settings =
            oxideterm_cloud_sync::plugin_settings::load_plugin_settings(self.settings_store.path())
                .unwrap_or_default();
        let sync_plugin_settings_revisions =
            native_plugin_settings_revision_map(&sync_plugin_settings);
        let plugin_secret_store = self.ai.state.read(cx).key_store().clone();
        let telnet_transport_plugins = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .terminal_transports
            .iter()
            .filter(|transport| transport.transport == "telnet")
            .map(|transport| transport.plugin_id.clone())
            .collect::<std::collections::HashSet<_>>();
        // The resolver outlives this call, so it carries the live registry
        // and resolves handles per BLE call instead of a frozen snapshot.
        let ble_handles = self.ble_gatt_handles.clone();
        let ble_runtime = self.forwarding_runtime.clone();
        let ble_bridge = self.ble_notification_router.bridge();
        Arc::new(move |plugin_id, permissions, call, on_waiting| {
            let audit_context = if matches!(
                call.namespace.as_str(),
                "api"
                    | "ble"
                    | "secrets"
                    | "sftp"
                    | "scp"
                    | "forward"
                    | "sync"
                    | "transfers"
                    | "hostTools"
                    | "terminal"
            ) {
                oxideterm_audit::AuditContext::current_request()
                    .or_else(oxideterm_audit::AuditContext::current)
                    .map(|mut context| {
                        context.source = oxideterm_audit::AuditSource::Plugin;
                        context.agent_id = Some(oxideterm_audit::redact(&plugin_id));
                        context
                    })
            } else {
                None
            };
            let audit = audit_context.as_ref().map(|context| {
                context.operation(
                    oxideterm_audit::AuditCategory::Automation,
                    "plugin_call",
                    Some(&format!("{}.{}", call.namespace, call.method)),
                )
            });
            let request_context = audit_context.map(|mut context| {
                context.parent_id = audit
                    .as_ref()
                    .and_then(|operation| operation.id().map(str::to_owned));
                context
            });
            let response = oxideterm_audit::AuditContext::with_sync_request(
                request_context.as_ref(),
                || {
                    (|| {
                        if call.namespace == "api" && call.method == "invoke" {
                            return Some(native_plugin_api_invoke_response(
                                &snapshot,
                                &plugin_id,
                                call,
                                NativePluginBackendAdapters {
                                    audit_context: request_context.as_ref(),
                                    permissions: &permissions,
                                    sftp_router: &sftp_router,
                                    sftp_runtime: &sftp_runtime,
                                    forwarding_registry: &forwarding_registry,
                                    forwarding_runtime: &forwarding_runtime,
                                    transfer_manager: &transfer_manager,
                                },
                            ));
                        }
                        if call.namespace == "ui" && call.method == "showProgress" {
                            return Some(native_plugin_show_progress_response(
                                &plugin_id,
                                call,
                                Some(&request_senders.sync),
                            ));
                        }
                        if call.namespace == "ui" && call.method == "showConfirm" {
                            return Some(native_plugin_show_confirm_response(
                                &plugin_id,
                                call,
                                &request_senders.confirm,
                            ));
                        }
                        if call.namespace == "ui" && call.method == "notify" {
                            // The notice overlay rides the terminal request
                            // delivery: it is the same display-only pane
                            // effect with the same lifecycle handling.
                            return Some(native_plugin_terminal_response(
                                &plugin_id,
                                call,
                                &request_senders.terminal,
                            ));
                        }
                        if call.namespace == "toolbar" && call.method == "reportActionState" {
                            // The plugin resolved the chip click semantics;
                            // the state lands on the GPUI thread through the
                            // terminal request channel under the calling
                            // plugin's identity.
                            return Some(native_plugin_terminal_response(
                                &plugin_id,
                                call,
                                &request_senders.terminal,
                            ));
                        }
                        if call.namespace == "secrets" {
                            return Some(native_plugin_secret_response(
                                &plugin_id,
                                call,
                                &plugin_secret_store,
                                on_waiting,
                            ));
                        }
                        if call.namespace == "sftp" {
                            return Some(native_plugin_sftp_response(
                                call,
                                &permissions,
                                &sftp_router,
                                &sftp_runtime,
                                Some(&transfer_manager),
                            ));
                        }
                        if call.namespace == "ble" {
                            // Resolve against the live registry so sessions
                            // opened after this resolver was built stay
                            // reachable (reconnect also mints new ids).
                            let ble_handles = ble_session_handles_for_plugins(&ble_handles);
                            return Some(native_plugin_ble_response(
                                &plugin_id,
                                call,
                                &permissions,
                                &ble_handles,
                                &ble_runtime,
                                &ble_bridge,
                            ));
                        }
                        if call.namespace == "scp" {
                            return Some(native_plugin_scp_response(
                                call,
                                &permissions,
                                &sftp_router,
                                &sftp_runtime,
                                &transfer_manager,
                                request_context.as_ref(),
                            ));
                        }
                        if call.namespace == "forward" {
                            return Some(native_plugin_forward_response(
                                call,
                                &permissions,
                                &forwarding_registry,
                                &forwarding_runtime,
                                &forward_valid_owner_connection_ids,
                            ));
                        }
                        if call.namespace == "sync" {
                            return Some(native_plugin_sync_response(
                                &plugin_id,
                                call,
                                &sync_connection_store,
                                &sync_saved_connections,
                                sync_saved_connections_snapshot.as_ref(),
                                sync_local_metadata.as_ref(),
                                sync_saved_forwards_revision.as_deref(),
                                &sync_plugin_settings,
                                &sync_plugin_settings_revisions,
                                Some(&request_senders.sync),
                            ));
                        }
                        if call.namespace == "transfers" {
                            return Some(native_plugin_transfers_response(call, &transfer_manager));
                        }
                        if call.namespace == "hostTools"
                            && matches!(
                                call.method.as_str(),
                                "getExtensions"
                                    | "capture"
                                    | "execute"
                                    | "terminate"
                                    | "runExtension"
                            )
                        {
                            return Some(native_plugin_host_tools_response(
                                &plugin_id,
                                call,
                                &permissions,
                                snapshot.registry.contributions(),
                                &sftp_router,
                                &sftp_runtime,
                            ));
                        }
                        if call.namespace == "profiler" {
                            return Some(native_plugin_profiler_response(
                                call,
                                &profiler_registry,
                                &profiler_node_connection_ids,
                            ));
                        }
                        if call.namespace == "ide" {
                            return Some(native_plugin_ide_response(call, &ide_snapshot));
                        }
                        if call.namespace == "ai" {
                            return Some(native_plugin_ai_response(call, &ai_snapshot));
                        }
                        if call.namespace == "terminal"
                            && matches!(
                                call.method.as_str(),
                                "writeToActive" | "writeToNode" | "writeLocal" | "clearBuffer"
                            )
                        {
                            return Some(native_plugin_terminal_response(
                                &plugin_id,
                                call,
                                &request_senders.terminal,
                            ));
                        }
                        if call.namespace == "terminal" && call.method == "openTelnet" {
                            if !telnet_transport_plugins.contains(&plugin_id) {
                                return Some(plugin_runtime::PluginResponse::error(
                                    call.request_id,
                                    plugin_runtime::PluginError::protocol(
                                        "terminal_transport_not_declared",
                                        "terminal.openTelnet requires contributes.terminalTransports to include \"telnet\"",
                                    ),
                                ));
                            }
                            return Some(native_plugin_terminal_response(
                                &plugin_id,
                                call,
                                &request_senders.terminal,
                            ));
                        }
                        native_plugin_returnable_host_api_response(&snapshot, &plugin_id, call)
                    })()
                },
            );
            if let Some(audit) = audit {
                let mut audit = audit;
                let mut denied = false;
                if let Some(response) = response.as_ref() {
                    let authorization = match &response.result {
                        plugin_runtime::PluginResponseResult::Ok { .. } => {
                            oxideterm_audit::AuditAuthorization::Approved
                        }
                        plugin_runtime::PluginResponseResult::Error { error }
                            if error.code.contains("permission")
                                || error.code.contains("capability")
                                || error.code.contains("denied") =>
                        {
                            oxideterm_audit::AuditAuthorization::Denied
                        }
                        _ => oxideterm_audit::AuditAuthorization::Unknown,
                    };
                    denied = authorization == oxideterm_audit::AuditAuthorization::Denied;
                    audit.authorization(authorization, Some("plugin_capabilities"));
                }
                let outcome = match response.as_ref().map(|response| &response.result) {
                    Some(plugin_runtime::PluginResponseResult::Ok { .. }) => {
                        oxideterm_audit::AuditOutcome::Sent
                    }
                    Some(plugin_runtime::PluginResponseResult::Error { .. }) if denied => {
                        oxideterm_audit::AuditOutcome::Denied
                    }
                    Some(plugin_runtime::PluginResponseResult::Error { .. }) => {
                        oxideterm_audit::AuditOutcome::Failed
                    }
                    None => oxideterm_audit::AuditOutcome::Unknown,
                };
                audit.finish(
                    outcome,
                    oxideterm_audit::AuditEvidence::Dispatch,
                    None,
                    None,
                );
            }
            response
        })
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
            } => self.handle_native_plugin_host_call(plugin_id, &namespace, &method, args, cx),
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
        args: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = args.get("key").and_then(serde_json::Value::as_str) else {
            self.plugin_entity.update(cx, |plugins, _cx| {
                plugins.registry_mut().record_manager_error(
                    plugin_id.to_string(),
                    "Native plugin storage.set requires args.key".to_string(),
                );
            });
            return;
        };
        let value = args
            .get("value")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let result = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins
                .registry_mut()
                .set_plugin_storage_value(plugin_id, key, value)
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
            plugins
                .registry_mut()
                .remove_plugin_storage_value(plugin_id, key)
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
