use serde::{Deserialize, Serialize};

use crate::NativePluginDeclarativeUiSchema;

fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NativePluginConnectionWorkbench {
    #[default]
    Declarative,
    Database,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NativePluginDatabaseConfig {
    pub protocol_version: u32,
    pub default_port: Option<u16>,
    pub command_prefix: Option<String>,
}

impl Default for NativePluginDatabaseConfig {
    fn default() -> Self {
        Self {
            protocol_version: 1,
            default_port: None,
            command_prefix: None,
        }
    }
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
    #[serde(default)]
    pub workbench: NativePluginConnectionWorkbench,
    #[serde(default)]
    pub supports_ssh_tunnel: bool,
    #[serde(default)]
    pub database: Option<NativePluginDatabaseConfig>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn database_category_does_not_opt_legacy_connections_into_the_workbench() {
        let mut manifest = json!({
            "id": "postgres", "title": "PostgreSQL", "icon": "database",
            "category": "database", "form": {}
        });
        let legacy: NativePluginConnectionDef = serde_json::from_value(manifest.clone()).unwrap();
        assert_eq!(
            legacy.workbench,
            NativePluginConnectionWorkbench::Declarative
        );
        assert!(!legacy.supports_ssh_tunnel);
        assert_eq!(legacy.database, None);

        manifest["workbench"] = json!("database");
        manifest["supportsSshTunnel"] = json!(true);
        manifest["database"] = json!({"defaultPort": 5432, "commandPrefix": "pg"});
        let driver: NativePluginConnectionDef = serde_json::from_value(manifest).unwrap();
        assert_eq!(driver.workbench, NativePluginConnectionWorkbench::Database);
        assert!(driver.supports_ssh_tunnel);
        assert_eq!(
            driver.database,
            Some(NativePluginDatabaseConfig {
                protocol_version: 1,
                default_port: Some(5432),
                command_prefix: Some("pg".into()),
            })
        );
    }
}
