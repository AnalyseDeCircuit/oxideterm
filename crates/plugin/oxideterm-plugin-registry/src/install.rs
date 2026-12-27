// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Package install, extraction, checksum, and update helpers.

use super::*;
use flate2::read::MultiGzDecoder;
use std::io::{self, Read};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativePluginArchiveFormat {
    Zip,
    TarGz,
}

#[derive(Clone, Debug)]
pub struct NativePluginPackagePreview {
    pub manifest: NativePluginManifest,
    pub sha256: String,
    pub archive_size_bytes: u64,
    pub archive_format: NativePluginArchiveFormat,
}

/// Only this object owns the staging directory. Dropping an uncommitted package
/// discards it without touching the live plugin or its configuration.
pub struct PreparedPluginInstall {
    staging: tempfile::TempDir,
    settings: PathBuf,
    source: PathBuf,
    manifest: NativePluginManifest,
    checksum: String,
    effective: Option<oxideterm_plugin_manifest::NativePluginEngines>,
    runtime: NativePluginRuntimePlan,
    warnings: Vec<String>,
}

pub struct PluginInstallReceipt {
    pub result: NativePluginUrlInstallResult,
    pub(crate) effective: Option<oxideterm_plugin_manifest::NativePluginEngines>,
    pub(crate) runtime: NativePluginRuntimePlan,
    pub(crate) warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageFailure {
    Network,
    Timeout,
    TooLarge,
    Integrity,
    Invalid,
    Incompatible,
    Storage,
    Internal,
}

pub(crate) fn install_native_plugin_package_bytes(
    settings_path: &Path,
    package_bytes: &[u8],
    checksum: Option<&str>,
    overwrite: bool,
    expected_id: Option<&str>,
) -> Result<NativePluginUrlInstallResult, String> {
    validate_native_plugin_package_size(package_bytes.len() as u64)?;
    let actual = native_plugin_sha256_hex(package_bytes);
    if let Some(expected) = checksum {
        verify_native_plugin_checksum(&actual, expected)?;
    }
    PreparedPluginInstall::stage(
        settings_path,
        package_bytes,
        actual,
        expected_id,
        None,
        None,
    )
    .map_err(|(_, reason)| reason)?
    .commit(overwrite)
    .map(|receipt| receipt.result)
}

fn install_lock(root: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(".install.lock"))
}

