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
    ssh_stream::native_plugin_ssh_stream_response,
    sync::native_plugin_settings_revision_map,
    transfers::native_plugin_transfers_response,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
};

struct LazySyncState {
    store: oxideterm_connections::ConnectionStore,
    saved_connections: Value,
    saved_connections_snapshot:
        Result<oxideterm_connections::SavedConnectionsSyncSnapshot, anyhow::Error>,
    local_metadata: Result<oxideterm_connections::LocalSyncMetadata, anyhow::Error>,
    saved_forwards_revision: Option<String>,
    plugin_settings: Vec<oxideterm_connections::oxide_file::EncryptedPluginSetting>,
    plugin_settings_revisions: serde_json::Map<String, Value>,
}

/// Only routing metadata crosses the UI channel; arguments and credentials
/// stay with the permission-checked host call.
pub struct ViewRequest {
    pub namespace: String,
    pub method: String,
    pub target: Option<String>,
    pub reply: std::sync::mpsc::SyncSender<HostView>,
}

pub struct HostView {
    pub snapshot: NativePluginHostApiSnapshot,
    pub profiler_node_connection_ids: HashMap<String, String>,
    pub ide_snapshot: Value,
    pub ai_snapshot: Arc<Value>,
    pub sync_connection_store: Option<oxideterm_connections::ConnectionStore>,
}

pub struct HostServices {
    pub request_view: Arc<dyn Fn(ViewRequest) -> bool + Send + Sync>,
    pub request_senders: PluginRuntimeRequestSenders,
    pub sftp_router: oxideterm_ssh::NodeRouter,
    pub runtime: Arc<tokio::runtime::Runtime>,
    pub forwarding_registry: oxideterm_forwarding::ForwardingRegistry,
    pub transfer_manager: Arc<oxideterm_sftp::SftpTransferManager>,
    pub profiler_registry: oxideterm_connection_monitor::ProfilerRegistry,
    /// Deferred loader so non-sync UI/host calls never perform disk I/O to read
    /// persisted plugin sync settings.
    pub load_sync_plugin_settings: Arc<
        dyn Fn() -> Vec<oxideterm_connections::oxide_file::EncryptedPluginSetting> + Send + Sync,
    >,
    pub plugin_secret_store: oxideterm_ai::AiProviderKeyStore,
    pub ble_handles: Arc<
        Mutex<HashMap<oxideterm_workspace::TerminalSessionId, oxideterm_terminal::BleGattHandle>>,
    >,
    pub ble_bridge: BleNotificationBridge,
}

