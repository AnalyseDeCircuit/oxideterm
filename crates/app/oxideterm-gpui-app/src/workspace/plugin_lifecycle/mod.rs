// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::HashMap, sync::Arc, time::Duration};

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Context, IntoElement, KeyDownEvent,
    ParentElement, Timer, Window, div,
};
use oxideterm_connections::{SavedConnectionsConflictStrategy, SavedConnectionsSyncSnapshot};
use oxideterm_gpui_terminal::{TerminalNotice, TerminalNoticeVariant};
use oxideterm_gpui_ui::{ConfirmDialogVariant, ConfirmDialogView};
use serde_json::{Value, json};

use super::{
    PaneId, TelnetSessionConfig, TerminalInputInterceptor, TerminalOutputProcessor,
    TerminalSessionId, WorkspaceApp, WorkspaceOverlayIntent, plugin_entity, plugin_host,
    plugin_runtime,
};

mod ble;
mod host_api_snapshot;
mod ide;
mod product_host_calls;
mod profiler;
mod runtime;
mod settings_payload;
mod terminal_queries;
mod workspace;

use host_api_snapshot::*;
use ide::*;
use oxideterm_gpui_plugins::{terminal_hooks::*, ui_helpers};
use oxideterm_plugin_host_api::bridge::requests::{
    NativePluginOxideImportCoreResult, NativePluginOxidePostImportOptions,
    NativePluginProductUiEffect, NativePluginSyncAction, NativePluginSyncRequest,
    NativePluginTerminalAction, NativePluginTerminalRequest,
};
use oxideterm_plugin_host_api::bridge::{
    snapshots::*,
    subscriptions::{PluginSubscriptionSample, Subscriptions},
    sync::*,
};
use profiler::*;
use settings_payload::*;
use terminal_queries::*;
pub(super) use ui_helpers::native_plugin_theme_snapshot;
use ui_helpers::*;

pub(in crate::workspace) use ble::spawn_ble_notification_dispatcher;
pub(in crate::workspace) use oxideterm_plugin_host_api::bridge::notifications::BleNotificationRouter;
use oxideterm_plugin_host_api::{
    ai::{native_plugin_ai_message_sample, native_plugin_ai_snapshot_value},
    forwarding::native_plugin_forward_saved_forwards,
    transfers::native_plugin_transfer_snapshot_array,
};

const NATIVE_PLUGIN_TOAST_TTL: Duration = Duration::from_secs(4);

impl WorkspaceApp {
    fn promote_native_plugin_confirm(&mut self, cx: &mut Context<Self>) {
        let promoted = self
            .plugin_entity
            .update(cx, |plugins, _cx| plugins.promote_confirm_request());
        if promoted {
            // The root retains only the shared overlay focus adapter.
            self.reset_standard_confirm_focus();
            cx.notify();
        }
    }