// A backup name alone is not proof that an installation was interrupted.
// Only the writer holding the swap lock may create or consume this journal.
fn recover_swap(root: &Path) -> io::Result<()> {
    let journal = root.join(".install-pending");
    let id = match fs::read_to_string(&journal) {
        Ok(id) => id,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if validate_native_plugin_id(&id).is_err() {
        return Err(io::Error::other("Invalid plugin installation journal"));
    }
    let backup = root.join(format!(".install-previous-{id}"));
    let dest = root.join(&id);
    if !dest.try_exists()? && backup.try_exists()? {
        if !backup.symlink_metadata()?.is_dir()
            || !read_native_plugin_manifest_from_dir(&backup).is_ok_and(|m| m.id == id)
        {
            return Err(io::Error::other(
                "Plugin backup does not match the interrupted installation",
            ));
        }
        fs::rename(backup, dest)?;
    }
    fs::remove_file(journal)
}

pub(crate) fn recover_interrupted_install(root: &Path) -> io::Result<()> {
    if root.join(".install-pending").try_exists()? {
        let lock = install_lock(root)?;
        if lock.try_lock().is_ok() {
            recover_swap(root)?;
        }
    }
    Ok(())
}

impl PreparedPluginInstall {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }
    pub fn version(&self) -> &str {
        &self.manifest.version
    }
    pub fn replaces_existing(&self) -> bool {
        native_plugins_dir(&self.settings).join(self.id()).exists()
    }

    pub(crate) fn stage(
        settings_path: &Path,
        bytes: &[u8],
        checksum: String,
        expected_id: Option<&str>,
        expected_version: Option<&str>,
        catalog: Option<&NativePluginRegistryIndex>,
    ) -> Result<Self, (PackageFailure, String)> {
        use PackageFailure::*;
        let root = native_plugins_dir(settings_path);
        fs::create_dir_all(&root).map_err(|e| (Storage, e.to_string()))?;
        let staging = tempfile::Builder::new()
            .prefix(".url-install-")
            .tempdir_in(root)
            .map_err(|e| (Storage, e.to_string()))?;
        extract_native_plugin_archive(bytes, staging.path()).map_err(|e| (e.kind, e.message))?;
        let (source, manifest, runtime, warnings) =
            validate_native_plugin_staged_package(staging.path()).map_err(|e| (Invalid, e))?;
        if let Some(id) = expected_id
            && manifest.id != id
        {
            return Err((
                Integrity,
                format!(
                    "Plugin ID mismatch: expected \"{id}\", got \"{}\"",
                    manifest.id
                ),
            ));
        }
        if expected_version.is_some_and(|version| version != manifest.version) {
            return Err((Integrity, "Plugin version mismatch".into()));
        }
        let mut effective = manifest.clone();
        if let Some(index) = catalog {
            if let Some(entry) = index.plugins.iter().find(|e| e.id == manifest.id) {
                let cached = if entry.history_pending() {
                    catalog::load_cached_history(settings_path, entry).map_err(|e| (Storage, e))?
                } else {
                    None
                };
                if let Some(engines) =
                    catalog_engines(cached.as_ref().unwrap_or(entry), &manifest.version)
                {
                    effective.engines = Some(engines.clone());
                }
            }
        } else if let Some(index) =
            load_catalog_cache(settings_path, &[&manifest.id]).map_err(|e| (Storage, e))?
        {
            apply_catalog_compatibility(&mut effective, &index);
        }
        validate_native_plugin_host(&effective).map_err(|e| (Incompatible, e))?;
        Ok(Self {
            staging,
            source,
            settings: settings_path.to_owned(),
            manifest,
            checksum,
            runtime,
            warnings,
            effective: effective.engines,
        })
    }

    pub fn commit(self, overwrite: bool) -> Result<PluginInstallReceipt, String> {
        let Self {
            staging: _staging,
            settings,
            source: source_dir,
            manifest,
            checksum,
            effective,
            runtime,
            warnings,
        } = self;
        let settings_path = settings.as_path();
        let plugins_dir = native_plugins_dir(settings_path);
        let lock = install_lock(&plugins_dir).map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        recover_swap(&plugins_dir).map_err(|e| e.to_string())?;
        let dest_dir = plugins_dir.join(&manifest.id);
        let backup_dir = plugins_dir.join(format!(".install-previous-{}", manifest.id));
        let replaced_existing = dest_dir.exists();
        if replaced_existing && !overwrite {
            return Err(format!("{PLUGIN_ID_CONFLICT_ERROR_PREFIX}{}", manifest.id));
        }
        if backup_dir.exists() {
            fs::remove_dir_all(&backup_dir)
                .map_err(|error| format!("Failed to remove stale backup: {error}"))?;
        }
        let journal = plugins_dir.join(".install-pending");
        if replaced_existing {
            oxideterm_atomic_file::durable_write(&journal, manifest.id.as_bytes())
                .map_err(|e| e.to_string())?;
            fs::rename(&dest_dir, &backup_dir)
                .map_err(|error| format!("Failed to backup old plugin: {error}"))?;
        }

        // Install uses staging + backup under the plugin directory so the final
        // rename is same-filesystem and rollback can restore the previous copy.
        match fs::rename(&source_dir, &dest_dir) {
            Ok(()) => {}
            Err(error) => {
                if backup_dir.exists() {
                    fs::rename(&backup_dir, &dest_dir).map_err(|restore_error| {
                        format!(
                            "Failed to finalize plugin install: {error}. Rollback also failed: {restore_error}"
                        )
                    })?;
                }
                return Err(format!("Failed to finalize plugin install: {error}"));
            }
        }

        // Gallery copies remain user-owned after package removal and keep active videos stable.
        let background_sources = manifest
            .contributes
            .as_ref()
            .and_then(|value| value.backgrounds.as_ref())
            .into_iter()
            .flatten()
            .map(|path| dest_dir.join(path))
            .collect::<Vec<_>>();
        let imported_backgrounds = if background_sources.is_empty() {
            Vec::new()
        } else {
            match oxideterm_settings::import_background_pack(
                settings_path,
                &format!("{}-{}", manifest.id, manifest.version),
                &background_sources,
            ) {
                Ok(paths) => paths,
                Err(error) => {
                    fs::remove_dir_all(&dest_dir).map_err(|rollback| {
                        format!("{error}; package rollback failed: {rollback}")
                    })?;
                    if backup_dir.exists() {
                        fs::rename(&backup_dir, &dest_dir).map_err(|rollback| {
                            format!("{error}; package rollback failed: {rollback}")
                        })?;
                    }
                    return Err(error.to_string());
                }
            }
        };
        // The swap and gallery import are committed. Cleanup cannot undo them.
        if replaced_existing && let Err(error) = fs::remove_file(journal) {
            tracing::warn!(plugin_id = %manifest.id, kind = ?error.kind(), "plugin journal cleanup deferred");
        }
        if replaced_existing && let Err(error) = fs::remove_dir_all(&backup_dir) {
            tracing::warn!(plugin_id = %manifest.id, kind = ?error.kind(), "plugin backup cleanup deferred");
        }
        Ok(PluginInstallReceipt {
            result: NativePluginUrlInstallResult {
                manifest,
                checksum,
                replaced_existing,
                imported_backgrounds,
            },
            effective,
            runtime,
            warnings,
        })
    }
}