impl HostServices {
    pub fn into_resolver(self) -> plugin_runtime::NativeHostApiResolver {
        let Self {
            request_view,
            request_senders,
            sftp_router,
            runtime,
            forwarding_registry,
            transfer_manager,
            profiler_registry,
            load_sync_plugin_settings,
            plugin_secret_store,
            ble_handles,
            ble_bridge,
        } = self;
        // Build forwarding and sync snapshots on first use so frequent UI events
        // avoid repeated serialization and disk reads when those namespaces stay idle.
        let forward_valid_owner_connection_ids = OnceLock::<HashSet<String>>::new();
        let lazy_sync = OnceLock::<LazySyncState>::new();
        Arc::new(move |plugin_id, permissions, mut call, process| {
            macro_rules! view {
                () => {{
                    let (reply, receive) = std::sync::mpsc::sync_channel(1);
                    let target = match call.namespace.as_str() {
                        "ai" => call.args.get("conversationId"),
                        "terminal" => call.args.get("nodeId"),
                        _ => None,
                    }
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                    let request = ViewRequest {
                        namespace: call.namespace.clone(),
                        method: call.method.clone(),
                        target,
                        reply,
                    };
                    let Some(view) = request_view(request)
                        .then(|| receive.recv_timeout(std::time::Duration::from_secs(5)).ok())
                        .flatten()
                    else {
                        call.zeroize_args();
                        return Some(plugin_runtime::PluginResponse::error(
                            call.request_id,
                            plugin_runtime::PluginError::runtime(
                                "workspace_unavailable",
                                "Plugin workspace snapshot unavailable",
                            ),
                        ));
                    };
                    view
                }};
            }
            let audit_context = if matches!(
                call.namespace.as_str(),
                "api"
                    | "ble"
                    | "secrets"
                    | "sftp"
                    | "scp"
                    | "forward"
                    | "sshStream"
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
                                &view!().snapshot,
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
                                process.on_waiting,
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
                        if call.namespace == "sshStream" {
                            return Some(native_plugin_ssh_stream_response(
                                &plugin_id,
                                call,
                                &permissions,
                                process.ssh_streams,
                                &sftp_router,
                                &runtime,
                            ));
                        }
                        if call.namespace == "forward" {
                            let store = if forward_valid_owner_connection_ids.get().is_none() {
                                view!().sync_connection_store
                            } else {
                                None
                            };
                            let valid_owner_ids =
                                forward_valid_owner_connection_ids.get_or_init(|| {
                                    store
                                        .as_ref()
                                        .expect("forwarding view")
                                        .connections()
                                        .iter()
                                        .map(|connection| connection.id.clone())
                                        .collect()
                                });
                            return Some(native_plugin_forward_response(
                                call,
                                &permissions,
                                &forwarding_registry,
                                &runtime,
                                valid_owner_ids,
                            ));
                        }
                        if call.namespace == "sync" {
                            let store = if lazy_sync.get().is_none() {
                                view!().sync_connection_store
                            } else {
                                None
                            };
                            let sync_state = lazy_sync.get_or_init(|| {
                                let sync_connection_store = store.expect("sync view");
                                let plugin_settings = (load_sync_plugin_settings)();
                                let plugin_settings_revisions =
                                    native_plugin_settings_revision_map(&plugin_settings);
                                LazySyncState {
                                    saved_connections: json!(
                                        sync_connection_store.connection_infos()
                                    ),
                                    saved_connections_snapshot: sync_connection_store
                                        .export_saved_connections_snapshot(),
                                    local_metadata: sync_connection_store.local_sync_metadata(),
                                    saved_forwards_revision: forwarding_registry
                                        .export_saved_forwards_snapshot()
                                        .ok()
                                        .map(|snapshot| snapshot.revision),
                                    plugin_settings,
                                    plugin_settings_revisions,
                                    store: sync_connection_store,
                                }
                            });
                            return Some(native_plugin_sync_response(
                                &plugin_id,
                                call,
                                &sync_state.store,
                                &sync_state.saved_connections,
                                sync_state.saved_connections_snapshot.as_ref(),
                                sync_state.local_metadata.as_ref(),
                                sync_state.saved_forwards_revision.as_deref(),
                                &sync_state.plugin_settings,
                                &sync_state.plugin_settings_revisions,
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
                            let view = view!();
                            return Some(native_plugin_host_tools_response(
                                &plugin_id,
                                call,
                                &permissions,
                                view.snapshot.registry.contributions(),
                                &sftp_router,
                                &runtime,
                            ));
                        }
                        if call.namespace == "profiler" {
                            let view = view!();
                            return Some(native_plugin_profiler_response(
                                call,
                                &profiler_registry,
                                &view.profiler_node_connection_ids,
                            ));
                        }
                        if call.namespace == "ide" {
                            let view = view!();
                            return Some(native_plugin_ide_response(call, &view.ide_snapshot));
                        }
                        if call.namespace == "ai" {
                            let view = view!();
                            return Some(native_plugin_ai_response(call, &view.ai_snapshot));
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
                            let allows_telnet = view!()
                                .snapshot
                                .registry
                                .contributions()
                                .terminal_transports
                                .iter()
                                .any(|transport| {
                                    transport.transport == "telnet"
                                        && transport.plugin_id == plugin_id
                                });
                            if !allows_telnet {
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
                        if call.namespace == "pluginConnection" && call.method == "updateState" {
                            return Some(validate_plugin_connection_update_state_response(call));
                        }
                        native_plugin_returnable_host_api_response(
                            &view!().snapshot,
                            &plugin_id,
                            call,
                        )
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

const PLUGIN_CONNECTION_ALLOWED_STATUSES: &[&str] = &[
    "connecting",
    "authenticating",
    "connected",
    "reconnecting",
    "degraded",
    "disconnected",
    "failed",
    "unavailable",
];

fn validate_plugin_connection_update_state_response(
    call: plugin_runtime::PluginHostCall,
) -> plugin_runtime::PluginResponse {
    let Some(object) = call.args.as_object() else {
        return plugin_runtime::PluginResponse::error(
            call.request_id,
            plugin_runtime::PluginError::protocol(
                "invalid_plugin_connection_state",
                "pluginConnection.updateState requires an object argument",
            ),
        );
    };
    let Some(instance_id) = object
        .get("instanceId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return plugin_runtime::PluginResponse::error(
            call.request_id,
            plugin_runtime::PluginError::protocol(
                "invalid_plugin_connection_state",
                "pluginConnection.updateState requires a non-empty args.instanceId",
            ),
        );
    };
    if let Some(status_value) = object.get("status") {
        let Some(status) = status_value.as_str() else {
            return plugin_runtime::PluginResponse::error(
                call.request_id,
                plugin_runtime::PluginError::protocol(
                    "invalid_plugin_connection_state",
                    "pluginConnection.updateState args.status must be a string",
                ),
            );
        };
        if !PLUGIN_CONNECTION_ALLOWED_STATUSES.contains(&status) {
            return plugin_runtime::PluginResponse::error(
                call.request_id,
                plugin_runtime::PluginError::protocol(
                    "invalid_plugin_connection_state",
                    format!("Unsupported plugin connection status \"{status}\""),
                ),
            );
        }
    }
    for field in ["summary", "error", "parentNodeId"] {
        if let Some(value) = object.get(field)
            && !(value.is_string() || value.is_null())
        {
            return plugin_runtime::PluginResponse::error(
                call.request_id,
                plugin_runtime::PluginError::protocol(
                    "invalid_plugin_connection_state",
                    format!("pluginConnection.updateState args.{field} must be a string or null"),
                ),
            );
        }
    }
    for field in ["busy", "hasUnsavedChanges"] {
        if let Some(value) = object.get(field)
            && !value.is_boolean()
        {
            return plugin_runtime::PluginResponse::error(
                call.request_id,
                plugin_runtime::PluginError::protocol(
                    "invalid_plugin_connection_state",
                    format!("pluginConnection.updateState args.{field} must be a boolean"),
                ),
            );
        }
    }
    plugin_runtime::PluginResponse::ok(
        call.request_id,
        json!({ "queued": true, "instanceId": instance_id }),
    )
}
