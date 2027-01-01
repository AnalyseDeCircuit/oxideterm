// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const NATIVE_PLUGIN_DECLARATIVE_UI_FORM_KIND: &str = "form";

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub main: Option<String>,
    #[serde(default)]
    pub engines: Option<NativePluginEngines>,
    #[serde(default)]
    pub manifest_version: Option<u8>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub assets: Option<String>,
    #[serde(default)]
    pub styles: Option<Vec<String>>,
    #[serde(default)]
    pub shared_dependencies: Option<HashMap<String, String>>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub checksum: Option<String>,
    #[serde(default)]
    pub contributes: Option<NativePluginContributes>,
    #[serde(default)]
    pub locales: Option<String>,
    #[serde(default)]
    pub runtime: Option<NativePluginRuntime>,
    /// Declares sensitive reads and side effects that require user approval.
    #[serde(default)]
    pub permissions: NativePluginPermissions,
}

/// Permission requests exclude the safe, redacted data plane available to all plugins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginPermissions {
    /// Capability names requested by the plugin.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginEngines {
    #[serde(default)]
    pub oxideterm: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginRuntime {
    pub kind: NativePluginRuntimeKind,
    pub entry: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NativePluginRuntimeKind {
    Language,
    Wasm,
    Process,
    Acp,
    RemoteDesktop,
    TerminalTransport,
    Helper,
    ManifestOnly,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginContributes {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discovery_providers: Vec<crate::discovery::NativePluginDiscoveryProviderDef>,
    #[serde(default)]
    pub connections: Option<Vec<crate::NativePluginConnectionDef>>,
    /// Package-relative media imported into the user's background gallery on installation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backgrounds: Option<Vec<String>>,
    /// Checksum-verified remote Linux agent binaries uploaded over SSH; never executed locally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_agents: Option<NativePluginRemoteAgents>,
    #[serde(default)]
    pub helper: Option<NativePluginHelperDef>,
    #[serde(default)]
    pub terminal_transport: Option<NativePluginTerminalTransportDef>,
    #[serde(default)]
    pub remote_desktop: Option<NativePluginRemoteDesktopDef>,
    #[serde(default)]
    pub file_previews: Option<Vec<NativePluginFilePreviewDef>>,
    #[serde(default)]
    pub language: Option<NativePluginLanguage>,
    #[serde(default)]
    pub tabs: Option<Vec<NativePluginTabDef>>,
    #[serde(default)]
    pub sidebar_panels: Option<Vec<NativePluginSidebarDef>>,
    #[serde(default)]
    pub activity_bar_items: Option<Vec<NativePluginActivityBarItemDef>>,
    #[serde(default)]
    pub settings: Option<Vec<NativePluginSettingDef>>,
    #[serde(default)]
    pub terminal_hooks: Option<NativePluginTerminalHooksDef>,
    #[serde(default)]
    pub terminal_transports: Option<Vec<String>>,
    #[serde(default)]
    pub connection_hooks: Option<Vec<String>>,
    #[serde(default)]
    pub ai_tools: Option<Vec<NativePluginAiToolDef>>,
    #[serde(default)]
    pub api_commands: Option<Vec<String>>,
    #[serde(default)]
    pub host_monitors: Option<Vec<NativePluginHostMonitorDef>>,
    #[serde(default)]
    pub terminal_toolbar: Option<Vec<NativePluginTerminalToolbarActionDef>>,
}

/// Declares remote-only agent binaries that OxideTerm uploads to SSH hosts.
///
/// Remote agent packs are strictly `manifest-only` asset bundles and are never
/// executed on the local desktop host.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginRemoteAgents {
    pub compatibility_version: u32,
    pub targets: HashMap<String, NativePluginRemoteAgentBinary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginRemoteAgentBinary {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginHelperDef {
    pub feature: String,
    pub protocol: String,
    pub protocol_version: u32,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginRemoteDesktopDef {
    pub protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    pub protocol_version: u32,
    #[serde(default)]
    pub capabilities: oxideterm_remote_desktop::RemoteDesktopProviderCapabilities,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginTerminalTransportDef {
    pub protocol: String,
    pub protocol_version: u32,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginLanguage {
    #[serde(flatten)]
    pub definition: crate::NativePluginLanguageDefinition,
    pub highlights: String,
    pub parser_sha256: String,
    pub highlights_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_light: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_light_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub injections: Vec<NativePluginInjectedLanguage>,
}

/// Embedded grammars belong to their parent package, with independently verified assets.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginInjectedLanguage {
    pub id: String,
    pub grammar_name: Option<String>,
    pub parser: String,
    pub highlights: String,
    pub query: String,
    pub parser_sha256: String,
    pub highlights_sha256: String,
    pub query_sha256: String,
}

/// A paginated file renderer invoked through the process plugin protocol.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginFilePreviewDef {
    pub mime_types: Vec<String>,
    pub command: String,
}

/// Declares one activity-bar action that dispatches a plugin runtime command.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginActivityBarItemDef {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub command: String,
    #[serde(default = "default_activity_bar_position")]
    pub position: String,
}

/// Declares one bounded Host Tools sampler backed by a static per-platform command.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginHostMonitorDef {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    pub commands: HashMap<String, String>,
    #[serde(default)]
    pub output: NativePluginHostMonitorOutputDef,
    #[serde(default = "default_host_monitor_timeout_seconds")]
    pub timeout_seconds: u64,
    #[serde(default = "default_host_monitor_max_output_bytes")]
    pub max_output_bytes: usize,
}

/// Describes how the host converts monitor stdout into plugin-facing data.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginHostMonitorOutputDef {
    #[serde(default)]
    pub format: NativePluginHostMonitorOutputFormat,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default = "default_host_monitor_max_rows")]
    pub max_rows: usize,
}

