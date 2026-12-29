// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Registry state, lifecycle transitions, and host-facing mutations.

use super::*;
use std::io::Read;

/// Official catalog endpoint shipped with OxideTerm builds.
pub const OFFICIAL_NATIVE_PLUGIN_REGISTRY_URL: &str = "https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm-plugins/main/registry/v1/index.json";
pub use oxideterm_plugin_manifest::catalog::OFFICIAL_NATIVE_PLUGIN_REGISTRY_V2_URL;
const NATIVE_PLUGIN_REGISTRY_VERSION: u32 = 1;
// The catalog is metadata, not a package transport. Keep malformed endpoints
// from allocating package-sized responses on the application runtime.
pub(crate) use oxideterm_plugin_manifest::catalog::MAX_CATALOG_BYTES as NATIVE_PLUGIN_REGISTRY_MAX_BYTES;
const PORTABLE_PLUGIN_PACKAGE_TARGET: &str = "any";

#[derive(Clone, Debug, Default)]
pub struct NativePluginRegistry {
    plugins: Vec<NativePluginInfo>,
    // Discovery fixes the order; activation and permission changes update entries in place.
    security_key_index: Option<usize>,
    diagnostics: Vec<NativePluginDiagnostic>,
    manager_diagnostics: usize,
    contributions: NativePluginContributionStore,
    config: NativePluginGlobalConfig,
    config_path: PathBuf,
    catalog: Option<std::sync::Arc<NativePluginRegistryIndex>>,
    // The next snapshot can withdraw a correction without changing package files.
    package_engines: HashMap<String, Option<oxideterm_plugin_manifest::NativePluginEngines>>,
    catalog_tags: HashMap<String, Vec<String>>,
    catalog_languages: Vec<(String, NativePluginLanguageDefinition)>,
}

impl NativePluginRegistry {
    pub const VCXSRV_ID: &'static str = "com.oxideterm.x11.vcxsrv";

    pub fn discover(settings_path: &Path) -> Self {
        let plugins_dir = native_plugins_dir(settings_path);
        let config_path = native_plugin_config_path(settings_path);
        let config = load_native_plugin_config(&config_path);
        // Phase 1 owns the native plugin config file. Persist a missing file so
        // later enable/disable/error transitions have a stable location without
        // falling back to ad hoc state.
        if !config_path.exists() {
            let _ = save_native_plugin_config(&config_path, &config);
        }
        // Discovery owns the plugin root contract. Creating it here keeps
        // portable profiles, custom data directories, and older packages
        // consistent before users install or manually copy their first plugin.
        let (plugins, diagnostics) = match fs::create_dir_all(&plugins_dir) {
            Ok(()) => discover_native_plugins_in_dir(&plugins_dir, &config),
            Err(error) => (
                Vec::new(),
                vec![NativePluginDiagnostic {
                    plugin_dir: plugins_dir,
                    plugin_id: None,
                    message: format!("Cannot create plugin directory: {error}"),
                }],
            ),
        };
        let mut registry = Self {
            security_key_index: plugins
                .iter()
                .position(|plugin| plugin.manifest.id == "com.oxideterm.auth.fido2"),
            plugins,
            diagnostics,
            config,
            config_path,
            ..Self::default()
        };
        let installed_ids = registry
            .plugins
            .iter()
            .map(|plugin| plugin.manifest.id.as_str())
            .collect::<Vec<_>>();
        match load_catalog_cache(settings_path, &installed_ids) {
            Ok(Some(catalog)) => {
                registry.apply_catalog(&catalog);
            }
            Ok(None) => {}
            Err(error) => registry.diagnostics.push(NativePluginDiagnostic {
                plugin_dir: catalog_cache_path(settings_path),
                plugin_id: None,
                message: error,
            }),
        }
        registry.contributions = NativePluginContributionStore::from_plugins(&registry.plugins);
        registry
    }

    pub fn install_catalog(&self) -> Option<std::sync::Arc<NativePluginRegistryIndex>> {
        self.catalog.clone()
    }

    /// Merge into the current configuration, not the one observed before downloading.
    pub fn accept_install(&mut self, receipt: PluginInstallReceipt) {
        let PluginInstallReceipt {
            result,
            effective,
            runtime,
            warnings,
        } = receipt;
        let mut manifest = result.manifest;
        let id = manifest.id.clone();
        let dir = native_plugins_dir_from_config_path(&self.config_path).join(&id);
        self.package_engines.remove(&id);
        if manifest.engines != effective {
            self.package_engines
                .insert(id.clone(), manifest.engines.take());
            manifest.engines = effective;
        }
        let config = self.config.plugins.get(&id).cloned().unwrap_or_default();
        let state = native_plugin_state_for_manifest(&manifest, &runtime, &config);
        self.diagnostics.retain(|d| d.plugin_dir != dir);
        let suffix = self.diagnostics.len() - self.manager_diagnostics;
        self.diagnostics.splice(
            suffix..suffix,
            warnings
                .into_iter()
                .map(|message| native_plugin_diagnostic(&dir, Some(id.clone()), message)),
        );
        self.plugins
            .retain(|p| p.manifest.id != id && p.install_dir != dir);
        self.plugins.push(NativePluginInfo {
            manifest,
            install_dir: dir,
            runtime_plan: runtime,
            config,
            state,
        });
        self.plugins.sort_by(|a, b| {
            a.manifest
                .name
                .cmp(&b.manifest.name)
                .then_with(|| a.manifest.id.cmp(&b.manifest.id))
        });
        self.security_key_index = self
            .plugins
            .iter()
            .position(|p| p.manifest.id == "com.oxideterm.auth.fido2");
        let mut contributions = NativePluginContributionStore::from_plugins(&self.plugins);
        for p in &self.plugins {
            if matches!(
                p.state,
                NativePluginState::Loading | NativePluginState::Active
            ) {
                contributions.copy_runtime_plugin_from(&self.contributions, &p.manifest.id);
            }
        }
        self.contributions = contributions;
    }

    fn apply_catalog(&mut self, catalog: &NativePluginRegistryIndex) -> Vec<String> {
        self.catalog = Some(std::sync::Arc::new(catalog::summaries(catalog)));
        self.catalog_languages = catalog
            .plugins
            .iter()
            .filter(|entry| {
                entry.language.is_some() && Self::registry_entry_supports_current_version(entry)
            })
            .filter_map(|entry| {
                entry
                    .language
                    .clone()
                    .map(|language| (entry.id.clone(), language))
            })
            .collect();
        self.catalog_tags = catalog
            .plugins
            .iter()
            .map(|entry| (entry.id.clone(), entry.tags.clone().unwrap_or_default()))
            .collect();
        let by_id = catalog
            .plugins
            .iter()
            .map(|entry| (entry.id.as_str(), entry))
            .collect::<HashMap<_, _>>();
        let mut changed = Vec::new();
        for plugin in &mut self.plugins {
            let id = &plugin.manifest.id;
            // An unavailable history is not a withdrawal of a verified correction.
            if by_id
                .get(id.as_str())
                .is_some_and(|entry| entry.history_pending())
            {
                continue;
            }
            let correction = by_id
                .get(id.as_str())
                .and_then(|entry| compatibility::catalog_engines(entry, &plugin.manifest.version));
            let previous = &mut plugin.manifest.engines;
            if let Some(engines) = correction {
                if previous.as_ref() == Some(engines) {
                    continue;
                }
                self.package_engines
                    .entry(id.clone())
                    .or_insert_with(|| previous.take());
                *previous = Some(engines.clone());
            } else if let Some(original) = self.package_engines.remove(id) {
                *previous = original;
            } else {
                continue;
            }
            changed.push(id.clone());
            plugin.config = self
                .config
                .plugins
                .get(&plugin.manifest.id)
                .cloned()
                .unwrap_or_default();
            plugin.state = native_plugin_state_for_manifest(
                &plugin.manifest,
                &plugin.runtime_plan,
                &plugin.config,
            );
            if let Err(error) = validate_native_plugin_host(&plugin.manifest) {
                plugin.config.last_error = Some(error);
            }
        }
        changed
    }

    /// Apply a verified startup snapshot without rediscovering packages or reloading user config.
    pub fn refresh_catalog(&mut self, catalog: &NativePluginRegistryIndex) -> Vec<String> {
        let settings = settings_path_from_native_plugin_config_path(&self.config_path);
        let cache = catalog_cache_path(&settings);
        self.diagnostics
            .retain(|diagnostic| diagnostic.plugin_dir != cache);
        let changed = self.apply_catalog(catalog);
        if !changed.is_empty() {
            let mut contributions = NativePluginContributionStore::from_plugins(&self.plugins);
            for plugin in &self.plugins {
                if matches!(
                    plugin.state,
                    NativePluginState::Loading | NativePluginState::Active
                ) {
                    contributions
                        .copy_runtime_plugin_from(&self.contributions, &plugin.manifest.id);
                }
            }
            self.contributions = contributions;
        }
        changed
    }

