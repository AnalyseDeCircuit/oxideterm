// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow};
use oxideterm_atomic_file::{durable_remove, durable_write_with_before_replace};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    model::{DiscoverySource, PersistedSettings, SETTINGS_SCHEMA_VERSION},
    normalize::sanitize_settings_value,
};

mod discovery_secrets;
pub use discovery_secrets::{DiscoverySaveOutcome, DiscoverySecretBinding};

pub const SETTINGS_FILENAME: &str = "settings.json";
const MAX_SETTINGS_FILE_BYTES: u64 = 2 * 1024 * 1024;
const BOOTSTRAP_FILENAME: &str = "bootstrap.json";
// Serialize read-modify-write operations from independent windows and background writers.
static SETTINGS_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_ATOMIC_REPLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct BootstrapConfig {
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    data_dir: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataDirectoryInfo {
    pub path: PathBuf,
    pub is_custom: bool,
    pub default_path: PathBuf,
    pub is_portable: bool,
    pub can_change: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataDirectoryCheck {
    pub has_existing_data: bool,
    pub files_found: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsEnvelope<T = PersistedSettings> {
    pub version: u32,
    pub settings: T,
    pub updated_at: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsLoadResult {
    pub settings: PersistedSettings,
    pub version: u32,
    pub updated_at: u64,
    pub migration_warnings: Vec<String>,
    pub validation_warnings: Vec<String>,
    pub recovered_from_corrupt_file: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsSaveResult {
    pub settings: PersistedSettings,
    pub version: u32,
    pub updated_at: u64,
    pub validation_warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SettingsStore {
    path: PathBuf,
    settings: Arc<PersistedSettings>,
    updated_at: u64,
    writes_blocked: bool,
    layout: Arc<LayoutWrites>,
}

#[derive(Debug, Default)]
struct LayoutWrites {
    pending: std::sync::Mutex<LayoutChange>,
    writer: std::sync::Mutex<()>,
}
#[derive(Default, Debug, Clone)]
struct LayoutChange {
    revision: u64,
    sidebar: Option<(crate::model::SidebarUiState, f32)>,
    window: Option<crate::model::WindowUiState>,
}
impl LayoutWrites {
    fn flush(&self, path: &Path) -> Result<Option<u64>> {
        let _gate = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let change = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if change.sidebar.is_none() && change.window.is_none() {
            return Ok(None);
        }
        let saved = write_settings(path, SettingsUpdate::Layout(&change))?;
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.revision == change.revision {
            pending.sidebar = None;
            pending.window = None;
        }
        Ok(Some(saved.updated_at))
    }
}

#[derive(Serialize, Deserialize)]
enum SettingsFileCheckpoint {
    Missing,
    Present(Vec<u8>),
}

/// Opaque rollback state for the exact settings file and in-memory envelope.
#[must_use = "settings checkpoints should be restored or deliberately discarded"]
#[derive(Serialize, Deserialize)]
pub struct SettingsStoreCheckpoint {
    path: PathBuf,
    settings: PersistedSettings,
    updated_at: u64,
    writes_blocked: bool,
    file: SettingsFileCheckpoint,
}

impl std::fmt::Debug for SettingsStoreCheckpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SettingsStoreCheckpoint")
            .field("path", &self.path)
            .field("contents", &"[redacted settings checkpoint]")
            .finish()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn default_settings_path() -> PathBuf {
    if let Ok(Some(data_dir)) = oxideterm_portable_runtime::portable_data_dir() {
        return user_visible_data_dir_path(data_dir).join(SETTINGS_FILENAME);
    }

    if let Some(data_dir) = bootstrap_data_dir() {
        return data_dir.join(SETTINGS_FILENAME);
    }

    default_settings_dir().join(SETTINGS_FILENAME)
}

fn default_settings_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(config_home) = std::env::var_os("APPDATA") {
            return PathBuf::from(config_home).join("OxideTerm");
        }
    }

    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".oxideterm");
    }

    PathBuf::from(".")
}

pub fn data_directory_info() -> Result<DataDirectoryInfo> {
    let is_portable = oxideterm_portable_runtime::is_portable_mode()
        .map_err(|error| anyhow!("failed to detect portable mode: {}", error))?;
    let default_path = user_visible_data_dir_path(default_settings_dir());
    let path = if is_portable {
        oxideterm_portable_runtime::portable_data_dir()
            .map_err(|error| anyhow!("failed to resolve portable data directory: {}", error))?
            .map(user_visible_data_dir_path)
            .unwrap_or_else(|| default_path.clone())
    } else {
        bootstrap_data_dir().unwrap_or_else(|| default_path.clone())
    };
    Ok(DataDirectoryInfo {
        is_custom: !is_portable && path != default_path,
        can_change: !is_portable,
        is_portable,
        path,
        default_path,
    })
}

pub fn check_data_directory(path: &Path) -> Result<DataDirectoryCheck> {
    if !path.is_dir() {
        return Ok(DataDirectoryCheck {
            has_existing_data: false,
            files_found: Vec::new(),
        });
    }

    let known_files = [
        "connections.json",
        "state.redb",
        "chat_history.redb",
        "agent_history.redb",
        "sftp_progress.redb",
        "rag_index.redb",
        "plugin-config.json",
        "bootstrap.json",
        "topology_edges.json",
    ];
    let mut files_found = Vec::new();
    for name in known_files {
        if path.join(name).exists() {
            files_found.push(name.to_string());
        }
    }
    for name in ["logs", "plugins", "rag_hnsw.bin"] {
        if path.join(name).exists() {
            files_found.push(name.to_string());
        }
    }

    Ok(DataDirectoryCheck {
        has_existing_data: !files_found.is_empty(),
        files_found,
    })
}

pub fn set_data_directory(path: &Path) -> Result<()> {
    if oxideterm_portable_runtime::is_portable_mode()
        .map_err(|error| anyhow!("failed to detect portable mode: {}", error))?
    {
        return Err(anyhow!("Data directory cannot be changed in portable mode"));
    }
    if !path.is_absolute() {
        return Err(anyhow!("Data directory must be an absolute path"));
    }
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(anyhow!("Data directory path must not contain '..'"));
    }

    fs::create_dir_all(path).context("Failed to create directory")?;
    let canonical = path.canonicalize().context("Failed to resolve path")?;
    let test_file = canonical.join(format!(".oxideterm_test_{}", std::process::id()));
    // Tauri verifies writability before writing bootstrap.json; keep the same
    // guard so a restart never points native at an unusable data directory.
    fs::write(&test_file, b"test").context("Directory is not writable")?;
    let _ = fs::remove_file(&test_file);

    let data_dir = user_visible_data_dir_path(canonical);
    save_bootstrap_config(&BootstrapConfig {
        data_dir: Some(data_dir.to_string_lossy().to_string()),
    })
}

pub fn reset_data_directory() -> Result<()> {
    if oxideterm_portable_runtime::is_portable_mode()
        .map_err(|error| anyhow!("failed to detect portable mode: {}", error))?
    {
        return Err(anyhow!("Data directory cannot be reset in portable mode"));
    }
    save_bootstrap_config(&BootstrapConfig::default())
}

fn save_bootstrap_config(config: &BootstrapConfig) -> Result<()> {
    let path = default_settings_dir().join(BOOTSTRAP_FILENAME);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("failed to create bootstrap directory")?;
    }
    let bytes =
        serde_json::to_vec_pretty(config).context("failed to serialize bootstrap config")?;
    atomic_write_file(&path, &bytes).context("failed to write bootstrap config")
}

