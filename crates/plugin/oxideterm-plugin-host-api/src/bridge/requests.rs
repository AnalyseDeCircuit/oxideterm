// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::mpsc;

use crate::sync::{NativePluginOxideImportOptions, NativePluginQuickCommandImportStrategy};
use oxideterm_connections::{
    SavedConnectionsConflictStrategy, SavedConnectionsSyncSnapshot,
    oxide_file::ImportResultEnvelope,
};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::runtime as plugin_runtime;

pub enum NativePluginRuntimeDelivery {
    StorageFailed {
        owners: Vec<String>,
        error: String,
    },
    Scoped {
        plugin_id: String,
        lifetime: tokio_util::sync::CancellationToken,
        delivery: Box<NativePluginRuntimeDelivery>,
    },
    ConnectionClose {
        plugin_id: String,
        generation: u64,
        result:
            Result<plugin_runtime::NativePluginRuntimeCommandDispatch, plugin_runtime::PluginError>,
    },
    ConnectionOpen {
        plugin_id: String,
        instance_id: String,
        generation: u64,
        result:
            Result<plugin_runtime::NativePluginRuntimeCommandDispatch, plugin_runtime::PluginError>,
    },
    PrepareView(super::dispatch::ViewRequest),
    Push {
        plugin_id: String,
        generation: u64,
        source_action_authority: Option<tokio_util::sync::CancellationToken>,
        result: Result<plugin_runtime::NativePluginRuntimePush, plugin_runtime::PluginError>,
        consumed: tokio::sync::oneshot::Sender<()>,
    },
    Activation {
        plugin_id: String,
        result: Result<plugin_runtime::NativePluginRuntimeActivation, plugin_runtime::PluginError>,
    },
    Deactivation {
        plugin_id: String,
        result: Result<plugin_runtime::PluginResponse, plugin_runtime::PluginError>,
    },
    CommandDispatch {
        plugin_id: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        result:
            Result<plugin_runtime::NativePluginRuntimeCommandDispatch, plugin_runtime::PluginError>,
    },
    EventDispatch {
        plugin_id: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        result:
            Result<plugin_runtime::NativePluginRuntimeEventDispatch, plugin_runtime::PluginError>,
    },
}

pub struct NativePluginConfirmRequest {
    pub plugin_id: String,
    pub request_id: String,
    pub title: String,
    pub description: String,
    pub response_tx: mpsc::Sender<bool>,
}

pub struct NativePluginConfirmDialog {
    pub plugin_id: String,
    pub request_id: String,
    pub title: String,
    pub description: String,
    pub response_tx: mpsc::Sender<bool>,
    response_sent: bool,
}

impl From<NativePluginConfirmRequest> for NativePluginConfirmDialog {
    fn from(request: NativePluginConfirmRequest) -> Self {
        Self {
            plugin_id: request.plugin_id,
            request_id: request.request_id,
            title: request.title,
            description: request.description,
            response_tx: request.response_tx,
            response_sent: false,
        }
    }
}

impl NativePluginConfirmDialog {
    pub fn respond(&mut self, confirmed: bool) -> bool {
        if self.response_sent {
            return false;
        }
        self.response_sent = true;
        // Keep the request identity alive with the retained exit-frame payload.
        let _request_id = &self.request_id;
        let _ = self.response_tx.send(confirmed);
        true
    }
}

pub struct NativePluginTerminalRequest {
    pub plugin_id: String,
    pub request_id: String,
    pub action: NativePluginTerminalAction,
    pub response_tx: mpsc::Sender<plugin_runtime::PluginResponse>,
}

pub enum NativePluginTerminalAction {
    WriteActive {
        text: String,
    },
    WriteNode {
        node_id: String,
        text: String,
    },
    WriteLocal {
        terminal_id: Option<String>,
        text: String,
    },
    ClearBuffer {
        node_id: String,
    },
    OpenTelnet {
        host: String,
        port: u16,
    },
    Notify {
        title: String,
        description: Option<String>,
        variant: String,
    },
    /// The plugin resolved the state for a toolbar chip click; the host
    /// applies it for the pane under the requesting plugin's identity.
    ReportToolbarActionState {
        action_id: String,
        state_id: String,
        pane_id: u64,
    },
}

/// Describes a plugin effect that must be applied with a live workspace window.
pub struct NativePluginProductUiEffect {
    pub plugin_id: String,
    pub audit_context: Option<oxideterm_audit::AuditContext>,
    pub namespace: String,
    pub method: String,
    pub args: Value,
}

pub struct NativePluginSyncRequest {
    pub request_id: String,
    pub action: NativePluginSyncAction,
    pub response_tx: mpsc::Sender<plugin_runtime::PluginResponse>,
}

pub enum NativePluginSyncAction {
    ApplySavedConnectionsSnapshot {
        snapshot: SavedConnectionsSyncSnapshot,
        conflict_strategy: SavedConnectionsConflictStrategy,
    },
    ReportProgress {
        plugin_id: String,
        registration_id: String,
        value: Value,
    },
    ImportOxide {
        bytes: Vec<u8>,
        password: Zeroizing<String>,
        options: NativePluginOxideImportOptions,
        progress_registration_id: Option<String>,
        plugin_id: String,
    },
}

pub struct NativePluginOxideImportCoreResult {
    pub store: oxideterm_connections::ConnectionStore,
    pub envelope: ImportResultEnvelope,
}

/// Options applied on the GPUI owner after the background import commits.
pub struct NativePluginOxidePostImportOptions {
    pub import_app_settings: bool,
    pub selected_app_settings_sections: Option<std::collections::HashSet<String>>,
    pub import_plugin_settings: bool,
    pub selected_plugin_ids: Option<std::collections::HashSet<String>>,
    pub import_quick_commands: bool,
    pub quick_command_strategy: NativePluginQuickCommandImportStrategy,
}

pub enum NativePluginOxideImportWorkerMessage {
    Progress {
        operation_id: u64,
        stage: String,
        current: usize,
        total: usize,
    },
    Done {
        operation_id: u64,
        result: Result<NativePluginOxideImportCoreResult, ()>,
    },
}

use oxideterm_workspace::delivery;

/// Producer endpoints shared by one native plugin host resolver.
pub struct PluginRuntimeRequestSenders {
    pub confirm: delivery::ActiveDeliverySender<NativePluginConfirmRequest>,
    pub terminal: delivery::ActiveDeliverySender<NativePluginTerminalRequest>,
    pub sync: delivery::ActiveDeliverySender<NativePluginSyncRequest>,
}
