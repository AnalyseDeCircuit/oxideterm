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
            batch: None,
            failed_target: None,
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
    fn selected_profiles(&self) -> &[PluginConnectionProfile] {
        self.batch.as_ref().map_or_else(
            || std::slice::from_ref(&self.profile),
            |batch| batch.originals.as_slice(),
        )
    }

    pub fn schema(
        &self,
        i18n: &I18n,
        store: &ConnectionStore,
    ) -> Option<plugin_host::NativePluginDeclarativeUiSchema> {
        let mut schema = self
            .definition
            .as_ref()
            .map(|d| d.form.clone())
            .unwrap_or_else(|| serde_json::from_value(serde_json::json!({})).expect("empty form"));
        let mut ssh_options: Vec<plugin_host::NativePluginDeclarativeUiOption> = store
            .connection_infos()
            .iter()
            .map(|connection| {
                let endpoint = format!(
                    "{}@{}:{}",
                    connection.username, connection.host, connection.port
                );
                let label = if connection.name.trim().is_empty() || connection.name == endpoint {
                    endpoint
                } else {
                    format!("{} ({endpoint})", connection.name)
                };
                plugin_host::NativePluginDeclarativeUiOption {
                    label,
                    value: serde_json::Value::String(connection.id.clone()),
                }
            })
            .collect();
        ssh_options.sort_by(|left, right| {
            left.label
                .to_lowercase()
                .cmp(&right.label.to_lowercase())
                .then_with(|| left.value.as_str().cmp(&right.value.as_str()))
        });

        fn fill(
            controls: &mut [plugin_host::NativePluginDeclarativeUiControl],
            section: &str,
            form: &PluginConnectionForm,
            password_hint: &str,
            ssh_options: &[plugin_host::NativePluginDeclarativeUiOption],
        ) {
            for control in controls {
                let field_key = control.id.as_ref().map(|id| format!("{section}/{id}"));
                if control.kind != "password"
                    && let Some(value) = field_key
                        .as_deref()
                        .and_then(|key| form.profile.config.get(key))
                {
                    control.value = Some(value.clone());
                }
                if control.kind == "select"
                    && control.options_source.as_deref() == Some("sshConnections")
                {
                    let options = control.options.get_or_insert_with(Vec::new);
                    for option in ssh_options {
                        if !options
                            .iter()
                            .any(|existing| existing.value == option.value)
                        {
                            options.push(option.clone());
                        }
                    }
                    // Preserve a saved SSH connection ID even if that host was later removed.
                    if let Some(selected) = control
                        .value
                        .as_ref()
                        .and_then(serde_json::Value::as_str)
                        .filter(|value| !value.is_empty())
                        && !options
                            .iter()
                            .any(|existing| existing.value.as_str() == Some(selected))
                    {
                        options.push(plugin_host::NativePluginDeclarativeUiOption {
                            label: selected.to_string(),
                            value: serde_json::Value::String(selected.to_string()),
                        });
                    }
                }
                if control.kind == "password" {
                    control.value = None;
                    let has_saved_secret = field_key.as_deref().is_some_and(|key| {
                        form.selected_profiles().iter().any(|profile| {
                            profile
                                .credential_refs
                                .get(key)
                                .is_some_and(Option::is_some)
                        })
                    });
                    if has_saved_secret {
                        control.placeholder = Some(password_hint.to_string());
                    }
                }
                fill(
                    &mut control.children,
                    section,
                    form,
                    password_hint,
                    ssh_options,
                );
            }
        }
        plugin_ui::localize_native_plugin_schema(&mut schema, i18n.locale());
        let hint = i18n.t("plugin.connections.password_unchanged");
        fill(&mut schema.controls, "root", self, &hint, &ssh_options);
        for section in &mut schema.sections {
            fill(
                &mut section.controls,
                &section.id,
                self,
                &hint,
                &ssh_options,
            );
        }
        let has_saved_credentials = self
            .selected_profiles()
            .iter()
            .any(|profile| profile.credential_refs.values().any(Option::is_some));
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
        if let Some(batch) = &self.batch {
            fn mask(
                controls: &mut [plugin_host::NativePluginDeclarativeUiControl],
                section: &str,
                batch: &PluginBatch,
                hint: &str,
            ) {
                for control in controls {
                    if control.kind != "password"
                        && control
                            .id
                            .as_ref()
                            .is_some_and(|id| batch.mixed.contains(&format!("{section}/{id}")))
                    {
                        control.value = None;
                        control.placeholder = Some(hint.to_owned());
                    }
                    mask(&mut control.children, section, batch, hint);
                }
            }
            for section in &mut schema.sections {
                mask(
                    &mut section.controls,
                    &section.id,
                    batch,
                    &i18n.t("sessionManager.batch.mixed"),
                );
            }
        }
        Some(schema)
    }
}