fn bootstrap_data_dir() -> Option<PathBuf> {
    let path = default_settings_dir().join(BOOTSTRAP_FILENAME);
    let contents = fs::read_to_string(path).ok()?;
    let bootstrap: BootstrapConfig = serde_json::from_str(&contents).ok()?;
    let data_dir = user_visible_data_dir_path(PathBuf::from(bootstrap.data_dir?));
    // Tauri ignores relative bootstrap paths; native must do the same so both
    // frontends resolve to one effective data directory.
    data_dir.is_absolute().then_some(data_dir)
}

fn user_visible_data_dir_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    // Windows canonicalize() returns verbatim paths such as `\\?\D:\...`.
    // Bootstrap and settings UI should keep the user-facing path form.
    if let Some(stripped) = text.strip_prefix("\\\\?\\UNC\\") {
        return PathBuf::from(format!("\\\\{stripped}"));
    }
    if let Some(stripped) = text.strip_prefix("\\\\?\\") {
        return PathBuf::from(stripped);
    }
    path
}

pub fn save_settings_to_path(
    path: &Path,
    settings: PersistedSettings,
) -> Result<SettingsSaveResult> {
    write_settings(path, SettingsUpdate::Preferences(&settings))
}

enum SettingsUpdate<'a> {
    Preferences(&'a PersistedSettings),
    Layout(&'a LayoutChange),
    PaletteUses(&'a [String], &'a PersistedSettings),
    DiscoverySources(&'a [DiscoverySource]),
    DiscoveryEnabled(&'a str, bool),
}

fn write_settings(path: &Path, update: SettingsUpdate<'_>) -> Result<SettingsSaveResult> {
    let mut audit = if oxideterm_audit::AuditContext::current_request()
        .as_ref()
        .is_some_and(|context| context.protocol.as_deref() == Some("cloud_sync_apply"))
    {
        // The cross-store transaction reports the final result after commit or rollback.
        oxideterm_audit::AuditOperation::in_context(
            None,
            oxideterm_audit::AuditCategory::Configuration,
            "settings_save",
            None,
        )
    } else {
        oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "settings_save",
            None,
            None,
        )
    };
    let audit_result = (|| {
        let _guard = SETTINGS_WRITE_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let previous = read_envelope(path)?.map(|mut value| match value.get_mut("settings") {
            Some(settings) => settings.take(),
            None => value,
        });
        let proposed = match update {
            SettingsUpdate::Layout(change) => {
                // Rebase only the owned layout fields; another window may have saved preferences.
                let mut proposed = previous
                    .clone()
                    .unwrap_or_else(|| PersistedSettings::default().to_value());
                if let Some((sidebar, fraction)) = &change.sidebar {
                    proposed["sidebarUI"] = serde_json::to_value(sidebar)?;
                    proposed["sftp"]["sidebarSessionFraction"] = serde_json::to_value(fraction)?;
                }
                if let Some(window) = &change.window {
                    let mut next = serde_json::to_value(window)?;
                    if let Some(editor) = proposed.pointer("/windowUI/knowledgeEditor") {
                        next["knowledgeEditor"] = editor.clone();
                    }
                    proposed["windowUI"] = next;
                }
                proposed
            }
            SettingsUpdate::Preferences(settings) => {
                let mut proposed = settings.to_value();
                // An ordinary save may have started before a different window deleted a source.
                if let Some(sources) = previous
                    .as_ref()
                    .and_then(|raw| raw.get("discoverySources"))
                {
                    proposed["discoverySources"] = sources.clone();
                } else if let Some(fields) = proposed.as_object_mut() {
                    fields.remove("discoverySources");
                }
                proposed
            }
            SettingsUpdate::PaletteUses(ids, current) => {
                // Never replace another window's preferences with our old snapshot.
                let mut proposed = previous.clone().unwrap_or_else(|| current.to_value());
                let mut recent = PersistedSettings::default();
                if let Some(value) = proposed.get_mut("commandPaletteMru") {
                    recent.command_palette_mru = serde_json::from_value(value.take())?;
                }
                for id in ids.iter().rev() {
                    recent.record_command_palette_use(id);
                }
                proposed["commandPaletteMru"] = serde_json::to_value(recent.command_palette_mru)?;
                proposed
            }
            SettingsUpdate::DiscoveryEnabled(id, enabled) => {
                let mut proposed = previous
                    .clone()
                    .context("Discovery source no longer exists")?;
                let source = proposed["discoverySources"]
                    .as_array_mut()
                    .and_then(|sources| {
                        sources
                            .iter_mut()
                            .find(|source| source["id"].as_str() == Some(id))
                    })
                    .context("Discovery source no longer exists")?;
                anyhow::ensure!(
                    source["removalPending"] != true,
                    "Discovery source is being removed"
                );
                source["enabled"] = Value::Bool(enabled);
                proposed
            }
            SettingsUpdate::DiscoverySources(sources) => {
                let mut proposed = previous.clone().unwrap_or_else(|| serde_json::json!({}));
                proposed["discoverySources"] = serde_json::to_value(sources)?;
                proposed
            }
        };
        let sanitized = sanitize_settings_value(proposed)?;
        let changed_sections = changed_settings_sections(previous.as_ref(), &sanitized.settings);
        audit.summary(&changed_sections.join(","));
        let updated_at = now_ms();
        write_envelope(path, &sanitized.settings, updated_at, None)?;
        Ok((
            SettingsSaveResult {
                settings: sanitized.settings,
                version: SETTINGS_SCHEMA_VERSION,
                updated_at,
                validation_warnings: sanitized.validation_warnings,
            },
            !changed_sections.is_empty(),
        ))
    })();
    match &audit_result {
        Ok((_, true)) => audit.finish(
            oxideterm_audit::AuditOutcome::Succeeded,
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        ),
        Ok((_, false)) => audit.finish(
            oxideterm_audit::AuditOutcome::Unchanged,
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        ),
        Err(error) => {
            tracing::warn!(
                path = %path.display(),
                error = %format!("{error:#}"),
                "failed to save settings"
            );
            audit.finish(
                oxideterm_audit::AuditOutcome::Failed,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        }
    }
    audit_result.map(|(saved, _)| saved)
}

fn changed_settings_sections(previous: Option<&Value>, current: &PersistedSettings) -> Vec<String> {
    let current = current.to_value();
    let schema = PersistedSettings::default().to_value();
    let mut changed = Vec::new();
    let Some(previous) = previous else {
        return vec!["settings".to_string()];
    };
    let Some(schema_sections) = schema.as_object() else {
        return vec!["settings".to_string()];
    };
    for (section, defaults) in schema_sections {
        let before = previous.get(section);
        let after = current.get(section);
        if before == after {
            continue;
        }
        match defaults.as_object() {
            Some(fields) if !fields.is_empty() => {
                let changed_before = changed.len();
                for field in fields.keys() {
                    if before.and_then(|value| value.get(field))
                        != after.and_then(|value| value.get(field))
                    {
                        changed.push(format!("{section}.{field}"));
                    }
                }
                let dynamic_before = before.and_then(Value::as_object).map(|map| {
                    map.iter()
                        .filter(|(key, _)| !fields.contains_key(*key))
                        .collect::<Vec<_>>()
                });
                let dynamic_after = after.and_then(Value::as_object).map(|map| {
                    map.iter()
                        .filter(|(key, _)| !fields.contains_key(*key))
                        .collect::<Vec<_>>()
                });
                // Dynamic keys are never copied into audit metadata.
                if dynamic_before != dynamic_after || changed.len() == changed_before {
                    changed.push(section.clone());
                }
            }
            _ => changed.push(section.clone()),
        }
    }
    let unknown_before = previous.as_object().map(|map| {
        map.iter()
            .filter(|(key, _)| !schema_sections.contains_key(*key))
            .collect::<Vec<_>>()
    });
    let unknown_after = current.as_object().map(|map| {
        map.iter()
            .filter(|(key, _)| !schema_sections.contains_key(*key))
            .collect::<Vec<_>>()
    });
    if unknown_before != unknown_after {
        changed.push("other".to_string());
    }
    changed
}

fn read_envelope(path: &Path) -> Result<Option<Value>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(anyhow!("failed to stat settings file: {}", err)),
    };
    if metadata.len() > MAX_SETTINGS_FILE_BYTES {
        return Err(anyhow!("settings file exceeds size limit"));
    }
    let contents = fs::read_to_string(path).context("failed to read settings file")?;
    if contents.trim().is_empty() {
        return Err(anyhow!("settings file is empty"));
    }
    let value: Value = serde_json::from_str(&contents).context("failed to parse settings file")?;
    if value.get("settings").is_some() {
        let envelope_version = value
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| anyhow!("settings envelope version is missing or invalid"))?;
        if envelope_version > u64::from(SETTINGS_SCHEMA_VERSION) {
            return Err(anyhow!(
                "settings envelope version {envelope_version} is newer than supported version {SETTINGS_SCHEMA_VERSION}"
            ));
        }
    }
    Ok(Some(value))
}