pub(crate) fn validate_native_plugin_staged_package(
    staging_dir: &Path,
) -> Result<
    (
        PathBuf,
        NativePluginManifest,
        NativePluginRuntimePlan,
        Vec<String>,
    ),
    String,
> {
    let source_dir = native_plugin_package_root(staging_dir)?;
    let text = fs::read_to_string(source_dir.join(PLUGIN_MANIFEST_FILENAME))
        .map_err(|e| format!("Failed to read plugin.json: {e}"))?;
    let (manifest, warnings) = discovery_providers::parse_manifest(&text, &source_dir)?;
    validate_native_plugin_id(&manifest.id)
        .map_err(|error| format!("Invalid plugin ID in manifest: {error}"))?;
    validate_native_plugin_manifest(&manifest)?;
    let runtime_plan = native_runtime_plan_for_manifest(&manifest)?;
    if let Some(runtime) = &manifest.runtime {
        validate_archive_path(runtime.entry.as_bytes())?;
    }
    validate_runtime_entry_exists(&source_dir, &runtime_plan)?;
    let background_sources = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.backgrounds.as_ref())
        .into_iter()
        .flatten()
        .map(|path| source_dir.join(path))
        .collect::<Vec<_>>();
    if background_sources.iter().any(|path| !path.is_file()) {
        return Err("Background pack media is missing".into());
    }
    if let Some(remote_agents) = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.remote_agents.as_ref())
    {
        const MAX_REMOTE_AGENT_BINARY_BYTES: u64 = 32 * 1024 * 1024;
        for (target, binary) in &remote_agents.targets {
            validate_archive_path(binary.path.as_bytes())?;
            let path = source_dir.join(&binary.path);
            if !path.is_file() {
                return Err(format!("Remote agent binary for {target} is missing"));
            }
            let mut bytes = Vec::new();
            fs::File::open(&path)
                .map_err(|error| error.to_string())?
                .take(MAX_REMOTE_AGENT_BINARY_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            if bytes.len() as u64 > MAX_REMOTE_AGENT_BINARY_BYTES
                || native_plugin_sha256_hex(&bytes) != binary.sha256
            {
                return Err(format!(
                    "Remote agent binary for {target} failed size or checksum verification"
                ));
            }
            if !bytes.starts_with(b"\x7fELF") {
                return Err(format!(
                    "Remote agent binary for {target} is not a Linux ELF executable"
                ));
            }
        }
    }
    if let Some(language) = manifest
        .contributes
        .as_ref()
        .and_then(|value| value.language.as_ref())
    {
        let parser = &manifest
            .runtime
            .as_ref()
            .expect("validated language runtime")
            .entry;
        let mut assets = vec![
            (parser, &language.parser_sha256, 16 * 1024 * 1024, true),
            (
                &language.highlights,
                &language.highlights_sha256,
                1024 * 1024,
                false,
            ),
        ];
        for injection in &language.injections {
            assets.extend([
                (
                    &injection.parser,
                    &injection.parser_sha256,
                    16 * 1024 * 1024,
                    true,
                ),
                (
                    &injection.highlights,
                    &injection.highlights_sha256,
                    1024 * 1024,
                    false,
                ),
                (
                    &injection.query,
                    &injection.query_sha256,
                    1024 * 1024,
                    false,
                ),
            ]);
        }
        for (file, checksum, maximum, is_parser) in assets {
            validate_archive_path(file.as_bytes())?;
            let mut bytes = Vec::new();
            fs::File::open(source_dir.join(file))
                .map_err(|error| error.to_string())?
                .take(maximum + 1)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            if bytes.len() as u64 > maximum || native_plugin_sha256_hex(&bytes) != *checksum {
                return Err("Language asset size or checksum mismatch".into());
            }
            if is_parser && !bytes.starts_with(b"\0asm") {
                return Err("Language parser is not a WebAssembly module".into());
            }
        }
        if let (Some(icon), Some(checksum)) =
            (language.icon.as_deref(), language.icon_sha256.as_deref())
        {
            load_verified_language_icon_bytes(&source_dir, icon, checksum)?;
        }
        if let (Some(icon_light), Some(checksum)) = (
            language.icon_light.as_deref(),
            language.icon_light_sha256.as_deref(),
        ) {
            load_verified_language_icon_bytes(&source_dir, icon_light, checksum)?;
        }
    }
    Ok((source_dir, manifest, runtime_plan, warnings))
}