impl Default for NativePluginHostMonitorOutputDef {
    fn default() -> Self {
        Self {
            format: NativePluginHostMonitorOutputFormat::default(),
            columns: Vec::new(),
            max_rows: default_host_monitor_max_rows(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NativePluginHostMonitorOutputFormat {
    #[default]
    Json,
    JsonLines,
    Tsv,
    TextLines,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginTabDef {
    pub id: String,
    pub title: String,
    pub icon: String,
}

/// A multi-state toolbar chip a plugin adds to every terminal pane. Label
/// keys resolve in the plugin's own locale bundle (`manifest.locales`), which
/// the host reads from the package directory so the chip follows the app
/// locale even while the plugin runtime is stopped. The host assigns no
/// meaning to the state id strings: it cycles through `states` in declaration
/// order and demotes to `default_state`. It does interpret the per-state
/// `overlay` flag, described below.
///
/// When a state is marked `overlay`, the host provides the anchor primitive:
/// it pins the workspace-unique overlay card to the pane that entered the
/// state, gates rendering on that pane's focus, draws the card chrome, and
/// delivers visibility events. The card's content and refresh semantics
/// belong entirely to the plugin, which renders `overlay_tab`'s runtime view.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginTerminalToolbarActionDef {
    pub id: String,
    pub label_key: String,
    pub states: Vec<NativePluginTerminalToolbarStateDef>,
    pub default_state: String,
    /// Locale-bundle key for the tooltip shown while the plugin is unavailable.
    #[serde(default)]
    pub disabled_hint_key: Option<String>,
    /// Contributed tab id whose runtime view fills the overlay card body.
    /// Required when one of `states` declares `overlay`.
    #[serde(default)]
    pub overlay_tab: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginTerminalToolbarStateDef {
    pub id: String,
    pub label_key: String,
    /// Entering this state anchors the plugin's overlay card to the pane.
    /// At most one state per action may set it.
    #[serde(default)]
    pub overlay: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginSidebarDef {
    pub id: String,
    pub title: String,
    pub icon: String,
    #[serde(default = "default_sidebar_position")]
    pub position: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginSettingDef {
    pub id: String,
    #[serde(rename = "type")]
    pub setting_type: String,
    pub default: Value,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub options: Option<Vec<NativePluginSettingOption>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginSettingOption {
    pub label: String,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginTerminalHooksDef {
    #[serde(default)]
    pub input_interceptor: Option<bool>,
    #[serde(default)]
    pub output_processor: Option<bool>,
    #[serde(default)]
    pub shortcuts: Option<Vec<NativePluginShortcutDef>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginShortcutDef {
    pub key: String,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginDeclarativeUiSchema {
    #[serde(default)]
    pub translations: HashMap<String, HashMap<String, String>>,
    #[serde(default = "default_declarative_ui_component_version")]
    pub component_version: u8,
    #[serde(default = "default_declarative_ui_kind")]
    pub kind: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub sections: Vec<NativePluginDeclarativeUiSection>,
    #[serde(default)]
    pub controls: Vec<NativePluginDeclarativeUiControl>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginDeclarativeUiSection {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub controls: Vec<NativePluginDeclarativeUiControl>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginDeclarativeUiControl {
    pub kind: String,
    /// Interpreted only by the discovery form contract.
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub discovery_use: Option<String>,
    /// Non-secret configuration fields that determine which identity may use this secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_scope: Option<Vec<String>>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// Hover hint for static readouts; the host renders the tooltip chrome.
    #[serde(default)]
    pub tooltip: Option<String>,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub tone: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub gap: Option<String>,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub options: Option<Vec<NativePluginDeclarativeUiOption>>,
    /// Optional host-managed option catalog (e.g. `"sshConnections"`) appended
    /// to `select` controls by the host when rendering plugin connection forms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options_source: Option<String>,
    #[serde(default)]
    pub rows: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<Value>>,
    #[serde(default)]
    pub row_key: Option<String>,
    #[serde(default)]
    pub selectable: bool,
    #[serde(default)]
    pub columns: Option<Vec<String>>,
    #[serde(default)]
    pub column_defs: Option<Vec<NativePluginDeclarativeUiColumn>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_row_numbers: Option<bool>,
    #[serde(default)]
    pub children: Vec<NativePluginDeclarativeUiControl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flex_grow: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub justify: Option<String>,
    #[serde(default)]
    pub resizable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_col_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_span: Option<u8>,
    #[serde(default)]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu_items: Option<Vec<NativePluginDeclarativeUiMenuItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<Vec<NativePluginDeclarativeUiChartSeries>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default)]
    pub line_numbers: bool,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub indeterminate: bool,
    #[serde(default)]
    pub strong: bool,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub loading: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginDeclarativeUiOption {
    pub label: String,
    pub value: Value,
}

/// Describes one host-rendered menu item for `menuButton`, `contextMenu`, or table row menus.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginDeclarativeUiMenuItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub divider: bool,
}

/// Describes one numeric data series for host-rendered declarative `chart` controls.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginDeclarativeUiChartSeries {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
    #[serde(default)]
    pub values: Vec<f64>,
}

/// Describes one host-rendered table column without exposing layout code.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePluginDeclarativeUiColumn {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sortable: Option<bool>,
}

impl NativePluginDeclarativeUiControl {
    /// Array rows use the same column order for validation and selection events.
    pub fn grid_row_key_index(&self) -> Option<usize> {
        let field = self.row_key.as_ref()?;
        if let Some(defs) = &self.column_defs {
            defs.iter().position(|col| &col.key == field)
        } else {
            self.columns.as_ref()?.iter().position(|key| key == field)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NativePluginAiToolDef {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub parameters: Option<Value>,
    #[serde(default)]
    pub capabilities: Option<Vec<String>>,
    #[serde(default)]
    pub risk: Option<String>,
    #[serde(default)]
    pub target_kinds: Option<Vec<String>>,
    #[serde(default)]
    pub result_schema: Option<Value>,
}

fn default_sidebar_position() -> String {
    "bottom".to_string()
}

fn default_activity_bar_position() -> String {
    "top".to_string()
}

fn default_declarative_ui_kind() -> String {
    NATIVE_PLUGIN_DECLARATIVE_UI_FORM_KIND.to_string()
}

fn default_declarative_ui_component_version() -> u8 {
    1
}

fn default_host_monitor_timeout_seconds() -> u64 {
    10
}

fn default_host_monitor_max_output_bytes() -> usize {
    256 * 1024
}

fn default_host_monitor_max_rows() -> usize {
    1_000
}
