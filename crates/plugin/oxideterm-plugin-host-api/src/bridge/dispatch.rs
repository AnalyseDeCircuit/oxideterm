// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! A resolver captures one host view; authority and audit context belong to each invocation.
use super::{
    notifications::ble_session_handles_for_plugins,
    requests::PluginRuntimeRequestSenders,
    secrets::native_plugin_secret_response,
    sync::native_plugin_sync_response,
    terminal::native_plugin_terminal_response,
    ui_host_calls::{native_plugin_show_confirm_response, native_plugin_show_progress_response},
};
use crate::{
    ai::native_plugin_ai_response,
    backend::{NativePluginBackendAdapters, native_plugin_api_invoke_response},
    ble::{BleNotificationBridge, native_plugin_ble_response},
    forwarding::native_plugin_forward_response,
    host_tools::native_plugin_host_tools_response,
    ide::native_plugin_ide_response,
    profiler::native_plugin_profiler_response,
    readonly::{NativePluginHostApiSnapshot, native_plugin_returnable_host_api_response},
    runtime as plugin_runtime,
    scp::native_plugin_scp_response,
    sftp::native_plugin_sftp_response,
    sync::native_plugin_settings_revision_map,
    transfers::native_plugin_transfers_response,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

pub struct HostServices {
    pub snapshot: NativePluginHostApiSnapshot,
    pub request_senders: PluginRuntimeRequestSenders,
    pub sftp_router: oxideterm_ssh::NodeRouter,
    pub runtime: Arc<tokio::runtime::Runtime>,
    pub forwarding_registry: oxideterm_forwarding::ForwardingRegistry,
    pub transfer_manager: Arc<oxideterm_sftp::SftpTransferManager>,
    pub profiler_registry: oxideterm_connection_monitor::ProfilerRegistry,
    pub profiler_node_connection_ids: HashMap<String, String>,
    pub ide_snapshot: Value,
    pub ai_snapshot: Value,
    pub sync_connection_store: oxideterm_connections::ConnectionStore,
    pub sync_plugin_settings: Vec<oxideterm_connections::oxide_file::EncryptedPluginSetting>,
    pub plugin_secret_store: oxideterm_ai::AiProviderKeyStore,
    pub ble_handles: Arc<
        Mutex<HashMap<oxideterm_workspace::TerminalSessionId, oxideterm_terminal::BleGattHandle>>,
    >,
    pub ble_bridge: BleNotificationBridge,
}

impl HostServices {
    pub fn into_resolver(self) -> plugin_runtime::NativeHostApiResolver {
        let Self {
            snapshot,
            request_senders,
            sftp_router,
            runtime,
            forwarding_registry,
            transfer_manager,
            profiler_registry,
            profiler_node_connection_ids,
            ide_snapshot,
            ai_snapshot,
            sync_connection_store,
            sync_plugin_settings,
            plugin_secret_store,
            ble_handles,
            ble_bridge,
        } = self;
        let forward_valid_owner_connection_ids = sync_connection_store
            .connections()
            .iter()
            .map(|connection| connection.id.clone())
            .collect::<HashSet<_>>();
        let sync_saved_connections = json!(sync_connection_store.connection_infos());
        let sync_saved_connections_snapshot =
            sync_connection_store.export_saved_connections_snapshot();
        let sync_local_metadata = sync_connection_store.local_sync_metadata();
        let sync_saved_forwards_revision = forwarding_registry
            .export_saved_forwards_snapshot()
            .ok()
            .map(|snapshot| snapshot.revision);
        let sync_plugin_settings_revisions =
            native_plugin_settings_revision_map(&sync_plugin_settings);
        let telnet_transport_plugins = snapshot
            .registry
            .contributions()
            .terminal_transports
            .iter()
            .filter(|transport| transport.transport == "telnet")
            .map(|transport| transport.plugin_id.clone())
            .collect::<std::collections::HashSet<_>>();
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
                                    sftp_runtime: &runtime,
                                    forwarding_registry: &forwarding_registry,
                                    forwarding_runtime: &runtime,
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
                                &runtime,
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
                                &runtime,
                                &ble_bridge,
                            ));
                        }
                        if call.namespace == "scp" {
                            return Some(native_plugin_scp_response(
                                call,
                                &permissions,
                                &sftp_router,
                                &runtime,
                                &transfer_manager,
                                request_context.as_ref(),
                            ));
                        }
                        if call.namespace == "forward" {
                            return Some(native_plugin_forward_response(
                                call,
                                &permissions,
                                &forwarding_registry,
                                &runtime,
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
                                &runtime,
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
}