pub(crate) fn validate_native_plugin_package_size(size: u64) -> Result<(), String> {
    if size > PLUGIN_PACKAGE_MAX_BYTES {
        return Err(format!(
            "Plugin package too large: {size} bytes (max {PLUGIN_PACKAGE_MAX_BYTES} bytes)"
        ));
    }
    Ok(())
}

pub(crate) fn native_plugin_archive_format(
    bytes: &[u8],
) -> Result<NativePluginArchiveFormat, String> {
    if bytes.starts_with(b"PK") {
        Ok(NativePluginArchiveFormat::Zip)
    } else if bytes.starts_with(&[0x1f, 0x8b]) {
        Ok(NativePluginArchiveFormat::TarGz)
    } else {
        Err("Unsupported plugin archive format: expected ZIP or gzip-compressed tar".into())
    }
}

pub(crate) struct ArchiveFailure {
    kind: PackageFailure,
    pub(crate) message: String,
}
impl From<String> for ArchiveFailure {
    fn from(message: String) -> Self {
        Self {
            kind: PackageFailure::Invalid,
            message,
        }
    }
}
impl From<io::Error> for ArchiveFailure {
    fn from(error: io::Error) -> Self {
        Self {
            kind: PackageFailure::Storage,
            message: error.to_string(),
        }
    }
}

