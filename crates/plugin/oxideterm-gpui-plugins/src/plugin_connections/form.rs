// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::plugin_ui;
use oxideterm_i18n::I18n;

impl PluginWorkspaceEntity {
    pub fn connection_types(&self) -> Vec<(String, plugin_host::NativePluginConnectionDef)> {
        self.registry()
            .plugins()
            .iter()
            .filter(|plugin| plugin_host::native_plugin_process_activatable(plugin))
            .flat_map(|plugin| {
                plugin
                    .manifest
                    .contributes
                    .as_ref()
                    .and_then(|c| c.connections.as_ref())
                    .into_iter()
                    .flatten()
                    .map(|definition| (plugin.manifest.id.clone(), definition.clone()))
            })
            .collect()
    }

    pub fn connection_form(
        &self,
        store: &ConnectionStore,
        plugin_id: &str,
        type_id: &str,
        saved: Option<String>,
    ) -> Option<PluginConnectionForm> {
        let definition = self
            .registry()
            .plugins()
            .iter()
            .find(|plugin| plugin.manifest.id == plugin_id)
            .and_then(|plugin| {
                plugin
                    .manifest
                    .contributes
                    .as_ref()?
                    .connections
                    .as_ref()?
                    .iter()
                    .find(|definition| definition.id == type_id)
            })
            .cloned();
        if saved.is_none() && !self.connection_type_available(plugin_id, type_id) {
            return None;
        }
        let now = chrono::Utc::now();
        let profile = saved
            .and_then(|id| store.plugin_profiles().iter().find(|p| p.id == id).cloned())
            .unwrap_or_else(|| PluginConnectionProfile {
                id: uuid::Uuid::new_v4().to_string(),
                plugin_id: plugin_id.into(),
                type_id: type_id.into(),
                name: definition
                    .as_ref()
                    .map(|d| d.title.clone())
                    .unwrap_or_default(),
                group: None,
                config: BTreeMap::new(),
                credential_refs: BTreeMap::new(),
                created_at: now,
                updated_at: now,
                last_used_at: None,
            });
        if profile.plugin_id != plugin_id || profile.type_id != type_id {
            return None;
        }
        Some(PluginConnectionForm {
            profile,
            definition,
            error: false,
        })
    }

    pub fn connection_type_available(&self, plugin_id: &str, type_id: &str) -> bool {
        self.registry().plugins().iter().any(|plugin| {
            plugin.manifest.id == plugin_id
                && plugin_host::native_plugin_process_activatable(plugin)
                && plugin
                    .manifest
                    .contributes
                    .as_ref()
                    .and_then(|c| c.connections.as_ref())
                    .is_some_and(|defs| defs.iter().any(|d| d.id == type_id))
        })
    }

    pub fn close_connection_form(&mut self) {
        if let Some(form) = self.connections.form.take() {
            self.ui_state_mut().remove_surface(
                &form.profile.plugin_id,
                "connectionForm",
                &form.profile.id,
            );
        }
    }

    pub fn connection_draft(
        &self,
    ) -> Option<(PluginConnectionProfile, BTreeMap<String, SecretString>)> {
        let mut profile = self.connections.form.as_ref()?.profile.clone();
        let (mut values, secrets) = self
            .ui_state()
            .connection_values(&profile.plugin_id, &profile.id);
        profile.name = values
            .remove("__profile/name")
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        profile.group = values
            .remove("__profile/group")
            .and_then(|v| v.as_str().map(str::to_string));
        if values
            .remove("__profile/clearCredentials")
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
        {
            profile
                .credential_refs
                .values_mut()
                .for_each(|reference| *reference = None);
        }
        profile.config.extend(values);
        for key in secrets.keys() {
            profile.config.remove(key);
        }
        let secrets = secrets
            .into_iter()
            .map(|(field, mut value)| (field, SecretString::from(std::mem::take(&mut *value))))
            .collect();
        Some((profile, secrets))
    }
}

impl PluginConnectionForm {
    pub fn schema(&self, i18n: &I18n) -> Option<plugin_host::NativePluginDeclarativeUiSchema> {
        let mut schema = self
            .definition
            .as_ref()
            .map(|d| d.form.clone())
            .unwrap_or_else(|| serde_json::from_value(serde_json::json!({})).expect("empty form"));
        fn fill(
            controls: &mut [plugin_host::NativePluginDeclarativeUiControl],
            section: &str,
            profile: &PluginConnectionProfile,
            password_hint: &str,
        ) {
            for control in controls {
                let field_key = control.id.as_ref().map(|id| format!("{section}/{id}"));
                if control.kind != "password"
                    && let Some(value) =
                        field_key.as_deref().and_then(|key| profile.config.get(key))
                {
                    control.value = Some(value.clone());
                }
                if control.kind == "password" {
                    control.value = None;
                    let has_saved_secret = field_key
                        .as_deref()
                        .and_then(|key| profile.credential_refs.get(key))
                        .is_some_and(Option::is_some);
                    if has_saved_secret {
                        control.placeholder = Some(password_hint.to_string());
                    }
                }
                fill(&mut control.children, section, profile, password_hint);
            }
        }
        plugin_ui::localize_native_plugin_schema(&mut schema, i18n.locale());
        let hint = i18n.t("plugin.connections.password_unchanged");
        fill(&mut schema.controls, "root", &self.profile, &hint);
        for section in &mut schema.sections {
            fill(&mut section.controls, &section.id, &self.profile, &hint);
        }
        let has_saved_credentials = self.profile.credential_refs.values().any(Option::is_some);
        let mut profile_controls = vec![serde_json::json!({
            "kind": "columns",
            "children": [
                {
                    "kind": "text",
                    "id": "name",
                    "label": i18n.t("plugin.connections.name"),
                    "value": self.profile.name
                },
                {
                    "kind": "text",
                    "id": "group",
                    "label": i18n.t("plugin.connections.group"),
                    "value": self.profile.group.clone().unwrap_or_default()
                }
            ]
        })];
        if has_saved_credentials {
            profile_controls.push(serde_json::json!({
                "kind": "switch",
                "id": "clearCredentials",
                "label": i18n.t("plugin.connections.clear_credentials"),
                "value": false
            }));
        }
        let metadata: plugin_host::NativePluginDeclarativeUiSection =
            serde_json::from_value(serde_json::json!({
                "id": "__profile",
                "controls": profile_controls
            }))
            .ok()?;
        schema.sections.insert(0, metadata);
        if !schema.controls.is_empty() {
            // Keep the host identity fields first without changing plugin field keys.
            schema.sections.insert(
                1,
                plugin_host::NativePluginDeclarativeUiSection {
                    id: "root".into(),
                    title: None,
                    description: None,
                    controls: std::mem::take(&mut schema.controls),
                },
            );
        }
        Some(schema)
    }
}
