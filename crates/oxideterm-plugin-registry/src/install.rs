// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Package install, extraction, checksum, and update helpers.

use super::*;

pub(crate) fn install_native_plugin_package_bytes(
    settings_path: &Path,
    package_bytes: &[u8],
    checksum: Option<&str>,
    overwrite: bool,
    expected_id: Option<&str>,
) -> Result<NativePluginUrlInstallResult, String> {
    if package_bytes.len() as u64 > PLUGIN_PACKAGE_MAX_BYTES {
        return Err(format!(
            "Plugin package too large: {} bytes (max {} bytes)",
            package_bytes.len(),
            PLUGIN_PACKAGE_MAX_BYTES
        ));
    }
    let actual_checksum = native_plugin_sha256_hex(package_bytes);
    if let Some(expected_checksum) = checksum {
        verify_native_plugin_checksum(package_bytes, expected_checksum)?;
    }

    let plugins_dir = native_plugins_dir(settings_path);
    fs::create_dir_all(&plugins_dir)
        .map_err(|error| format!("Failed to create plugins directory: {error}"))?;
    let staging_dir = plugins_dir.join(native_plugin_staging_dir_name("url-install"));
    if staging_dir.exists() {
        fs::remove_dir_all(&staging_dir)
            .map_err(|error| format!("Failed to clean staging dir: {error}"))?;
    }
    fs::create_dir_all(&staging_dir)
        .map_err(|error| format!("Failed to create staging dir: {error}"))?;

    let install_result = (|| {
        extract_native_plugin_zip(package_bytes, &staging_dir)?;
        let source_dir = native_plugin_package_root(&staging_dir)?;
        let manifest = read_native_plugin_manifest_from_dir(&source_dir)?;
        validate_native_plugin_id(&manifest.id)
            .map_err(|error| format!("Invalid plugin ID in manifest: {error}"))?;
        validate_native_plugin_manifest(&manifest)?;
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
                use std::io::Read as _;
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
        let mut effective_manifest = manifest.clone();
        if let Some(catalog) = load_catalog_cache(settings_path, &[&manifest.id])? {
            apply_catalog_compatibility(&mut effective_manifest, &catalog);
        }
        validate_native_plugin_host(&effective_manifest)?;
        if let Some(expected_id) = expected_id
            && manifest.id != expected_id
        {
            return Err(format!(
                "Plugin ID mismatch: expected \"{expected_id}\", got \"{}\"",
                manifest.id
            ));
        }
        let dest_dir = plugins_dir.join(&manifest.id);
        let backup_dir = plugins_dir.join(format!(".{}-backup", manifest.id));
        let replaced_existing = dest_dir.exists();
        if replaced_existing && !overwrite {
            return Err(format!("{PLUGIN_ID_CONFLICT_ERROR_PREFIX}{}", manifest.id));
        }
        if backup_dir.exists() {
            fs::remove_dir_all(&backup_dir)
                .map_err(|error| format!("Failed to remove stale backup: {error}"))?;
        }
        if dest_dir.exists() {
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
        if backup_dir.exists() {
            fs::remove_dir_all(&backup_dir)
                .map_err(|error| format!("Failed to remove plugin backup: {error}"))?;
        }

        Ok(NativePluginUrlInstallResult {
            manifest,
            checksum: actual_checksum,
            replaced_existing,
            imported_backgrounds,
        })
    })();

    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    match &install_result {
        Ok(installed) => tracing::info!(
            plugin_id = %installed.manifest.id,
            version = %installed.manifest.version,
            replaced_existing = installed.replaced_existing,
            "installed native plugin package"
        ),
        Err(error) => tracing::warn!(
            expected_id = expected_id.unwrap_or(""),
            error = %error,
            "failed to install native plugin package"
        ),
    }
    install_result
}

#[allow(dead_code)]
pub(crate) fn extract_native_plugin_zip(package_bytes: &[u8], dest: &Path) -> Result<(), String> {
    let cursor = Cursor::new(package_bytes);
    let mut archive =
        ZipArchive::new(cursor).map_err(|error| format!("Invalid ZIP archive: {error}"))?;
    if archive.len() > PLUGIN_PACKAGE_MAX_ENTRIES {
        return Err(format!(
            "Plugin archive contains too many entries: {} (max {})",
            archive.len(),
            PLUGIN_PACKAGE_MAX_ENTRIES
        ));
    }

    let mut extracted_bytes = 0_u64;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|error| format!("Failed to read ZIP entry {index}: {error}"))?;
        if native_plugin_zip_entry_is_symlink(file.unix_mode()) {
            return Err(format!(
                "Plugin archive contains unsupported symlink entry: {}",
                file.name()
            ));
        }
        let relative_path = file
            .enclosed_name()
            .ok_or_else(|| format!("Plugin archive entry escapes target dir: {}", file.name()))?
            .to_path_buf();
        let out_path = dest.join(relative_path);
        if file.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|error| format!("Failed to create dir {:?}: {error}", out_path))?;
            continue;
        }
        extracted_bytes = extracted_bytes
            .checked_add(file.size())
            .ok_or_else(|| "Plugin archive extracted size overflowed".to_string())?;
        if extracted_bytes > PLUGIN_PACKAGE_MAX_EXTRACTED_BYTES {
            return Err(format!(
                "Plugin archive expands to {} bytes (max {} bytes)",
                extracted_bytes, PLUGIN_PACKAGE_MAX_EXTRACTED_BYTES
            ));
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Failed to create parent dir {:?}: {error}", parent))?;
        }
        let mut out_file = fs::File::create(&out_path)
            .map_err(|error| format!("Failed to create file {:?}: {error}", out_path))?;
        std::io::copy(&mut file, &mut out_file)
            .map_err(|error| format!("Failed to write file {:?}: {error}", out_path))?;
        #[cfg(unix)]
        if let Some(archive_mode) = file.unix_mode() {
            use std::os::unix::fs::PermissionsExt as _;

            // Preserve only executable bits from the archive. Read and write
            // permissions remain controlled by the application's umask.
            let executable_bits = archive_mode & 0o111;
            if executable_bits != 0 {
                let mut permissions = out_file
                    .metadata()
                    .map_err(|error| format!("Failed to inspect file {:?}: {error}", out_path))?
                    .permissions();
                permissions.set_mode(permissions.mode() | executable_bits);
                fs::set_permissions(&out_path, permissions).map_err(|error| {
                    format!(
                        "Failed to mark plugin entry executable {:?}: {error}",
                        out_path
                    )
                })?;
            }
        }
    }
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
pub(crate) fn verify_native_plugin_checksum(
    package_bytes: &[u8],
    expected: &str,
) -> Result<(), String> {
    let actual = native_plugin_sha256_hex(package_bytes);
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
pub(crate) fn native_plugin_zip_entry_is_symlink(unix_mode: Option<u32>) -> bool {
    unix_mode.is_some_and(|mode| (mode & 0o170000) == 0o120000)
}

#[allow(dead_code)]
pub(crate) fn native_plugin_staging_dir_name(prefix: &str) -> String {
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    format!(".{prefix}-{timestamp_ms}")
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