    pub fn plugins(&self) -> &[NativePluginInfo] {
        &self.plugins
    }

    pub fn ai_tool_inventory(&self) -> serde_json::Value {
        let plugins = self
            .plugins
            .iter()
            .map(|plugin| {
                serde_json::json!({
                    "id": plugin.manifest.id,
                    "name": plugin.manifest.name,
                    "version": plugin.manifest.version,
                    "state": ai_plugin_state_label(plugin.state),
                    "enabled": plugin.config.enabled,
                    "requestedCapabilities": plugin.manifest.permissions.capabilities,
                    "approvedCapabilities": plugin.config.approved_capabilities,
                    "contributions": {
                        "aiTools": plugin.manifest.contributes.as_ref()
                            .and_then(|contributes| contributes.ai_tools.as_ref())
                            .map_or(0, Vec::len),
                        "hostMonitors": plugin.manifest.contributes.as_ref()
                            .and_then(|contributes| contributes.host_monitors.as_ref())
                            .map_or(0, Vec::len),
                        "apiCommands": plugin.manifest.contributes.as_ref()
                            .and_then(|contributes| contributes.api_commands.as_ref())
                            .map_or(0, Vec::len),
                    }
                })
            })
            .collect::<Vec<_>>();
        serde_json::json!({ "plugins": plugins })
    }

    pub fn catalog_languages(&self) -> &[(String, NativePluginLanguageDefinition)] {
        &self.catalog_languages
    }

    pub fn preserve_unchanged_runtimes(&mut self, previous: &Self) {
        for plugin in &mut self.plugins {
            if !matches!(
                plugin.state,
                NativePluginState::ReadyWasm
                    | NativePluginState::ReadyProcess
                    | NativePluginState::Loading
                    | NativePluginState::Active
            ) {
                continue;
            }
            let Some(old) = previous.plugins.iter().find(|old| {
                old.manifest == plugin.manifest
                    && old.install_dir == plugin.install_dir
                    && old.runtime_plan == plugin.runtime_plan
                    && matches!(
                        old.state,
                        NativePluginState::Loading | NativePluginState::Active
                    )
            }) else {
                continue;
            };
            plugin.state = old.state;
            self.contributions
                .copy_runtime_plugin_from(&previous.contributions, &plugin.manifest.id);
        }
    }

    pub fn installed_tags<'a>(&'a self, plugin: &'a NativePluginInfo) -> &'a [String] {
        self.catalog_tags
            .get(&plugin.manifest.id)
            .map(Vec::as_slice)
            .or(plugin.manifest.tags.as_deref())
            .unwrap_or_default()
    }

    pub fn catalog_tags(&self, plugin_id: &str) -> &[String] {
        self.catalog_tags
            .get(plugin_id)
            .map(Vec::as_slice)
            .or_else(|| {
                self.plugins
                    .iter()
                    .find(|plugin| plugin.manifest.id == plugin_id)
                    .and_then(|plugin| plugin.manifest.tags.as_deref())
            })
            .unwrap_or_default()
    }

    pub fn diagnostics(&self) -> &[NativePluginDiagnostic] {
        &self.diagnostics
    }

    pub fn contributions(&self) -> &NativePluginContributionStore {
        &self.contributions
    }

    #[allow(dead_code)]
    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    #[allow(dead_code)]
    pub fn configured_plugin_count(&self) -> usize {
        self.config.plugins.len()
    }

    pub fn process_activation_plans(&self) -> Vec<NativePluginProcessActivationPlan> {
        self.plugins
            .iter()
            .filter_map(|plugin| {
                if !matches!(plugin.state, NativePluginState::ReadyProcess) {
                    return None;
                }
                let NativePluginRuntimePlan::Process { entry } = &plugin.runtime_plan else {
                    return None;
                };
                Some(NativePluginProcessActivationPlan {
                    plugin_id: plugin.manifest.id.clone(),
                    manifest: plugin.manifest.clone(),
                    install_dir: plugin.install_dir.clone(),
                    entry: entry.clone(),
                })
            })
            .collect()
    }

    /// Activation plan for one installed process plugin regardless of its
    /// current runtime state. Registry state can lag a just-completed
    /// deactivation, and on-demand activation (mode-gated plugins) must still
    /// be able to restart such a runtime.
    pub fn process_activation_plan(
        &self,
        plugin_id: &str,
    ) -> Option<NativePluginProcessActivationPlan> {
        let plugin = self
            .plugins
            .iter()
            .find(|plugin| plugin.manifest.id == plugin_id)?;
        let NativePluginRuntimePlan::Process { entry } = &plugin.runtime_plan else {
            return None;
        };
        Some(NativePluginProcessActivationPlan {
            plugin_id: plugin.manifest.id.clone(),
            manifest: plugin.manifest.clone(),
            install_dir: plugin.install_dir.clone(),
            entry: entry.clone(),
        })
    }

    /// ACP processes are launched lazily by the ACP owner, never by the plugin supervisor.
    pub fn acp_agents(&self) -> Vec<NativePluginAcpAgent> {
        self.plugins
            .iter()
            .filter_map(|plugin| {
                if !native_plugin_state_is_active_like(plugin.state)
                    || native_plugin_requires_permission_review(
                        &plugin.manifest,
                        &plugin.runtime_plan,
                        &plugin.config,
                    )
                {
                    return None;
                }
                let entry = plugin.runtime_plan.helper_entry("acp", "acp", 1)?;
                let root = plugin.install_dir.canonicalize().ok()?;
                let command = root.join(entry).canonicalize().ok()?;
                if !command.starts_with(&root) || !command.is_file() {
                    return None;
                }
                Some(NativePluginAcpAgent {
                    plugin_id: plugin.manifest.id.clone(),
                    name: plugin.manifest.name.clone(),
                    version: plugin.manifest.version.clone(),
                    command,
                })
            })
            .collect()
    }

    /// The terminal session owns this process and its private pipe.
    pub fn mosh_executable(&self) -> Option<PathBuf> {
        self.terminal_transport_executable("com.oxideterm.terminal.mosh", "oxideterm-mosh")
    }

    pub fn et_executable(&self) -> Option<PathBuf> {
        self.terminal_transport_executable("com.oxideterm.terminal.et", "oxideterm-et")
    }

    fn terminal_transport_executable(&self, id: &str, protocol: &str) -> Option<PathBuf> {
        self.approved_helper_executable(id, "terminal-transport", protocol)
    }

    #[cfg(windows)]
    pub fn vcxsrv_executable(&self) -> Option<PathBuf> {
        self.approved_helper_executable(Self::VCXSRV_ID, "x11-server", "vcxsrv")
    }

    fn approved_helper_executable(
        &self,
        id: &str,
        feature: &str,
        protocol: &str,
    ) -> Option<PathBuf> {
        self.plugins.iter().find_map(|plugin| {
            if plugin.manifest.id != id
                || !native_plugin_state_is_active_like(plugin.state)
                || native_plugin_requires_permission_review(
                    &plugin.manifest,
                    &plugin.runtime_plan,
                    &plugin.config,
                )
            {
                return None;
            }
            let entry = plugin.runtime_plan.helper_entry(feature, protocol, 1)?;
            let root = plugin.install_dir.canonicalize().ok()?;
            let command = root.join(entry).canonicalize().ok()?;
            (command.starts_with(&root) && command.is_file()).then_some(command)
        })
    }

    /// Only the approved FIDO provider may receive private SSH key handles.
    pub fn security_key_executable(&self) -> Option<PathBuf> {
        self.security_key_paths().map(|(_, executable)| executable)
    }

    /// Retain the configured path as well as the approved target so the signing
    /// worker can detect a redirected helper immediately before launch.
    pub fn security_key_paths(&self) -> Option<(PathBuf, PathBuf)> {
        let plugin = self.plugins.get(self.security_key_index?)?;
        if !native_plugin_state_is_active_like(plugin.state)
            || native_plugin_requires_permission_review(
                &plugin.manifest,
                &plugin.runtime_plan,
                &plugin.config,
            )
        {
            return None;
        }
        let entry =
            plugin
                .runtime_plan
                .helper_entry("ssh-authentication", "oxideterm-security-key", 1)?;
        let root = plugin.install_dir.canonicalize().ok()?;
        let source = plugin.install_dir.join(entry);
        let command = source.canonicalize().ok()?;
        (command.starts_with(&root) && command.is_file()).then_some((source, command))
    }

