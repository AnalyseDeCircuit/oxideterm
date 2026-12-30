// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use web_time::{SystemTime, UNIX_EPOCH};

use crate::{PersistedSettings, SETTINGS_SCHEMA_VERSION, sanitize_settings_value};

pub const OXIDE_SETTINGS_FORMAT: &str = "oxide-settings-sections-v1";
pub const OXIDE_SETTINGS_VERSION: u32 = 1;

pub const DEFAULT_OXIDE_SETTINGS_SECTIONS: &[&str] = &[
    "general",
    "terminalAppearance",
    "terminalBehavior",
    "appearance",
    "connections",
    "network",
    "fileAndEditor",
];
pub const ALL_OXIDE_SETTINGS_SECTIONS: &[&str] = &[
    "general",
    "terminalAppearance",
    "terminalBehavior",
    "appearance",
    "connections",
    "network",
    "fileAndEditor",
    "ai",
    "localTerminal",
    "nativePreferences",
];

const GENERAL_KEYS: &[&str] = &["language", "updateChannel"];
const TERMINAL_APPEARANCE_KEYS: &[&str] = &[
    "theme",
    "fontFamily",
    "customFontFamily",
    "fontSize",
    "characterSpacing",
    "lineHeight",
    "paddingHorizontal",
    "paddingVertical",
    "cursorStyle",
    "cursorBlink",
    "backgroundEnabled",
    "backgroundImage",
    "backgroundOpacity",
    "backgroundBlur",
    "backgroundFit",
    "backgroundScope",
    "backgroundEnabledTabs",
];
const TERMINAL_BEHAVIOR_KEYS: &[&str] = &[
    "scrollback",
    "renderer",
    "adaptiveRenderer",
    "showFpsOverlay",
    "highlightTabOnNewOutput",
    "pasteProtection",
    "smartCopy",
    "osc52Clipboard",
    "osc52ClipboardRead",
    "copyOnSelect",
    "middleClickPaste",
    "rightClickPaste",
    "rightClickPasteRespectsMouseTracking",
    "openLinksWithModifier",
    "selectionRequiresShift",
    "applicationMouseFirst",
    "autosuggest",
    "commandBar",
    "commandMarks",
    "highlightRules",
    "inBandTransfer",
    "terminalDropFallback",
    "xmodemBlockSize",
    "sessionLog",
    "terminalEncoding",
    "backspaceSequence",
    "deleteSequence",
    "graphics",
    "unicode",
];
const APPEARANCE_KEYS: &[&str] = &[
    "theme",
    "sidebarCollapsedDefault",
    "uiDensity",
    "borderRadius",
    "uiFontFamily",
    "showWindowTitlebar",
    "zenModeKeepTabbar",
    "windowOpacity",
    "animationSpeed",
    "frostedGlass",
    "inAppFrostedGlass",
    "inAppFrostedGlassOpacity",
    "inAppFrostedGlassBlurStrength",
    "renderProfile",
];
const CONNECTION_DEFAULT_KEYS: &[&str] = &["username", "port"];
const RECONNECT_KEYS: &[&str] = &["enabled", "maxAttempts", "baseDelayMs", "maxDelayMs"];
const CONNECTION_POOL_KEYS: &[&str] = &["idleTimeoutSecs"];
const NETWORK_KEYS: &[&str] = &[
    "upstreamProxy",
    "upstreamProxyDisclaimerAccepted",
    "applicationProxyMode",
];
const AI_KEYS: &[&str] = &[
    "enabled",
    "enabledConfirmed",
    "baseUrl",
    "model",
    "providers",
    "activeProviderId",
    "activeModel",
    "activeBackend",
    "activeAcpAgentId",
    "thinkingStyle",
    "reasoningEffort",
    "reasoningProviderOverrides",
    "reasoningModelOverrides",
    "thinkingDefaultExpanded",
    "modelContextWindows",
    "userContextWindows",
    "customSystemPrompt",
    "memory",
    "toolUse",
    "contextSources",
    "mcpServers",
    "acpAgents",
    "embeddingConfig",
    "agentRoles",
];
const SFTP_KEYS: &[&str] = &[
    "consoleEnabled",
    "presentation",
    "sidebarViewMode",
    "maxConcurrentTransfers",
    "directoryParallelism",
    "speedLimitEnabled",
    "speedLimitKBps",
    "conflictAction",
];
const IDE_KEYS: &[&str] = &[
    "autoSave",
    "fontSize",
    "lineHeight",
    "agentMode",
    "wordWrap",
];
const LOCAL_TERMINAL_KEYS: &[&str] = &[
    // shellPaths is device-local: neither cloud sync nor .oxide imports may replace it.
    "defaultShellId",
    "recentShellIds",
    "defaultCwd",
    "gitBashPath",
    "loadShellProfile",
    "ohMyPoshEnabled",
    "ohMyPoshTheme",
];
const NATIVE_PREFERENCES_KEYS: &[&str] = &[
    "keybindings",
    "customThemes",
    "experimental",
    "newConnection",
    "settingsNavigation",
    "hostTools",
];

