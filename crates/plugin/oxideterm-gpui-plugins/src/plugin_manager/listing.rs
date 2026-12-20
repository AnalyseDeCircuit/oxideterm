// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{plugin_entity, plugin_runtime};
use gpui::{Rgba, rgba};
use oxideterm_gpui_ui::StatusTone;
use oxideterm_i18n::I18n;
pub fn normalized_optional_string(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

pub use plugin_host::catalog_browser::{
    entry_matches as native_plugin_marketplace_entry_matches,
    filter_tags as native_plugin_filter_tags, tag_matches as native_plugin_tag_matches,
};

pub fn sort_plugin_marketplace_entries(
    entries: &mut [plugin_host::NativePluginRegistryEntry],
    sort: oxideterm_settings::PluginMarketplaceSort,
) {
    plugin_host::catalog_browser::sort_entries(entries, |entry| match sort {
        oxideterm_settings::PluginMarketplaceSort::Name => None,
        oxideterm_settings::PluginMarketplaceSort::RecentUpdates => {
            entry.latest_release_at.as_deref()
        }
        oxideterm_settings::PluginMarketplaceSort::NewestListings => entry.listed_at.as_deref(),
    });
}

pub fn native_plugin_tags_for_id<'a>(
    id: &str,
    entries: &'a [plugin_host::NativePluginRegistryEntry],
    registry: &'a plugin_host::NativePluginRegistry,
) -> &'a [String] {
    entries
        .iter()
        .find(|entry| entry.id == id)
        .map(|entry| entry.tags.as_deref().unwrap_or_default())
        .unwrap_or_else(|| registry.catalog_tags(id))
}

pub fn native_plugin_marketplace_entry_visible(
    entry: &plugin_host::NativePluginRegistryEntry,
    query: &str,
    tag: Option<&str>,
    updates_only: bool,
    installed_version: Option<&str>,
) -> bool {
    native_plugin_marketplace_entry_matches(entry, query)
        && native_plugin_tag_matches(entry.tags.as_deref().unwrap_or_default(), tag)
        && (!updates_only
            || installed_version.is_some_and(|version| {
                plugin_host::NativePluginRegistry::select_registry_release(entry).is_some_and(
                    |entry| {
                        plugin_host::NativePluginRegistry::registry_entry_is_update(&entry, version)
                    },
                )
            }))
}

pub fn native_plugin_safe_https_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    (parsed.scheme() == "https" && parsed.username().is_empty() && parsed.password().is_none())
        .then(|| url.to_string())
}

pub fn format_local_archive_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn native_plugin_package_document_url(
    root: &std::path::Path,
    names: &[&str],
) -> Option<String> {
    let root = root.canonicalize().ok()?;
    names.iter().find_map(|name| {
        let document = root.join(name).canonicalize().ok()?;
        // A locally edited package must not point the document link outside its installation.
        if !document.starts_with(&root) {
            return None;
        }
        url::Url::from_file_path(document)
            .ok()
            .map(|url| url.to_string())
    })
}

pub fn native_plugin_contribution_labels(
    i18n: &I18n,
    manifest: &plugin_host::NativePluginManifest,
) -> Vec<String> {
    let Some(contributes) = manifest.contributes.as_ref() else {
        return Vec::new();
    };

    let mut labels = Vec::new();
    if let Some(tabs) = &contributes.tabs
        && !tabs.is_empty()
    {
        labels.push(
            i18n.t("plugin.contrib_tabs")
                .replace("{{count}}", &tabs.len().to_string()),
        );
    }
    if let Some(sidebar_panels) = &contributes.sidebar_panels
        && !sidebar_panels.is_empty()
    {
        labels.push(
            i18n.t("plugin.contrib_sidebar_panels")
                .replace("{{count}}", &sidebar_panels.len().to_string()),
        );
    }
    if let Some(settings) = &contributes.settings
        && !settings.is_empty()
    {
        labels.push(
            i18n.t("plugin.contrib_settings")
                .replace("{{count}}", &settings.len().to_string()),
        );
    }
    if let Some(terminal_hooks) = &contributes.terminal_hooks {
        if terminal_hooks.input_interceptor == Some(true) {
            labels.push(i18n.t("plugin.contrib_input_interceptor"));
        }
        if terminal_hooks.output_processor == Some(true) {
            labels.push(i18n.t("plugin.contrib_output_processor"));
        }
        if let Some(shortcuts) = &terminal_hooks.shortcuts
            && !shortcuts.is_empty()
        {
            labels.push(
                i18n.t("plugin.contrib_shortcuts")
                    .replace("{{count}}", &shortcuts.len().to_string()),
            );
        }
    }
    if let Some(connection_hooks) = &contributes.connection_hooks
        && !connection_hooks.is_empty()
    {
        labels.push(
            i18n.t("plugin.contrib_connection_hooks")
                .replace("{{count}}", &connection_hooks.len().to_string()),
        );
    }
    labels
}