    pub fn file_preview_provider(&self, mime_type: &str) -> Option<(NativePluginInfo, String)> {
        self.plugins.iter().find_map(|plugin| {
            if !native_plugin_state_is_active_like(plugin.state)
                || native_plugin_requires_permission_review(
                    &plugin.manifest,
                    &plugin.runtime_plan,
                    &plugin.config,
                )
            {
                return None;
            }
            let preview = plugin
                .manifest
                .contributes
                .as_ref()?
                .file_previews
                .as_ref()?
                .iter()
                .find(|preview| preview.mime_types.iter().any(|value| value == mime_type))?;
            Some((plugin.clone(), preview.command.clone()))
        })
    }

    /// UI status uses discovered metadata; executable paths are checked when a connection starts.
    pub fn enabled_remote_desktop_plugin_ids(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> impl Iterator<Item = &str> {
        self.enabled_remote_desktop_plugins(protocol)
            .map(|(id, _)| id)
    }

    /// Returns an installed plugin for `protocol` regardless of enabled state,
    /// preferring active providers, then disabled providers, then other matches.
    pub fn installed_remote_desktop_plugin(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> Option<&NativePluginInfo> {
        let official_id = format!("com.oxideterm.remote-desktop.{}", protocol.provider_id());
        let matches_protocol = |plugin: &&NativePluginInfo| {
            plugin
                .manifest
                .contributes
                .as_ref()
                .and_then(|contributes| contributes.remote_desktop.as_ref())
                .is_some_and(|definition| definition.protocol == protocol)
                || plugin.manifest.id == official_id
        };
        self.plugins
            .iter()
            .filter(matches_protocol)
            .min_by_key(|plugin| {
                if native_plugin_state_is_active_like(plugin.state)
                    && !native_plugin_requires_permission_review(
                        &plugin.manifest,
                        &plugin.runtime_plan,
                        &plugin.config,
                    )
                    && plugin
                        .runtime_plan
                        .helper_entry(
                            "remote-desktop",
                            "oxideterm-remote-desktop",
                            oxideterm_remote_desktop::REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION,
                        )
                        .is_some()
                {
                    0u8
                } else if plugin.state == NativePluginState::Disabled {
                    1u8
                } else {
                    2u8
                }
            })
    }

    pub fn enabled_remote_desktop_plugins(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> impl Iterator<
        Item = (
            &str,
            &oxideterm_remote_desktop::RemoteDesktopProviderCapabilities,
        ),
    > {
        self.plugins.iter().filter_map(move |plugin| {
            if !native_plugin_state_is_active_like(plugin.state)
                || native_plugin_requires_permission_review(
                    &plugin.manifest,
                    &plugin.runtime_plan,
                    &plugin.config,
                )
            {
                return None;
            }
            plugin.runtime_plan.helper_entry(
                "remote-desktop",
                "oxideterm-remote-desktop",
                oxideterm_remote_desktop::REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION,
            )?;
            let definition = plugin
                .manifest
                .contributes
                .as_ref()?
                .remote_desktop
                .as_ref()?;
            (definition.protocol == protocol)
                .then_some((plugin.manifest.id.as_str(), &definition.capabilities))
        })
    }

    /// Protocol helpers use the session-owned binary transport, not plugin messages.
    pub fn remote_desktop_providers(
        &self,
    ) -> Vec<oxideterm_remote_desktop::RemoteDesktopProviderManifest> {
        self.plugins
            .iter()
            .filter_map(|plugin| {
                if !native_plugin_state_is_active_like(plugin.state)
                    || native_plugin_requires_permission_review(
                        &plugin.manifest,
                        &plugin.runtime_plan,
                        &plugin.config,
                    )
                {
                    return None;
                }
                let entry = plugin.runtime_plan.helper_entry(
                    "remote-desktop",
                    "oxideterm-remote-desktop",
                    oxideterm_remote_desktop::REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION,
                )?;
                let definition = plugin
                    .manifest
                    .contributes
                    .as_ref()?
                    .remote_desktop
                    .as_ref()?;
                let root = plugin.install_dir.canonicalize().ok()?;
                let command = root.join(entry).canonicalize().ok()?;
                if !command.starts_with(&root) || !command.is_file() {
                    return None;
                }
                Some(oxideterm_remote_desktop::RemoteDesktopProviderManifest {
                    id: plugin.manifest.id.clone(),
                    name: plugin.manifest.name.clone(),
                    description: plugin.manifest.description.clone().unwrap_or_default(),
                    version: plugin.manifest.version.clone(),
                    protocol: definition.protocol,
                    entry: oxideterm_remote_desktop::RemoteDesktopProviderEntry {
                        command: command.to_string_lossy().into_owned(),
                        args: vec!["--stdio".into()],
                        working_dir: Some(root.to_string_lossy().into_owned()),
                    },
                    capabilities: definition.capabilities.clone(),
                    ui: None,
                })
            })
            .collect()
    }

    pub fn wasm_activation_plans(&self) -> Vec<NativePluginWasmActivationPlan> {
        self.plugins
            .iter()
            .filter_map(|plugin| {
                if !matches!(plugin.state, NativePluginState::ReadyWasm) {
                    return None;
                }
                let NativePluginRuntimePlan::Wasm { entry } = &plugin.runtime_plan else {
                    return None;
                };
                Some(NativePluginWasmActivationPlan {
                    plugin_id: plugin.manifest.id.clone(),
                    manifest: plugin.manifest.clone(),
                    install_dir: plugin.install_dir.clone(),
                    entry: entry.clone(),
                })
            })
            .collect()
    }

    #[allow(dead_code)]
    pub fn install_plugin_package(
        settings_path: &Path,
        expected_id: &str,
        checksum: Option<&str>,
        package_bytes: &[u8],
    ) -> Result<NativePluginManifest, String> {
        Self::install_managed_plugin_package(
            settings_path,
            expected_id,
            checksum,
            package_bytes,
            true,
        )
        .map(|result| result.manifest)
    }

    /// Installs a verified package only after its manifest identity is known.
    pub fn install_managed_plugin_package(
        settings_path: &Path,
        expected_id: &str,
        checksum: Option<&str>,
        package_bytes: &[u8],
        overwrite: bool,
    ) -> Result<NativePluginUrlInstallResult, String> {
        validate_native_plugin_id(expected_id)?;
        install_native_plugin_package_bytes(
            settings_path,
            package_bytes,
            checksum,
            overwrite,
            Some(expected_id),
        )
    }

    /// Validates an archive without installing it or applying local catalog policy.
    pub fn inspect_plugin_package_bytes(
        package_bytes: &[u8],
    ) -> Result<NativePluginPackagePreview, String> {
        let archive_size_bytes = package_bytes.len() as u64;
        validate_native_plugin_package_size(archive_size_bytes)?;
        let archive_format = native_plugin_archive_format(package_bytes)?;
        let staging_dir = tempfile::tempdir()
            .map_err(|error| format!("Failed to create plugin inspection staging dir: {error}"))?;
        extract_native_plugin_archive(package_bytes, staging_dir.path()).map_err(|e| e.message)?;
        let (_, manifest, _, _) = validate_native_plugin_staged_package(staging_dir.path())?;
        Ok(NativePluginPackagePreview {
            manifest,
            sha256: native_plugin_sha256_hex(package_bytes),
            archive_size_bytes,
            archive_format,
        })
    }

    /// Reads a local package once so installation can use the exact bytes inspected.
    pub fn read_and_inspect_plugin_package_file(
        path: &Path,
    ) -> Result<(Vec<u8>, NativePluginPackagePreview), String> {
        let file = fs::File::open(path)
            .map_err(|error| format!("Failed to open plugin package: {error}"))?;
        let size = file
            .metadata()
            .map_err(|error| format!("Failed to inspect plugin package file: {error}"))?
            .len();
        validate_native_plugin_package_size(size)?;
        let mut bytes = Vec::new();
        file.take(PLUGIN_PACKAGE_MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("Failed to read plugin package: {error}"))?;
        let preview = Self::inspect_plugin_package_bytes(&bytes)?;
        Ok((bytes, preview))
    }

    /// Installs local package bytes, replacing an existing plugin only when requested.
    pub fn install_plugin_package_from_bytes(
        settings_path: &Path,
        package_bytes: &[u8],
        checksum: Option<&str>,
        overwrite: bool,
    ) -> Result<NativePluginUrlInstallResult, String> {
        install_native_plugin_package_bytes(settings_path, package_bytes, checksum, overwrite, None)
    }

    #[allow(dead_code)]
    pub async fn fetch_plugin_registry(url: &str) -> Result<NativePluginRegistryIndex, String> {
        let body = catalog::download_metadata(url, NATIVE_PLUGIN_REGISTRY_MAX_BYTES)
            .await
            .map_err(|error| error.to_string())?;
        let registry: NativePluginRegistryIndex =
            serde_json::from_slice(&body).map_err(|_| "Invalid plugin catalog JSON".to_string())?;
        validate_native_plugin_registry(&registry)?;
        catalog::validate_history_origins(url, &registry)?;
        Ok(registry)
    }

    pub async fn fetch_official_plugin_registry() -> Result<NativePluginRegistryIndex, String> {
        // Frozen v1 cannot replace newer compatibility corrections when v2 is
        // unavailable. The workspace keeps its last valid cache on fetch failure.
        Self::fetch_plugin_registry(OFFICIAL_NATIVE_PLUGIN_REGISTRY_V2_URL).await
    }

    /// Reopen the validated summary and installed histories saved by startup discovery.
    pub fn cached_official_catalog(
        settings_path: &Path,
        installed_ids: &[String],
    ) -> Result<Option<NativePluginRegistryIndex>, String> {
        let ids = installed_ids.iter().map(String::as_str).collect::<Vec<_>>();
        load_catalog_cache(settings_path, &ids)
    }

    pub fn cache_marketplace_refresh(
        settings: &Path,
        index: &NativePluginRegistryIndex,
        installed: &[String],
    ) -> Result<(), String> {
        let mut summary = catalog::summaries(index);
        if index
            .plugins
            .iter()
            .any(|e| e.history_pending() && installed.contains(&e.id))
            && let Some(previous) = load_catalog_cache(settings, &[])?
        {
            for (saved, received) in summary.plugins.iter_mut().zip(&index.plugins) {
                if received.history_pending()
                    && installed.contains(&received.id)
                    && let Some(old) = previous.plugins.iter().find(|p| p.id == received.id)
                {
                    *saved = old.clone();
                }
            }
        }
        Self::write_catalog_summary(settings, &summary)
    }

    pub fn cache_official_catalog(
        settings_path: &Path,
        catalog: &NativePluginRegistryIndex,
    ) -> Result<(), String> {
        validate_native_plugin_registry(catalog)?;
        Self::write_catalog_summary(settings_path, &catalog::summaries(catalog))
    }

    fn write_catalog_summary(
        settings_path: &Path,
        summary: &NativePluginRegistryIndex,
    ) -> Result<(), String> {
        let bytes = serde_json::to_vec(summary).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > NATIVE_PLUGIN_REGISTRY_MAX_BYTES {
            return Err("Plugin catalog cache exceeds size limit".into());
        }
        oxideterm_atomic_file::durable_write(&catalog_cache_path(settings_path), &bytes)
            .map_err(|error| format!("Cannot save plugin catalog cache: {error}"))
    }

    /// Resolves one immutable package without exposing platform selection to the UI.
    pub fn resolve_registry_package(
        entry: &NativePluginRegistryEntry,
    ) -> Result<NativePluginRegistryPackage, String> {
        let host_target = native_plugin_host_target().ok_or_else(|| {
            format!(
                "Plugin packages are not available for {}/{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        })?;
        resolve_registry_package_for_target(entry, host_target)
    }

    /// Resolve both badges and the install target in a single pass. The listing
    /// only needs one asset, never the package matrix for every platform.
    pub fn marketplace_listing(
        entry: &NativePluginRegistryEntry,
    ) -> (NativePluginRegistryEntry, Option<(String, String)>) {
        let mut listing = catalog::metadata(entry);
        listing.version = entry.version.clone();
        listing.engines = entry.engines.clone();
        listing.min_oxideterm_version = entry.min_oxideterm_version.clone();
        let (Some(target), Ok(host)) = (
            native_plugin_host_target(),
            semver::Version::parse(oxideterm_environment::app_version()),
        ) else {
            return (listing, None);
        };
        if entry.releases.is_empty() {
            listing
                .packages
                .extend(resolve_registry_package_for_target(entry, target).ok());
            let newer = (!listing.packages.is_empty()
                && !registry_entry_supports_version(entry, &host))
            .then(|| {
                let requirement = entry
                    .engines
                    .as_ref()
                    .and_then(|e| e.oxideterm.clone())
                    .or_else(|| {
                        entry
                            .min_oxideterm_version
                            .as_ref()
                            .map(|s| format!(">={s}"))
                    })
                    .unwrap_or_default();
                (entry.version.clone(), requirement)
            });
            return (listing, newer);
        }
        let (compatible, latest) = release_pair(entry, &host, target);
        let newer = latest
            .filter(|last| {
                compatible.is_none_or(|c| native_plugin_version_is_newer(&last.version, &c.version))
            })
            .map(|last| {
                (
                    last.version.clone(),
                    last.effective_engines()
                        .oxideterm
                        .clone()
                        .unwrap_or_default(),
                )
            });
        if let Some(selected) = compatible.or(latest) {
            listing.version = selected.version.clone();
            listing.engines = Some(selected.effective_engines().clone());
            listing.min_oxideterm_version = None;
            listing.packages.extend(
                selected
                    .packages
                    .iter()
                    .find(|p| p.target == target)
                    .or_else(|| {
                        selected
                            .packages
                            .iter()
                            .find(|p| p.target == PORTABLE_PLUGIN_PACKAGE_TARGET)
                    })
                    .cloned(),
            );
        }
        // A resolved history with no matching target is unavailable, not loading.
        listing.history = None;
        (listing, newer)
    }

    /// Returns the highest release usable by both this app and this platform.
    pub fn select_registry_release(
        entry: &NativePluginRegistryEntry,
    ) -> Option<NativePluginRegistryEntry> {
        select_registry_release_for(
            entry,
            oxideterm_environment::app_version(),
            native_plugin_host_target()?,
            true,
        )
    }

    /// Allows the UI to explain why a newer platform release cannot be installed.
    pub fn latest_registry_release(
        entry: &NativePluginRegistryEntry,
    ) -> Option<NativePluginRegistryEntry> {
        select_registry_release_for(
            entry,
            oxideterm_environment::app_version(),
            native_plugin_host_target()?,
            false,
        )
    }

    pub fn registry_entry_supports_current_host(entry: &NativePluginRegistryEntry) -> bool {
        Self::resolve_registry_package(entry).is_ok()
    }

    pub fn registry_entry_supports_current_version(entry: &NativePluginRegistryEntry) -> bool {
        semver::Version::parse(oxideterm_environment::app_version())
            .is_ok_and(|host| registry_entry_supports_version(entry, &host))
    }

    pub fn has_registry_update(entry: &NativePluginRegistryEntry, installed: &str) -> bool {
        let Some(target) = native_plugin_host_target() else {
            return false;
        };
        let Ok(host) = semver::Version::parse(oxideterm_environment::app_version()) else {
            return false;
        };
        if entry.releases.is_empty() {
            return Self::registry_entry_is_update(entry, installed)
                && registry_entry_supports_version(entry, &host)
                && (entry.packages.iter().any(|package| {
                    package.target == target || package.target == PORTABLE_PLUGIN_PACKAGE_TARGET
                }) || !entry.download_url.trim().is_empty());
        }
        matching_release(entry, &host, target, true)
            .is_some_and(|release| native_plugin_version_is_newer(&release.version, installed))
    }

    pub fn registry_entry_is_update(
        entry: &NativePluginRegistryEntry,
        installed_version: &str,
    ) -> bool {
        native_plugin_version_is_newer(&entry.version, installed_version)
    }

    #[allow(dead_code)]
    pub async fn install_plugin_package_from_url(
        settings_path: &Path,
        download_url: &str,
        checksum: Option<&str>,
        overwrite: bool,
    ) -> Result<NativePluginUrlInstallResult, String> {
        Self::install_url(settings_path, None, download_url, checksum, overwrite).await
    }

    /// Installs a marketplace package only after its catalog identity and
    /// required digest have been checked against the package manifest.
    pub async fn install_managed_plugin_package_from_url(
        settings_path: &Path,
        expected_id: &str,
        download_url: &str,
        checksum: &str,
        overwrite: bool,
    ) -> Result<NativePluginUrlInstallResult, String> {
        if checksum.trim().is_empty() {
            return Err("Marketplace plugin package is missing SHA-256".to_string());
        }
        Self::install_url(
            settings_path,
            Some(expected_id),
            download_url,
            Some(checksum),
            overwrite,
        )
        .await
    }

    async fn install_url(
        settings: &Path,
        id: Option<&str>,
        url: &str,
        checksum: Option<&str>,
        overwrite: bool,
    ) -> Result<NativePluginUrlInstallResult, String> {
        let package = Self::prepare_plugin_url(
            settings.to_owned(),
            id.map(str::to_owned),
            None,
            url,
            checksum,
            None,
            |_, _| {},
        )
        .await
        .map_err(|e| format!("Package preparation failed: {e:?}"))?;
        tokio::task::spawn_blocking(move || package.commit(overwrite).map(|r| r.result))
            .await
            .map_err(|_| "Plugin installation interrupted".to_string())?
    }

    pub async fn prepare_plugin_url(
        settings: PathBuf,
        expected_id: Option<String>,
        release: Option<(String, Option<u64>)>,
        url: &str,
        checksum: Option<&str>,
        catalog: Option<std::sync::Arc<NativePluginRegistryIndex>>,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<PreparedPluginInstall, PackageFailure> {
        if expected_id.is_some() && checksum.is_none_or(|digest| digest.trim().is_empty()) {
            return Err(PackageFailure::Integrity);
        }
        let (bytes, actual) =
            download_native_plugin_package(url, release.as_ref().and_then(|r| r.1), progress)
                .await?;
        if let Some(expected) = checksum {
            verify_native_plugin_checksum(&actual, expected)
                .map_err(|_| PackageFailure::Integrity)?;
        }
        tokio::task::spawn_blocking(move || {
            PreparedPluginInstall::stage(
                &settings,
                &bytes,
                actual,
                expected_id.as_deref(),
                release.as_ref().map(|r| r.0.as_str()),
                catalog.as_deref(),
            )
            .map_err(|(kind, _)| kind)
        })
        .await
        .map_err(|_| PackageFailure::Internal)?
    }

    #[allow(dead_code)]
    pub fn check_plugin_updates(
        registry: impl std::borrow::Borrow<NativePluginRegistryIndex>,
        installed: &[NativePluginInstalledInfo],
    ) -> Vec<NativePluginRegistryEntry> {
        let installed_versions = installed
            .iter()
            .map(|plugin| (plugin.id.as_str(), plugin.version.as_str()))
            .collect::<HashMap<_, _>>();
        registry
            .borrow()
            .plugins
            .iter()
            .filter(|entry| installed_versions.contains_key(entry.id.as_str()))
            .filter_map(Self::select_registry_release)
            .filter(|entry| {
                installed_versions
                    .get(entry.id.as_str())
                    .is_some_and(|version| Self::registry_entry_is_update(entry, version))
            })
            .collect()
    }

    pub fn uninstall_plugin(
        &mut self,
        plugin_id: &str,
        remove_settings: bool,
    ) -> Result<(), String> {
        validate_native_plugin_id(plugin_id)?;
        let plugin_dir = native_plugins_dir_from_config_path(&self.config_path).join(plugin_id);
        if !plugin_dir.exists() {
            return Err(format!("Plugin \"{plugin_id}\" is not installed"));
        }
        if !plugin_dir.join(PLUGIN_MANIFEST_FILENAME).exists() {
            return Err(format!(
                "Directory \"{plugin_id}\" does not appear to be a valid plugin"
            ));
        }

        fs::remove_dir_all(&plugin_dir)
            .map_err(|error| format!("Failed to remove plugin directory: {error}"))?;
        self.cleanup_runtime_plugin_contributions(plugin_id);
        self.config.plugins.remove(plugin_id);
        if remove_settings {
            self.config.settings.remove(plugin_id);
            self.config.storage.remove(plugin_id);
        }
        save_native_plugin_config(&self.config_path, &self.config)?;
        let settings_path = settings_path_from_native_plugin_config_path(&self.config_path);
        let mut refreshed = NativePluginRegistry::discover(&settings_path);
        refreshed.preserve_unchanged_runtimes(self);
        *self = refreshed;
        Ok(())
    }

    pub fn mark_runtime_loading(&mut self, plugin_id: &str) -> Result<(), String> {
        self.set_runtime_state(plugin_id, NativePluginState::Loading, None)
    }

    pub fn mark_runtime_active(&mut self, plugin_id: &str) -> Result<(), String> {
        self.set_runtime_state(plugin_id, NativePluginState::Active, None)
    }

    pub fn mark_runtime_error(&mut self, plugin_id: &str, message: String) -> Result<(), String> {
        self.set_runtime_state(plugin_id, NativePluginState::Error, Some(message.clone()))?;
        self.record_manager_error(plugin_id.to_string(), message);
        Ok(())
    }

    fn set_runtime_state(
        &mut self,
        plugin_id: &str,
        state: NativePluginState,
        last_error: Option<String>,
    ) -> Result<(), String> {
        validate_native_plugin_id(plugin_id)?;
        let plugin = self
            .plugins
            .iter_mut()
            .find(|plugin| plugin.manifest.id == plugin_id)
            .ok_or_else(|| format!("Plugin \"{plugin_id}\" is not discovered"))?;
        if matches!(
            state,
            NativePluginState::Active | NativePluginState::Loading
        ) {
            validate_native_plugin_host(&plugin.manifest)?;
        }
        // Tauri stores transient plugin lifecycle separately from persisted
        // plugin-config. Native keeps active/loading in memory while persisting
        // runtime errors so Plugin Manager still explains failed activation
        // after restart.
        plugin.state = state;
        if let Some(error) = last_error {
            plugin.config.last_error = Some(error.clone());
            let entry = self
                .config
                .plugins
                .entry(plugin_id.to_string())
                .or_default();
            entry.last_error = Some(error);
            entry.runtime_kind = Some(native_runtime_kind_label(&plugin.runtime_plan).to_string());
            save_native_plugin_config(&self.config_path, &self.config)?;
        } else if matches!(
            state,
            NativePluginState::Active | NativePluginState::Loading
        ) {
            plugin.config.last_error = None;
        }
        Ok(())
    }

    // Phase 3 process/WASM bridges feed dynamic registrations through these
    // entry points once WorkspaceApp owns live runtime supervisors.
    #[allow(dead_code)]
    pub fn apply_runtime_registration(
        &mut self,
        registration: PluginRegistration,
    ) -> Result<(), String> {
        validate_native_plugin_id(&registration.plugin_id)?;
        let plugin = self
            .plugins
            .iter()
            .find(|plugin| plugin.manifest.id == registration.plugin_id)
            .ok_or_else(|| format!("Plugin \"{}\" is not discovered", registration.plugin_id))?;
        let plugin_name = plugin.manifest.name.clone();
        if registration.kind == PluginRegistrationKind::TerminalShortcut {
            return self.contributions.apply_runtime_terminal_shortcut(
                registration,
                plugin_name,
                &plugin.manifest,
            );
        }
        if registration.kind == PluginRegistrationKind::Tab {
            return self.contributions.apply_runtime_tab_view(
                registration,
                plugin_name,
                &plugin.manifest,
            );
        }
        if registration.kind == PluginRegistrationKind::SidebarPanel {
            return self.contributions.apply_runtime_sidebar_panel(
                registration,
                plugin_name,
                &plugin.manifest,
            );
        }
        if registration.kind == PluginRegistrationKind::ActivityBarItem {
            return self.contributions.apply_runtime_activity_bar_item(
                registration,
                plugin_name,
                &plugin.manifest,
            );
        }
        if matches!(
            registration.kind,
            PluginRegistrationKind::TerminalInputInterceptor
                | PluginRegistrationKind::TerminalOutputProcessor
        ) {
            return self.contributions.apply_runtime_terminal_hook(
                registration,
                plugin_name,
                &plugin.manifest,
            );
        }
        self.contributions
            .apply_runtime_registration(registration, plugin_name)
    }

    #[allow(dead_code)]
    pub fn dispose_runtime_registration(&mut self, plugin_id: &str, registration_id: &str) -> bool {
        self.contributions
            .dispose_runtime_registration(plugin_id, registration_id)
    }

    #[allow(dead_code)]
    pub fn cleanup_runtime_plugin_contributions(&mut self, plugin_id: &str) -> usize {
        self.contributions
            .cleanup_runtime_plugin_contributions(plugin_id)
    }

    // Process/WASM runtimes emit protocol messages, while this registry owns
    // the host-visible contribution rows. Keep the bridge explicit so runtime
    // transports cannot mutate UI state outside the same validation path used
    // by manifest-only contributions.
    #[allow(dead_code)]
    pub fn apply_runtime_outbound_message(
        &mut self,
        plugin_id: &str,
        message: &PluginOutboundMessage,
    ) -> Result<(), String> {
        validate_native_plugin_id(plugin_id)?;
        match message {
            PluginOutboundMessage::RegisterContribution { registration } => {
                if registration.plugin_id != plugin_id {
                    return Err(format!(
                        "Runtime registration plugin id \"{}\" does not match owner \"{}\"",
                        registration.plugin_id, plugin_id
                    ));
                }
                self.apply_runtime_registration(registration.clone())
            }
            PluginOutboundMessage::DisposeContribution { registration_id } => {
                self.dispose_runtime_registration(plugin_id, registration_id);
                Ok(())
            }
            PluginOutboundMessage::RuntimeError { error } => {
                self.record_manager_error(plugin_id.to_string(), error.message.clone());
                Ok(())
            }
            PluginOutboundMessage::Log { level, message } => {
                if matches!(level, PluginRuntimeLogLevel::Error) {
                    self.record_manager_error(plugin_id.to_string(), message.clone());
                }
                Ok(())
            }
            PluginOutboundMessage::RuntimeReady
            | PluginOutboundMessage::ReportProgress { .. }
            | PluginOutboundMessage::EmitEvent { .. }
            | PluginOutboundMessage::CallHostApi { .. } => Ok(()),
        }
    }

    pub fn record_manager_error(&mut self, plugin_id: String, mut message: String) {
        // Discovery diagnostics precede the rolling runtime suffix and must survive it.
        const MAX_RUNTIME_DIAGNOSTICS: usize = 128;
        const MAX_DIAGNOSTIC_BYTES: usize = 4096;
        if message.len() > MAX_DIAGNOSTIC_BYTES {
            message = message[..message.floor_char_boundary(MAX_DIAGNOSTIC_BYTES)].to_owned();
        }
        if self.manager_diagnostics == MAX_RUNTIME_DIAGNOSTICS {
            self.diagnostics
                .remove(self.diagnostics.len() - self.manager_diagnostics);
        } else {
            self.manager_diagnostics += 1;
        }
        // Manager-side persistence failures should be visible in the same
        // diagnostics stream as manifest validation failures instead of being
        // lost in stdout/stderr.
        self.diagnostics.push(NativePluginDiagnostic {
            plugin_dir: self.config_path.clone(),
            plugin_id: Some(plugin_id),
            message,
        });
    }

    pub fn set_plugin_enabled(&mut self, plugin_id: &str, enabled: bool) -> Result<(), String> {
        validate_native_plugin_id(plugin_id)?;
        let plugin_snapshot = self
            .plugins
            .iter()
            .find(|plugin| plugin.manifest.id == plugin_id)
            .cloned()
            .ok_or_else(|| format!("Plugin \"{plugin_id}\" is not discovered"))?;

        if enabled {
            validate_native_plugin_host(&plugin_snapshot.manifest)?;
        }

        if matches!(
            plugin_snapshot.runtime_plan,
            NativePluginRuntimePlan::UnsupportedLegacyJs { .. }
        ) && enabled
        {
            return Err(
                "Legacy Tauri JavaScript plugins cannot be enabled in native mode".to_string(),
            );
        }

        let entry = self
            .config
            .plugins
            .entry(plugin_id.to_string())
            .or_default();
        entry.enabled = enabled;
        entry.install_path = Some(plugin_snapshot.install_dir.display().to_string());
        let runtime_kind = native_runtime_kind_label(&plugin_snapshot.runtime_plan).to_string();
        entry.runtime_kind = Some(runtime_kind.clone());
        entry.last_loaded_version = Some(plugin_snapshot.manifest.version.clone());

        if enabled {
            // Enabling is the single consent point for the complete current
            // request, including implicit trust in an unsandboxed process.
            entry.approved_capabilities = native_plugin_requested_capabilities(
                &plugin_snapshot.manifest,
                &plugin_snapshot.runtime_plan,
            )?;
            entry.approved_for_version = Some(plugin_snapshot.manifest.version);
            entry.approved_runtime_kind = Some(runtime_kind);
            // Tauri reload clears the disabled/error path before trying to load
            // again. Native Phase 1 has no runtime yet, but the config state must
            // still be ready for Phase 3 activation.
            entry.auto_disabled = false;
            entry.last_error = None;
            entry.error_count = 0;
            entry.error_window_started_at_ms = None;
        }

        save_native_plugin_config(&self.config_path, &self.config)?;
        self.refresh_plugin_state(plugin_id);
        let mut contributions = NativePluginContributionStore::from_plugins(&self.plugins);
        for plugin in &self.plugins {
            if plugin.manifest.id != plugin_id
                && matches!(
                    plugin.state,
                    NativePluginState::Loading | NativePluginState::Active
                )
            {
                contributions.copy_runtime_plugin_from(&self.contributions, &plugin.manifest.id);
            }
        }
        self.contributions = contributions;
        Ok(())
    }

    pub fn plugin_setting_value(&self, plugin_id: &str, setting_id: &str) -> Option<Value> {
        validate_native_plugin_id(plugin_id).ok()?;
        let setting = self.find_plugin_setting(plugin_id, setting_id)?;
        Some(
            self.config
                .settings
                .get(plugin_id)
                .and_then(|values| values.get(setting_id))
                .cloned()
                .unwrap_or_else(|| setting.definition.default.clone()),
        )
    }

    // Phase 2 settings controls will call this once the manifest-only settings
    // panel is wired; keeping the typed writer here prevents page-local state
    // from inventing a different persistence path.
    #[allow(dead_code)]
    pub fn set_plugin_setting_value(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
        value: Value,
    ) -> Result<(), String> {
        validate_native_plugin_id(plugin_id)?;
        let setting = self
            .find_plugin_setting(plugin_id, setting_id)
            .ok_or_else(|| {
                format!("Plugin setting \"{plugin_id}.{setting_id}\" is not declared")
            })?;
        validate_plugin_setting_value(&setting.definition, &value)?;
        self.config
            .settings
            .entry(plugin_id.to_string())
            .or_default()
            .insert(setting_id.to_string(), value);
        save_native_plugin_config(&self.config_path, &self.config)
    }

    #[allow(dead_code)]
    pub fn plugin_storage_value(&self, plugin_id: &str, key: &str) -> Option<Value> {
        validate_native_plugin_id(plugin_id).ok()?;
        validate_plugin_storage_key(key).ok()?;
        self.config
            .storage
            .get(plugin_id)
            .and_then(|values| values.get(key))
            .cloned()
    }

    pub fn set_plugin_storage_value(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: Value,
    ) -> Result<(), String> {
        if self.edit_storage(plugin_id, key, Some(value))? {
            save_native_plugin_config(&self.config_path, &self.config)?;
        }
        Ok(())
    }

    pub fn remove_plugin_storage_value(
        &mut self,
        plugin_id: &str,
        key: &str,
    ) -> Result<(), String> {
        if self.edit_storage(plugin_id, key, None)? {
            save_native_plugin_config(&self.config_path, &self.config)?;
        }
        Ok(())
    }

    fn edit_storage(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: Option<Value>,
    ) -> Result<bool, String> {
        validate_native_plugin_id(plugin_id)?;
        validate_plugin_storage_key(key)?;
        if self
            .config
            .storage
            .get(plugin_id)
            .and_then(|bucket| bucket.get(key))
            == value.as_ref()
        {
            return Ok(false);
        }
        let bucket = self.config.storage.entry(plugin_id.to_owned()).or_default();
        if let Some(value) = value {
            let old = bucket.insert(key.to_owned(), value);
            if let Err(error) = validate_plugin_storage_size(bucket) {
                if let Some(old) = old {
                    bucket.insert(key.to_owned(), old);
                } else {
                    bucket.remove(key);
                }
                if bucket.is_empty() {
                    self.config.storage.remove(plugin_id);
                }
                return Err(error);
            }
        } else {
            bucket.remove(key);
            if bucket.is_empty() {
                self.config.storage.remove(plugin_id);
            }
        }
        Ok(true)
    }

    /// The workspace submits the returned job to its blocking pool with an exit ticket.
    pub fn stage_storage_change(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: Option<Value>,
    ) -> Result<
        Option<impl FnOnce() -> Result<(), (Vec<String>, String)> + Send + 'static + use<>>,
        String,
    > {
        if !self.edit_storage(plugin_id, key, value)?
            || !queue_storage_save(&self.config_path, &self.config, plugin_id)
        {
            return Ok(None);
        }
        let path = self.config_path.clone();
        Ok(Some(move || flush_storage(&path)))
    }

    #[allow(dead_code)]
    pub fn clear_plugin_storage(&mut self, plugin_id: &str) -> Result<(), String> {
        validate_native_plugin_id(plugin_id)?;
        self.config.storage.remove(plugin_id);
        save_native_plugin_config(&self.config_path, &self.config)
    }

    fn find_plugin_setting(
        &self,
        plugin_id: &str,
        setting_id: &str,
    ) -> Option<&NativePluginSettingContribution> {
        self.contributions
            .settings
            .iter()
            .find(|setting| setting.plugin_id == plugin_id && setting.definition.id == setting_id)
    }

    fn refresh_plugin_state(&mut self, plugin_id: &str) {
        for plugin in &mut self.plugins {
            if plugin.manifest.id == plugin_id {
                let config_entry = self
                    .config
                    .plugins
                    .get(plugin_id)
                    .cloned()
                    .unwrap_or_else(NativePluginConfigEntry::default);
                plugin.state = native_plugin_state_for_manifest(
                    &plugin.manifest,
                    &plugin.runtime_plan,
                    &config_entry,
                );
                plugin.config = config_entry;
                if let Err(error) = validate_native_plugin_host(&plugin.manifest) {
                    plugin.config.last_error = Some(error);
                }
                break;
            }
        }
    }
}

async fn download_native_plugin_package(
    url: &str,
    expected_size: Option<u64>,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(Vec<u8>, String), PackageFailure> {
    use PackageFailure::*;
    validate_native_plugin_package_url(url).map_err(|_| Internal)?;
    let client = oxideterm_network_proxy::application_http_client().map_err(|_| Network)?;
    let transport = |e: reqwest::Error| if e.is_timeout() { Timeout } else { Network };
    let mut response = client
        .get(url)
        .timeout(std::time::Duration::from_secs(120))
        .send()
        .await
        .map_err(transport)?
        .error_for_status()
        .map_err(transport)?;
    if !response.status().is_success() {
        return Err(Network);
    }
    let size = expected_size.or_else(|| response.content_length());
    if size.is_some_and(|len| len > PLUGIN_PACKAGE_MAX_BYTES)
        || response
            .content_length()
            .is_some_and(|len| len > PLUGIN_PACKAGE_MAX_BYTES)
    {
        return Err(TooLarge);
    }
    let mut bytes = Vec::with_capacity(size.unwrap_or(0) as usize);
    let mut digest = Sha256::new();
    let mut last = std::time::Instant::now();
    let mut reported = 0;
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        let received = bytes.len() as u64 + chunk.len() as u64;
        if received > PLUGIN_PACKAGE_MAX_BYTES {
            return Err(TooLarge);
        }
        if expected_size.is_some_and(|len| received > len) {
            return Err(Integrity);
        }
        digest.update(&chunk);
        bytes.extend_from_slice(&chunk);
        if last.elapsed() >= std::time::Duration::from_millis(100) {
            progress(received, size);
            reported = received;
            last = std::time::Instant::now();
        }
    }
    let received = bytes.len() as u64;
    if expected_size.is_some_and(|n| n != received) {
        return Err(Integrity);
    }
    if received == 0 {
        return Err(Invalid);
    }
    if reported != received {
        progress(received, size);
    }
    Ok((bytes, format!("{:x}", digest.finalize())))
}

fn resolve_registry_package_for_target(
    entry: &NativePluginRegistryEntry,
    target: &str,
) -> Result<NativePluginRegistryPackage, String> {
    if let Some(package) = entry
        .packages
        .iter()
        .find(|package| package.target == target)
        .or_else(|| {
            entry
                .packages
                .iter()
                .find(|package| package.target == PORTABLE_PLUGIN_PACKAGE_TARGET)
        })
    {
        return Ok(package.clone());
    }
    if !entry.download_url.trim().is_empty() {
        return Ok(NativePluginRegistryPackage {
            target: PORTABLE_PLUGIN_PACKAGE_TARGET.into(),
            download_url: entry.download_url.clone(),
            checksum: entry.checksum.clone().unwrap_or_default(),
            size: entry.size,
        });
    }
    Err(format!(
        "Plugin \"{}\" has no package for {target}",
        entry.id
    ))
}

fn registry_entry_supports_version(
    entry: &NativePluginRegistryEntry,
    host: &semver::Version,
) -> bool {
    entry
        .min_oxideterm_version
        .as_deref()
        .is_none_or(|minimum| semver::Version::parse(minimum).is_ok_and(|minimum| host >= &minimum))
        && host_version_matches(
            entry
                .engines
                .as_ref()
                .and_then(|engines| engines.oxideterm.as_deref()),
            host,
        )
}

fn entry_at_release(
    entry: &NativePluginRegistryEntry,
    release: &NativePluginRegistryRelease,
) -> NativePluginRegistryEntry {
    NativePluginRegistryEntry {
        version: release.version.clone(),
        engines: Some(release.effective_engines().clone()),
        packages: release.packages.clone(),
        ..catalog::metadata(entry)
    }
}

fn select_registry_release_for(
    entry: &NativePluginRegistryEntry,
    host: &str,
    target: &str,
    require_compatible: bool,
) -> Option<NativePluginRegistryEntry> {
    let host = semver::Version::parse(host).ok()?;
    if entry.releases.is_empty() {
        return (resolve_registry_package_for_target(entry, target).is_ok()
            && (!require_compatible || registry_entry_supports_version(entry, &host)))
        .then(|| entry.clone());
    }
    matching_release(entry, &host, target, require_compatible)
        .map(|release| entry_at_release(entry, release))
}

fn matching_release<'a>(
    entry: &'a NativePluginRegistryEntry,
    host: &semver::Version,
    target: &str,
    require_compatible: bool,
) -> Option<&'a NativePluginRegistryRelease> {
    let (compatible, latest) = release_pair(entry, host, target);
    if require_compatible {
        compatible
    } else {
        latest
    }
}

fn release_pair<'a>(
    entry: &'a NativePluginRegistryEntry,
    host: &semver::Version,
    target: &str,
) -> (
    Option<&'a NativePluginRegistryRelease>,
    Option<&'a NativePluginRegistryRelease>,
) {
    let mut latest = None;
    let mut compatible = None;
    for release in &entry.releases {
        if !release
            .packages
            .iter()
            .any(|p| p.target == target || p.target == PORTABLE_PLUGIN_PACKAGE_TARGET)
        {
            continue;
        }
        let Ok(version) = semver::Version::parse(&release.version) else {
            continue;
        };
        let newer = |candidate: &Option<(semver::Version, &NativePluginRegistryRelease)>| {
            candidate
                .as_ref()
                .is_none_or(|(other, _)| !version.cmp_precedence(other).is_lt())
        };
        if newer(&compatible)
            && release
                .effective_engines()
                .oxideterm
                .as_deref()
                .is_some_and(|req| host_version_matches(Some(req), host))
        {
            compatible = Some((version.clone(), release));
        }
        if newer(&latest) {
            latest = Some((version, release));
        }
    }
    (compatible.map(|(_, r)| r), latest.map(|(_, r)| r))
}

pub(crate) fn validate_native_plugin_registry(
    registry: &NativePluginRegistryIndex,
) -> Result<(), String> {
    if registry.version != NATIVE_PLUGIN_REGISTRY_VERSION && registry.version != 2 {
        return Err(format!(
            "Unsupported plugin registry version {}",
            registry.version
        ));
    }
    let mut plugin_ids = std::collections::HashSet::new();
    for entry in &registry.plugins {
        if let Some(language) = &entry.language {
            language.validate()?;
        }
        if registry.version == 2 && entry.history.is_none() {
            return Err("Catalog v2 entries require history references".into());
        }
        if entry.history_pending()
            && entry
                .engines
                .as_ref()
                .and_then(|engines| engines.oxideterm.as_deref())
                .is_none()
        {
            return Err("Catalog summaries must declare engines.oxideterm".into());
        }
        if let Some(history) = &entry.history {
            if registry.version != 2 {
                return Err("History references require catalog v2".into());
            }
            catalog::validate_history_reference(history)?;
        }
        validate_native_plugin_id(&entry.id)
            .map_err(|error| format!("Invalid registry plugin id: {error}"))?;
        if !plugin_ids.insert(entry.id.as_str()) {
            return Err(format!("Duplicate plugin registry id \"{}\"", entry.id));
        }
        if entry.name.trim().is_empty() {
            return Err(format!(
                "Plugin registry entry \"{}\" has no name",
                entry.id
            ));
        }
        semver::Version::parse(&entry.version).map_err(|error| {
            format!(
                "Plugin registry entry \"{}\" has invalid version: {error}",
                entry.id
            )
        })?;
        if let Some(required) = entry.min_oxideterm_version.as_deref() {
            semver::Version::parse(required).map_err(|error| {
                format!(
                    "Plugin registry entry \"{}\" has invalid minimum OxideTerm version: {error}",
                    entry.id
                )
            })?;
        }
        if let Some(required) = entry
            .engines
            .as_ref()
            .and_then(|engines| engines.oxideterm.as_deref())
        {
            semver::VersionReq::parse(required)
                .map_err(|error| format!("Invalid host range for {}: {error}", entry.id))?;
        }
        let mut versions = std::collections::HashSet::new();
        for release in &entry.releases {
            let mut version = semver::Version::parse(&release.version)
                .map_err(|error| format!("Invalid release version for {}: {error}", entry.id))?;
            version.build = semver::BuildMetadata::EMPTY;
            if !versions.insert(version) {
                return Err(format!(
                    "Duplicate release version for {}: {}",
                    entry.id, release.version
                ));
            }
            let required = release
                .engines
                .oxideterm
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    format!(
                        "Release {}@{} must declare engines.oxideterm",
                        entry.id, release.version
                    )
                })?;
            semver::VersionReq::parse(required)
                .map_err(|error| format!("Invalid host range for {}: {error}", entry.id))?;
            if release.packages.is_empty() {
                return Err(format!(
                    "Release {}@{} has no packages",
                    entry.id, release.version
                ));
            }
            validate_registry_packages(&entry.id, &release.packages)?;
            for correction in &release.compatibility_corrections {
                let requirement = correction
                    .engines
                    .oxideterm
                    .as_deref()
                    .filter(|range| !range.trim().is_empty())
                    .ok_or_else(|| format!("Missing corrected host range for {}", entry.id))?;
                semver::VersionReq::parse(requirement).map_err(|error| error.to_string())?;
                if correction.reason.trim().is_empty() || correction.recorded_at.trim().is_empty() {
                    return Err(format!(
                        "Compatibility correction for {} needs a reason and timestamp",
                        entry.id
                    ));
                }
            }
        }
        if !entry.releases.is_empty()
            && !entry.releases.iter().any(|release| {
                release.version == entry.version
                    && release.packages.len() == entry.packages.len()
                    && entry
                        .packages
                        .iter()
                        .all(|package| release.packages.contains(package))
            })
        {
            return Err(format!(
                "Release history must retain the legacy package record for {}",
                entry.id
            ));
        }
        if !entry.history_pending() {
            validate_registry_packages(&entry.id, &entry.packages)?;
        }
    }
    Ok(())
}

fn validate_registry_packages(
    id: &str,
    packages: &[NativePluginRegistryPackage],
) -> Result<(), String> {
    let mut package_targets = std::collections::HashSet::new();
    for package in packages {
        if !package_targets.insert(package.target.as_str()) {
            return Err(format!(
                "Plugin registry entry \"{}\" has duplicate target \"{}\"",
                id, package.target
            ));
        }
        let package_url = reqwest::Url::parse(&package.download_url).map_err(|error| {
            format!(
                "Plugin registry entry \"{}\" has invalid package URL: {error}",
                id
            )
        })?;
        if package_url.scheme() != "https" {
            return Err(format!(
                "Plugin registry entry \"{}\" package URL must use HTTPS",
                id
            ));
        }
        let checksum = package
            .checksum
            .strip_prefix("sha256:")
            .unwrap_or(&package.checksum);
        if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!(
                "Plugin registry entry \"{}\" has invalid SHA-256",
                id
            ));
        }
        if package
            .size
            .is_some_and(|size| size > PLUGIN_PACKAGE_MAX_BYTES)
        {
            return Err(format!(
                "Plugin registry entry \"{}\" package exceeds the size limit",
                id
            ));
        }
    }
    Ok(())
}