pub(crate) fn extract_native_plugin_archive(
    package_bytes: &[u8],
    dest: &Path,
) -> Result<(), ArchiveFailure> {
    validate_native_plugin_package_size(package_bytes.len() as u64)?;
    match native_plugin_archive_format(package_bytes)? {
        NativePluginArchiveFormat::Zip => extract_native_plugin_zip(package_bytes, dest),
        NativePluginArchiveFormat::TarGz => extract_native_plugin_tar_gz(package_bytes, dest),
    }
}

fn extract_native_plugin_zip(package_bytes: &[u8], dest: &Path) -> Result<(), ArchiveFailure> {
    let cursor = Cursor::new(package_bytes);
    let mut archive =
        ZipArchive::new(cursor).map_err(|error| format!("Invalid ZIP archive: {error}"))?;
    if archive.len() > PLUGIN_PACKAGE_MAX_ENTRIES {
        return Err(format!(
            "Plugin archive contains too many entries: {} (max {})",
            archive.len(),
            PLUGIN_PACKAGE_MAX_ENTRIES
        )
        .into());
    }

    let mut extracted_bytes = 0;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|error| format!("Failed to read ZIP entry {index}: {error}"))?;
        validate_archive_path(file.name_raw())?;
        validate_archive_path(file.name().as_bytes())?;
        let mode = file.unix_mode().unwrap_or_default();
        let kind = mode & 0o170000;
        match kind {
            0 | 0o040000 | 0o100000 => {}
            _ => {
                return Err(format!(
                    "Plugin archive contains unsupported ZIP entry: {}",
                    file.name()
                )
                .into());
            }
        }
        extract_archive_entry(
            &dest.join(file.name()),
            file.is_dir() || kind == 0o040000,
            mode,
            file.size(),
            &mut extracted_bytes,
            &mut file,
        )?;
    }
    Ok(())
}

fn extract_native_plugin_tar_gz(package_bytes: &[u8], dest: &Path) -> Result<(), ArchiveFailure> {
    // Bound the entire gzip stream, including tar headers, padding, and extension records.
    let decoder = MultiGzDecoder::new(package_bytes).take(PLUGIN_PACKAGE_MAX_EXTRACTED_BYTES + 1);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| format!("Invalid tar archive: {error}"))?;
    let mut extracted_bytes = 0;
    for (index, entry) in entries.enumerate() {
        if index >= PLUGIN_PACKAGE_MAX_ENTRIES {
            return Err(format!(
                "Plugin archive contains too many entries (max {PLUGIN_PACKAGE_MAX_ENTRIES})"
            )
            .into());
        }
        let mut entry = entry.map_err(|error| format!("Invalid tar entry: {error}"))?;
        let directory = match entry.header().entry_type() {
            tar::EntryType::Directory => true,
            tar::EntryType::Regular => false,
            kind => {
                return Err(format!(
                    "Plugin archive contains unsupported tar entry type: {kind:?}"
                )
                .into());
            }
        };
        validate_archive_path(&entry.path_bytes())?;
        let path = entry
            .path()
            .map_err(|error| format!("Invalid tar entry path: {error}"))?;
        let out_path = dest.join(path.as_ref());
        let mode = entry
            .header()
            .mode()
            .map_err(|error| format!("Invalid tar entry mode: {error}"))?;
        extract_archive_entry(
            &out_path,
            directory,
            mode,
            entry.size(),
            &mut extracted_bytes,
            &mut entry,
        )?;
    }

    // Tar stops at the first end marker; drain the bounded reader to check gzip CRCs and padding.
    let mut decoder = archive.into_inner();
    io::copy(&mut decoder, &mut io::sink())
        .map_err(|error| format!("Invalid gzip stream: {error}"))?;
    if decoder.limit() == 0 {
        return Err(format!(
            "Plugin archive expands past {PLUGIN_PACKAGE_MAX_EXTRACTED_BYTES} bytes"
        )
        .into());
    }
    Ok(())
}