pub fn export_oxide_settings_snapshot_json(
    settings: &PersistedSettings,
    selected_sections: Option<&HashSet<String>>,
    include_local_terminal_env_vars: bool,
) -> Result<String> {
    let snapshot = settings_envelope(
        &settings.to_value(),
        effective_section_ids(selected_sections),
        include_local_terminal_env_vars,
    );
    serde_json::to_string_pretty(&snapshot).context("failed to serialize app settings snapshot")
}

/// Share one serialized source across the independently versioned cloud sections.
pub fn oxide_settings_section(
    source: &Value,
    section: &str,
    include_local_terminal_env_vars: bool,
) -> Value {
    let ids = ALL_OXIDE_SETTINGS_SECTIONS
        .iter()
        .filter(|id| **id == section)
        .map(|id| (*id).to_owned())
        .collect();
    settings_envelope(source, ids, include_local_terminal_env_vars)
}

fn settings_envelope(
    source: &Value,
    section_ids: Vec<String>,
    include_local_terminal_env_vars: bool,
) -> Value {
    let mut partial = json!({ "version": SETTINGS_SCHEMA_VERSION });
    for section in &section_ids {
        copy_section(
            source,
            &mut partial,
            section,
            include_local_terminal_env_vars,
        );
    }

    // Protected-store handles belong to one device; cloud secrets restore a new local handle.
    if let Some(auth) = partial
        .pointer_mut("/network/upstreamProxy/auth")
        .and_then(Value::as_object_mut)
    {
        auth.remove("keychain_id");
    }
    let mut envelope = json!({
        "format": OXIDE_SETTINGS_FORMAT,
        "version": OXIDE_SETTINGS_VERSION,
        "exportedAt": now_ms(),
        "sectionIds": section_ids,
        "settings": null,
    });
    envelope["settings"] = partial;
    envelope
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Materializes the released shared theme before snapshot fields are filtered by section.
pub fn migrate_legacy_theme_selection(settings: &mut Value) {
    if settings.pointer("/appearance/theme").is_none()
        && let Some(theme) = settings.pointer("/terminal/theme").cloned()
    {
        ensure_object_path(settings, &["appearance"]).insert("theme".to_string(), theme);
    }
}

pub fn merge_oxide_settings_snapshot(
    current: &PersistedSettings,
    snapshot_json: &str,
    selected_sections: Option<&HashSet<String>>,
) -> Result<PersistedSettings> {
    let mut parsed: Value =
        serde_json::from_str(snapshot_json).context("failed to parse app settings snapshot")?;
    let mut merge = OxideSettingsMerge::new(current);
    merge.apply(&mut parsed, selected_sections)?;
    merge.finish()
}

/// Per-import working copy. Section migration and allowlists run before final normalization.
pub struct OxideSettingsMerge {
    merged: Value,
    font_family: crate::FontFamily,
}

impl OxideSettingsMerge {
    pub fn new(current: &PersistedSettings) -> Self {
        Self {
            merged: current.to_value(),
            font_family: current.terminal.font_family,
        }
    }

    pub fn apply(
        &mut self,
        parsed: &mut Value,
        selected_sections: Option<&HashSet<String>>,
    ) -> Result<()> {
        let sectioned = parsed.get("format").and_then(Value::as_str) == Some(OXIDE_SETTINGS_FORMAT);
        let sections = if sectioned {
            parsed
                .get("sectionIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
        } else {
            None
        };
        let settings = if sectioned {
            parsed
                .get_mut("settings")
                .context("app settings snapshot is missing settings")?
        } else {
            parsed
        };
        // Materialize the released shared theme before current settings fill this key.
        migrate_legacy_theme_selection(settings);
        if settings.get("version").and_then(Value::as_u64).unwrap_or(0) < 4 {
            crate::normalize::migrate_legacy_terminal_line_height(settings, self.font_family);
            crate::normalize::migrate_legacy_terminal_character_spacing(settings);
        }
        for &section in ALL_OXIDE_SETTINGS_SECTIONS {
            let included = match &sections {
                Some(ids) => ids.iter().any(|id| id == section),
                None => DEFAULT_OXIDE_SETTINGS_SECTIONS.contains(&section),
            };
            if included && selected_sections.is_none_or(|selected| selected.contains(section)) {
                copy_section(settings, &mut self.merged, section, false);
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Result<PersistedSettings> {
        sanitize_settings_value(self.merged).map(|sanitized| sanitized.settings)
    }
}

fn effective_section_ids(selected_sections: Option<&HashSet<String>>) -> Vec<String> {
    let mut sections = selected_sections
        .map(|selected| {
            ALL_OXIDE_SETTINGS_SECTIONS
                .iter()
                .filter(|section| selected.contains(**section))
                .map(|section| (*section).to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| {
            DEFAULT_OXIDE_SETTINGS_SECTIONS
                .iter()
                .map(|section| (*section).to_string())
                .collect()
        });
    sections.retain(|section| !section.is_empty());
    sections
}

fn copy_section(
    source: &Value,
    target: &mut Value,
    section_id: &str,
    include_local_terminal_env_vars: bool,
) {
    match section_id {
        "general" => copy_object_keys(source, target, &["general"], GENERAL_KEYS),
        "terminalAppearance" => {
            copy_object_keys(source, target, &["terminal"], TERMINAL_APPEARANCE_KEYS)
        }
        "terminalBehavior" => {
            copy_object_keys(source, target, &["terminal"], TERMINAL_BEHAVIOR_KEYS);
            // A legacy snapshot that explicitly chooses right-click paste chose
            // to override mouse tracking; don't inherit the destination's new mode.
            if source
                .pointer("/terminal/rightClickPaste")
                .and_then(Value::as_bool)
                == Some(true)
                && source
                    .pointer("/terminal/rightClickPasteRespectsMouseTracking")
                    .is_none()
            {
                ensure_object_path(target, &["terminal"]).insert(
                    "rightClickPasteRespectsMouseTracking".to_string(),
                    Value::Bool(false),
                );
            }
        }
        "appearance" => copy_object_keys(source, target, &["appearance"], APPEARANCE_KEYS),
        "connections" => {
            copy_object_keys(
                source,
                target,
                &["connectionDefaults"],
                CONNECTION_DEFAULT_KEYS,
            );
            copy_object_keys(source, target, &["reconnect"], RECONNECT_KEYS);
            copy_object_keys(source, target, &["connectionPool"], CONNECTION_POOL_KEYS);
            copy_object_keys(
                source,
                target,
                &["sidebarUI"],
                &["closedSessionRetentionSecs"],
            );
        }
        "network" => copy_object_keys(source, target, &["network"], NETWORK_KEYS),
        "ai" => copy_object_keys(source, target, &["ai"], AI_KEYS),
        "fileAndEditor" => {
            copy_sftp_keys(source, target);
            copy_object_keys(source, target, &["ide"], IDE_KEYS);
        }
        "localTerminal" => {
            copy_object_keys(source, target, &["localTerminal"], LOCAL_TERMINAL_KEYS);
            if include_local_terminal_env_vars {
                copy_object_keys(source, target, &["localTerminal"], &["customEnvVars"]);
            }
        }
        "nativePreferences" => copy_root_keys(source, target, NATIVE_PREFERENCES_KEYS),
        _ => {}
    }
}

fn copy_sftp_keys(source: &Value, target: &mut Value) {
    copy_object_keys(source, target, &["sftp"], SFTP_KEYS);

    let Some(source_obj) = get_path(source, &["sftp"]).and_then(Value::as_object) else {
        return;
    };
    let Some(value) = source_obj
        .get("speedLimitKBps")
        .or_else(|| source_obj.get("speedLimitKbps"))
    else {
        return;
    };

    // Older native settings may still contain serde's plain camelCase acronym.
    // Sectioned snapshots stay on Tauri's KBps spelling.
    ensure_object_path(target, &["sftp"]).insert("speedLimitKBps".to_string(), value.clone());
}

fn copy_object_keys(source: &Value, target: &mut Value, path: &[&str], keys: &[&str]) {
    let Some(source_obj) = get_path(source, path).and_then(Value::as_object) else {
        return;
    };
    let target_obj = ensure_object_path(target, path);
    for key in keys {
        if let Some(value) = source_obj.get(*key) {
            target_obj.insert((*key).to_string(), value.clone());
        }
    }
}

fn copy_root_keys(source: &Value, target: &mut Value, keys: &[&str]) {
    let Some(source_obj) = source.as_object() else {
        return;
    };
    let target_obj = target
        .as_object_mut()
        .expect("settings root must be an object");
    for key in keys {
        if let Some(value) = source_obj.get(*key) {
            target_obj.insert((*key).to_string(), value.clone());
        }
    }
}

fn get_path<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for segment in path {
        current = current.get(*segment)?;
    }
    Some(current)
}

fn ensure_object_path<'a>(value: &'a mut Value, path: &[&str]) -> &'a mut Map<String, Value> {
    let mut current = value;
    for segment in path {
        if !current.get(*segment).is_some_and(Value::is_object) {
            current
                .as_object_mut()
                .expect("settings root must be an object")
                .insert((*segment).to_string(), Value::Object(Map::new()));
        }
        current = current
            .as_object_mut()
            .expect("settings root must be an object")
            .get_mut(*segment)
            .expect("path segment was just inserted");
    }
    current
        .as_object_mut()
        .expect("path target must be an object")
}

#[cfg(test)]
mod tests {
    #[test]
    fn note_split_preferences_persist_locally_and_never_enter_snapshots() {
        use crate::{KnowledgeEditorMode, SettingsStore};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let mut store = SettingsStore::load_from_path(&path).unwrap();
        store.settings_mut().window_ui.knowledge_editor.mode = KnowledgeEditorMode::Split;
        store.settings_mut().window_ui.knowledge_editor.source_ratio = 0.65;
        store.save().unwrap();
        let reloaded = SettingsStore::load_from_path(path).unwrap();
        assert_eq!(
            reloaded.settings().window_ui.knowledge_editor.mode,
            KnowledgeEditorMode::Split
        );
        assert_eq!(
            reloaded.settings().window_ui.knowledge_editor.source_ratio,
            0.65
        );
        let sections = super::ALL_OXIDE_SETTINGS_SECTIONS
            .iter()
            .map(|s| s.to_string())
            .collect();
        let exported =
            super::export_oxide_settings_snapshot_json(reloaded.settings(), Some(&sections), false)
                .unwrap();
        let mut snapshot: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert!(snapshot["settings"].get("windowUI").is_none());
        snapshot["settings"]["windowUI"] =
            serde_json::json!({"knowledgeEditor":{"mode":"source", "sourceRatio":0.25}});
        let imported = super::merge_oxide_settings_snapshot(
            reloaded.settings(),
            &snapshot.to_string(),
            Some(&sections),
        )
        .unwrap();
        assert_eq!(
            imported.window_ui.knowledge_editor.mode,
            KnowledgeEditorMode::Split
        );
        assert_eq!(imported.window_ui.knowledge_editor.source_ratio, 0.65);
    }
    use super::*;
    use crate::{ConnectionPoolSettings, Language, PersistedSettings};

    #[test]
    fn host_tools_device_overrides_survive_reload_and_stay_out_of_native_preferences() {
        use crate::{HostToolChange, HostToolId, SettingsStore};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let mut store = SettingsStore::load_from_path(&path).unwrap();
        store
            .settings_mut()
            .local_host_tools
            .set(HostToolId::Gpu, HostToolChange::Enabled(Some(false)))
            .unwrap();
        store
            .settings_mut()
            .host_tools
            .monitor_sampling_interval_secs = 30;
        store.save().unwrap();
        let reloaded = SettingsStore::load_from_path(path).unwrap();
        let settings = reloaded.settings();
        assert_eq!(
            settings.local_host_tools.get(HostToolId::Gpu).enabled,
            Some(false)
        );
        let selected = HashSet::from(["nativePreferences".to_owned()]);
        let json = export_oxide_settings_snapshot_json(settings, Some(&selected), false).unwrap();
        let mut snapshot: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            snapshot["settings"]["hostTools"]["monitorSamplingIntervalSecs"],
            30
        );
        assert!(snapshot["settings"].get("localHostTools").is_none());
        snapshot["settings"]["localHostTools"] = serde_json::json!({});
        snapshot["settings"]["hostTools"]["monitorSamplingIntervalSecs"] = 15.into();
        let merged = merge_oxide_settings_snapshot(settings, &snapshot.to_string(), None).unwrap();
        assert_eq!(merged.host_tools.monitor_sampling_interval_secs, 15);
        assert_eq!(
            merged.local_host_tools.get(HostToolId::Gpu).enabled,
            Some(false)
        );
    }

    #[test]
    fn connections_snapshot_preserves_legacy_idle_timeout_and_optional_retention() {
        let mut settings = PersistedSettings::default();
        settings.sidebar_ui.closed_session_retention_secs = 60;
        settings.connection_pool.idle_timeout_secs =
            ConnectionPoolSettings::DISCONNECT_IMMEDIATELY_SECS;
        let sections = HashSet::from(["connections".to_owned()]);
        let exported =
            export_oxide_settings_snapshot_json(&settings, Some(&sections), false).unwrap();
        let doc: Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(
            doc.pointer("/settings/sidebarUI/closedSessionRetentionSecs"),
            Some(&json!(60))
        );
        let restored =
            merge_oxide_settings_snapshot(&PersistedSettings::default(), &exported, None).unwrap();
        assert_eq!(restored.sidebar_ui.closed_session_retention_secs, 60);
        assert_eq!(
            restored.connection_pool.idle_timeout(),
            Some(std::time::Duration::ZERO)
        );
        let old = r#"{"connectionPool":{"idleTimeoutSecs":0}}"#;
        let imported = merge_oxide_settings_snapshot(&settings, old, Some(&sections)).unwrap();
        assert_eq!(imported.connection_pool.idle_timeout(), None);
        assert_eq!(imported.sidebar_ui.closed_session_retention_secs, 60);
    }

    #[test]
    fn theme_snapshot_preserves_independent_choices_and_section_boundaries() {
        let mut settings = PersistedSettings::default();
        settings.appearance.theme = "github-dark".into();
        settings.terminal.theme = "monokai".into();
        let snapshot = export_oxide_settings_snapshot_json(&settings, None, false).unwrap();
        let value: Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(
            value.pointer("/settings/appearance/theme"),
            Some(&json!("github-dark"))
        );
        assert_eq!(
            value.pointer("/settings/terminal/theme"),
            Some(&json!("monokai"))
        );
        for (section, application, terminal) in [
            ("appearance", "github-dark", "default"),
            ("terminalAppearance", "default", "monokai"),
        ] {
            let selected = HashSet::from([section.to_string()]);
            let restored = merge_oxide_settings_snapshot(
                &PersistedSettings::default(),
                &snapshot,
                Some(&selected),
            )
            .unwrap();
            assert_eq!(restored.appearance.theme, application, "{section}");
            assert_eq!(restored.terminal.theme, terminal, "{section}");
        }

        let mut current = PersistedSettings::default();
        current.appearance.theme = "solarized-light".into();
        current.terminal.font_size = 19;
        // Released backups stored one shared theme, including in sectioned exports.
        let legacy_settings = json!({"terminal": {"theme": "monokai"}});
        for legacy in [
            legacy_settings.clone(),
            json!({
                "format": OXIDE_SETTINGS_FORMAT,
                "sectionIds": ["appearance", "terminalAppearance"],
                "settings": legacy_settings,
            }),
        ] {
            for (sections, application, terminal) in [
                (None, "monokai", "monokai"),
                (Some(vec!["appearance"]), "monokai", "default"),
                (
                    Some(vec!["terminalAppearance"]),
                    "solarized-light",
                    "monokai",
                ),
                (Some(vec!["general"]), "solarized-light", "default"),
            ] {
                let selected = sections.map(|sections| {
                    sections
                        .into_iter()
                        .map(str::to_string)
                        .collect::<HashSet<_>>()
                });
                let restored =
                    merge_oxide_settings_snapshot(&current, &legacy.to_string(), selected.as_ref())
                        .unwrap();
                assert_eq!(
                    restored.appearance.theme, application,
                    "{legacy}: {selected:?}"
                );
                assert_eq!(restored.terminal.theme, terminal, "{legacy}: {selected:?}");
                assert_eq!(restored.terminal.font_size, 19);
            }
        }
    }

    #[test]
    fn merge_sectioned_snapshot_applies_only_selected_sections() {
        let current = PersistedSettings::default();
        let snapshot = json!({
            "format": OXIDE_SETTINGS_FORMAT,
            "version": OXIDE_SETTINGS_VERSION,
            "sectionIds": ["general", "terminalAppearance", "terminalBehavior", "ai"],
            "settings": {
                "general": { "language": "en" },
                "terminal": {
                    "fontSize": 18,
                    "highlightTabOnNewOutput": false,
                    "commandMarks": {
                        "enabled": false, "foldingEnabled": true, "showHoverActions": false,
                        "userInputObserved": true, "heuristicDetection": true
                    },
                    "applicationMouseFirst": false,
                    "terminalDropFallback": "zmodem",
                    "xmodemBlockSize": "1024"
                },
                "ai": { "enabled": true, "enabledConfirmed": true }
            }
        });
        let selected = ["general", "terminalBehavior", "ai"]
            .into_iter()
            .map(str::to_string)
            .collect::<HashSet<_>>();

        let mut merged =
            merge_oxide_settings_snapshot(&current, &snapshot.to_string(), Some(&selected))
                .expect("merge");

        let marks = &mut merged.terminal.command_marks;
        assert!(!marks.enabled && marks.folding_enabled && !marks.show_hover_actions);
        assert!(marks.user_input_observed && marks.heuristic_detection);
        assert!(!marks.auto_detect_command_boundaries);
        marks.auto_detect_command_boundaries = true;
        assert_eq!(merged.general.language, Language::En);
        assert_eq!(merged.terminal.font_size, current.terminal.font_size);
        assert!(!merged.terminal.highlight_tab_on_new_output);
        assert!(!merged.terminal.application_mouse_first);
        assert_eq!(
            merged.terminal.terminal_drop_fallback,
            crate::TerminalDropFallback::Zmodem
        );
        assert_eq!(
            merged.terminal.xmodem_block_size,
            crate::XmodemBlockSize::Bytes1024
        );
        let exported =
            export_oxide_settings_snapshot_json(&merged, Some(&selected), false).unwrap();
        let imported = merge_oxide_settings_snapshot(&current, &exported, Some(&selected)).unwrap();
        assert_eq!(
            imported.terminal.command_marks,
            merged.terminal.command_marks
        );
        let exported: Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(
            exported["settings"]["terminal"]["terminalDropFallback"],
            "zmodem"
        );
        assert_eq!(exported["settings"]["terminal"]["xmodemBlockSize"], "1024");
        assert_eq!(
            exported["settings"]["terminal"]["applicationMouseFirst"],
            false
        );
        assert!(merged.ai.enabled);
    }

    #[test]
    fn retired_ai_size_controls_are_ignored_without_losing_sources_or_model_windows() {
        let mut source = PersistedSettings::default().to_value();
        source["ai"]["contextMaxChars"] = json!(8000);
        source["ai"]["contextVisibleLines"] = json!(50);
        source["ai"]["modelMaxResponseTokens"] = json!({"provider":{"model":256}});
        source["ai"]["contextSources"] = json!({"ide":false,"sftp":true});
        source["ai"]["userContextWindows"] = json!({"provider":{"model":128000}});
        let loaded: PersistedSettings = serde_json::from_value(source).unwrap();
        let exported = export_oxide_settings_snapshot_json(
            &loaded,
            Some(&HashSet::from(["ai".into()])),
            false,
        )
        .unwrap();
        let restored =
            merge_oxide_settings_snapshot(&PersistedSettings::default(), &exported, None).unwrap();
        let ai = &restored.to_value()["ai"];
        for retired in [
            "contextMaxChars",
            "contextVisibleLines",
            "modelMaxResponseTokens",
        ] {
            assert_eq!(ai.get(retired), None);
        }
        assert_eq!(ai["contextSources"], json!({"ide":false,"sftp":true}));
        assert_eq!(
            ai["userContextWindows"],
            json!({"provider":{"model":128000}})
        );
    }

    #[test]
    fn importing_local_terminal_settings_keeps_this_devices_shell_paths() {
        let mut current = PersistedSettings::default();
        current
            .local_terminal
            .shell_paths
            .insert("zsh".into(), "/this-device/bin/zsh".into());
        let imported = merge_oxide_settings_snapshot(
            &current,
            &json!({
                "format": OXIDE_SETTINGS_FORMAT,
                "version": OXIDE_SETTINGS_VERSION,
                "sectionIds": ["localTerminal"],
                "settings": {"localTerminal": {
                    "defaultShellId": "zsh",
                    "shellPaths": {"zsh": "/other-device/bin/zsh", "bash": "/other-device/bin/bash"}
                }}
            })
            .to_string(),
            None,
        )
        .unwrap();
        assert_eq!(
            imported.local_terminal.default_shell_id.as_deref(),
            Some("zsh")
        );
        assert_eq!(
            imported.local_terminal.shell_paths,
            std::collections::BTreeMap::from([("zsh".into(), "/this-device/bin/zsh".into())])
        );
    }

    #[test]
    fn export_selected_extended_sections() {
        let mut settings = PersistedSettings::default();
        settings.ai.enabled = true;
        settings.ai.providers = vec![
            json!({"id":"responses-provider","type":"openai_compatible","apiProtocol":"responses","baseUrl":"https://example.test/v1","models":["model"]}),
            json!({"id":"grok-provider","type":"xai","apiProtocol":"responses","baseUrl":"https://api.x.ai/v1","models":["grok-4.6"]}),
        ];
        settings.settings_navigation.groups = vec![vec!["terminal".to_string()]];
        settings.network.upstream_proxy = Some(
            serde_json::from_value(json!({
                "protocol": "socks5",
                "host": "proxy.test",
                "port": 1080,
                "auth": {
                    "type": "password",
                    "username": "user",
                    "keychain_id": "device-secret-reference"
                }
            }))
            .expect("proxy settings"),
        );
        settings.local_terminal.default_cwd = Some("/tmp".to_string());
        settings
            .local_terminal
            .shell_paths
            .insert("zsh".into(), "/device-a/bin/zsh".into());
        settings
            .local_terminal
            .custom_env_vars
            .insert("FOO".to_string(), Value::String("bar".to_string()));
        let selected = ["network", "ai", "localTerminal", "nativePreferences"]
            .into_iter()
            .map(str::to_string)
            .collect::<HashSet<_>>();

        let exported =
            export_oxide_settings_snapshot_json(&settings, Some(&selected), false).expect("export");
        let parsed: Value = serde_json::from_str(&exported).expect("json");
        assert!(!exported.contains("device-secret-reference"));
        assert!(
            parsed["settings"]["localTerminal"]
                .get("shellPaths")
                .is_none()
        );
        assert_eq!(
            parsed["settings"]["network"]["upstreamProxy"]["host"],
            "proxy.test"
        );
        let restored = merge_oxide_settings_snapshot(
            &PersistedSettings::default(),
            &exported,
            Some(&selected),
        )
        .unwrap();
        assert_eq!(
            restored.ai.providers,
            vec![
                json!({"id":"responses-provider","type":"openai_compatible","apiProtocol":"responses","baseUrl":"https://example.test/v1","models":["model"]}),
                json!({"id":"grok-provider","type":"xai","apiProtocol":"responses","baseUrl":"https://api.x.ai/v1","models":["grok-4.6"]})
            ]
        );
        let section_ids = parsed["sectionIds"]
            .as_array()
            .expect("section ids")
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();

        assert_eq!(
            section_ids,
            vec!["network", "ai", "localTerminal", "nativePreferences"]
        );
        assert!(parsed["settings"].get("ai").is_some());
        assert!(parsed["settings"]["ai"].get("acpAgents").is_some());
        assert!(parsed["settings"]["ai"].get("activeBackend").is_some());
        assert_eq!(
            parsed["settings"]["localTerminal"]["defaultCwd"].as_str(),
            Some("/tmp")
        );
        assert!(parsed["settings"].get("keybindings").is_some());
        assert!(parsed["settings"].get("customThemes").is_some());
        assert!(parsed["settings"].get("experimental").is_some());
        assert!(parsed["settings"].get("newConnection").is_some());
        assert!(parsed["settings"].get("hostTools").is_some());
        assert_eq!(
            parsed["settings"]["settingsNavigation"]["groups"][0][0],
            Value::String("terminal".to_string())
        );
        assert!(
            parsed["settings"]["localTerminal"]
                .get("customEnvVars")
                .is_none()
        );

        let exported_with_env =
            export_oxide_settings_snapshot_json(&settings, Some(&selected), true).expect("export");
        let parsed_with_env: Value = serde_json::from_str(&exported_with_env).expect("json");
        assert_eq!(
            parsed_with_env["settings"]["localTerminal"]["customEnvVars"]["FOO"].as_str(),
            Some("bar")
        );
    }
}