#[derive(Debug, PartialEq, Eq)]
pub struct NativePluginPermissionDetails {
    pub capabilities: Vec<String>,
    pub requires_review: bool,
}

pub fn native_plugin_permission_details(
    plugin: &plugin_host::NativePluginInfo,
) -> NativePluginPermissionDetails {
    // Discovery validates permission declarations, so an error here reflects an
    // already surfaced invalid manifest and must not invent a partial grant list.
    let capabilities =
        plugin_host::native_plugin_requested_capabilities(&plugin.manifest, &plugin.runtime_plan)
            .unwrap_or_default();
    let requires_review = plugin_host::native_plugin_requires_permission_review(
        &plugin.manifest,
        &plugin.runtime_plan,
        &plugin.config,
    );
    NativePluginPermissionDetails {
        capabilities,
        requires_review,
    }
}

pub fn native_plugin_status_badge(
    i18n: &I18n,
    plugin: &plugin_host::NativePluginInfo,
) -> (String, StatusTone) {
    if plugin_host::validate_native_plugin_host(&plugin.manifest).is_err() {
        return (
            i18n.t("plugin.marketplace_incompatible"),
            StatusTone::Warning,
        );
    }
    match plugin.state {
        plugin_host::NativePluginState::Active
        | plugin_host::NativePluginState::ReadyManifestOnly
        | plugin_host::NativePluginState::ReadyWasm
        | plugin_host::NativePluginState::ReadyProcess => {
            (i18n.t("plugin.status.active"), StatusTone::Success)
        }
        plugin_host::NativePluginState::Loading => {
            (i18n.t("plugin.status.loading"), StatusTone::Warning)
        }
        plugin_host::NativePluginState::Error | plugin_host::NativePluginState::AutoDisabled => {
            (i18n.t("plugin.status.error"), StatusTone::Error)
        }
        plugin_host::NativePluginState::Disabled => {
            (i18n.t("plugin.status.disabled"), StatusTone::Warning)
        }
        plugin_host::NativePluginState::UnsupportedLegacyJs => {
            (i18n.t("plugin.status.inactive"), StatusTone::Warning)
        }
        plugin_host::NativePluginState::Discovered => {
            (i18n.t("plugin.status.inactive"), StatusTone::Neutral)
        }
    }
}

pub fn native_plugin_visible_error(
    i18n: &I18n,
    plugin: &plugin_host::NativePluginInfo,
) -> Option<String> {
    if plugin_host::validate_native_plugin_host(&plugin.manifest).is_err() {
        let requirement = plugin
            .manifest
            .engines
            .as_ref()
            .and_then(|engines| engines.oxideterm.as_deref())
            .unwrap_or_default();
        return Some(
            i18n.t("plugin.host_version_incompatible")
                .replace("{{requirement}}", requirement)
                .replace("{{current}}", oxideterm_environment::app_version()),
        );
    }
    if !matches!(
        plugin.state,
        plugin_host::NativePluginState::Error | plugin_host::NativePluginState::AutoDisabled
    ) {
        return None;
    }
    let Some(error) = plugin.config.last_error.as_deref() else {
        return Some(i18n.t("plugin.load_failed_default"));
    };
    if plugin_host::native_plugin_error_has_code(
        error,
        plugin_runtime::WASM_RUNTIME_UNAVAILABLE_CODE,
    ) {
        return Some(i18n.t("plugin.wasm_runtime_unavailable"));
    }
    if error == plugin_entity::NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC {
        return Some(i18n.t("plugin.runtime_failure"));
    }
    Some(error.to_string())
}

pub fn native_plugin_diagnostic_message(i18n: &I18n, message: &str) -> String {
    if plugin_host::native_plugin_error_has_code(
        message,
        plugin_runtime::WASM_RUNTIME_UNAVAILABLE_CODE,
    ) {
        return i18n.t("plugin.wasm_runtime_unavailable");
    }
    if message == plugin_entity::NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC {
        return i18n.t("plugin.runtime_failure");
    }
    message.to_string()
}

pub fn native_plugin_diagnostic_is_visible(
    diagnostic: &plugin_host::NativePluginDiagnostic,
    dismissed: &HashSet<NativePluginDiagnosticKey>,
) -> bool {
    !dismissed.contains(&NativePluginDiagnosticKey::from(diagnostic))
}

pub fn plugin_manager_theme_alpha(color: u32, alpha: u32) -> Rgba {
    rgba((color << 8) | alpha)
}

pub fn plugin_manager_palette_alpha(color: u32, alpha: u32) -> Rgba {
    rgba((color << 8) | alpha)
}