fn validate_archive_path(path: &[u8]) -> Result<(), String> {
    if path.is_empty()
        || path.starts_with(b"/")
        || path.iter().any(|byte| matches!(byte, b'\\' | b'\0' | b':'))
        || path.split(|byte| *byte == b'/').any(|component| {
            component == b".."
                || cfg!(windows) && component != b"." && component.ends_with(b".")
                || cfg!(windows) && component.ends_with(b" ")
        })
    {
        return Err(format!(
            "Plugin archive entry escapes target dir or uses an invalid path: {:?}",
            String::from_utf8_lossy(path)
        ));
    }
    Ok(())
}

fn extract_archive_entry(
    out_path: &Path,
    directory: bool,
    mode: u32,
    size: u64,
    extracted_bytes: &mut u64,
    reader: &mut impl Read,
) -> Result<(), ArchiveFailure> {
    if directory {
        fs::create_dir_all(out_path)?;
        return Ok(());
    }
    if size > PLUGIN_PACKAGE_MAX_EXTRACTED_BYTES - *extracted_bytes {
        return Err(format!(
            "Plugin archive expands past {PLUGIN_PACKAGE_MAX_EXTRACTED_BYTES} bytes"
        )
        .into());
    }
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out_file = fs::File::create(out_path)?;
    let written = io::copy(&mut reader.take(size + 1), &mut out_file).map_err(|error| {
        if matches!(
            error.kind(),
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
        ) {
            ArchiveFailure::from(error.to_string())
        } else {
            ArchiveFailure::from(error)
        }
    })?;
    if written != size {
        return Err(format!("Plugin archive entry size mismatch: {out_path:?}").into());
    }
    *extracted_bytes += written;

    #[cfg(unix)]
    if mode & 0o111 != 0 {
        use std::os::unix::fs::PermissionsExt as _;

        // Keep umask-controlled permissions and never copy privileged mode bits.
        let mut permissions = out_file.metadata()?.permissions();
        permissions.set_mode(permissions.mode() | (mode & 0o111));
        out_file.set_permissions(permissions)?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn native_plugin_package_root(staging_dir: &Path) -> Result<PathBuf, String> {
    if staging_dir.join(PLUGIN_MANIFEST_FILENAME).exists() {
        return Ok(staging_dir.to_path_buf());
    }
    let mut candidates = Vec::new();
    for entry in fs::read_dir(staging_dir)
        .map_err(|error| format!("Failed to read staging directory: {error}"))?
    {
        let entry = entry.map_err(|error| format!("Failed to read staging entry: {error}"))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("Failed to inspect staging entry: {error}"))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() && entry.path().join(PLUGIN_MANIFEST_FILENAME).exists() {
            candidates.push(entry.path());
        }
    }
    match candidates.len() {
        1 => Ok(candidates.remove(0)),
        0 => Err("No plugin.json found in package (checked root and subdirectories)".to_string()),
        _ => Err("Multiple nested plugin.json files found in package".to_string()),
    }
}

#[allow(dead_code)]
pub(crate) fn read_native_plugin_manifest_from_dir(
    plugin_dir: &Path,
) -> Result<NativePluginManifest, String> {
    let manifest_path = plugin_dir.join(PLUGIN_MANIFEST_FILENAME);
    let manifest_json = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("Failed to read plugin.json: {error}"))?;
    discovery_providers::parse_manifest(&manifest_json, plugin_dir).map(|(manifest, _)| manifest)
}