fn write_envelope(
    path: &Path,
    settings: &PersistedSettings,
    updated_at: u64,
    existing: Option<&Value>,
) -> Result<()> {
    let envelope = SettingsEnvelope {
        version: SETTINGS_SCHEMA_VERSION,
        settings,
        updated_at,
    };
    let json = serde_json::to_vec_pretty(&envelope).context("failed to serialize settings")?;
    // Compare the on-disk representation so formatting differences do not trigger the watcher.
    if let Some(existing) = existing
        && *existing == serde_json::from_slice::<Value>(&json)?
    {
        return Ok(());
    }
    if json.len() as u64 > MAX_SETTINGS_FILE_BYTES {
        return Err(anyhow!("settings snapshot exceeds size limit"));
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).context("failed to create settings directory")?;
    }
    atomic_write_file(path, &json).context("failed to replace settings file")
}

fn atomic_write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    durable_write_with_before_replace(path, bytes, fail_before_atomic_replace_for_tests)
}

#[cfg(test)]
fn fail_before_atomic_replace_for_tests() -> io::Result<()> {
    FAIL_NEXT_ATOMIC_REPLACE.with(|fail| {
        if fail.replace(false) {
            Err(io::Error::other("injected failure before atomic replace"))
        } else {
            Ok(())
        }
    })
}