fn native_plugin_host_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        ("linux", "loongarch64") => Some("loongarch64-unknown-linux-gnu"),
        ("linux", "riscv64") => Some("riscv64gc-unknown-linux-gnu"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("windows", "aarch64") => Some("aarch64-pc-windows-msvc"),
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc"),
        _ => None,
    }
}

#[cfg(test)]
mod release_tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> NativePluginRegistryIndex {
        let package = |target: &str, version: &str| {
            json!({
                "target": target,
                "downloadUrl": format!("https://example.com/{target}/{version}.zip"),
                "checksum": "a".repeat(64),
                "size": 100
            })
        };
        let release = |version: &str, requirement: &str, targets: &[&str]| {
            json!({
                "version": version,
                "engines": {"oxideterm": requirement},
                "packages": targets.iter().map(|target| package(target, version)).collect::<Vec<_>>()
            })
        };
        serde_json::from_value(json!({
            "version": 1,
            "plugins": [{
                "id": "com.example.history",
                "name": "History",
                "version": "1.0.0",
                "minOxideTermVersion": "1.0.0",
                "packages": [package("any", "1.0.0")],
                "releases": [
                    release("3.0.0", ">=4.0.0", &["any"]),
                    release("1.0.0", ">=1.0.0, <3.0.0", &["any"]),
                    release("1.11.0", ">=2.0.0, <3.0.0", &["x86_64-pc-windows-msvc"]),
                    release("1.10.0", ">=2.0.0, <3.0.0", &["any", "aarch64-apple-darwin"]),
                    release("2.0.0", ">=3.0.0, <4.0.0", &["any"])
                ]
            }]
        }))
        .unwrap()
    }

    #[test]
    fn chooses_highest_compatible_release_and_keeps_legacy_snapshot() {
        let catalog = catalog();
        validate_native_plugin_registry(&catalog).unwrap();
        let entry = &catalog.plugins[0];
        for (host, target, expected) in [
            ("2.2.0", "aarch64-apple-darwin", Some("1.10.0")),
            ("2.2.0", "x86_64-pc-windows-msvc", Some("1.11.0")),
            ("2.3.4-beta.1", "aarch64-apple-darwin", Some("1.10.0")),
            ("1.9.0", "aarch64-apple-darwin", Some("1.0.0")),
            ("3.2.0", "aarch64-apple-darwin", Some("2.0.0")),
            ("4.0.0", "aarch64-apple-darwin", Some("3.0.0")),
            ("0.9.0", "aarch64-apple-darwin", None),
        ] {
            let selected = select_registry_release_for(entry, host, target, true);
            assert_eq!(
                selected.as_ref().map(|entry| entry.version.as_str()),
                expected,
                "{host}/{target}"
            );
        }
        let selected =
            select_registry_release_for(entry, "2.2.0", "aarch64-apple-darwin", true).unwrap();
        assert_eq!(
            resolve_registry_package_for_target(&selected, "aarch64-apple-darwin")
                .unwrap()
                .download_url,
            "https://example.com/aarch64-apple-darwin/1.10.0.zip"
        );
        assert!(!NativePluginRegistry::registry_entry_is_update(
            &selected, "2.0.0"
        ));
        let mut rebuilt = selected;
        rebuilt.version = "1.10.0+new-build".into();
        assert!(!NativePluginRegistry::registry_entry_is_update(
            &rebuilt, "1.10.0"
        ));
        let mut update_catalog = catalog.clone();
        for release in &mut update_catalog.plugins[0].releases {
            release.engines.oxideterm = Some(format!("={}", oxideterm_environment::app_version()));
        }
        let updates = NativePluginRegistry::check_plugin_updates(
            update_catalog,
            &[NativePluginInstalledInfo {
                id: "com.example.history".into(),
                version: "1.0.0".into(),
            }],
        );
        assert_eq!(
            updates
                .iter()
                .map(|entry| (entry.id.as_str(), entry.version.as_str()))
                .collect::<Vec<_>>(),
            vec![("com.example.history", "3.0.0")]
        );
        assert_eq!(
            updates[0].packages[0].download_url,
            "https://example.com/any/3.0.0.zip"
        );
        assert_eq!(
            select_registry_release_for(entry, "2.2.0", "aarch64-apple-darwin", false)
                .unwrap()
                .version,
            "3.0.0"
        );
        assert_eq!(entry.version, "1.0.0");
        assert_eq!(
            entry.packages[0].download_url,
            "https://example.com/any/1.0.0.zip"
        );
        let mut legacy = entry.clone();
        legacy.releases.clear();
        assert_eq!(
            select_registry_release_for(&legacy, "2.2.0", "aarch64-apple-darwin", true).unwrap(),
            legacy
        );
        assert!(
            select_registry_release_for(&legacy, "0.9.0", "aarch64-apple-darwin", true).is_none()
        );
    }

    #[test]
    fn history_rejects_ambiguous_or_unusable_records() {
        for scenario in [
            "duplicate",
            "range",
            "missing-range",
            "checksum",
            "missing-legacy",
        ] {
            let mut catalog = catalog();
            let entry = &mut catalog.plugins[0];
            match scenario {
                "duplicate" => {
                    let mut duplicate = entry.releases[0].clone();
                    duplicate.version.push_str("+another-build");
                    entry.releases.push(duplicate);
                }
                "range" => entry.releases[0].engines.oxideterm = Some("invalid".into()),
                "missing-range" => entry.releases[0].engines.oxideterm = None,
                "checksum" => entry.releases[0].packages[0].checksum = "bad".into(),
                "missing-legacy" => {
                    entry.releases.remove(1);
                }
                _ => unreachable!(),
            }
            assert!(
                validate_native_plugin_registry(&catalog).is_err(),
                "{scenario}"
            );
        }
    }
}
fn ai_plugin_state_label(state: NativePluginState) -> &'static str {
    match state {
        NativePluginState::Discovered => "discovered",
        NativePluginState::Disabled => "disabled",
        NativePluginState::UnsupportedLegacyJs => "unsupported_legacy_js",
        NativePluginState::ReadyManifestOnly => "ready_manifest_only",
        NativePluginState::ReadyWasm => "ready_wasm",
        NativePluginState::ReadyProcess => "ready_process",
        NativePluginState::Loading => "loading",
        NativePluginState::Active => "active",
        NativePluginState::Error => "error",
        NativePluginState::AutoDisabled => "auto_disabled",
    }
}
