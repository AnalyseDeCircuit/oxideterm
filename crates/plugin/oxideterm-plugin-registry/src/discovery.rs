// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native plugin discovery, manifest loading, and config persistence.

use super::*;

pub(crate) fn discover_native_plugins_in_dir(
    plugins_dir: &Path,
    config: &NativePluginGlobalConfig,
) -> (Vec<NativePluginInfo>, Vec<NativePluginDiagnostic>) {
    let mut diagnostics = Vec::new();
    if let Err(error) = recover_interrupted_install(plugins_dir) {
        diagnostics.push(native_plugin_diagnostic(
            plugins_dir,
            None,
            format!("Cannot recover plugin installation: {error}"),
        ));
    }
    let entries = match fs::read_dir(plugins_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Vec::new(), Vec::new());
        }
        Err(error) => {
            return (
                Vec::new(),
                vec![NativePluginDiagnostic {
                    plugin_dir: plugins_dir.to_path_buf(),
                    plugin_id: None,
                    message: format!("Cannot read plugin directory: {error}"),
                }],
            );
        }
    };

    let mut plugins = Vec::new();
    for entry in entries.flatten() {
        let plugin_dir = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') || !plugin_dir.is_dir() {
            continue;
        }
        match load_native_plugin_manifest(&plugin_dir, config) {
            Ok((info, warnings)) => {
                diagnostics.extend(warnings.into_iter().map(|warning| {
                    native_plugin_diagnostic(&plugin_dir, Some(info.manifest.id.clone()), warning)
                }));
                plugins.push(info);
            }
            Err(diagnostic) => diagnostics.push(diagnostic),
        }
    }
    // Runtime state and contributions are keyed by ID. The managed installation
    // must win over manual copies so an update cannot activate both versions.
    plugins.sort_by(|left, right| {
        left.manifest.id.cmp(&right.manifest.id).then_with(|| {
            let left_managed = left.install_dir == plugins_dir.join(&left.manifest.id);
            let right_managed = right.install_dir == plugins_dir.join(&right.manifest.id);
            right_managed.cmp(&left_managed).then_with(|| {
                if native_plugin_version_is_newer(&left.manifest.version, &right.manifest.version) {
                    std::cmp::Ordering::Less
                } else if native_plugin_version_is_newer(
                    &right.manifest.version,
                    &left.manifest.version,
                ) {
                    std::cmp::Ordering::Greater
                } else {
                    left.install_dir.cmp(&right.install_dir)
                }
            })
        })
    });
    plugins.dedup_by(|duplicate, selected| {
        if duplicate.manifest.id != selected.manifest.id {
            return false;
        }
        diagnostics.push(native_plugin_diagnostic(
            &duplicate.install_dir,
            Some(duplicate.manifest.id.clone()),
            format!(
                "Duplicate plugin installation ignored; using {} ({})",
                selected.install_dir.display(),
                selected.manifest.version
            ),
        ));
        true
    });
    plugins.sort_by(|left, right| {
        left.manifest
            .name
            .cmp(&right.manifest.name)
            .then_with(|| left.manifest.id.cmp(&right.manifest.id))
    });
    diagnostics.sort_by(|left, right| left.plugin_dir.cmp(&right.plugin_dir));
    (plugins, diagnostics)
}

pub(crate) fn load_native_plugin_manifest(
    plugin_dir: &Path,
    config: &NativePluginGlobalConfig,
) -> Result<(NativePluginInfo, Vec<String>), NativePluginDiagnostic> {
    let manifest_path = plugin_dir.join(PLUGIN_MANIFEST_FILENAME);
    let manifest_text = fs::read_to_string(&manifest_path).map_err(|error| {
        native_plugin_diagnostic(
            plugin_dir,
            None,
            format!("Cannot read plugin.json: {error}"),
        )
    })?;
    let (manifest, warnings) = discovery_providers::parse_manifest(&manifest_text, plugin_dir)
        .map_err(|error| native_plugin_diagnostic(plugin_dir, None, error))?;
    validate_native_plugin_manifest(&manifest)
        .map_err(|error| native_plugin_diagnostic(plugin_dir, Some(manifest.id.clone()), error))?;
    let runtime_plan = native_runtime_plan_for_manifest(&manifest)
        .map_err(|error| native_plugin_diagnostic(plugin_dir, Some(manifest.id.clone()), error))?;
    validate_runtime_entry_exists(plugin_dir, &runtime_plan)
        .map_err(|error| native_plugin_diagnostic(plugin_dir, Some(manifest.id.clone()), error))?;
    let mut config_entry = config
        .plugins
        .get(&manifest.id)
        .cloned()
        .unwrap_or_else(NativePluginConfigEntry::default);
    let state = native_plugin_state_for_manifest(&manifest, &runtime_plan, &config_entry);
    if let Err(error) = validate_native_plugin_host(&manifest) {
        config_entry.last_error = Some(error);
    }
    Ok((
        NativePluginInfo {
            manifest,
            install_dir: plugin_dir.to_path_buf(),
            runtime_plan,
            state,
            config: config_entry,
        },
        warnings,
    ))
}

pub(crate) fn native_plugin_diagnostic(
    plugin_dir: &Path,
    plugin_id: Option<String>,
    message: String,
) -> NativePluginDiagnostic {
    NativePluginDiagnostic {
        plugin_dir: plugin_dir.to_path_buf(),
        plugin_id,
        message,
    }
}

pub fn load_native_plugin_config(config_path: &Path) -> NativePluginGlobalConfig {
    let Ok(contents) = fs::read_to_string(config_path) else {
        return NativePluginGlobalConfig::default();
    };
    if contents.trim().is_empty() {
        return NativePluginGlobalConfig::default();
    }
    match serde_json::from_str::<NativePluginGlobalConfig>(&contents) {
        Ok(config) => config,
        Err(_) => {
            quarantine_corrupt_native_plugin_config(config_path);
            NativePluginGlobalConfig::default()
        }
    }
}

pub fn save_native_plugin_config(
    config_path: &Path,
    config: &NativePluginGlobalConfig,
) -> Result<(), String> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let json = serde_json::to_vec_pretty(config).map_err(|error| error.to_string())?;
    fs::write(config_path, json).map_err(|error| error.to_string())
}
