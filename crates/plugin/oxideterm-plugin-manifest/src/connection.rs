use serde::{Deserialize, Serialize};

use crate::NativePluginDeclarativeUiSchema;

fn default_true() -> bool {
    true
}

/// A connection type is namespaced by its owning plugin, not by its display title.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativePluginConnectionDef {
    pub id: String,
    pub title: String,
    pub icon: String,
    /// Optional short protocol badge rendered in Active Sessions (e.g. "PG", "MQTT").
    #[serde(default)]
    pub badge: Option<String>,
    /// Optional placement category for the New Connection protocol rail (e.g. "database").
    #[serde(default)]
    pub category: Option<String>,
    /// Whether the Active Sessions sidebar exposes reconnect actions for this type.
    #[serde(default = "default_true")]
    pub supports_reconnect: bool,
    /// Whether closing the workbench tab keeps the live session in Active Sessions.
    #[serde(default = "default_true")]
    pub keep_alive_in_sidebar: bool,
    pub form: NativePluginDeclarativeUiSchema,
    /// Terminal sessions may launch only this package-relative executable.
    #[serde(default)]
    pub terminal_entry: Option<String>,
}