impl PluginConnectionForm {
    pub fn begin_batch(&mut self, store: &ConnectionStore, ids: &[String]) -> bool {
        let Some(originals) = ids
            .iter()
            .map(|id| {
                store
                    .plugin_profiles()
                    .iter()
                    .find(|p| {
                        &p.id == id
                            && p.plugin_id == self.profile.plugin_id
                            && p.type_id == self.profile.type_id
                    })
                    .cloned()
            })
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        let mut mixed = std::collections::BTreeSet::new();
        for profile in &originals {
            if self.profile.name != profile.name {
                mixed.insert("__profile/name".to_owned());
            }
            if self.profile.group != profile.group {
                mixed.insert("__profile/group".to_owned());
            }
            for key in self.profile.config.keys().chain(profile.config.keys()) {
                if self.profile.config.get(key) != profile.config.get(key) {
                    mixed.insert(key.clone());
                }
            }
        }
        self.batch = Some(Arc::new(PluginBatch { originals, mixed }));
        true
    }
}

impl PluginWorkspaceEntity {
    pub fn batch_dirty(&self) -> bool {
        self.connections
            .form
            .as_ref()
            .is_some_and(|f| !self.ui_state().connection_changes(&f.profile.id).is_empty())
    }

    // Ok(None) requests confirmation before dropping a credential. No
    // store guard is kept by the caller while the prompt is visible.
    pub fn save_plugin_batch(
        &self,
        store: &mut ConnectionStore,
        confirmed: bool,
    ) -> Result<Option<oxideterm_connections::ProfileEdit>, String> {
        let form = self.connections.form.as_ref().ok_or_else(String::new)?;
        let batch = form.batch.as_ref().ok_or_else(String::new)?;
        let current = self.connection_form(
            store,
            &form.profile.plugin_id,
            &form.profile.type_id,
            Some(form.profile.id.clone()),
        );
        if current
            .as_ref()
            .and_then(|f| f.definition.as_ref())
            .map(|d| &d.form)
            != form.definition.as_ref().map(|d| &d.form)
        {
            return Err(form.profile.name.clone());
        }
        let changes = self.ui_state().connection_changes(&form.profile.id);
        let (values, mut secrets) = self
            .ui_state()
            .connection_values(&form.profile.plugin_id, &form.profile.id);
        secrets.retain(|key, value| changes.contains(key) && !value.is_empty());
        let clear = values
            .get("__profile/clearCredentials")
            .and_then(|v| v.as_bool())
            == Some(true);
        let mut failed = None;
        let mut removes = false;
        let committed = store.edit_profiles(|candidate| {
            let mut any = false;
            for before in &batch.originals {
                failed = Some(before.name.clone());
                let Some(old) = candidate
                    .plugin_profiles()
                    .iter()
                    .find(|p| p.id == before.id)
                else {
                    return Ok(false);
                };
                if old.plugin_id != before.plugin_id
                    || old.type_id != before.type_id
                    || clear && before.credential_refs != old.credential_refs
                    || secrets
                        .keys()
                        .any(|key| before.credential_refs.get(key) != old.credential_refs.get(key))
                {
                    return Ok(false);
                }
                let mut next = old.clone();
                for key in &changes {
                    let Some(value) = values.get(key) else {
                        continue;
                    };
                    match key.as_str() {
                        "__profile/name" => {
                            if before.name != old.name {
                                return Ok(false);
                            }
                            next.name = value.as_str().unwrap_or_default().trim().to_owned();
                        }
                        "__profile/group" => {
                            if before.group != old.group {
                                return Ok(false);
                            }
                            next.group = value
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned);
                        }
                        "__profile/clearCredentials" => {}
                        _ => {
                            if before.config.get(key) != old.config.get(key) {
                                return Ok(false);
                            }
                            next.config.insert(key.clone(), value.clone());
                        }
                    }
                }
                if clear {
                    for (key, reference) in &mut next.credential_refs {
                        if !secrets.contains_key(key) && reference.take().is_some() {
                            removes = true;
                        }
                    }
                }
                if next.name != old.name
                    || next.group != old.group
                    || next.config != old.config
                    || next.credential_refs != old.credential_refs
                    || !secrets.is_empty()
                {
                    candidate.save_plugin_profile_credentials(
                        next,
                        secrets
                            .iter()
                            .map(|(key, value)| (key.clone(), SecretString::from(value.as_str())))
                            .collect(),
                    )?;
                    any = true;
                }
            }
            failed = None;
            Ok(any && (!removes || confirmed))
        });
        if let Some(name) = failed {
            return Err(name);
        }
        committed
            .map(|edit| (!removes || confirmed).then_some(edit))
            .map_err(|_| String::new())
    }
}