    fn respond_native_plugin_confirm(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let Some(generation) = self
            .plugin_entity
            .update(cx, |plugins, _cx| plugins.begin_confirm_exit(confirmed))
        else {
            return;
        };
        self.clear_standard_confirm_focus();
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        if delay.is_zero() {
            let promoted = self
                .plugin_entity
                .update(cx, |plugins, _cx| plugins.finish_confirm_exit(generation));
            if promoted {
                self.reset_standard_confirm_focus();
            }
            cx.notify();
            return;
        }
        cx.spawn(async move |weak, cx| {
            Timer::after(delay).await;
            let _ = weak.update(cx, |this, cx| {
                let promoted = this
                    .plugin_entity
                    .update(cx, |plugins, _cx| plugins.finish_confirm_exit(generation));
                if promoted {
                    this.reset_standard_confirm_focus();
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn handle_native_plugin_terminal_request(
        &mut self,
        request: NativePluginTerminalRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let response = match request.action {
            NativePluginTerminalAction::WriteActive { text } => {
                let ok = self.write_native_plugin_active_terminal_text(&text, cx);
                plugin_runtime::PluginResponse::ok(request.request_id, json!(ok))
            }
            NativePluginTerminalAction::WriteNode { node_id, text } => {
                let ok = self.write_native_plugin_node_terminal_text(&node_id, &text, cx);
                plugin_runtime::PluginResponse::ok(request.request_id, json!(ok))
            }
            NativePluginTerminalAction::WriteLocal { terminal_id, text } => {
                let ok = match terminal_id.as_deref() {
                    Some(terminal_id) => {
                        self.write_native_plugin_terminal_local_display(terminal_id, &text, cx)
                    }
                    None => self.write_native_plugin_active_terminal_local_display(&text, cx),
                };
                plugin_runtime::PluginResponse::ok(request.request_id, json!(ok))
            }
            NativePluginTerminalAction::ClearBuffer { node_id } => {
                self.clear_native_plugin_node_terminal_buffer(&node_id, cx);
                plugin_runtime::PluginResponse::ok(request.request_id, Value::Null)
            }
            NativePluginTerminalAction::OpenTelnet { host, port } => {
                self.open_native_plugin_telnet_terminal(&request.request_id, host, port, window, cx)
            }
            NativePluginTerminalAction::Notify {
                title,
                description,
                variant,
            } => {
                // Display-only channel: overlay notices render above the
                // workspace without touching any session transport.
                let tx = self.overlay.read(cx).notice_sender();
                let _ = tx.send(oxideterm_gpui_terminal::TerminalNotice {
                    title,
                    description,
                    status_text: None,
                    progress: None,
                    variant: match variant.as_str() {
                        "success" => oxideterm_gpui_terminal::TerminalNoticeVariant::Success,
                        "error" => oxideterm_gpui_terminal::TerminalNoticeVariant::Error,
                        "warning" => oxideterm_gpui_terminal::TerminalNoticeVariant::Warning,
                        _ => oxideterm_gpui_terminal::TerminalNoticeVariant::Default,
                    },
                });
                plugin_runtime::PluginResponse::ok(request.request_id, json!(true))
            }
            NativePluginTerminalAction::ReportToolbarActionState {
                action_id,
                state_id,
                pane_id,
            } => {
                // The plugin resolved the chip click; the host applies the
                // reported state only while the pane is still open. The
                // overlay anchor takes the window processing this batch.
                let pane_id = PaneId(pane_id);
                let applied = self.tab_host.read(cx).panes().contains_key(&pane_id);
                if applied {
                    self.apply_plugin_toolbar_state(
                        &request.plugin_id,
                        &action_id,
                        &state_id,
                        pane_id,
                        Some(window.window_handle()),
                        cx,
                    );
                }
                plugin_runtime::PluginResponse::ok(request.request_id, json!(applied))
            }
        };
        let _ = request.response_tx.send(response);
    }

    pub(super) fn schedule_native_plugin_runtime_request_apply(
        &mut self,
        window_handle: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |weak, cx| {
            let _ = cx.update_window(window_handle, |_, window, cx| {
                weak.update(cx, |workspace, cx| {
                    workspace.apply_native_plugin_runtime_requests(window, cx);
                })
            });
        })
        .detach();
    }

    fn apply_native_plugin_runtime_requests(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.promote_native_plugin_confirm(cx);
        let terminal_batch = self
            .plugin_entity
            .update(cx, |plugins, _cx| plugins.take_terminal_requests());
        let terminal_backlog = terminal_batch.outcome.backlog_remaining;
        for request in terminal_batch.items {
            self.handle_native_plugin_terminal_request(request, window, cx);
        }

        let sync_batch = self
            .plugin_entity
            .update(cx, |plugins, _cx| plugins.take_sync_requests());
        let sync_backlog = sync_batch.outcome.backlog_remaining;
        for request in sync_batch.items {
            self.handle_native_plugin_sync_request(request, cx);
        }

        let product_backlog = self.apply_native_plugin_product_ui_effects(window, cx);
        if terminal_backlog || sync_backlog || product_backlog {
            // Continue through the Entity wake so one budgeted UI turn cannot
            // monopolize the application thread.
            self.plugin_entity.read(cx).mark_runtime_requests_ready();
        }
    }

    fn open_native_plugin_telnet_terminal(
        &mut self,
        request_id: &str,
        host: String,
        port: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> plugin_runtime::PluginResponse {
        let config = TelnetSessionConfig {
            pre_connect_command: None,
            line_endings: Default::default(),
            host: host.clone(),
            port,
            term_type: None,
        };
        let title = format!("Telnet {}", config.endpoint_label());
        match self.create_telnet_terminal_tab_with_title(
            config,
            oxideterm_connections::SavedUpstreamProxyPolicy::Direct,
            Default::default(),
            title,
            window,
            cx,
        ) {
            Ok(session_id) => {
                let label = format!("Telnet {host}:{port}");
                plugin_runtime::PluginResponse::ok(
                    request_id.to_string(),
                    json!({
                        "sessionId": session_id.0.to_string(),
                        "info": {
                            "id": session_id.0.to_string(),
                            "running": true,
                            "detached": false,
                            "shell": {
                                "id": "telnet",
                                "label": label,
                                "path": "telnet",
                                "args": []
                            },
                            "transport": {
                                "type": "telnet",
                                "host": host,
                                "port": port
                            }
                        }
                    }),
                )
            }
            Err(error) => plugin_runtime::PluginResponse::error(
                request_id.to_string(),
                plugin_runtime::PluginError::runtime(
                    "telnet_terminal_open_failed",
                    format!("Failed to create Telnet terminal: {error}"),
                ),
            ),
        }
    }

    fn handle_native_plugin_sync_request(
        &mut self,
        request: NativePluginSyncRequest,
        cx: &mut Context<Self>,
    ) {
        match request.action {
            NativePluginSyncAction::ApplySavedConnectionsSnapshot {
                snapshot,
                conflict_strategy,
            } => {
                let response = self.finish_native_plugin_apply_saved_connections_snapshot(
                    request.request_id,
                    snapshot,
                    conflict_strategy,
                    cx,
                );
                let _ = request.response_tx.send(response);
            }
            NativePluginSyncAction::ReportProgress {
                plugin_id,
                registration_id,
                value,
            } => {
                self.update_native_plugin_progress(&plugin_id, &registration_id, value, cx);
                let _ = request.response_tx.send(plugin_runtime::PluginResponse::ok(
                    request.request_id,
                    Value::Null,
                ));
            }
            NativePluginSyncAction::ImportOxide {
                bytes,
                password,
                options,
                progress_registration_id,
                plugin_id,
            } => {
                let store = self.connection_store.clone();
                self.plugin_entity.update(cx, |plugins, _cx| {
                    plugins.start_oxide_import(
                        store,
                        plugin_id,
                        request.request_id,
                        bytes,
                        password,
                        options,
                        progress_registration_id,
                        request.response_tx,
                    );
                });
            }
        }
    }

    fn finish_native_plugin_apply_saved_connections_snapshot(
        &mut self,
        request_id: String,
        snapshot: SavedConnectionsSyncSnapshot,
        conflict_strategy: SavedConnectionsConflictStrategy,
        cx: &mut Context<Self>,
    ) -> plugin_runtime::PluginResponse {
        let mut store = self.connection_store.clone();
        match store.apply_saved_connections_snapshot(snapshot, conflict_strategy) {
            Ok(outcome) => {
                // Apply through the Workspace owner so saved connections,
                // tombstones, and cloud-sync dirty state advance together.
                self.connection_store = store;
                self.sync_saved_ssh_tools(cx);
                self.queue_cloud_sync_dirty_refresh(cx);
                plugin_runtime::PluginResponse::ok(request_id, json!(outcome.result))
            }
            Err(error) => plugin_runtime::PluginResponse::error(
                request_id,
                plugin_runtime::PluginError::runtime(
                    "plugin_sync_apply_saved_connections_failed",
                    error.to_string(),
                ),
            ),
        }
    }

    fn finish_native_plugin_oxide_import(
        &mut self,
        request_id: String,
        result: Result<NativePluginOxideImportCoreResult, ()>,
        options: NativePluginOxidePostImportOptions,
        cx: &mut Context<Self>,
    ) -> plugin_runtime::PluginResponse {
        let Ok(core) = result else {
            return plugin_runtime::PluginResponse::error(
                request_id,
                plugin_runtime::PluginError::runtime(
                    "plugin_sync_oxide_error",
                    "Native plugin .oxide import failed",
                ),
            );
        };

        self.connection_store = core.store;
        self.sync_saved_ssh_tools(cx);
        let (sidecars, _) = self.import_oxide_sidecars(
            core.envelope,
            crate::workspace::session_manager::OxideSidecarOptions {
                forwards: true,
                quick_commands: options.import_quick_commands.then(|| {
                    native_plugin_quick_command_import_strategy(options.quick_command_strategy)
                }),
                plugin_settings: options.import_plugin_settings,
                selected_plugin_ids: options.selected_plugin_ids.as_ref(),
                app_settings: options.import_app_settings,
                selected_app_settings_sections: options.selected_app_settings_sections.as_ref(),
                portable_secrets: true,
            },
            cx,
        );
        self.queue_cloud_sync_dirty_refresh(cx);
        plugin_runtime::PluginResponse::ok(
            request_id,
            native_plugin_sync_import_result_value(
                &sidecars.envelope,
                sidecars.imported_app_settings,
                sidecars.skipped_app_settings,
                sidecars.imported_quick_commands,
                sidecars.skipped_quick_commands,
                sidecars.quick_commands_errors,
                sidecars.imported_plugin_settings,
                sidecars.skipped_plugin_settings,
            ),
        )
    }

    fn write_native_plugin_active_terminal_text(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let connection_states = self
            .ssh_registry
            .list()
            .into_iter()
            .map(|info| {
                (
                    info.connection_id.clone(),
                    native_plugin_connection_state(&info.state),
                )
            })
            .collect::<HashMap<_, _>>();
        let target = native_plugin_active_terminal_target(self, &connection_states, cx);
        if target
            .get("connectionState")
            .and_then(Value::as_str)
            .is_some_and(|state| state != "active")
        {
            return false;
        }
        let Some(pane) = self.active_pane(cx) else {
            return false;
        };
        // Plugin writes are routed through the same terminal input method used
        // by AI tooling so shell input tracking and terminal input guards stay
        // on the native terminal pane rather than in the plugin runtime.
        pane.update(cx, |pane, cx| pane.send_ai_input_bytes(text.as_bytes(), cx));
        true
    }

    fn clear_native_plugin_node_terminal_buffer(&mut self, node_id: &str, cx: &mut Context<Self>) {
        let node_id = oxideterm_ssh::NodeId::new(node_id);
        let Some(pane) = native_plugin_node_pane(self, &node_id, cx) else {
            return;
        };
        // Tauri clearBuffer is host-side and void-returning: missing nodes are
        // no-ops, while an existing pane clears native emulator state without
        // writing bytes into the remote or local shell.
        pane.update(cx, |pane, cx| pane.clear_buffer(cx));
    }

    fn write_native_plugin_node_terminal_text(
        &mut self,
        node_id: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let node_id = oxideterm_ssh::NodeId::new(node_id);
        let Some(node) = self.ssh_nodes.get(&node_id) else {
            return false;
        };
        let terminal_count = node.terminal_ids.len();
        let Some(runtime) = self.node_router.node_metadata(&node_id) else {
            return false;
        };
        if native_plugin_session_connection_state(
            &runtime.readiness,
            runtime.error.as_deref(),
            terminal_count,
        ) != "active"
        {
            return false;
        }
        let Some(pane) = native_plugin_node_pane(self, &node_id, cx) else {
            return false;
        };
        pane.update(cx, |pane, cx| pane.send_ai_input_bytes(text.as_bytes(), cx));
        true
    }

    // Display-only writes render on the terminal screen without touching the
    // session transport, the recorder, or the session log, so they skip the
    // connection-state gating the transport writes need.
    fn write_native_plugin_active_terminal_local_display(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.active_pane(cx) else {
            return false;
        };
        pane.update(cx, |pane, cx| {
            pane.feed_plugin_local_display(text.as_bytes(), cx)
        })
    }

    // Session-addressed display write: BLE and serial sessions have no SSH
    // node, so the pane is resolved from the terminal session id directly.
    fn write_native_plugin_terminal_local_display(
        &mut self,
        terminal_id: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session_id) = terminal_id.parse::<u64>().ok().map(TerminalSessionId) else {
            return false;
        };
        let Some(pane) = self.terminal_pane_for_session(session_id, cx) else {
            return false;
        };
        pane.update(cx, |pane, cx| {
            pane.feed_plugin_local_display(text.as_bytes(), cx)
        })
    }

    pub(super) fn refresh_native_plugin_terminal_hooks(&mut self, cx: &mut Context<Self>) {
        let panes = self
            .tab_host
            .read(cx)
            .panes()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        self.install_native_plugin_terminal_hooks(&panes, cx);
    }

    pub(super) fn install_native_plugin_terminal_hooks(
        &mut self,
        panes: &[gpui::Entity<super::TerminalPane>],
        cx: &mut Context<Self>,
    ) {
        if panes.is_empty() {
            return;
        }
        let registry = self.plugin_entity.read(cx).registry_snapshot();
        let locale = self.i18n.locale();
        // Registry writes use Arc::make_mut. A weak key invalidates on edits
        // without retaining older manifests, menu schemas or plugin processes.
        let key = Arc::downgrade(&registry);
        let actions = self
            .tab_host
            .read(cx)
            .plugin_actions
            .as_ref()
            .filter(|(old, lang, _)| old.ptr_eq(&key) && *lang == locale)
            .map(|(_, _, actions)| actions.clone())
            .unwrap_or_else(|| {
                let contributions = registry.contributions();
                let mut actions = Vec::new();
                for menu in &contributions.runtime_context_menus {
                    if menu.target != "terminal" {
                        continue;
                    }
                    for item in &menu.items {
                        if !item.enabled {
                            continue;
                        }
                        let (Some(tab_id), Some(control_id)) = (&item.tab_id, &item.control_id)
                        else {
                            continue;
                        };
                        let Some(mut view) =
                            contributions.runtime_tab_view(&menu.plugin_id, tab_id)
                        else {
                            continue;
                        };
                        view.schema.title = Some(item.label.clone());
                        super::plugin_ui::localize_native_plugin_schema(
                            &mut view.schema,
                            self.i18n.locale(),
                        );
                        actions.push(oxideterm_gpui_terminal::TerminalPluginTextAction {
                            plugin_id: menu.plugin_id.clone(),
                            tab_id: tab_id.clone(),
                            control_id: control_id.clone(),
                            label: view.schema.title.unwrap_or_else(|| item.label.clone()),
                        });
                    }
                }

                let actions: Arc<[_]> = actions.into();
                self.tab_host.update(cx, |host, _| {
                    host.plugin_actions = Some((key, locale, actions.clone()))
                });
                actions
            });
        let interceptor = self.native_terminal_interceptor(cx);
        let processor = self.native_terminal_processor(cx);
        for pane in panes {
            pane.update(cx, |pane, cx| {
                if pane.set_plugin_text_actions(&actions) {
                    cx.notify();
                }
                pane.set_plugin_input_interceptor(interceptor.clone());
                pane.set_plugin_output_processor(processor.clone());
            });
        }
    }

    fn native_terminal_interceptor(&self, cx: &gpui::App) -> Option<TerminalInputInterceptor> {
        let (hooks, runtime_host) = {
            let plugins = self.plugin_entity.read(cx);
            (
                plugins
                    .registry()
                    .contributions()
                    .runtime_terminal_input_interceptors
                    .clone(),
                plugins.runtime_hosts().clone(),
            )
        };
        if hooks.is_empty() {
            None
        } else {
            let runtime = self.forwarding_runtime.clone();
            let host_api_resolver = native_plugin_terminal_hook_host_api_resolver();
            Some(Arc::new(move |bytes: &[u8], session_id: Option<&str>| {
                native_plugin_apply_input_interceptors(
                    bytes,
                    session_id,
                    &hooks,
                    &runtime_host,
                    runtime.clone(),
                    host_api_resolver.clone(),
                )
            }) as TerminalInputInterceptor)
        }
    }

    fn native_terminal_processor(&self, cx: &gpui::App) -> Option<TerminalOutputProcessor> {
        let (hooks, runtime_host) = {
            let plugins = self.plugin_entity.read(cx);
            (
                plugins
                    .registry()
                    .contributions()
                    .runtime_terminal_output_processors
                    .clone(),
                plugins.runtime_hosts().clone(),
            )
        };
        if hooks.is_empty() {
            None
        } else {
            let runtime = self.forwarding_runtime.clone();
            let host_api_resolver = native_plugin_terminal_hook_host_api_resolver();
            Some(Arc::new(move |bytes: &[u8]| {
                native_plugin_apply_output_processors(
                    bytes,
                    &hooks,
                    &runtime_host,
                    runtime.clone(),
                    host_api_resolver.clone(),
                )
            }) as TerminalOutputProcessor)
        }
    }

    pub(super) fn handle_native_plugin_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let plugins = self.plugin_entity.read(cx);
        let confirm_is_visible = plugins.confirm_dialog().is_some()
            && plugins.confirm_phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        if !confirm_is_visible {
            return false;
        }

        match self.handle_standard_confirm_key(event, cx) {
            Some(super::ConfirmKeyboardAction::Cancel) => {
                self.respond_native_plugin_confirm(false, cx);
                true
            }
            Some(super::ConfirmKeyboardAction::Confirm) => {
                self.respond_native_plugin_confirm(true, cx);
                true
            }
            Some(super::ConfirmKeyboardAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn render_native_plugin_confirm_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let plugins = self.plugin_entity.read(cx);
        let dialog = plugins.confirm_dialog()?;
        Some(
            oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
                &self.tokens,
                "native-plugin-confirm-motion",
                plugins.confirm_phase(),
                ConfirmDialogView {
                    variant: ConfirmDialogVariant::Default,
                    title: div()
                        .child(native_plugin_dialog_title(&dialog.plugin_id, &dialog.title))
                        .into_any_element(),
                    description: Some(div().child(dialog.description.clone()).into_any_element()),
                    cancel_label: div()
                        .child(self.i18n.t("common.actions.cancel"))
                        .into_any_element(),
                    confirm_label: div()
                        .child(self.i18n.t("common.actions.confirm"))
                        .into_any_element(),
                },
                self.standard_confirm_focus(),
                cx.listener(|this, _event, _window, cx| {
                    this.respond_native_plugin_confirm(false, cx);
                    cx.stop_propagation();
                }),
                cx.listener(|this, _event, _window, cx| {
                    this.respond_native_plugin_confirm(true, cx);
                    cx.stop_propagation();
                }),
            ),
        )
    }

    pub(super) fn native_plugin_layout_snapshot(&self, cx: &App) -> Value {
        native_plugin_layout_snapshot(
            self.rails.left.collapsed(),
            self.active_tab_id(cx).map(|tab_id| tab_id.0.to_string()),
            self.tabs(cx).len(),
        )
    }

    pub(super) fn native_plugin_session_tree_snapshot(&self, cx: &App) -> Value {
        Value::Array(self.native_plugin_session_tree_snapshot_values(
            self.node_router.node_metadata_snapshots(),
            cx,
        ))
    }

    pub(super) fn native_plugin_saved_forwards_snapshot(&self) -> Value {
        native_plugin_forward_saved_forwards(self.forwarding_service.registry())
            .unwrap_or_else(|_| json!([]))
    }

    pub(super) fn native_plugin_transfer_snapshot(&self) -> Value {
        native_plugin_transfer_snapshot_array(&self.sftp_transfer_manager, None)
    }

    pub(super) fn native_plugin_profiler_snapshot(&self, cx: &mut Context<Self>) -> Value {
        native_plugin_profiler_snapshot_array(
            self.host_tools.read(cx).profiler_registry(),
            &native_plugin_profiler_node_connection_ids(
                self,
                &self.node_router.node_metadata_snapshots(),
            ),
        )
    }

    pub(super) fn native_plugin_ide_snapshot(&self, cx: &mut Context<Self>) -> Value {
        native_plugin_ide_workspace_snapshot(self, cx)
            .map(|snapshot| native_plugin_ide_snapshot_value(&snapshot))
            .unwrap_or_else(|| {
                json!({
                    "isOpen": false,
                    "project": null,
                    "openFiles": [],
                    "activeFile": null,
                })
            })
    }

    pub(super) fn native_plugin_ai_snapshot(
        &self,
        method: &str,
        target: Option<&str>,
        cx: &App,
    ) -> Value {
        let settings = self.settings_store.settings();
        native_plugin_ai_snapshot_value(
            method,
            target,
            self.ai.state.read(cx).conversation_state(),
            &settings.ai.providers,
            settings.ai.active_provider_id.as_deref(),
            &settings.ai.model_context_windows,
        )
    }

    pub(super) fn native_plugin_last_event_log_id(&self) -> u64 {
        self.notification_center
            .event_log
            .entries
            .back()
            .map(|entry| entry.id)
            .unwrap_or_default()
    }

    fn plugin_sample(&self, kind: PluginSubscriptionSample, cx: &mut Context<Self>) -> Value {
        match kind {
            PluginSubscriptionSample::Layout => self.native_plugin_layout_snapshot(cx),
            PluginSubscriptionSample::Sessions => self.native_plugin_session_tree_snapshot(cx),
            PluginSubscriptionSample::SavedForwards => self.native_plugin_saved_forwards_snapshot(),
            PluginSubscriptionSample::Transfers => self.native_plugin_transfer_snapshot(),
            PluginSubscriptionSample::Profiler => self.native_plugin_profiler_snapshot(cx),
            PluginSubscriptionSample::Ide => self.native_plugin_ide_snapshot(cx),
            PluginSubscriptionSample::Ai => {
                native_plugin_ai_message_sample(self.ai.state.read(cx).conversation_state())
            }
            PluginSubscriptionSample::EventLog => Value::Null,
        }
    }

    pub(super) fn refresh_native_plugin_event_polling(&mut self, cx: &mut Context<Self>) {
        let kinds = PluginSubscriptionSample::requested(self.plugin_entity.read(cx).registry());
        let current = self.plugin_entity.read(cx).subscription_samples().to_vec();
        if kinds == current {
            // A progress subscriber can join an existing completion subscription.
            self.plugin_entity
                .read(cx)
                .request_subscription_samples(&[PluginSubscriptionSample::Transfers]);
            return;
        }
        let event_log_last_id = kinds
            .contains(&PluginSubscriptionSample::EventLog)
            .then(|| self.native_plugin_last_event_log_id());
        let samples = kinds
            .into_iter()
            .map(|kind| {
                (
                    kind,
                    if current.contains(&kind) {
                        Value::Null
                    } else {
                        self.plugin_sample(kind, cx)
                    },
                )
            })
            .collect();
        self.plugin_entity.update(cx, move |plugins, cx| {
            plugins.configure_subscription_samples(samples, event_log_last_id, cx);
        });
    }

    pub(in crate::workspace) fn sample_native_plugin_subscriptions(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let sample_kinds = self
            .plugin_entity
            .read(cx)
            .take_pending_subscription_samples();
        // Only share the read snapshot within this synchronous delivery batch.
        let registry = self.plugin_entity.read(cx).registry_snapshot();
        let mut resolver = None;
        for kind in sample_kinds {
            if kind == PluginSubscriptionSample::EventLog {
                let next_last_id = self.native_plugin_last_event_log_id();
                let last_seen = self.plugin_entity.update(cx, |plugins, _| {
                    plugins.advance_event_log_last_id(next_last_id)
                });
                // Release the log borrow before dispatch can re-enter the workspace.
                let entries = oxideterm_plugin_host_api::bridge::subscriptions::event_log_since(
                    self.notification_center.event_log.entries.iter(),
                    last_seen,
                );
                let mut subscriptions = Subscriptions::new(&registry, |id, name, event| {
                    self.dispatch_batch_event(&mut resolver, id, name, event, cx)
                });
                for event in entries {
                    subscriptions.emit_to(
                        plugin_host::NATIVE_PLUGIN_EVENT_LOG_ENTRY_EVENT,
                        None,
                        event,
                    );
                }
            } else {
                let next = self.plugin_sample(kind, cx);
                let change = self
                    .plugin_entity
                    .update(cx, |plugins, cx| plugins.record_sample(kind, next, cx));
                if let Some(change) = change {
                    Subscriptions::new(&registry, |id, name, event| {
                        self.dispatch_batch_event(&mut resolver, id, name, event, cx)
                    })
                    .changes(change);
                }
            }
        }
    }

    fn native_plugin_session_tree_snapshot_values(
        &self,
        nodes: Vec<oxideterm_ssh::NodeMetadataSnapshot>,
        cx: &App,
    ) -> Vec<Value> {
        let (titles, terminal_ids): (HashMap<_, _>, HashMap<_, _>) = self
            .ssh_nodes
            .iter()
            .map(|(id, node)| {
                let sessions = node
                    .terminal_ids
                    .iter()
                    .map(|session| session.0.to_string())
                    .collect::<Vec<_>>();
                ((id.0.clone(), node.title.clone()), (id.0.clone(), sessions))
            })
            .unzip();
        let mut tree = native_plugin_session_tree_from_nodes(nodes, &titles, &terminal_ids);
        // Expose savedConnectionId on SSH nodes so plugins targeting a saved SSH
        // bastion can resolve its active runtime nodeId deterministically.
        for node in &mut tree {
            if let Some(fields) = node.as_object_mut()
                && let Some(node_id) = fields.get("id").and_then(Value::as_str)
            {
                let saved_id = self
                    .ssh_nodes
                    .get(&oxideterm_ssh::NodeId::new(node_id.to_string()))
                    .and_then(|ssh| ssh.saved_connection_id.as_deref());
                fields.insert("savedConnectionId".to_string(), json!(saved_id));
            }
        }
        let plugins = self.plugin_entity.read(cx);
        let mut plugin_sessions: Vec<_> = plugins.connections.sessions.iter().collect();
        plugin_sessions.sort_by(|(left, _), (right, _)| left.cmp(right));
        for (instance_id, session) in plugin_sessions {
            let readiness = match session.status {
                "connected" | "degraded" => "ready",
                "connecting" | "authenticating" | "reconnecting" => "connecting",
                "failed" => "error",
                _ => "disconnected",
            };
            tree.push(serde_json::json!({
                "id": format!("plugin:{instance_id}"),
                "kind": "plugin",
                "pluginId": session.plugin_id,
                "profileId": session.profile_id,
                "instanceId": instance_id,
                "title": session.title,
                "badge": session.badge(),
                "status": session.status,
                "summary": session.summary,
                "busy": session.busy,
                "hasUnsavedChanges": session.has_unsaved_changes,
                "parentId": session.parent_node_id.as_ref().map(|id| id.0.as_str()),
                "state": readiness,
                "readiness": readiness,
                "terminalIds": [],
            }));
        }
        tree
    }
}

fn native_plugin_toast_variant(variant: &str) -> TerminalNoticeVariant {
    match variant {
        "success" => TerminalNoticeVariant::Success,
        "error" => TerminalNoticeVariant::Error,
        "warning" => TerminalNoticeVariant::Warning,
        _ => TerminalNoticeVariant::Default,
    }
}