#[allow(dead_code)]
pub(crate) fn verify_native_plugin_checksum(actual: &str, expected: &str) -> Result<(), String> {
    let expected_hex = expected
        .strip_prefix("sha256:")
        .unwrap_or(expected)
        .to_lowercase();
    if actual != expected_hex {
        return Err(format!(
            "Checksum mismatch: expected {expected_hex}, got {actual}"
        ));
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn native_plugin_sha256_hex(package_bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(package_bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[allow(dead_code)]
pub(crate) fn native_plugin_version_is_newer(new_version: &str, old_version: &str) -> bool {
    if let (Ok(new_version), Ok(old_version)) = (
        semver::Version::parse(new_version),
        semver::Version::parse(old_version),
    ) {
        return new_version.cmp_precedence(&old_version).is_gt();
    }

    // Preserve comparison for legacy manifests that predate semantic-version
    // validation while official marketplace entries use strict SemVer.
    let new_parts = native_plugin_version_parts(new_version);
    let old_parts = native_plugin_version_parts(old_version);
    for index in 0..new_parts.len().max(old_parts.len()) {
        let new_part = new_parts.get(index).copied().unwrap_or(0);
        let old_part = old_parts.get(index).copied().unwrap_or(0);
        if new_part > old_part {
            return true;
        }
        if new_part < old_part {
            return false;
        }
    }
    false
}

#[allow(dead_code)]
pub(crate) fn native_plugin_version_parts(version: &str) -> Vec<u32> {
    version
        .split('.')
        .filter_map(|part| part.parse::<u32>().ok())
        .collect()
}

/// Maximum SVG icon size accepted for language plugins (256 KiB).
pub const NATIVE_PLUGIN_LANGUAGE_ICON_MAX_BYTES: u64 = 256 * 1024;

/// Loads a language plugin SVG icon from `root_dir` after checking path containment,
/// file size, SHA-256 integrity, and UTF-8 `<svg>` document structure.
pub fn load_verified_language_icon_bytes(
    root_dir: &Path,
    relative_path: &str,
    expected_sha256: &str,
) -> Result<Vec<u8>, String> {
    use std::io::Read as _;

    validation::validate_language_icon_asset(relative_path, expected_sha256)?;
    let canonical_root = fs::canonicalize(root_dir).map_err(|error| error.to_string())?;
    let icon_path = root_dir.join(relative_path);
    // Reject symlinks and non-regular files so installed plugins cannot read outside their root.
    let metadata = fs::symlink_metadata(&icon_path).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("Language icon must be a regular file".into());
    }
    let canonical_icon = fs::canonicalize(&icon_path).map_err(|error| error.to_string())?;
    if !canonical_icon.starts_with(&canonical_root) {
        return Err("Language icon path escapes plugin directory".into());
    }

    let mut bytes = Vec::new();
    fs::File::open(&canonical_icon)
        .map_err(|error| error.to_string())?
        .take(NATIVE_PLUGIN_LANGUAGE_ICON_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > NATIVE_PLUGIN_LANGUAGE_ICON_MAX_BYTES
        || native_plugin_sha256_hex(&bytes) != expected_sha256
    {
        return Err("Language icon size or checksum mismatch".into());
    }
    validate_svg_icon_bytes(&bytes)?;
    Ok(bytes)
}

fn validate_svg_icon_bytes(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Language icon must be valid UTF-8 SVG".to_string())?;
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("<?") {
            let Some(end) = after.find("?>") else {
                return Err("Language icon is not a valid SVG document".into());
            };
            rest = after[end + 2..].trim_start();
        } else if let Some(after) = rest.strip_prefix("<!--") {
            let Some(end) = after.find("-->") else {
                return Err("Language icon is not a valid SVG document".into());
            };
            rest = after[end + 3..].trim_start();
        } else if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case("<!doctype") {
            let Some(end) = rest.find('>') else {
                return Err("Language icon is not a valid SVG document".into());
            };
            rest = rest[end + 1..].trim_start();
        } else {
            break;
        }
    }
    let starts_with_svg = rest.len() >= 4
        && rest[..4].eq_ignore_ascii_case("<svg")
        && rest
            .as_bytes()
            .get(4)
            .is_some_and(|byte| byte.is_ascii_whitespace() || matches!(byte, b'>' | b'/'));
    if !starts_with_svg {
        return Err("Language icon root element must be <svg>".into());
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn validate_native_plugin_package_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url).map_err(|error| format!("Invalid URL: {error}"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        scheme => Err(format!(
            "Unsupported URL scheme: {scheme}. Only http and https are allowed."
        )),
    }
}
