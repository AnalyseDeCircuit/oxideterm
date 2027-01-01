// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native plugin registry crate.
//!
//! This crate owns native plugin discovery, package installation, contribution
//! indexing, config persistence, and validation. The GPUI app consumes this
//! crate as a host-facing boundary instead of carrying registry internals.

use std::{
    collections::HashMap,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::Value;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

pub use oxideterm_plugin_manifest::{
    NativePluginActivityBarItemContribution, NativePluginActivityBarItemDef,
    NativePluginAiToolContribution, NativePluginAiToolDef, NativePluginApiCommandContribution,
    NativePluginConfigEntry, NativePluginConnectionDef, NativePluginConnectionHookContribution,
    NativePluginConnectionWorkbench, NativePluginContributes, NativePluginDeclarativeUiChartSeries,
    NativePluginDeclarativeUiColumn, NativePluginDeclarativeUiControl,
    NativePluginDeclarativeUiMenuItem, NativePluginDeclarativeUiOption,
    NativePluginDeclarativeUiSchema, NativePluginDeclarativeUiSection, NativePluginDiagnostic,
    NativePluginGlobalConfig, NativePluginHelperDef, NativePluginHostMonitorContribution,
    NativePluginHostMonitorDef, NativePluginHostMonitorOutputDef,
    NativePluginHostMonitorOutputFormat, NativePluginInfo, NativePluginInstalledInfo,
    NativePluginLanguageDefinition, NativePluginManifest, NativePluginPermissions,
    NativePluginProcessActivationPlan, NativePluginRegistryEntry, NativePluginRegistryHistory,
    NativePluginRegistryIndex, NativePluginRegistryPackage, NativePluginRegistryRelease,
    NativePluginRemoteDesktopDef, NativePluginRuntime,
    NativePluginRuntimeActivityBarItemContribution, NativePluginRuntimeCommandContribution,
    NativePluginRuntimeContextMenuContribution, NativePluginRuntimeContextMenuItem,
    NativePluginRuntimeEventSubscriptionContribution, NativePluginRuntimeKeybindingContribution,
    NativePluginRuntimeKind, NativePluginRuntimePlan, NativePluginRuntimeSidebarPanelContribution,
    NativePluginRuntimeStatusItemContribution, NativePluginRuntimeTabViewContribution,
    NativePluginRuntimeTerminalHookContribution, NativePluginSettingContribution,
    NativePluginSettingDef, NativePluginSettingOption, NativePluginShortcutContribution,
    NativePluginShortcutDef, NativePluginSidebarContribution, NativePluginSidebarDef,
    NativePluginState, NativePluginTabContribution, NativePluginTabDef,
    NativePluginTerminalHooksDef, NativePluginTerminalToolbarActionContribution,
    NativePluginTerminalToolbarActionDef, NativePluginTerminalToolbarStateDef,
    NativePluginTransportContribution, NativePluginUrlInstallResult,
    NativePluginWasmActivationPlan,
};
use oxideterm_plugin_protocol::{
    PluginOutboundMessage, PluginRegistration, PluginRegistrationKind, PluginRuntimeLogLevel,
};

mod catalog;
mod compatibility;
mod constants;
mod contributions;
mod discovery;
mod discovery_providers;
mod install;
mod paths;
mod permissions;
mod registry;
mod state_semantics;
mod validation;

#[cfg(test)]
mod tests;

pub use compatibility::validate_native_plugin_host;
pub use constants::{
    NATIVE_PLUGIN_AI_MESSAGE_EVENT, NATIVE_PLUGIN_APP_SETTINGS_CHANGED_EVENT,
    NATIVE_PLUGIN_APP_THEME_CHANGED_EVENT, NATIVE_PLUGIN_BLE_NOTIFICATION_EVENT,
    NATIVE_PLUGIN_EVENT_LOG_ENTRY_EVENT, NATIVE_PLUGIN_FORWARD_SAVED_FORWARDS_CHANGED_EVENT,
    NATIVE_PLUGIN_I18N_LANGUAGE_CHANGED_EVENT, NATIVE_PLUGIN_IDE_ACTIVE_FILE_CHANGED_EVENT,
    NATIVE_PLUGIN_IDE_FILE_CLOSE_EVENT, NATIVE_PLUGIN_IDE_FILE_OPEN_EVENT,
    NATIVE_PLUGIN_LIFECYCLE_CONNECT_EVENT, NATIVE_PLUGIN_LIFECYCLE_DISCONNECT_EVENT,
    NATIVE_PLUGIN_LIFECYCLE_LINK_DOWN_EVENT, NATIVE_PLUGIN_LIFECYCLE_RECONNECT_EVENT,
    NATIVE_PLUGIN_PROFILER_METRICS_EVENT, NATIVE_PLUGIN_SESSION_NODE_STATE_CHANGED_EVENT,
    NATIVE_PLUGIN_SESSION_TREE_CHANGED_EVENT, NATIVE_PLUGIN_SETTING_CHANGED_EVENT,
    NATIVE_PLUGIN_TOOLBAR_ACTION_CLICKED_EVENT, NATIVE_PLUGIN_TOOLBAR_OVERLAY_CLOSED_EVENT,
    NATIVE_PLUGIN_TOOLBAR_OVERLAY_OPENED_EVENT,
    NATIVE_PLUGIN_TOOLBAR_OVERLAY_VISIBILITY_CHANGED_EVENT, NATIVE_PLUGIN_TRANSFER_COMPLETE_EVENT,
    NATIVE_PLUGIN_TRANSFER_ERROR_EVENT, NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT,
    NATIVE_PLUGIN_UI_EVENT, NATIVE_PLUGIN_UI_LAYOUT_CHANGED_EVENT,
};
pub use contributions::{
    NativePluginContributionStore, is_native_plugin_ai_tool_name, native_plugin_ai_tool_name,
};
pub use discovery::{load_native_plugin_config, save_native_plugin_config};
pub use install::{
    NATIVE_PLUGIN_LANGUAGE_ICON_MAX_BYTES, NativePluginArchiveFormat, NativePluginPackagePreview,
    PackageFailure, PluginInstallReceipt, PreparedPluginInstall, load_verified_language_icon_bytes,
};
pub use oxideterm_plugin_manifest::catalog as catalog_browser;
pub use oxideterm_plugin_manifest::discovery::{
    DiscoveryConfigUse, DiscoveryLaunchKind, NativePluginDiscoveryProviderDef,
};
pub use paths::{native_plugin_config_path, native_plugins_dir};
pub use permissions::{
    NATIVE_PLUGIN_TRUSTED_PROCESS_CAPABILITY, native_plugin_capabilities_fingerprint,
    native_plugin_capability_approval_matches, native_plugin_requested_capabilities,
    native_plugin_requires_permission_review, normalize_native_plugin_capabilities,
};
pub use registry::{
    NativePluginRegistry, OFFICIAL_NATIVE_PLUGIN_REGISTRY_URL,
    OFFICIAL_NATIVE_PLUGIN_REGISTRY_V2_URL,
};
pub use state_semantics::{
    PLUGIN_ID_CONFLICT_ERROR_PREFIX, native_plugin_conflict_id, native_plugin_error_has_code,
    native_plugin_process_activatable, native_plugin_state_is_active_like,
    native_plugin_state_is_error_like,
};
pub use validation::{
    native_plugin_custom_event_key, native_plugin_declarative_control_is_actionable,
    native_plugin_runtime_subscription_event, native_plugin_state_for,
    native_plugin_state_for_manifest, native_runtime_kind_label, native_runtime_plan_for_manifest,
    validate_native_plugin_declarative_ui_schema, validate_native_plugin_id,
    validate_plugin_relative_path,
};

/// Maximum package size accepted by every managed plugin install path.
pub const NATIVE_PLUGIN_PACKAGE_MAX_BYTES: u64 = PLUGIN_PACKAGE_MAX_BYTES;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativePluginAcpAgent {
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub command: PathBuf,
}

// Internal modules intentionally share helper functions through the crate root;
// that keeps the split mechanical while the public API remains explicit above.
pub(crate) use compatibility::*;
pub(crate) use constants::*;
pub(crate) use discovery::*;
pub(crate) use install::*;
pub(crate) use paths::*;
pub(crate) use validation::*;
