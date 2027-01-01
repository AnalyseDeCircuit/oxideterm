// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Manifest, runtime metadata, and contribution validation rules.

use super::*;
use std::collections::HashSet;

const NATIVE_PLUGIN_MAX_HOST_MONITORS: usize = 16;
const NATIVE_PLUGIN_MAX_HOST_MONITOR_COMMAND_BYTES: usize = 16 * 1024;
const NATIVE_PLUGIN_MIN_HOST_MONITOR_OUTPUT_BYTES: usize = 1024;
const NATIVE_PLUGIN_MAX_HOST_MONITOR_OUTPUT_BYTES: usize = 1024 * 1024;
const NATIVE_PLUGIN_MAX_HOST_MONITOR_TIMEOUT_SECONDS: u64 = 30;
const NATIVE_PLUGIN_MAX_HOST_MONITOR_ROWS: usize = 2_000;
const NATIVE_PLUGIN_MAX_HOST_MONITOR_COLUMNS: usize = 64;
const NATIVE_PLUGIN_MAX_ACTIVITY_BAR_ITEMS: usize = 16;
const NATIVE_PLUGIN_DECLARATIVE_UI_COMPONENT_VERSION: u8 = 1;
const DATA_GRID_KINDS: &[&str] = &["dataGrid", "data-grid"];
// Guardrails prevent OOM and stack overflow without constraining realistic workbenches.
const NATIVE_PLUGIN_MAX_DECLARATIVE_UI_DEPTH: usize = 32;
const NATIVE_PLUGIN_MAX_DECLARATIVE_UI_CONTROLS: usize = 4_096;
const NATIVE_PLUGIN_MAX_DECLARATIVE_UI_CHILDREN: usize = 512;
const NATIVE_PLUGIN_MAX_DECLARATIVE_UI_OPTIONS: usize = 4_096;
const NATIVE_PLUGIN_MAX_DECLARATIVE_UI_ROWS: usize = 50_000;
const NATIVE_PLUGIN_MAX_DECLARATIVE_UI_COLUMNS: usize = 256;
const NATIVE_PLUGIN_MAX_DECLARATIVE_UI_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn validate_native_plugin_manifest(
    manifest: &NativePluginManifest,
) -> Result<(), String> {
    validate_native_plugin_id(&manifest.id)?;
    validate_manifest_text_field("name", &manifest.name)?;
    validate_manifest_text_field("version", &manifest.version)?;
    if let Some(main) = &manifest.main {
        validate_plugin_relative_path(main)?;
    }
    if let Some(runtime) = &manifest.runtime {
        validate_plugin_relative_path(&runtime.entry)?;
    }
    if let Some(assets) = &manifest.assets {
        validate_plugin_relative_path(assets)?;
    }
    if let Some(styles) = &manifest.styles {
        for style_path in styles {
            validate_plugin_relative_path(style_path)?;
        }
    }
    if let Some(locales) = &manifest.locales {
        validate_plugin_relative_path(locales)?;
    }
    // Permission declarations cover only sensitive data and side effects; safe
    // redacted host projections remain available without declarations.
    normalize_native_plugin_capabilities(&manifest.permissions.capabilities)?;
    let helper = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.helper.as_ref());
    let is_helper = manifest
        .runtime
        .as_ref()
        .is_some_and(|runtime| runtime.kind == NativePluginRuntimeKind::Helper);
    if is_helper != helper.is_some() {
        return Err("Helper runtime and protocol metadata must be declared together".into());
    }
    if let Some(definition) = helper {
        if definition.feature == "x11-server"
            && (!cfg!(all(
                windows,
                any(target_arch = "x86_64", target_arch = "aarch64")
            )) || manifest.id != NativePluginRegistry::VCXSRV_ID)
        {
            return Err("Unsupported X11 server provider or platform".into());
        }
        if !matches!(
            (
                definition.feature.as_str(),
                definition.protocol.as_str(),
                definition.protocol_version
            ),
            ("acp", "acp", 1)
                | ("remote-desktop", "oxideterm-remote-desktop", 1)
                | ("terminal-transport", "oxideterm-mosh", 1)
                | ("terminal-transport", "oxideterm-et", 1)
                | ("ssh-authentication", "oxideterm-security-key", 1)
                | ("x11-server", "vcxsrv", 1)
        ) {
            return Err("Unsupported helper feature, protocol or version".into());
        }
        let mut ordinary = manifest.contributes.clone().unwrap_or_default();
        ordinary.helper = None;
        if definition.feature == "remote-desktop" {
            ordinary.remote_desktop = None;
        }
        if definition.feature == "terminal-transport" && definition.protocol == "oxideterm-mosh" {
            ordinary.terminal_transport = None;
        }
        if ordinary != NativePluginContributes::default() {
            return Err("Helper processes cannot declare ordinary plugin contributions".into());
        }
        if manifest
            .engines
            .as_ref()
            .and_then(|engines| engines.oxideterm.as_ref())
            .is_none()
        {
            return Err("Helper plugins must declare a host version range".into());
        }
    }
    let runtime_plan = native_runtime_plan_for_manifest(manifest)?;
    if let Some(connections) = manifest
        .contributes
        .as_ref()
        .and_then(|c| c.connections.as_ref())
    {
        if connections.is_empty()
            || !matches!(runtime_plan, NativePluginRuntimePlan::Process { .. })
        {
            return Err(
                "Connection providers require a process runtime and at least one connection type"
                    .into(),
            );
        }
        if manifest
            .engines
            .as_ref()
            .and_then(|e| e.oxideterm.as_deref())
            .is_none()
        {
            return Err("Connection providers must declare a host version range".into());
        }
        let capabilities =
            normalize_native_plugin_capabilities(&manifest.permissions.capabilities)?;
        if !capabilities.iter().any(|c| c == "ui.write") {
            return Err("Connection providers require ui.write".into());
        }
        fn has_password(controls: &[NativePluginDeclarativeUiControl]) -> bool {
            controls
                .iter()
                .any(|c| c.kind == "password" || has_password(&c.children))
        }
        if connections.iter().any(|c| {
            has_password(&c.form.controls)
                || c.form.sections.iter().any(|s| has_password(&s.controls))
        }) && !capabilities.iter().any(|c| c == "credentials.raw.read")
        {
            return Err("Connection password fields require credentials.raw.read".into());
        }
    }
    if let Some(backgrounds) = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.backgrounds.as_ref())
    {
        let mut ordinary = manifest.contributes.clone().unwrap_or_default();
        ordinary.backgrounds = None;
        if manifest.runtime.is_some()
            || manifest.main.is_some()
            || !manifest.permissions.capabilities.is_empty()
            || ordinary != NativePluginContributes::default()
            || backgrounds.is_empty()
            || manifest
                .engines
                .as_ref()
                .and_then(|engines| engines.oxideterm.as_deref())
                .is_none()
        {
            return Err("Background packs must contain only media declarations".into());
        }
        semver::Version::parse(&manifest.version)
            .map_err(|_| "Background pack version must be semantic")?;
        let mut names = HashSet::new();
        for background in backgrounds {
            validate_plugin_relative_path(background)?;
            let path = Path::new(background);
            if background.contains(['\\', ':'])
                || path
                    .components()
                    .any(|component| !matches!(component, std::path::Component::Normal(_)))
                || !oxideterm_settings::is_supported_background_image(path)
                || !names.insert(
                    path.file_name()
                        .map(|name| name.to_string_lossy().to_ascii_lowercase()),
                )
            {
                return Err("Background pack media must have supported, distinct filenames".into());
            }
        }
    }
    if let Some(remote_agents) = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.remote_agents.as_ref())
    {
        // Remote agent bundles carry Linux ELF payloads uploaded to SSH hosts
        // and must never declare local execution runtimes or capabilities.
        let mut ordinary = manifest.contributes.clone().unwrap_or_default();
        ordinary.remote_agents = None;
        let runtime_is_manifest_only = manifest
            .runtime
            .as_ref()
            .is_none_or(|runtime| runtime.kind == NativePluginRuntimeKind::ManifestOnly);
        if !runtime_is_manifest_only
            || manifest.main.is_some()
            || !manifest.permissions.capabilities.is_empty()
            || ordinary != NativePluginContributes::default()
            || remote_agents.compatibility_version == 0
            || remote_agents.targets.is_empty()
            || remote_agents.targets.len() > 16
            || manifest
                .engines
                .as_ref()
                .and_then(|engines| engines.oxideterm.as_deref())
                .is_none()
        {
            return Err(
                "Remote agent packs must be manifest-only and declare valid target binaries".into(),
            );
        }
        semver::Version::parse(&manifest.version)
            .map_err(|_| "Remote agent pack version must be semantic")?;
        for (target, binary) in &remote_agents.targets {
            if target.is_empty()
                || target.len() > 64
                || !target.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'_' | b'-')
                })
            {
                return Err(format!("Invalid remote agent target name: {target}"));
            }
            validate_plugin_relative_path(&binary.path)?;
            let path = Path::new(&binary.path);
            if binary.path.contains(['\\', ':'])
                || path
                    .components()
                    .any(|component| !matches!(component, std::path::Component::Normal(_)))
            {
                return Err("Remote agent binary path must stay inside the package".into());
            }
            if binary.sha256.len() != 64
                || !binary
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(format!(
                    "Remote agent binary for {target} requires a 64-character lowercase SHA-256"
                ));
            }
        }
    }
    let terminal = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.terminal_transport.as_ref());
    let is_terminal = runtime_plan
        .helper_entry("terminal-transport", "oxideterm-mosh", 1)
        .is_some();
    let is_legacy_terminal = manifest
        .runtime
        .as_ref()
        .is_some_and(|runtime| runtime.kind == NativePluginRuntimeKind::TerminalTransport);
    if (is_legacy_terminal && terminal.is_none()) || (terminal.is_some() && !is_terminal) {
        return Err("Terminal transport runtime and provider must be declared together".into());
    }
    if let Some(terminal) = terminal {
        if terminal.protocol != "mosh" || terminal.protocol_version != 1 {
            return Err("Unsupported terminal transport plugin protocol".into());
        }
        let mut ordinary = manifest.contributes.clone().unwrap_or_default();
        ordinary.terminal_transport = None;
        ordinary.helper = None;
        if ordinary != NativePluginContributes::default() {
            return Err("Terminal transports cannot declare ordinary plugin contributions".into());
        }
        if manifest
            .engines
            .as_ref()
            .and_then(|value| value.oxideterm.as_deref())
            .is_none()
        {
            return Err("Terminal transport plugins must declare a host version range".into());
        }
    }
    let desktop = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.remote_desktop.as_ref());
    let is_desktop = runtime_plan
        .helper_entry(
            "remote-desktop",
            "oxideterm-remote-desktop",
            oxideterm_remote_desktop::REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION,
        )
        .is_some();
    if is_desktop != desktop.is_some() {
        return Err("Remote desktop runtime and provider must be declared together".into());
    }
    if let Some(desktop) = desktop {
        if desktop.protocol_version
            != oxideterm_remote_desktop::REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION
        {
            return Err("Unsupported remote desktop plugin protocol version".into());
        }
        let mut ordinary = manifest.contributes.clone().unwrap_or_default();
        ordinary.remote_desktop = None;
        ordinary.helper = None;
        if ordinary != NativePluginContributes::default() {
            return Err(
                "Remote desktop providers cannot declare ordinary plugin contributions".into(),
            );
        }
        if manifest
            .engines
            .as_ref()
            .and_then(|value| value.oxideterm.as_deref())
            .is_none()
        {
            return Err("Remote desktop plugins must declare a host version range".into());
        }
    }
    if runtime_plan.helper_entry("acp", "acp", 1).is_some() {
        // ACP owns its stdio stream and cannot serve the ordinary plugin protocol.
        let mut ordinary = manifest.contributes.clone().unwrap_or_default();
        ordinary.helper = None;
        if ordinary != NativePluginContributes::default() {
            return Err("ACP agents cannot declare ordinary plugin contributions".into());
        }
        if manifest
            .engines
            .as_ref()
            .and_then(|value| value.oxideterm.as_deref())
            .is_none()
        {
            return Err("ACP plugins must declare a host version range".into());
        }
    }
    if let Some(contributes) = &manifest.contributes {
        validate_native_plugin_contributions(contributes)?;
        // Mirror the runtime registration gates so a manifest that declares a
        // terminal hook without its capabilities fails at load with a precise
        // error instead of a generic runtime failure at activation.
        if let Some(hooks) = &contributes.terminal_hooks {
            let capabilities =
                normalize_native_plugin_capabilities(&manifest.permissions.capabilities)?;
            let has = |capability: &str| capabilities.iter().any(|c| c == capability);
            if hooks.input_interceptor.unwrap_or(false)
                && (!has("terminal.content.read") || !has("terminal.write"))
            {
                return Err(
                    "contributes.terminalHooks.inputInterceptor requires the terminal.content.read and terminal.write capabilities"
                        .into(),
                );
            }
            if hooks.output_processor.unwrap_or(false) && !has("terminal.content.read") {
                return Err(
                    "contributes.terminalHooks.outputProcessor requires the terminal.content.read capability"
                        .into(),
                );
            }
        }
        if let Some(previews) = &contributes.file_previews {
            if !manifest
                .runtime
                .as_ref()
                .is_some_and(|runtime| runtime.kind == NativePluginRuntimeKind::Process)
            {
                return Err("File preview providers require a process runtime".into());
            }
            let mut types = HashSet::new();
            for preview in previews {
                validate_manifest_text_field("contributes.filePreviews.command", &preview.command)?;
                if preview.mime_types.is_empty() {
                    return Err("File preview providers must declare MIME types".into());
                }
                for mime in &preview.mime_types {
                    if !mime.contains('/')
                        || mime.contains('*')
                        || mime.chars().any(char::is_whitespace)
                        || !types.insert(mime)
                    {
                        return Err("File preview MIME types must be exact and unique".into());
                    }
                }
            }
        }
    }
    let language = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.language.as_ref());
    let is_language = manifest
        .runtime
        .as_ref()
        .is_some_and(|runtime| runtime.kind == NativePluginRuntimeKind::Language);
    if is_language != language.is_some() {
        return Err("Language runtime and language contribution must be declared together".into());
    }
    if let Some(language) = language {
        language.definition.validate()?;
        validate_language_asset(&language.highlights, &language.highlights_sha256)?;
        validate_language_asset(
            &manifest.runtime.as_ref().unwrap().entry,
            &language.parser_sha256,
        )?;
        validate_language_icon_fields(
            language.icon.as_deref(),
            language.icon_sha256.as_deref(),
            language.icon_light.as_deref(),
            language.icon_light_sha256.as_deref(),
        )?;
        if language.injections.len() > 8 {
            return Err("Too many embedded language grammars".into());
        }
        let mut ids = HashSet::new();
        for injection in &language.injections {
            NativePluginLanguageDefinition {
                id: injection.id.clone(),
                grammar_name: injection.grammar_name.clone(),
                ..Default::default()
            }
            .validate()?;
            if !ids.insert(&injection.id) {
                return Err("Duplicate embedded language grammar".into());
            }
            for (path, checksum) in [
                (&injection.parser, &injection.parser_sha256),
                (&injection.highlights, &injection.highlights_sha256),
                (&injection.query, &injection.query_sha256),
            ] {
                validate_language_asset(path, checksum)?;
            }
        }
        if manifest
            .engines
            .as_ref()
            .and_then(|engines| engines.oxideterm.as_deref())
            .is_none()
        {
            return Err("Language plugins must declare a host version range".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_language_asset(path: &str, checksum: &str) -> Result<(), String> {
    validate_plugin_relative_path(path)?;
    if checksum.len() != 64
        || !checksum
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err("Language assets require lowercase SHA-256 checksums".into());
    }
    Ok(())
}

pub(crate) fn validate_language_icon_asset(path: &str, checksum: &str) -> Result<(), String> {
    validate_language_asset(path, checksum)?;
    if !path.to_ascii_lowercase().ends_with(".svg") {
        return Err("Language icon assets must be SVG files".into());
    }
    Ok(())
}

fn validate_language_icon_fields(
    icon: Option<&str>,
    icon_sha256: Option<&str>,
    icon_light: Option<&str>,
    icon_light_sha256: Option<&str>,
) -> Result<(), String> {
    match (icon, icon_sha256) {
        (Some(path), Some(checksum)) => validate_language_icon_asset(path, checksum)?,
        (None, None) => {}
        _ => return Err("Language icon and iconSha256 must be declared together".into()),
    }
    match (icon_light, icon_light_sha256) {
        (Some(path), Some(checksum)) => {
            if icon.is_none() {
                return Err("Language iconLight requires icon to be declared".into());
            }
            validate_language_icon_asset(path, checksum)?;
        }
        (None, None) => {}
        _ => {
            return Err("Language iconLight and iconLightSha256 must be declared together".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_native_plugin_contributions(
    contributes: &NativePluginContributes,
) -> Result<(), String> {
    if let Some(connections) = &contributes.connections {
        let mut ids = HashSet::new();
        for connection in connections {
            validate_manifest_text_field("connections.id", &connection.id)?;
            validate_manifest_text_field("connections.title", &connection.title)?;
            validate_manifest_text_field("connections.icon", &connection.icon)?;
            if let Some(badge) = &connection.badge {
                let trimmed = badge.trim();
                if trimmed.is_empty()
                    || trimmed.chars().count() > 16
                    || badge.chars().any(char::is_control)
                {
                    return Err(
                        "connections.badge must be 1 to 16 printable characters".to_string()
                    );
                }
            }
            if !ids.insert(&connection.id) {
                return Err("Duplicate plugin connection type".into());
            }
            validate_native_plugin_declarative_ui_schema(&connection.form)?;
            fn fields(controls: &[NativePluginDeclarativeUiControl]) -> Result<(), String> {
                for control in controls {
                    if control.id.as_ref().is_some_and(|id| id.contains('/')) {
                        return Err("Connection field IDs cannot contain slashes".into());
                    }
                    if control.kind == "textWorkbench"
                        || DATA_GRID_KINDS.contains(&control.kind.as_str())
                    {
                        return Err(
                            "Connection forms accept fields and layout controls only".into()
                        );
                    }
                    fields(&control.children)?;
                }
                Ok(())
            }
            fields(&connection.form.controls)?;
            for section in &connection.form.sections {
                if section.id == "__profile" || section.id.contains('/') {
                    return Err("Invalid connection form section ID".into());
                }
                fields(&section.controls)?;
            }
            if let Some(entry) = &connection.terminal_entry {
                validate_plugin_relative_path(entry)?;
            }
        }
    }
    if let Some(tabs) = &contributes.tabs {
        for tab in tabs {
            validate_manifest_text_field("contributes.tabs.id", &tab.id)?;
            validate_manifest_text_field("contributes.tabs.title", &tab.title)?;
            validate_manifest_text_field("contributes.tabs.icon", &tab.icon)?;
        }
    }
    if let Some(sidebar_panels) = &contributes.sidebar_panels {
        for panel in sidebar_panels {
            validate_manifest_text_field("contributes.sidebarPanels.id", &panel.id)?;
            validate_manifest_text_field("contributes.sidebarPanels.title", &panel.title)?;
            validate_manifest_text_field("contributes.sidebarPanels.icon", &panel.icon)?;
            validate_one_of(
                "contributes.sidebarPanels.position",
                &panel.position,
                &["top", "bottom"],
            )?;
        }
    }
    if let Some(activity_bar_items) = &contributes.activity_bar_items {
        if activity_bar_items.len() > NATIVE_PLUGIN_MAX_ACTIVITY_BAR_ITEMS {
            return Err(format!(
                "Plugin contributes at most {NATIVE_PLUGIN_MAX_ACTIVITY_BAR_ITEMS} activity-bar items"
            ));
        }
        let mut item_ids = HashSet::new();
        for item in activity_bar_items {
            validate_manifest_text_field("contributes.activityBarItems.id", &item.id)?;
            validate_manifest_text_field("contributes.activityBarItems.title", &item.title)?;
            validate_manifest_text_field("contributes.activityBarItems.icon", &item.icon)?;
            validate_manifest_text_field("contributes.activityBarItems.command", &item.command)?;
            validate_one_of(
                "contributes.activityBarItems.position",
                &item.position,
                &["top", "bottom"],
            )?;
            if !item_ids.insert(item.id.as_str()) {
                return Err(format!(
                    "Duplicate contributes.activityBarItems id \"{}\"",
                    item.id
                ));
            }
        }
    }
    if let Some(settings) = &contributes.settings {
        for setting in settings {
            validate_manifest_text_field("contributes.settings.id", &setting.id)?;
            validate_manifest_text_field("contributes.settings.title", &setting.title)?;
            validate_one_of(
                "contributes.settings.type",
                &setting.setting_type,
                &["string", "number", "boolean", "select"],
            )?;
            if setting.setting_type == "select" {
                let options = setting.options.as_ref().ok_or_else(|| {
                    "Select plugin settings require contributes.settings.options".to_string()
                })?;
                for option in options {
                    validate_manifest_text_field(
                        "contributes.settings.options.label",
                        &option.label,
                    )?;
                    if !(option.value.is_string() || option.value.is_number()) {
                        return Err(
                            "Select plugin setting option values must be strings or numbers"
                                .to_string(),
                        );
                    }
                }
            }
            validate_plugin_setting_value(setting, &setting.default)?;
        }
    }
    if let Some(hooks) = &contributes.terminal_hooks
        && let Some(shortcuts) = &hooks.shortcuts
    {
        for shortcut in shortcuts {
            validate_manifest_text_field("contributes.terminalHooks.shortcuts.key", &shortcut.key)?;
            validate_manifest_text_field(
                "contributes.terminalHooks.shortcuts.command",
                &shortcut.command,
            )?;
        }
    }
    if let Some(transports) = &contributes.terminal_transports {
        for transport in transports {
            validate_one_of("contributes.terminalTransports", transport, &["telnet"])?;
        }
    }
    if let Some(connection_hooks) = &contributes.connection_hooks {
        for hook in connection_hooks {
            validate_one_of(
                "contributes.connectionHooks",
                hook,
                &["onConnect", "onDisconnect", "onReconnect", "onLinkDown"],
            )?;
        }
    }
    if let Some(ai_tools) = &contributes.ai_tools {
        for tool in ai_tools {
            validate_manifest_text_field("contributes.aiTools.name", &tool.name)?;
            validate_manifest_text_field("contributes.aiTools.description", &tool.description)?;
            if let Some(capabilities) = &tool.capabilities {
                for capability in capabilities {
                    validate_one_of(
                        "contributes.aiTools.capabilities",
                        capability,
                        &[
                            "command.run",
                            "terminal.send",
                            "terminal.observe",
                            "terminal.wait",
                            "filesystem.read",
                            "filesystem.write",
                            "filesystem.search",
                            "navigation.open",
                            "state.list",
                            "network.forward",
                            "settings.read",
                            "settings.write",
                            "plugin.invoke",
                            "mcp.invoke",
                        ],
                    )?;
                }
            }
            if let Some(risk) = &tool.risk {
                validate_one_of(
                    "contributes.aiTools.risk",
                    risk,
                    &[
                        "read",
                        "write-file",
                        "execute-command",
                        "interactive-input",
                        "destructive",
                        "network-expose",
                        "settings-change",
                        "credential-sensitive",
                    ],
                )?;
            }
            if let Some(target_kinds) = &tool.target_kinds {
                for target_kind in target_kinds {
                    validate_one_of(
                        "contributes.aiTools.targetKinds",
                        target_kind,
                        &[
                            "local-shell",
                            "ssh-node",
                            "terminal-session",
                            "sftp-session",
                            "ide-workspace",
                            "app-tab",
                            "mcp-server",
                            "rag-index",
                        ],
                    )?;
                }
            }
        }
    }
    if let Some(api_commands) = &contributes.api_commands {
        for command in api_commands {
            validate_manifest_text_field("contributes.apiCommands", command)?;
        }
    }
    if let Some(host_monitors) = &contributes.host_monitors {
        validate_native_plugin_host_monitors(host_monitors)?;
    }
    if let Some(actions) = &contributes.terminal_toolbar {
        let mut action_ids = HashSet::new();
        for action in actions {
            validate_manifest_text_field("contributes.terminalToolbar.id", &action.id)?;
            validate_manifest_text_field(
                "contributes.terminalToolbar.labelKey",
                &action.label_key,
            )?;
            if !action_ids.insert(action.id.as_str()) {
                return Err(format!(
                    "Duplicate contributes.terminalToolbar id \"{}\"",
                    action.id
                ));
            }
            if action.states.is_empty() {
                return Err(format!(
                    "Toolbar action \"{}\" requires at least one state",
                    action.id
                ));
            }
            if let Some(overlay_tab) = &action.overlay_tab {
                validate_manifest_text_field(
                    "contributes.terminalToolbar.overlayTab",
                    overlay_tab,
                )?;
            }
            let mut state_ids = HashSet::new();
            let mut overlay_states = 0usize;
            for state in &action.states {
                validate_manifest_text_field("contributes.terminalToolbar.states.id", &state.id)?;
                validate_manifest_text_field(
                    "contributes.terminalToolbar.states.labelKey",
                    &state.label_key,
                )?;
                if !state_ids.insert(state.id.as_str()) {
                    return Err(format!(
                        "Duplicate state \"{}\" in toolbar action \"{}\"",
                        state.id, action.id
                    ));
                }
                if state.overlay {
                    overlay_states += 1;
                }
            }
            if overlay_states > 1 {
                return Err(format!(
                    "Toolbar action \"{}\" declares more than one overlay state",
                    action.id
                ));
            }
            if overlay_states == 1 {
                // The host renders the overlay card from a contributed tab's
                // runtime view, so an anchored state must name an existing tab.
                let overlay_tab = action.overlay_tab.as_deref().ok_or_else(|| {
                    format!(
                        "Toolbar action \"{}\" with an overlay state requires overlayTab",
                        action.id
                    )
                })?;
                let known_tab = contributes
                    .tabs
                    .as_ref()
                    .is_some_and(|tabs| tabs.iter().any(|tab| tab.id == overlay_tab));
                if !known_tab {
                    return Err(format!(
                        "overlayTab \"{}\" of toolbar action \"{}\" is not a declared tab",
                        overlay_tab, action.id
                    ));
                }
            }
            validate_manifest_text_field(
                "contributes.terminalToolbar.defaultState",
                &action.default_state,
            )?;
            if !state_ids.contains(action.default_state.as_str()) {
                return Err(format!(
                    "defaultState \"{}\" of toolbar action \"{}\" is not a declared state",
                    action.default_state, action.id
                ));
            }
            if let Some(hint_key) = &action.disabled_hint_key {
                validate_manifest_text_field(
                    "contributes.terminalToolbar.disabledHintKey",
                    hint_key,
                )?;
            }
        }
    }
    Ok(())
}

fn validate_native_plugin_host_monitors(
    host_monitors: &[NativePluginHostMonitorDef],
) -> Result<(), String> {
    if host_monitors.len() > NATIVE_PLUGIN_MAX_HOST_MONITORS {
        return Err(format!(
            "Plugin contributes at most {NATIVE_PLUGIN_MAX_HOST_MONITORS} Host Tools monitors"
        ));
    }
    let mut monitor_ids = HashSet::new();
    for monitor in host_monitors {
        validate_manifest_text_field("contributes.hostMonitors.id", &monitor.id)?;
        validate_manifest_text_field("contributes.hostMonitors.title", &monitor.title)?;
        if !monitor_ids.insert(monitor.id.as_str()) {
            return Err(format!(
                "Duplicate contributes.hostMonitors id \"{}\"",
                monitor.id
            ));
        }
        if monitor.commands.is_empty() {
            return Err(format!(
                "Host Tools monitor \"{}\" requires at least one platform command",
                monitor.id
            ));
        }
        for (platform, command) in &monitor.commands {
            validate_one_of(
                "contributes.hostMonitors.commands",
                platform,
                &["linux", "macos", "bsd", "windows", "default"],
            )?;
            if command.trim().is_empty() {
                return Err(format!(
                    "Host Tools monitor \"{}\" command for \"{platform}\" cannot be empty",
                    monitor.id
                ));
            }
            if command.len() > NATIVE_PLUGIN_MAX_HOST_MONITOR_COMMAND_BYTES {
                return Err(format!(
                    "Host Tools monitor \"{}\" command exceeds {NATIVE_PLUGIN_MAX_HOST_MONITOR_COMMAND_BYTES} bytes",
                    monitor.id
                ));
            }
            if command.contains('\0') {
                return Err(format!(
                    "Host Tools monitor \"{}\" command contains an invalid null byte",
                    monitor.id
                ));
            }
        }
        if !(1..=NATIVE_PLUGIN_MAX_HOST_MONITOR_TIMEOUT_SECONDS).contains(&monitor.timeout_seconds)
        {
            return Err(format!(
                "Host Tools monitor \"{}\" timeoutSeconds must be between 1 and {NATIVE_PLUGIN_MAX_HOST_MONITOR_TIMEOUT_SECONDS}",
                monitor.id
            ));
        }
        if !(NATIVE_PLUGIN_MIN_HOST_MONITOR_OUTPUT_BYTES
            ..=NATIVE_PLUGIN_MAX_HOST_MONITOR_OUTPUT_BYTES)
            .contains(&monitor.max_output_bytes)
        {
            return Err(format!(
                "Host Tools monitor \"{}\" maxOutputBytes must be between {NATIVE_PLUGIN_MIN_HOST_MONITOR_OUTPUT_BYTES} and {NATIVE_PLUGIN_MAX_HOST_MONITOR_OUTPUT_BYTES}",
                monitor.id
            ));
        }
        if !(1..=NATIVE_PLUGIN_MAX_HOST_MONITOR_ROWS).contains(&monitor.output.max_rows) {
            return Err(format!(
                "Host Tools monitor \"{}\" output.maxRows must be between 1 and {NATIVE_PLUGIN_MAX_HOST_MONITOR_ROWS}",
                monitor.id
            ));
        }
        validate_native_plugin_host_monitor_columns(monitor)?;
    }
    Ok(())
}

fn validate_native_plugin_host_monitor_columns(
    monitor: &NativePluginHostMonitorDef,
) -> Result<(), String> {
    let columns = &monitor.output.columns;
    if monitor.output.format != NativePluginHostMonitorOutputFormat::Tsv {
        if !columns.is_empty() {
            return Err(format!(
                "Host Tools monitor \"{}\" output.columns is only valid for tsv output",
                monitor.id
            ));
        }
        return Ok(());
    }
    if columns.is_empty() || columns.len() > NATIVE_PLUGIN_MAX_HOST_MONITOR_COLUMNS {
        return Err(format!(
            "Host Tools monitor \"{}\" tsv output requires 1 to {NATIVE_PLUGIN_MAX_HOST_MONITOR_COLUMNS} columns",
            monitor.id
        ));
    }
    let mut unique_columns = HashSet::new();
    for column in columns {
        validate_manifest_text_field("contributes.hostMonitors.output.columns", column)?;
        if !unique_columns.insert(column.as_str()) {
            return Err(format!(
                "Host Tools monitor \"{}\" contains duplicate output column \"{column}\"",
                monitor.id
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_runtime_entry_exists(
    plugin_dir: &Path,
    runtime_plan: &NativePluginRuntimePlan,
) -> Result<(), String> {
    let entry = match runtime_plan {
        NativePluginRuntimePlan::Wasm { entry }
        | NativePluginRuntimePlan::Process { entry }
        | NativePluginRuntimePlan::Helper { entry, .. }
        | NativePluginRuntimePlan::Language { entry } => entry,
        NativePluginRuntimePlan::ManifestOnly
        | NativePluginRuntimePlan::UnsupportedLegacyJs { .. } => return Ok(()),
    };
    let entry_path = plugin_dir.join(entry);
    if !entry_path.is_file() {
        return Err(format!(
            "Native plugin runtime entry \"{entry}\" does not exist"
        ));
    }
    Ok(())
}

pub(crate) fn quarantine_corrupt_native_plugin_config(config_path: &Path) {
    let Some(file_name) = config_path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    let backup_name = format!("{file_name}.{PLUGIN_CONFIG_CORRUPT_MARKER}-{timestamp_ms}");
    let backup_path = config_path.with_file_name(backup_name);
    // Bad plugin config should not keep breaking startup. Preserve the raw file
    // next to the original path for manual inspection, then let discovery save
    // a fresh schema-valid config.
    let _ = fs::rename(config_path, backup_path);
}

#[allow(dead_code)]
pub(crate) fn validate_one_of(field: &str, value: &str, allowed: &[&str]) -> Result<(), String> {
    if allowed.contains(&value) {
        return Ok(());
    }
    Err(format!(
        "Plugin manifest field \"{field}\" has unsupported value \"{value}\""
    ))
}

pub(crate) fn validate_plugin_setting_value(
    setting: &NativePluginSettingDef,
    value: &Value,
) -> Result<(), String> {
    match setting.setting_type.as_str() {
        "string" => {
            if value.is_string() {
                Ok(())
            } else {
                Err(format!(
                    "Plugin setting \"{}\" requires a string",
                    setting.id
                ))
            }
        }
        "number" => {
            if value.is_number() {
                Ok(())
            } else {
                Err(format!(
                    "Plugin setting \"{}\" requires a number",
                    setting.id
                ))
            }
        }
        "boolean" => {
            if value.is_boolean() {
                Ok(())
            } else {
                Err(format!(
                    "Plugin setting \"{}\" requires a boolean",
                    setting.id
                ))
            }
        }
        "select" => {
            let allowed = setting
                .options
                .as_ref()
                .is_some_and(|options| options.iter().any(|option| option.value == *value));
            if allowed {
                Ok(())
            } else {
                Err(format!(
                    "Plugin setting \"{}\" requires one of its declared select options",
                    setting.id
                ))
            }
        }
        _ => Err(format!(
            "Plugin setting \"{}\" has unsupported type \"{}\"",
            setting.id, setting.setting_type
        )),
    }
}

pub(crate) fn validate_plugin_storage_key(key: &str) -> Result<(), String> {
    if key.trim().is_empty() {
        return Err("Plugin storage key cannot be empty".to_string());
    }
    if key.len() > PLUGIN_STORAGE_MAX_KEY_BYTES {
        return Err(format!(
            "Plugin storage key exceeds {} bytes",
            PLUGIN_STORAGE_MAX_KEY_BYTES
        ));
    }
    if key.bytes().any(|byte| byte < 0x20) {
        return Err("Plugin storage key contains invalid characters".to_string());
    }
    Ok(())
}

pub(crate) fn validate_plugin_storage_size(values: &HashMap<String, Value>) -> Result<(), String> {
    let encoded = serde_json::to_vec(values).map_err(|error| error.to_string())?;
    if encoded.len() > PLUGIN_STORAGE_MAX_PLUGIN_BYTES {
        return Err(format!(
            "Plugin storage exceeds {} bytes",
            PLUGIN_STORAGE_MAX_PLUGIN_BYTES
        ));
    }
    Ok(())
}

pub(crate) fn validate_manifest_text_field(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("Plugin manifest field \"{field}\" cannot be empty"));
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn runtime_metadata_string(metadata: &Value, key: &str) -> Option<String> {
    metadata
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

pub(crate) fn runtime_metadata_node_filter(metadata: &Value) -> Option<Value> {
    runtime_metadata_string(metadata, "nodeId")
        .map(|node_id| serde_json::json!({ "nodeId": node_id }))
}

pub(crate) fn manifest_declared_tab<'a>(
    manifest: &'a NativePluginManifest,
    tab_id: &str,
) -> Option<&'a NativePluginTabDef> {
    manifest
        .contributes
        .as_ref()
        .and_then(|contributes| contributes.tabs.as_ref())
        .and_then(|tabs| tabs.iter().find(|tab| tab.id == tab_id))
}

pub(crate) fn manifest_declared_sidebar_panel<'a>(
    manifest: &'a NativePluginManifest,
    panel_id: &str,
) -> Option<&'a NativePluginSidebarDef> {
    manifest
        .contributes
        .as_ref()
        .and_then(|contributes| contributes.sidebar_panels.as_ref())
        .and_then(|panels| panels.iter().find(|panel| panel.id == panel_id))
}

pub(crate) fn manifest_declared_activity_bar_item<'a>(
    manifest: &'a NativePluginManifest,
    item_id: &str,
) -> Option<&'a NativePluginActivityBarItemDef> {
    manifest
        .contributes
        .as_ref()
        .and_then(|contributes| contributes.activity_bar_items.as_ref())
        .and_then(|items| items.iter().find(|item| item.id == item_id))
}

pub(crate) fn runtime_declarative_ui_schema(
    metadata: &Value,
) -> Result<NativePluginDeclarativeUiSchema, String> {
    let schema = metadata.get("schema").unwrap_or(metadata);
    serde::Deserialize::deserialize(schema)
        .map_err(|error| format!("Runtime declarative UI schema is invalid: {error}"))
}

pub fn validate_native_plugin_declarative_ui_schema(
    schema: &NativePluginDeclarativeUiSchema,
) -> Result<(), String> {
    validate_declarative_form(schema, false)
}

pub(crate) fn validate_declarative_form(
    schema: &NativePluginDeclarativeUiSchema,
    allow_empty: bool,
) -> Result<(), String> {
    let encoded_size = serde_json::to_vec(schema)
        .map_err(|error| format!("Runtime declarative UI schema cannot be encoded: {error}"))?
        .len();
    if encoded_size > NATIVE_PLUGIN_MAX_DECLARATIVE_UI_BYTES {
        return Err(format!(
            "Runtime declarative UI schema exceeds {NATIVE_PLUGIN_MAX_DECLARATIVE_UI_BYTES} bytes"
        ));
    }
    if schema.component_version != NATIVE_PLUGIN_DECLARATIVE_UI_COMPONENT_VERSION {
        return Err(format!(
            "Runtime declarative UI componentVersion must be {NATIVE_PLUGIN_DECLARATIVE_UI_COMPONENT_VERSION}"
        ));
    }
    validate_one_of(
        "runtime.declarativeUi.kind",
        &schema.kind,
        &[NATIVE_PLUGIN_DECLARATIVE_UI_FORM_KIND, "workbench"],
    )?;
    if !allow_empty && schema.sections.is_empty() && schema.controls.is_empty() {
        return Err("Runtime declarative UI schema requires sections or controls".to_string());
    }
    let mut section_ids = HashSet::new();
    let mut control_count = 0;
    for section in &schema.sections {
        validate_manifest_text_field("runtime.declarativeUi.sections.id", &section.id)?;
        if section.id == "root" {
            return Err(
                "Runtime declarative UI section id \"root\" is reserved by the host".to_string(),
            );
        }
        if !section_ids.insert(section.id.as_str()) {
            return Err(format!(
                "Duplicate runtime declarative UI section id \"{}\"",
                section.id
            ));
        }
        let mut control_ids = HashSet::new();
        validate_native_plugin_declarative_controls(
            &section.controls,
            1,
            &mut control_count,
            &mut control_ids,
        )?;
    }
    let mut root_control_ids = HashSet::new();
    validate_native_plugin_declarative_controls(
        &schema.controls,
        1,
        &mut control_count,
        &mut root_control_ids,
    )
}

pub(crate) fn validate_native_plugin_declarative_controls(
    controls: &[NativePluginDeclarativeUiControl],
    depth: usize,
    control_count: &mut usize,
    control_ids: &mut HashSet<String>,
) -> Result<(), String> {
    if depth > NATIVE_PLUGIN_MAX_DECLARATIVE_UI_DEPTH {
        return Err(format!(
            "Runtime declarative UI supports at most {NATIVE_PLUGIN_MAX_DECLARATIVE_UI_DEPTH} nested component levels"
        ));
    }
    if controls.len() > NATIVE_PLUGIN_MAX_DECLARATIVE_UI_CHILDREN {
        return Err(format!(
            "Runtime declarative UI containers support at most {NATIVE_PLUGIN_MAX_DECLARATIVE_UI_CHILDREN} direct children"
        ));
    }
    for control in controls {
        *control_count += 1;
        if *control_count > NATIVE_PLUGIN_MAX_DECLARATIVE_UI_CONTROLS {
            return Err(format!(
                "Runtime declarative UI supports at most {NATIVE_PLUGIN_MAX_DECLARATIVE_UI_CONTROLS} controls"
            ));
        }
        if !DATA_GRID_KINDS.contains(&control.kind.as_str()) {
            validate_one_of(
                "runtime.declarativeUi.controls.kind",
                &control.kind,
                NATIVE_PLUGIN_DECLARATIVE_UI_CONTROL_KINDS,
            )?;
        }
        if native_plugin_declarative_control_requires_id(&control.kind)
            && control.id.as_deref().is_none_or(str::is_empty)
        {
            return Err(format!(
                "Runtime declarative UI control kind \"{}\" requires id",
                control.kind
            ));
        }
        if let Some(control_id) = control.id.as_ref()
            && !control_ids.insert(control_id.clone())
        {
            return Err(format!(
                "Duplicate runtime declarative UI control id \"{control_id}\""
            ));
        }
        if let Some(options) = &control.options {
            if options.len() > NATIVE_PLUGIN_MAX_DECLARATIVE_UI_OPTIONS {
                return Err(format!(
                    "Runtime declarative UI controls support at most {NATIVE_PLUGIN_MAX_DECLARATIVE_UI_OPTIONS} options"
                ));
            }
            for option in options {
                validate_manifest_text_field(
                    "runtime.declarativeUi.controls.options.label",
                    &option.label,
                )?;
            }
        }
        if control
            .rows
            .as_ref()
            .is_some_and(|rows| rows.len() > NATIVE_PLUGIN_MAX_DECLARATIVE_UI_ROWS)
        {
            return Err(format!(
                "Runtime declarative UI controls support at most {NATIVE_PLUGIN_MAX_DECLARATIVE_UI_ROWS} rows"
            ));
        }
        let column_count = control
            .column_defs
            .as_ref()
            .map(Vec::len)
            .or_else(|| control.columns.as_ref().map(Vec::len))
            .unwrap_or(0);
        if column_count > NATIVE_PLUGIN_MAX_DECLARATIVE_UI_COLUMNS {
            return Err(format!(
                "Runtime declarative UI tables support at most {NATIVE_PLUGIN_MAX_DECLARATIVE_UI_COLUMNS} columns"
            ));
        }
        if let Some(columns) = &control.column_defs {
            for column in columns {
                validate_manifest_text_field(
                    "runtime.declarativeUi.controls.columnDefs.key",
                    &column.key,
                )?;
                validate_manifest_text_field(
                    "runtime.declarativeUi.controls.columnDefs.label",
                    &column.label,
                )?;
                if let Some(style) = column.style.as_deref() {
                    validate_one_of(
                        "runtime.declarativeUi.controls.columnDefs.style",
                        style,
                        &["primary", "meta", "mono", "narrow", "badge"],
                    )?;
                }
                if let Some(align) = column.align.as_deref() {
                    validate_one_of(
                        "runtime.declarativeUi.controls.columnDefs.align",
                        align,
                        &["left", "center", "right"],
                    )?;
                }
                if column
                    .width
                    .is_some_and(|width| !width.is_finite() || width <= 0.0)
                {
                    return Err(
                        "Runtime declarative UI column width must be a positive finite number"
                            .to_string(),
                    );
                }
            }
        }
        validate_native_plugin_declarative_control_options(control)?;
        if !control.children.is_empty() {
            validate_native_plugin_declarative_controls(
                &control.children,
                depth.saturating_add(1),
                control_count,
                control_ids,
            )?;
        }
    }
    Ok(())
}

fn declarative_row_identity(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(format!("s:{text}")),
        Value::Number(number) => Some(format!("n:{number}")),
        Value::Bool(flag) => Some(format!("b:{flag}")),
        _ => None,
    }
}

fn validate_data_grid(control: &NativePluginDeclarativeUiControl) -> Result<(), String> {
    let mut keys = HashSet::new();
    if let Some(defs) = &control.column_defs {
        for column in defs {
            if let Some(data_type) = &column.data_type {
                validate_manifest_text_field(
                    "runtime.declarativeUi.controls.columnDefs.dataType",
                    data_type,
                )?;
            }
            if !keys.insert(&column.key) {
                return Err("Duplicate data grid column key".into());
            }
        }
    } else if let Some(columns) = &control.columns {
        for key in columns {
            validate_manifest_text_field("runtime.declarativeUi.controls.columns", key)?;
            if !keys.insert(key) {
                return Err("Duplicate data grid column key".into());
            }
        }
    }
    if let Some(direction) = &control.sort_dir {
        validate_one_of(
            "runtime.declarativeUi.controls.sortDir",
            direction,
            &["asc", "desc"],
        )?;
        if control.sort_by.is_none() {
            return Err("Data grid sortDir requires sortBy".into());
        }
    }
    if control
        .sort_by
        .as_ref()
        .is_some_and(|key| !keys.contains(key))
    {
        return Err("Data grid sortBy must name a declared column".into());
    }
    let rows = control.rows.as_deref().unwrap_or_default();
    if !rows.is_empty() && keys.is_empty() {
        return Err("Data grid rows require columnDefs or columns".into());
    }
    if rows.iter().any(|row| !row.is_object() && !row.is_array()) {
        return Err("Data grid rows must be objects or arrays".into());
    }
    Ok(())
}

fn validate_native_plugin_declarative_control_options(
    control: &NativePluginDeclarativeUiControl,
) -> Result<(), String> {
    let grid = DATA_GRID_KINDS.contains(&control.kind.as_str());
    if grid {
        validate_data_grid(control)?;
    }
    if matches!(
        control.kind.as_str(),
        "textarea" | "codeEditor" | "code-editor"
    ) && control
        .value
        .as_ref()
        .is_some_and(|value| !value.is_null() && !value.is_string())
    {
        return Err("Textarea and code editor values must be strings or null".to_string());
    }
    if control.selectable
        && control.value.as_ref().is_some_and(|value| {
            !value.is_null() && !value.is_string() && !value.is_number() && !value.is_boolean()
        })
    {
        return Err(
            "Selectable control values must be strings, numbers, booleans, or null".to_string(),
        );
    }
    if control.selectable
        && !grid
        && (!matches!(control.kind.as_str(), "table" | "list" | "tree")
            || control.id.as_deref().is_none_or(str::is_empty)
            || (matches!(control.kind.as_str(), "table" | "list") && control.row_key.is_none()))
    {
        return Err("Selectable tables and lists require id and rowKey".to_string());
    }
    if let Some(key) = &control.row_key {
        if (!grid && !matches!(control.kind.as_str(), "table" | "list")) || key.is_empty() {
            return Err(
                "rowKey requires a table, list or grid and a nonempty field name".to_string(),
            );
        }
        let index = grid.then(|| control.grid_row_key_index()).flatten();
        let mut keys = HashSet::new();
        for row in control.rows.iter().flatten() {
            let identity = row.get(key).or_else(|| index.and_then(|i| row.get(i)));
            let Some(id) = identity.and_then(declarative_row_identity) else {
                return Err("Every keyed row requires a nonempty scalar identity".to_string());
            };
            if !keys.insert(id) {
                return Err("Duplicate table, list or grid row identity".to_string());
            }
        }
    }
    if let Some(direction) = control.direction.as_deref() {
        let allowed = if control.kind == "scroll" {
            &["horizontal", "vertical", "both"][..]
        } else {
            &["horizontal", "vertical"][..]
        };
        validate_one_of(
            "runtime.declarativeUi.controls.direction",
            direction,
            allowed,
        )?;
    }
    if control
        .ratio
        .is_some_and(|ratio| !ratio.is_finite() || !(0.05..=0.95).contains(&ratio))
    {
        return Err("Runtime declarative UI split ratio must be between 0.05 and 0.95".to_string());
    }
    if control
        .sidebar_width
        .is_some_and(|width| !width.is_finite() || width <= 0.0)
    {
        return Err(
            "Runtime declarative UI sidebarWidth must be a positive finite number".to_string(),
        );
    }
    if control
        .height
        .is_some_and(|height| !height.is_finite() || height <= 0.0)
    {
        return Err("Runtime declarative UI height must be a positive finite number".to_string());
    }
    if control.kind == "textWorkbench" {
        let options = control
            .options
            .as_ref()
            .filter(|options| !options.is_empty())
            .ok_or("Text workbench requires tools")?;
        for option in options {
            let command = option
                .value
                .get("command")
                .and_then(Value::as_str)
                .ok_or("Text workbench tool requires a command")?;
            validate_manifest_text_field("textWorkbench.command", command)?;
        }
    }
    if let (Some(min), Some(max)) = (control.min, control.max)
        && max < min
    {
        return Err(
            "Runtime declarative UI control max must be greater than or equal to min".to_string(),
        );
    }
    if control.step.is_some_and(|step| step <= 0.0) {
        return Err("Runtime declarative UI control step must be greater than zero".to_string());
    }
    if control.kind == "password" && control.value.as_ref().is_some_and(|value| !value.is_null()) {
        return Err(
            "Runtime declarative UI password controls cannot declare an initial value".to_string(),
        );
    }
    if let Some(variant) = control.variant.as_deref() {
        let allowed = match control.kind.as_str() {
            "button" | "iconButton" | "icon-button" | "menuButton" | "menu-button" => &[
                "default",
                "primary",
                "secondary",
                "outline",
                "ghost",
                "destructive",
                "danger",
                "link",
            ][..],
            "card" => &["panel", "inset", "inspector"][..],
            "chart" => &["line", "bar", "sparkline"][..],
            _ => &["default"][..],
        };
        validate_one_of("runtime.declarativeUi.controls.variant", variant, allowed)?;
    }
    if let Some(tone) = control.tone.as_deref() {
        validate_one_of(
            "runtime.declarativeUi.controls.tone",
            tone,
            &["neutral", "accent", "success", "warning", "error", "info"],
        )?;
    }
    if let Some(size) = control.size.as_deref() {
        validate_one_of(
            "runtime.declarativeUi.controls.size",
            size,
            &["small", "compact", "default", "large", "fill", "icon"],
        )?;
    }
    if let Some(gap) = control.gap.as_deref() {
        validate_one_of(
            "runtime.declarativeUi.controls.gap",
            gap,
            &["none", "compact", "normal", "spacious"],
        )?;
    }
    if matches!(control.kind.as_str(), "iconButton" | "icon-button")
        && control.icon.as_deref().is_none_or(str::is_empty)
    {
        return Err("Runtime declarative UI iconButton requires icon".to_string());
    }
    if matches!(control.kind.as_str(), "iconButton" | "icon-button")
        && control.label.as_deref().is_none_or(str::is_empty)
    {
        return Err("Runtime declarative UI iconButton requires label for its tooltip".to_string());
    }
    if let Some(source) = control.options_source.as_deref() {
        if control.kind != "select" {
            return Err(
                "Runtime declarative UI optionsSource is only supported on select controls"
                    .to_string(),
            );
        }
        validate_one_of(
            "runtime.declarativeUi.controls.optionsSource",
            source,
            &["sshConnections"],
        )?;
    }
    if matches!(
        control.kind.as_str(),
        "radioGroup" | "radio-group" | "segmentedControl" | "segmented-control"
    ) && control.options.as_ref().is_none_or(Vec::is_empty)
    {
        return Err(format!(
            "Runtime declarative UI control kind \"{}\" requires options",
            control.kind
        ));
    }
    if matches!(
        control.kind.as_str(),
        "menuButton" | "menu-button" | "contextMenu" | "context-menu"
    ) && control.menu_items.as_ref().is_none_or(Vec::is_empty)
    {
        return Err(format!(
            "Runtime declarative UI control kind \"{}\" requires menuItems",
            control.kind
        ));
    }
    if let Some(items) = &control.menu_items {
        for item in items {
            if item.divider {
                continue;
            }
            if item.id.trim().is_empty() || item.label.trim().is_empty() {
                return Err(format!(
                    "Runtime declarative UI control \"{}\" menuItems require non-empty id and label",
                    control.kind
                ));
            }
        }
    }
    if control.kind == "chart" {
        let Some(series) = control.series.as_ref().filter(|s| !s.is_empty()) else {
            return Err(
                "Runtime declarative UI control kind \"chart\" requires series".to_string(),
            );
        };
        for item in series {
            if item.label.trim().is_empty() {
                return Err("Runtime declarative UI chart series requires a label".to_string());
            }
            if item.values.iter().any(|v| !v.is_finite()) {
                return Err(
                    "Runtime declarative UI chart series values must be finite numbers".to_string(),
                );
            }
        }
    }
    if let (Some(min), Some(max)) = (control.min_size, control.max_size)
        && (!min.is_finite() || !max.is_finite() || min < 0.0 || min > max)
    {
        return Err(format!(
            "Runtime declarative UI control \"{}\" has invalid minSize/maxSize bounds",
            control.kind
        ));
    }
    if let Some(side) = control.side.as_deref()
        && !matches!(side, "left" | "right")
    {
        return Err(format!(
            "Runtime declarative UI control \"{}\" side must be \"left\" or \"right\"",
            control.kind
        ));
    }
    if !control.children.is_empty()
        && !matches!(
            control.kind.as_str(),
            "stack"
                | "row"
                | "columns"
                | "grid"
                | "scroll"
                | "split"
                | "actionRow"
                | "card"
                | "collapsible"
                | "disclosure"
                | "toolbar"
                | "tabs"
                | "contextMenu"
                | "context-menu"
                | "modal"
                | "drawer"
        )
    {
        return Err(format!(
            "Runtime declarative UI control kind \"{}\" cannot contain children",
            control.kind
        ));
    }
    Ok(())
}

pub fn native_plugin_declarative_control_is_actionable(
    control: &NativePluginDeclarativeUiControl,
) -> bool {
    matches!(
        control.kind.as_str(),
        "button" | "iconButton" | "icon-button"
    ) && !control.disabled
        && !control.loading
        && control.id.is_some()
}

pub(crate) fn native_plugin_declarative_control_requires_id(kind: &str) -> bool {
    if DATA_GRID_KINDS.contains(&kind) {
        return true;
    }
    matches!(
        kind,
        "text"
            | "textarea"
            | "codeEditor"
            | "code-editor"
            | "searchBar"
            | "search-bar"
            | "textWorkbench"
            | "password"
            | "number"
            | "checkbox"
            | "switch"
            | "select"
            | "radioGroup"
            | "radio-group"
            | "slider"
            | "segmentedControl"
            | "segmented-control"
            | "tabs"
            | "collapsible"
            | "disclosure"
            | "tree"
            | "button"
            | "iconButton"
            | "icon-button"
            | "menuButton"
            | "menu-button"
            | "contextMenu"
            | "context-menu"
            | "modal"
            | "drawer"
    )
}

pub(crate) fn native_plugin_sidebar_position_sort_key(position: &str) -> u8 {
    match position {
        "top" => 0,
        "bottom" => 1,
        _ => 2,
    }
}

#[allow(dead_code)]
pub(crate) fn runtime_context_menu_items(
    metadata: &Value,
) -> Result<Vec<NativePluginRuntimeContextMenuItem>, String> {
    let items = metadata
        .get("items")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "Runtime context menu registration requires metadata.items".to_string())?;
    let mut parsed = Vec::with_capacity(items.len());
    for item in items {
        let label = item
            .get("label")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "Runtime context menu item requires label".to_string())?
            .to_string();
        validate_manifest_text_field("runtime.contextMenu.items.label", &label)?;
        parsed.push(NativePluginRuntimeContextMenuItem {
            label,
            tab_id: runtime_metadata_string(item, "tabId"),
            control_id: runtime_metadata_string(item, "controlId"),
            icon: runtime_metadata_string(item, "icon"),
            // Tauri allowed a render-time `when()` predicate. Native cannot run
            // arbitrary plugin code while painting a menu, so runtime plugins
            // must send the current enabled state as data.
            enabled: item
                .get("enabled")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true),
        });
    }
    Ok(parsed)
}

pub(crate) fn runtime_subscription_event(
    metadata: &Value,
    subscriber_plugin_id: &str,
) -> Result<String, String> {
    if runtime_metadata_string(metadata, "namespace").as_deref() == Some("events")
        && runtime_metadata_string(metadata, "method").as_deref() == Some("on")
    {
        let event_name = runtime_metadata_string(metadata, "name")
            .or_else(|| runtime_metadata_string(metadata, "event"))
            .ok_or_else(|| "Runtime events.on subscription requires metadata.name".to_string())?;
        let owner_plugin_id = runtime_metadata_string(metadata, "pluginId")
            .or_else(|| runtime_metadata_string(metadata, "ownerPluginId"))
            .unwrap_or_else(|| subscriber_plugin_id.to_string());
        return native_plugin_custom_event_key(&owner_plugin_id, &event_name);
    }

    let event = runtime_metadata_string(metadata, "event")
        .or_else(|| runtime_subscription_event_from_method(metadata))
        .ok_or_else(|| {
            "Runtime event subscription requires metadata.event or metadata.namespace/method"
                .to_string()
        })?;
    if event.starts_with("plugin.") {
        validate_plugin_event_key(&event)?;
        return Ok(event);
    }
    validate_one_of(
        "runtime.eventSubscription.event",
        &event,
        NATIVE_PLUGIN_PHASE4_SUBSCRIPTION_EVENTS,
    )?;
    Ok(event)
}

/// Resolves runtime subscription metadata to the stable event name used by the host.
pub fn native_plugin_runtime_subscription_event(
    metadata: &Value,
    subscriber_plugin_id: &str,
) -> Result<String, String> {
    runtime_subscription_event(metadata, subscriber_plugin_id)
}

pub(crate) fn runtime_subscription_event_from_method(metadata: &Value) -> Option<String> {
    let namespace = runtime_metadata_string(metadata, "namespace")?;
    let method = runtime_metadata_string(metadata, "method")?;
    // Native replaces JS callback registration methods with stable event names
    // that a process/WASM runtime can receive through PluginEvent frames.
    match (namespace.as_str(), method.as_str()) {
        ("app", "onThemeChange") => Some(NATIVE_PLUGIN_APP_THEME_CHANGED_EVENT.to_string()),
        ("app", "onSettingsChange") => Some(NATIVE_PLUGIN_APP_SETTINGS_CHANGED_EVENT.to_string()),
        ("i18n", "onLanguageChange") => Some(NATIVE_PLUGIN_I18N_LANGUAGE_CHANGED_EVENT.to_string()),
        ("settings", "onChange") => Some(NATIVE_PLUGIN_SETTING_CHANGED_EVENT.to_string()),
        ("ui", "onLayoutChange") => Some(NATIVE_PLUGIN_UI_LAYOUT_CHANGED_EVENT.to_string()),
        ("sessions", "onTreeChange") => Some(NATIVE_PLUGIN_SESSION_TREE_CHANGED_EVENT.to_string()),
        ("sessions", "onNodeStateChange") => {
            Some(NATIVE_PLUGIN_SESSION_NODE_STATE_CHANGED_EVENT.to_string())
        }
        ("eventLog", "onEntry") => Some(NATIVE_PLUGIN_EVENT_LOG_ENTRY_EVENT.to_string()),
        ("forward", "onSavedForwardsChange") => {
            Some(NATIVE_PLUGIN_FORWARD_SAVED_FORWARDS_CHANGED_EVENT.to_string())
        }
        ("transfers", "onProgress") => Some(NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT.to_string()),
        ("transfers", "onComplete") => Some(NATIVE_PLUGIN_TRANSFER_COMPLETE_EVENT.to_string()),
        ("transfers", "onError") => Some(NATIVE_PLUGIN_TRANSFER_ERROR_EVENT.to_string()),
        ("profiler", "onMetrics") => Some(NATIVE_PLUGIN_PROFILER_METRICS_EVENT.to_string()),
        ("ide", "onFileOpen") => Some(NATIVE_PLUGIN_IDE_FILE_OPEN_EVENT.to_string()),
        ("ide", "onFileClose") => Some(NATIVE_PLUGIN_IDE_FILE_CLOSE_EVENT.to_string()),
        ("ide", "onActiveFileChange") => {
            Some(NATIVE_PLUGIN_IDE_ACTIVE_FILE_CHANGED_EVENT.to_string())
        }
        ("ai", "onMessage") => Some(NATIVE_PLUGIN_AI_MESSAGE_EVENT.to_string()),
        ("events", "onConnect") => Some(NATIVE_PLUGIN_LIFECYCLE_CONNECT_EVENT.to_string()),
        ("events", "onDisconnect") => Some(NATIVE_PLUGIN_LIFECYCLE_DISCONNECT_EVENT.to_string()),
        ("events", "onLinkDown") => Some(NATIVE_PLUGIN_LIFECYCLE_LINK_DOWN_EVENT.to_string()),
        ("events", "onReconnect") => Some(NATIVE_PLUGIN_LIFECYCLE_RECONNECT_EVENT.to_string()),
        _ => None,
    }
}

pub fn native_plugin_custom_event_key(
    owner_plugin_id: &str,
    event_name: &str,
) -> Result<String, String> {
    // Event-key validation belongs to the plugin host API contract crate; the
    // app registry keeps this wrapper so existing call sites stay localized.
    native_plugin_custom_event_key_checked(owner_plugin_id, event_name)
}

pub fn native_plugin_custom_event_key_checked(
    owner_plugin_id: &str,
    event_name: &str,
) -> Result<String, String> {
    validate_native_plugin_id(owner_plugin_id)?;
    validate_plugin_event_name(event_name)?;
    Ok(format!("plugin.{owner_plugin_id}:{event_name}"))
}

pub(crate) fn validate_plugin_event_name(event_name: &str) -> Result<(), String> {
    if event_name.trim().is_empty() {
        return Err("Plugin event name cannot be empty".to_string());
    }
    if event_name.len() > 128 {
        return Err("Plugin event name is too long".to_string());
    }
    if event_name.contains("..") || event_name.contains('/') || event_name.contains('\\') {
        return Err("Plugin event name cannot contain path separators or traversal".to_string());
    }
    if event_name
        .bytes()
        .any(|byte| byte < 0x20 || byte == b'*' || byte == b' ')
    {
        return Err("Plugin event name contains invalid characters".to_string());
    }
    Ok(())
}

pub(crate) fn validate_plugin_event_key(event_key: &str) -> Result<(), String> {
    let Some(rest) = event_key.strip_prefix("plugin.") else {
        return Err("Plugin event key must start with plugin.".to_string());
    };
    let Some((owner_plugin_id, event_name)) = rest.split_once(':') else {
        return Err("Plugin event key requires owner plugin id and event name".to_string());
    };
    native_plugin_custom_event_key(owner_plugin_id, event_name).map(|_| ())
}

pub fn validate_native_plugin_id(plugin_id: &str) -> Result<(), String> {
    if plugin_id.is_empty() {
        return Err("Plugin ID cannot be empty".to_string());
    }
    if plugin_id.contains("..") {
        return Err("Plugin ID cannot contain path traversal (..)".to_string());
    }
    if plugin_id.contains('/') || plugin_id.contains('\\') {
        return Err("Plugin ID cannot contain path separators".to_string());
    }
    if plugin_id.bytes().any(|byte| byte < 0x20) {
        return Err("Plugin ID contains invalid characters".to_string());
    }
    Ok(())
}

pub fn validate_plugin_relative_path(relative_path: &str) -> Result<(), String> {
    if relative_path.trim().is_empty() {
        return Err("Plugin relative path cannot be empty".to_string());
    }
    if relative_path.starts_with('/') || relative_path.starts_with('\\') {
        return Err("Absolute plugin paths are not allowed".to_string());
    }
    for component in relative_path.split(['/', '\\']) {
        if component == ".." {
            return Err("Plugin paths cannot escape the plugin directory".to_string());
        }
    }
    Ok(())
}

pub fn native_runtime_plan_for_manifest(
    manifest: &NativePluginManifest,
) -> Result<NativePluginRuntimePlan, String> {
    if let Some(runtime) = &manifest.runtime {
        validate_plugin_relative_path(&runtime.entry)?;
        return Ok(match runtime.kind {
            NativePluginRuntimeKind::Wasm => NativePluginRuntimePlan::Wasm {
                entry: runtime.entry.clone(),
            },
            NativePluginRuntimeKind::Process => NativePluginRuntimePlan::Process {
                entry: runtime.entry.clone(),
            },
            // Published manifest kinds normalize into the same feature-owned runtime.
            NativePluginRuntimeKind::Acp => NativePluginRuntimePlan::Helper {
                entry: runtime.entry.clone(),
                definition: NativePluginHelperDef {
                    feature: "acp".into(),
                    protocol: "acp".into(),
                    protocol_version: 1,
                },
            },
            NativePluginRuntimeKind::RemoteDesktop => NativePluginRuntimePlan::Helper {
                entry: runtime.entry.clone(),
                definition: NativePluginHelperDef {
                    feature: "remote-desktop".into(),
                    protocol: "oxideterm-remote-desktop".into(),
                    protocol_version:
                        oxideterm_remote_desktop::REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION,
                },
            },
            NativePluginRuntimeKind::TerminalTransport => NativePluginRuntimePlan::Helper {
                entry: runtime.entry.clone(),
                definition: NativePluginHelperDef {
                    feature: "terminal-transport".into(),
                    protocol: "oxideterm-mosh".into(),
                    protocol_version: 1,
                },
            },
            NativePluginRuntimeKind::ManifestOnly => NativePluginRuntimePlan::ManifestOnly,
            NativePluginRuntimeKind::Helper => NativePluginRuntimePlan::Helper {
                entry: runtime.entry.clone(),
                definition: manifest
                    .contributes
                    .as_ref()
                    .and_then(|contributes| contributes.helper.clone())
                    .ok_or("Helper runtime requires protocol metadata")?,
            },
            NativePluginRuntimeKind::Language => NativePluginRuntimePlan::Language {
                entry: runtime.entry.clone(),
            },
        });
    }

    // Tauri plugins use ESM activate(ctx). Native keeps these visible for
    // migration, but never evaluates JavaScript or creates a WebView.
    if let Some(main) = &manifest.main {
        validate_plugin_relative_path(main)?;
        return Ok(NativePluginRuntimePlan::UnsupportedLegacyJs {
            entry: main.clone(),
        });
    }

    Ok(NativePluginRuntimePlan::ManifestOnly)
}

pub fn native_plugin_state_for(
    runtime_plan: &NativePluginRuntimePlan,
    config: &NativePluginConfigEntry,
) -> NativePluginState {
    if config.auto_disabled {
        return NativePluginState::AutoDisabled;
    }
    if !config.enabled {
        return NativePluginState::Disabled;
    }
    if config.last_error.is_some() {
        return NativePluginState::Error;
    }

    match runtime_plan {
        NativePluginRuntimePlan::ManifestOnly | NativePluginRuntimePlan::Language { .. } => {
            NativePluginState::ReadyManifestOnly
        }
        NativePluginRuntimePlan::Wasm { .. } => NativePluginState::ReadyWasm,
        NativePluginRuntimePlan::Process { .. } | NativePluginRuntimePlan::Helper { .. } => {
            NativePluginState::ReadyProcess
        }
        NativePluginRuntimePlan::UnsupportedLegacyJs { .. } => {
            NativePluginState::UnsupportedLegacyJs
        }
    }
}

/// Resolves plugin state while withholding activation until the current
/// sensitive capability request has been approved.
pub fn native_plugin_state_for_manifest(
    manifest: &NativePluginManifest,
    runtime_plan: &NativePluginRuntimePlan,
    config: &NativePluginConfigEntry,
) -> NativePluginState {
    if validate_native_plugin_host(manifest).is_err() {
        return NativePluginState::Error;
    }
    let state = native_plugin_state_for(runtime_plan, config);
    if matches!(
        state,
        NativePluginState::ReadyManifestOnly
            | NativePluginState::ReadyWasm
            | NativePluginState::ReadyProcess
    ) && native_plugin_requires_permission_review(manifest, runtime_plan, config)
    {
        return NativePluginState::Disabled;
    }
    state
}

pub fn native_runtime_kind_label(runtime_plan: &NativePluginRuntimePlan) -> &'static str {
    match runtime_plan {
        NativePluginRuntimePlan::ManifestOnly => "manifest-only",
        NativePluginRuntimePlan::Language { .. } => "language",
        NativePluginRuntimePlan::Wasm { .. } => "wasm",
        NativePluginRuntimePlan::Process { .. } => "process",
        // Permission approvals retain their published feature boundaries after normalization.
        NativePluginRuntimePlan::Helper { definition, .. } => match definition.feature.as_str() {
            "acp" => "acp",
            "remote-desktop" => "remote-desktop",
            "terminal-transport" => "terminal-transport",
            _ => "helper",
        },
        NativePluginRuntimePlan::UnsupportedLegacyJs { .. } => "legacy-js",
    }
}