#[cfg(not(test))]
fn fail_before_atomic_replace_for_tests() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
fn inject_atomic_replace_failure() {
    FAIL_NEXT_ATOMIC_REPLACE.with(|fail| fail.set(true));
}

impl SettingsStore {
    pub fn from_read_only(path: impl Into<PathBuf>, settings: PersistedSettings) -> Self {
        // CLI previews need the same in-memory shape as SettingsStore without triggering
        // migrations or envelope rewrites in the user's settings directory.
        Self {
            path: path.into(),
            settings: Arc::new(settings),
            updated_at: 0,
            writes_blocked: true,
            layout: Default::default(),
        }
    }

    pub fn load_default() -> Result<Self> {
        Self::load_from_path(default_settings_path())
    }

    pub fn load_from_path(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let load = load_settings_from_path(&path)?;
        Ok(Self {
            path,
            settings: Arc::new(load.settings),
            updated_at: load.updated_at,
            writes_blocked: load.recovered_from_corrupt_file,
            layout: Default::default(),
        })
    }

    pub fn settings(&self) -> &PersistedSettings {
        &self.settings
    }

    pub fn settings_mut(&mut self) -> &mut PersistedSettings {
        Arc::make_mut(&mut self.settings)
    }

    pub fn snapshot(&self) -> Arc<PersistedSettings> {
        self.settings.clone()
    }

    pub fn updated_at(&self) -> u64 {
        self.updated_at
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn queue_layout_save(
        &self,
        window: bool,
    ) -> impl FnOnce() -> Result<Option<u64>> + Send + use<> {
        let layout = self.layout.clone();
        let path = self.path.clone();
        let blocked = self.writes_blocked;
        if !blocked {
            let mut pending = layout.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.revision = pending.revision.wrapping_add(1);
            if window {
                pending.window = Some(self.settings.window_ui.clone());
            } else {
                pending.sidebar = Some((
                    self.settings.sidebar_ui.clone(),
                    self.settings.sftp.sidebar_session_fraction,
                ));
            }
        }
        move || {
            anyhow::ensure!(
                !blocked,
                "refusing to overwrite an unreadable or newer settings file"
            );
            layout.flush(&path)
        }
    }
    pub fn acknowledge_layout(&mut self, stamp: u64) {
        self.updated_at = self.updated_at.max(stamp);
    }
    pub fn flush_layout(&mut self) -> Result<()> {
        if let Some(stamp) = self.layout.flush(&self.path)? {
            self.acknowledge_layout(stamp);
        }
        Ok(())
    }

    pub fn create_checkpoint(&self) -> Result<SettingsStoreCheckpoint> {
        self.layout.flush(&self.path)?;
        let file = match fs::read(&self.path) {
            Ok(bytes) => SettingsFileCheckpoint::Present(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                SettingsFileCheckpoint::Missing
            }
            Err(error) => return Err(error).context("failed to checkpoint settings file"),
        };
        Ok(SettingsStoreCheckpoint {
            path: self.path.clone(),
            settings: self.settings.as_ref().clone(),
            updated_at: self.updated_at,
            writes_blocked: self.writes_blocked,
            file,
        })
    }

    pub fn restore_checkpoint(&mut self, checkpoint: &SettingsStoreCheckpoint) -> Result<()> {
        if self.path != checkpoint.path {
            return Err(anyhow!("settings checkpoint belongs to a different store"));
        }
        self.layout.flush(&self.path)?;
        // Restore disk first so memory continues to describe the current file
        // if the durable rollback itself fails.
        match &checkpoint.file {
            SettingsFileCheckpoint::Missing => {
                if self.path.exists() {
                    durable_remove(&self.path).context("failed to remove settings file")?;
                }
            }
            SettingsFileCheckpoint::Present(bytes) => {
                atomic_write_file(&self.path, bytes).context("failed to restore settings file")?;
            }
        }
        self.settings = Arc::new(checkpoint.settings.clone());
        self.updated_at = checkpoint.updated_at;
        self.writes_blocked = checkpoint.writes_blocked;
        Ok(())
    }

    pub fn save(&mut self) -> Result<SettingsSaveResult> {
        let current = self.snapshot();
        self.persist(SettingsUpdate::Preferences(&current))
    }

    /// Commit the normalized preferences without retaining a second owned result.
    pub fn save_current(&mut self) -> Result<()> {
        let saved = self.write(SettingsUpdate::Preferences(&self.settings))?;
        self.settings = Arc::new(saved.settings);
        self.updated_at = saved.updated_at;
        Ok(())
    }

    /// Return whether the external watcher may acknowledge the entire envelope.
    pub fn save_palette_uses(&mut self, newest_first: &[String]) -> Result<bool> {
        let saved = self.write(SettingsUpdate::PaletteUses(newest_first, &self.settings))?;
        if self.settings.command_palette_mru != saved.settings.command_palette_mru {
            self.settings_mut().command_palette_mru = saved.settings.command_palette_mru.clone();
        }
        if *self.settings != saved.settings {
            return Ok(false);
        }
        self.updated_at = saved.updated_at;
        Ok(true)
    }

    pub fn replace_and_save(&mut self, settings: PersistedSettings) -> Result<SettingsSaveResult> {
        self.persist(SettingsUpdate::Preferences(&settings))
    }

    pub fn discovery_uses_login_credential(&self, id: &str) -> Result<bool> {
        // An editor in another window may have bound the credential since this window opened.
        let Some(envelope) = read_envelope(&self.path)? else {
            return Ok(self
                .settings
                .discovery_sources
                .iter()
                .any(|source| source.ssh_preferences.shared_credential_id.as_deref() == Some(id)));
        };
        let settings = envelope.get("settings").unwrap_or(&envelope);
        let Some(sources) = settings.get("discoverySources") else {
            return Ok(false);
        };
        let sources = sources.as_array().context("Invalid discovery sources")?;
        Ok(sources.iter().any(|source| {
            source
                .pointer("/sshPreferences/sharedCredentialId")
                .and_then(Value::as_str)
                == Some(id)
        }))
    }

    pub fn set_discovery_source_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<SettingsSaveResult> {
        self.persist(SettingsUpdate::DiscoveryEnabled(id, enabled))
    }

    pub fn replace_discovery_sources(
        &mut self,
        sources: Vec<DiscoverySource>,
    ) -> Result<SettingsSaveResult> {
        self.persist(SettingsUpdate::DiscoverySources(&sources))
    }

    fn write(&self, update: SettingsUpdate<'_>) -> Result<SettingsSaveResult> {
        if self.writes_blocked {
            return Err(anyhow!(
                "refusing to overwrite an unreadable or newer settings file"
            ));
        }
        self.layout.flush(&self.path)?;
        write_settings(&self.path, update)
    }

    fn persist(&mut self, update: SettingsUpdate<'_>) -> Result<SettingsSaveResult> {
        // Callers of the original API also own a complete, normalized result.
        let saved = self.write(update)?;
        self.settings = Arc::new(saved.settings.clone());
        self.updated_at = saved.updated_at;
        Ok(saved)
    }
}

pub fn load_settings_from_path(path: &Path) -> Result<SettingsLoadResult> {
    let mut recovered_from_corrupt_file = false;
    let mut migration_warnings = Vec::new();
    let mut validation_warnings = Vec::new();

    // Loading can also persist a normalized envelope.
    let _guard = SETTINGS_WRITE_LOCK
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let (raw, updated_at, existing) = match read_envelope(path) {
        Ok(Some(value)) => {
            let (settings, updated_at) = match value.get("settings") {
                Some(settings) => (
                    settings,
                    value
                        .get("updatedAt")
                        .or_else(|| value.get("updated_at"))
                        .and_then(Value::as_u64),
                ),
                None => (&value, None),
            };
            (
                settings.clone(),
                updated_at.unwrap_or_else(now_ms),
                Some(value),
            )
        }
        Ok(None) => {
            let mut settings = PersistedSettings::default();
            // Only a new profile starts in system mode; older files may omit the preference.
            settings.appearance.follow_system_appearance = true;
            settings.general.language = crate::detect_system_language();
            (settings.to_value(), now_ms(), None)
        }
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %format!("{err:#}"),
                "recovered from unreadable settings file using defaults"
            );
            recovered_from_corrupt_file = true;
            migration_warnings.push(format!("Recovered from unreadable settings file: {}", err));
            (PersistedSettings::default().to_value(), now_ms(), None)
        }
    };

    let sanitized = sanitize_settings_value(raw)?;
    migration_warnings.extend(sanitized.migration_warnings);
    validation_warnings.extend(sanitized.validation_warnings);
    if !recovered_from_corrupt_file {
        write_envelope(path, &sanitized.settings, updated_at, existing.as_ref())?;
    }
    tracing::debug!(
        path = %path.display(),
        recovered_from_corrupt_file,
        migration_warnings = migration_warnings.len(),
        validation_warnings = validation_warnings.len(),
        "loaded settings"
    );

    Ok(SettingsLoadResult {
        settings: sanitized.settings,
        version: SETTINGS_SCHEMA_VERSION,
        updated_at,
        migration_warnings,
        validation_warnings,
        recovered_from_corrupt_file,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn settings_change_summary_exposes_only_known_section_names() {
        let previous = PersistedSettings::default();
        let mut current = previous.clone();
        current.terminal.font_size = 18;
        current
            .extra
            .insert("token-for-test".to_string(), json!("known-secret-for-test"));

        assert_eq!(
            changed_settings_sections(Some(&previous.to_value()), &current),
            vec!["terminal.fontSize", "other"]
        );
        assert!(changed_settings_sections(Some(&current.to_value()), &current).is_empty());
    }

    #[test]
    fn appearance_corner_style_preserves_radius_and_defaults_to_circular() {
        use crate::CornerStyle;
        for (raw, expected) in [
            (
                json!({"appearance": {"borderRadius": 12}}),
                CornerStyle::Circular,
            ),
            (
                json!({"appearance": {"borderRadius": 12, "cornerStyle": "continuous"}}),
                CornerStyle::Continuous,
            ),
            (
                json!({"appearance": {"borderRadius": 12, "cornerStyle": "circular"}}),
                CornerStyle::Circular,
            ),
            (
                json!({"appearance": {"borderRadius": 12, "cornerStyle": "invalid"}}),
                CornerStyle::Circular,
            ),
        ] {
            let settings = sanitize_settings_value(raw).unwrap().settings;
            assert_eq!(settings.appearance.corner_style, expected);
            assert_eq!(settings.appearance.border_radius, 12);
            assert_eq!(
                settings.to_value()["appearance"]["cornerStyle"],
                if expected == CornerStyle::Continuous {
                    "continuous"
                } else {
                    "circular"
                }
            );
        }
    }

    #[test]
    fn terminal_padding_defaults_and_saved_axes_are_independent() {
        let defaults = sanitize_settings_value(json!({})).unwrap().settings;
        assert_eq!(
            (
                defaults.terminal.padding_horizontal,
                defaults.terminal.padding_vertical
            ),
            (1, 1)
        );
        let configured = sanitize_settings_value(
            json!({"terminal": {"paddingHorizontal": 0, "paddingVertical": 12}}),
        )
        .unwrap()
        .settings;
        let round_trip = sanitize_settings_value(serde_json::to_value(&configured).unwrap())
            .unwrap()
            .settings;
        assert_eq!(
            (
                round_trip.terminal.padding_horizontal,
                round_trip.terminal.padding_vertical
            ),
            (0, 12)
        );
        let invalid = sanitize_settings_value(
            json!({"terminal": {"paddingHorizontal": -1, "paddingVertical": 999}}),
        )
        .unwrap()
        .settings;
        assert_eq!(
            (
                invalid.terminal.padding_horizontal,
                invalid.terminal.padding_vertical
            ),
            (0, crate::MAX_TERMINAL_PADDING)
        );
    }

    #[test]
    fn invalid_numeric_values_normalize_safely() {
        let raw = json!({
            "terminal": {
                "scrollback": 1,
                "fontSize": 99,
                "lineHeight": 9.0,
                "inBandTransfer": {
                    "maxChunkBytes": 1,
                    "maxFileCount": 999999,
                    "maxTotalBytes": 1
                },
                "sessionLog": {
                    "retentionDays": -10,
                    "maxFileSizeMib": 999999
                }
            },
            "sidebarUI": { "width": 9999 },
            "connectionPool": { "idleTimeoutSecs": 1 }
        });
        let sanitized = sanitize_settings_value(raw).unwrap();
        assert_eq!(sanitized.settings.terminal.scrollback, 100);
        assert_eq!(sanitized.settings.terminal.font_size, 32);
        assert_eq!(sanitized.settings.terminal.line_height, 3.0);
        assert_eq!(sanitized.settings.terminal.session_log.retention_days, 0);
        assert_eq!(
            sanitized.settings.terminal.session_log.max_file_size_mib,
            4096
        );
        assert_eq!(sanitized.settings.sidebar_ui.width, 600);
        assert!(sanitized.settings.sidebar_ui.show_app_lock_icon);
        assert_eq!(sanitized.settings.connection_pool.idle_timeout_secs, 1);
        assert!(!sanitized.validation_warnings.is_empty());
    }

    #[test]
    fn immediate_timeout_requires_an_explicit_persisted_value() {
        use std::time::Duration;

        let defaults = sanitize_settings_value(json!({})).unwrap().settings;
        assert_eq!(defaults.sidebar_ui.closed_session_retention_secs, -1);
        assert_eq!(defaults.connection_pool.idle_timeout_secs, 1800);

        for (stored, retained_for, disconnect_after) in [
            (json!(0), Some(Duration::ZERO), None),
            (json!(-1), None, Some(Duration::ZERO)),
            (json!(-2), None, None),
            (json!(-1.2), None, None),
            (
                json!(60),
                Some(Duration::from_secs(60)),
                Some(Duration::from_secs(60)),
            ),
        ] {
            let settings = sanitize_settings_value(json!({
                "sidebarUI": { "closedSessionRetentionSecs": &stored },
                "connectionPool": { "idleTimeoutSecs": &stored },
            }))
            .unwrap()
            .settings;
            assert_eq!(
                crate::configured_timeout(settings.sidebar_ui.closed_session_retention_secs),
                retained_for,
                "sidebar retention {stored}"
            );
            assert_eq!(
                settings.connection_pool.idle_timeout(),
                disconnect_after,
                "SSH idle timeout {stored}"
            );
        }
    }

    #[test]
    fn serde_round_trip_preserves_stable_and_future_fields() {
        let raw = json!({
            "terminal": {
                "fontFamily": "menlo",
                "futureTerminalFlag": true
            },
            "futureTopLevel": { "enabled": true }
        });
        let sanitized = sanitize_settings_value(raw).unwrap();
        let value = sanitized.settings.to_value();
        assert_eq!(value["terminal"]["fontFamily"], "menlo");
        assert_eq!(value["terminal"]["futureTerminalFlag"], true);
        assert_eq!(value["futureTopLevel"]["enabled"], true);
    }

    #[test]
    fn user_visible_data_dir_path_strips_windows_verbatim_prefixes() {
        let disk =
            user_visible_data_dir_path(PathBuf::from(r"\\?\D:\DevSoftWare\Remote\OxideTerm\data"));
        assert_eq!(
            disk.to_string_lossy(),
            r"D:\DevSoftWare\Remote\OxideTerm\data"
        );

        let unc = user_visible_data_dir_path(PathBuf::from(r"\\?\UNC\server\share\OxideTerm"));
        assert_eq!(unc.to_string_lossy(), r"\\server\share\OxideTerm");
    }

    #[test]
    fn shared_login_usage_reads_another_windows_disabled_discovery_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let credentials = SettingsStore::load_from_path(&path).unwrap();
        let mut editor = SettingsStore::load_from_path(&path).unwrap();
        let mut source = DiscoverySource {
            id: "inventory".into(),
            enabled: false,
            ..Default::default()
        };
        source.ssh_preferences.shared_credential_id = Some("fleet".into());
        editor.replace_discovery_sources(vec![source]).unwrap();
        assert!(
            credentials
                .discovery_uses_login_credential("fleet")
                .unwrap()
        );
        assert!(
            !credentials
                .discovery_uses_login_credential("other")
                .unwrap()
        );
        editor.replace_discovery_sources(vec![]).unwrap();
        assert!(
            !credentials
                .discovery_uses_login_credential("fleet")
                .unwrap()
        );
    }

    #[test]
    fn load_and_save_use_envelope_format() {
        let tempdir = tempfile::tempdir().unwrap();
        let path = tempdir.path().join("settings.json");
        let mut store = SettingsStore::load_from_path(&path).unwrap();
        store.settings_mut().terminal.font_size = 18;
        store.settings_mut().plugin_marketplace_sort = crate::PluginMarketplaceSort::NewestListings;
        store.save().unwrap();

        // Pin a distinct mtime even on filesystems with coarse timestamp resolution.
        let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let reloaded = SettingsStore::load_from_path(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
        assert_eq!(reloaded.settings().terminal.font_size, 18);
        assert_eq!(
            reloaded.settings().plugin_marketplace_sort,
            crate::PluginMarketplaceSort::NewestListings
        );
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(raw["version"], SETTINGS_SCHEMA_VERSION);
        assert!(raw.get("settings").is_some());
    }

    #[test]
    fn delayed_palette_writes_merge_with_another_windows_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.json");
        let mut first = SettingsStore::load_from_path(&path).unwrap();
        let mut second = SettingsStore::load_from_path(&path).unwrap();
        first.settings_mut().sidebar_ui.swap_sidebars = true;
        let older = first.queue_layout_save(false);
        first.settings_mut().window_ui.left_group_percent = Some(37.);
        let latest = first.queue_layout_save(true);
        second.settings_mut().terminal.font_size = 23;
        second.settings_mut().record_command_palette_use("other");
        second.save_current().unwrap();
        latest().unwrap();
        older().unwrap();
        let layout = SettingsStore::load_from_path(&path).unwrap();
        assert!(layout.settings().sidebar_ui.swap_sidebars);
        assert_eq!(layout.settings().window_ui.left_group_percent, Some(37.));
        assert_eq!(layout.settings().terminal.font_size, 23);
        assert!(
            !first
                .save_palette_uses(&["latest".into(), "older".into()])
                .unwrap()
        );
        let stored = SettingsStore::load_from_path(&path).unwrap();
        assert_eq!(stored.settings().terminal.font_size, 23);
        assert_eq!(
            stored.settings().command_palette_mru,
            ["latest", "older", "other"]
        );
    }

    #[test]
    fn new_profile_saves_system_theme_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(SETTINGS_FILENAME);
        let store = SettingsStore::load_from_path(&path).unwrap();
        let reloaded = SettingsStore::load_from_path(&path).unwrap();
        for settings in [store.settings(), reloaded.settings()] {
            let appearance = &settings.appearance;
            assert_eq!(
                appearance.active_scheme(false),
                Some(crate::AppearanceScheme::Light)
            );
            assert_eq!(
                appearance.active_scheme(true),
                Some(crate::AppearanceScheme::Dark)
            );
            for themes in [&appearance.system_themes, &settings.terminal.system_themes] {
                assert_eq!(
                    (themes.light.as_str(), themes.dark.as_str()),
                    ("code-light", "github-dark")
                );
            }
        }
    }

    #[test]
    fn existing_profile_keeps_saved_appearance_choices() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(SETTINGS_FILENAME);
        fs::write(
            &path,
            br#"{
                "appearance": {
                    "theme": "monokai",
                    "systemThemes": {"light": "paper-oxide", "dark": "magnetite"}
                },
                "terminal": {
                    "theme": "dracula",
                    "systemThemes": {"light": "solarized-light", "dark": "tokyo-night"}
                }
            }"#,
        )
        .unwrap();
        let store = SettingsStore::load_from_path(&path).unwrap();
        let settings = store.settings();
        let migrated: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(migrated["version"], SETTINGS_SCHEMA_VERSION);
        assert_eq!(migrated["settings"]["appearance"]["theme"], "monokai");
        assert_eq!(settings.appearance.active_scheme(true), None);
        let stored = settings.to_value();
        assert_eq!(
            stored["appearance"]["systemThemes"],
            json!({"light": "paper-oxide", "dark": "magnetite"})
        );
        assert_eq!(
            stored["terminal"]["systemThemes"],
            json!({"light": "solarized-light", "dark": "tokyo-night"})
        );
        assert_eq!(settings.appearance.theme, "monokai");
        assert_eq!(settings.terminal.theme, "dracula");
    }

    #[test]
    fn corrupt_settings_are_preserved_and_block_later_saves() {
        let tempdir = tempfile::tempdir().unwrap();
        let path = tempdir.path().join("settings.json");
        let corrupt = b"{ not valid settings";
        fs::write(&path, corrupt).unwrap();

        let mut store = SettingsStore::load_from_path(&path).unwrap();

        assert_eq!(fs::read(&path).unwrap(), corrupt);
        assert!(store.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), corrupt);
    }

    #[test]
    fn future_settings_envelope_is_preserved() {
        let tempdir = tempfile::tempdir().unwrap();
        let path = tempdir.path().join("settings.json");
        let future = serde_json::to_vec_pretty(&json!({
            "version": SETTINGS_SCHEMA_VERSION + 1,
            "settings": PersistedSettings::default().to_value(),
            "updated_at": 42
        }))
        .unwrap();
        fs::write(&path, &future).unwrap();

        let load = load_settings_from_path(&path).unwrap();

        assert!(load.recovered_from_corrupt_file);
        assert_eq!(fs::read(&path).unwrap(), future);
    }

    #[test]
    fn failed_atomic_settings_replace_preserves_previous_file() {
        let tempdir = tempfile::tempdir().unwrap();
        let path = tempdir.path().join("settings.json");
        let mut store = SettingsStore::load_from_path(&path).unwrap();
        let previous = fs::read(&path).unwrap();
        store.settings_mut().terminal.font_size = 19;
        inject_atomic_replace_failure();

        assert!(store.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), previous);
    }

    #[test]
    fn failed_settings_replacement_preserves_in_memory_value() {
        let tempdir = tempfile::tempdir().unwrap();
        let path = tempdir.path().join("settings.json");
        let mut store = SettingsStore::load_from_path(&path).unwrap();
        let previous = store.settings().clone();
        let mut replacement = previous.clone();
        replacement.terminal.font_size = 19;
        inject_atomic_replace_failure();

        assert!(store.replace_and_save(replacement).is_err());
        assert_eq!(store.settings(), &previous);
    }

    #[test]
    fn settings_checkpoint_restores_exact_file_and_timestamp() {
        let tempdir = tempfile::tempdir().unwrap();
        let path = tempdir.path().join("settings.json");
        let mut store = SettingsStore::load_from_path(&path).unwrap();
        let checkpoint = store.create_checkpoint().unwrap();
        let original_bytes = fs::read(&path).unwrap();
        let original_updated_at = store.updated_at();
        let mut replacement = store.settings().clone();
        replacement.terminal.font_size = 19;
        store.replace_and_save(replacement).unwrap();

        store.restore_checkpoint(&checkpoint).unwrap();

        assert_eq!(fs::read(&path).unwrap(), original_bytes);
        assert_eq!(store.updated_at(), original_updated_at);
        assert_eq!(
            store.settings(),
            SettingsStore::load_from_path(&path).unwrap().settings()
        );
    }

    #[test]
    fn settings_checkpoint_restores_missing_file_state() {
        let tempdir = tempfile::tempdir().unwrap();
        let path = tempdir.path().join("settings.json");
        let store = SettingsStore::from_read_only(&path, PersistedSettings::default());
        let checkpoint = store.create_checkpoint().unwrap();
        fs::write(&path, b"replacement").unwrap();
        let mut store = store;

        store.restore_checkpoint(&checkpoint).unwrap();

        assert!(!path.exists());
    }

    #[test]
    fn future_settings_value_is_rejected_before_normalization() {
        let future = json!({ "version": SETTINGS_SCHEMA_VERSION + 1 });

        assert!(sanitize_settings_value(future).is_err());
    }
}
