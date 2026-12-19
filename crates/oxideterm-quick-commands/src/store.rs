// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[cfg(not(target_family = "wasm"))]
use oxideterm_atomic_file::{durable_remove, durable_write_with_before_replace};
#[cfg(not(target_family = "wasm"))]
use std::fs;
use web_time::{SystemTime, UNIX_EPOCH};

use crate::model::{
    QUICK_COMMANDS_SCHEMA_VERSION, QuickCommand, QuickCommandAvailability, QuickCommandCategory,
    QuickCommandConfirmationPolicy, QuickCommandIcon, QuickCommandImportResult,
    QuickCommandImportStrategy, QuickCommandParameter, QuickCommandParameterKind,
    QuickCommandsSnapshot,
};
use crate::{decode_snapshot_json, encode_snapshot_json, validate_quick_command_template};

const QUICK_COMMANDS_FILENAME: &str = "quick-commands.json";
pub const MAX_QUICK_COMMANDS_FILE_BYTES: u64 = 512 * 1024;
pub const MAX_CATEGORIES: usize = 100;
const MAX_COMMANDS: usize = 1000;
const MAX_ID_LEN: usize = 128;
const MAX_NAME_LEN: usize = 160;
const MAX_COMMAND_LEN: usize = 4096;
const MAX_DESCRIPTION_LEN: usize = 1024;
const MAX_HOST_PATTERN_LEN: usize = 256;
const MAX_PARAMETERS_PER_COMMAND: usize = 32;
const MAX_PARAMETER_NAME_LEN: usize = 64;
const MAX_PARAMETER_LABEL_LEN: usize = 160;
const MAX_PARAMETER_VALUE_LEN: usize = 1024;
const MAX_PARAMETER_CHOICES: usize = 64;
const MAX_HOST_PATTERNS: usize = 32;
const BUILTIN_CATEGORY_IDS: &[&str] = &["system", "network", "files", "docker", "custom"];
static QUICK_COMMAND_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

// Browser profiles use the same store identity as native callers, for this page lifetime.
#[cfg(target_family = "wasm")]
thread_local! {
    static SNAPSHOTS: std::cell::RefCell<HashMap<PathBuf, Vec<u8>>> = Default::default();
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_ATOMIC_REPLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_NEXT_CHECKPOINT_REMOVAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// An opaque copy of the exact Quick Commands file state used for rollback.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct QuickCommandsCheckpoint {
    state: QuickCommandsCheckpointState,
}

#[derive(serde::Serialize, serde::Deserialize)]
enum QuickCommandsCheckpointState {
    Missing,
    Present(Vec<u8>),
}

pub fn quick_commands_path(settings_path: &Path) -> PathBuf {
    settings_path
        .parent()
        .unwrap_or(settings_path)
        .join(QUICK_COMMANDS_FILENAME)
}

pub fn export_snapshot_json(settings_path: &Path) -> Result<String, String> {
    let path = quick_commands_path(settings_path);
    let snapshot = load_snapshot_from_path(&path)?.unwrap_or_else(default_snapshot);
    encode_snapshot_json(&snapshot)
}

pub fn load_snapshot(settings_path: &Path) -> Result<QuickCommandsSnapshot, String> {
    let path = quick_commands_path(settings_path);
    load_snapshot_from_path(&path).map(|snapshot| snapshot.unwrap_or_else(default_snapshot))
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub fn save_snapshot(settings_path: &Path, snapshot: &QuickCommandsSnapshot) -> Result<(), String> {
    save_snapshot_to_path(&quick_commands_path(settings_path), snapshot)
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub fn save_snapshot(settings_path: &Path, snapshot: &QuickCommandsSnapshot) -> Result<(), String> {
    let path = quick_commands_path(settings_path);
    let previous = load_snapshot_from_path(&path).ok().flatten();
    let mut audit = quick_command_audit("quick_command_configuration_save");
    audit.summary(&quick_command_change_summary(previous.as_ref(), snapshot));
    let result = save_snapshot_to_path(&path, snapshot);
    audit.finish(
        match &result {
            Ok(_)
                if previous
                    .as_ref()
                    .is_some_and(|previous| quick_commands_unchanged(previous, snapshot)) =>
            {
                oxideterm_audit::AuditOutcome::Unchanged
            }
            Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
            Err(_) => oxideterm_audit::AuditOutcome::Failed,
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        None,
    );
    result
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn quick_command_audit(action: &str) -> oxideterm_audit::AuditOperation {
    if oxideterm_audit::AuditContext::current_request()
        .as_ref()
        .is_some_and(|context| context.protocol.as_deref() == Some("cloud_sync_apply"))
    {
        // The cross-store transaction owns the result until commit or rollback.
        oxideterm_audit::AuditOperation::in_context(
            None,
            oxideterm_audit::AuditCategory::Configuration,
            action,
            None,
        )
    } else {
        oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            action,
            None,
            None,
        )
    }
}

#[cfg(any(test, not(all(target_family = "wasm", target_os = "unknown"))))]
fn quick_command_change_summary(
    previous: Option<&QuickCommandsSnapshot>,
    current: &QuickCommandsSnapshot,
) -> String {
    let Some(previous) = previous else {
        return format!(
            "commands_created={},categories_created={}",
            current.commands.len(),
            current.categories.len()
        );
    };
    let created = current
        .commands
        .iter()
        .filter(|command| !previous.commands.iter().any(|old| old.id == command.id))
        .count();
    let edited = current
        .commands
        .iter()
        .filter(|command| {
            previous
                .commands
                .iter()
                .any(|old| old.id == command.id && !quick_command_definition_eq(old, command))
        })
        .count();
    let deleted = previous
        .commands
        .iter()
        .filter(|command| !current.commands.iter().any(|next| next.id == command.id))
        .count();
    let categories_created = current
        .categories
        .iter()
        .filter(|category| !previous.categories.iter().any(|old| old.id == category.id))
        .count();
    let categories_edited = current
        .categories
        .iter()
        .filter(|category| {
            previous
                .categories
                .iter()
                .any(|old| old.id == category.id && old != *category)
        })
        .count();
    let categories_deleted = previous
        .categories
        .iter()
        .filter(|category| !current.categories.iter().any(|next| next.id == category.id))
        .count();
    format!(
        "commands_created={created},commands_edited={edited},commands_deleted={deleted},categories_created={categories_created},categories_edited={categories_edited},categories_deleted={categories_deleted}"
    )
}

#[cfg(any(test, not(all(target_family = "wasm", target_os = "unknown"))))]
fn quick_commands_unchanged(
    previous: &QuickCommandsSnapshot,
    current: &QuickCommandsSnapshot,
) -> bool {
    previous.categories == current.categories
        && previous.commands.len() == current.commands.len()
        && current.commands.iter().all(|command| {
            previous
                .commands
                .iter()
                .any(|old| old.id == command.id && quick_command_definition_eq(old, command))
        })
}

#[cfg(any(test, not(all(target_family = "wasm", target_os = "unknown"))))]
fn quick_command_definition_eq(left: &QuickCommand, right: &QuickCommand) -> bool {
    left.id == right.id
        && left.name == right.name
        && left.command == right.command
        && left.category == right.category
        && left.description == right.description
        && left.parameters == right.parameters
        && left.availability == right.availability
        && left.confirmation == right.confirmation
        && left.sort_order == right.sort_order
}

/// Captures whether the Quick Commands file exists and its complete contents.
pub fn capture_checkpoint(settings_path: &Path) -> Result<QuickCommandsCheckpoint, String> {
    let path = quick_commands_path(settings_path);
    #[cfg(target_family = "wasm")]
    let state = SNAPSHOTS
        .with_borrow(|store| store.get(&path).cloned())
        .map_or(
            QuickCommandsCheckpointState::Missing,
            QuickCommandsCheckpointState::Present,
        );
    #[cfg(not(target_family = "wasm"))]
    let state = match fs::metadata(&path) {
        Ok(metadata) => {
            if metadata.len() > MAX_QUICK_COMMANDS_FILE_BYTES {
                return Err("Quick Commands file exceeds size limit".to_string());
            }
            let bytes = fs::read(&path)
                .map_err(|error| format!("failed to read Quick Commands checkpoint: {error}"))?;
            QuickCommandsCheckpointState::Present(bytes)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            QuickCommandsCheckpointState::Missing
        }
        Err(error) => {
            return Err(format!(
                "failed to stat Quick Commands checkpoint source: {error}"
            ));
        }
    };
    Ok(QuickCommandsCheckpoint { state })
}

/// Restores the exact file state represented by a previously captured checkpoint.
pub fn restore_checkpoint(
    settings_path: &Path,
    checkpoint: &QuickCommandsCheckpoint,
) -> Result<(), String> {
    let path = quick_commands_path(settings_path);
    match &checkpoint.state {
        QuickCommandsCheckpointState::Present(bytes) => atomic_write_file(&path, bytes)
            .map_err(|error| format!("failed to restore Quick Commands checkpoint: {error}")),
        QuickCommandsCheckpointState::Missing => remove_file_if_present(&path)
            .map_err(|error| format!("failed to restore missing Quick Commands state: {error}")),
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub fn apply_snapshot_json(
    settings_path: &Path,
    snapshot_json: &str,
    strategy: QuickCommandImportStrategy,
) -> QuickCommandImportResult {
    let mut audit = quick_command_audit("quick_command_configuration_import");
    let result = apply_snapshot_json_inner(settings_path, snapshot_json, strategy);
    audit.summary(&format!(
        "imported={},skipped={},errors={}",
        result.imported,
        result.skipped,
        result.errors.len()
    ));
    audit.finish(
        if !result.errors.is_empty() {
            oxideterm_audit::AuditOutcome::Failed
        } else if result.imported == 0 {
            oxideterm_audit::AuditOutcome::Unchanged
        } else {
            oxideterm_audit::AuditOutcome::Succeeded
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        None,
    );
    result
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub fn apply_snapshot_json(
    settings_path: &Path,
    snapshot_json: &str,
    strategy: QuickCommandImportStrategy,
) -> QuickCommandImportResult {
    apply_snapshot_json_inner(settings_path, snapshot_json, strategy)
}

fn apply_snapshot_json_inner(
    settings_path: &Path,
    snapshot_json: &str,
    strategy: QuickCommandImportStrategy,
) -> QuickCommandImportResult {
    if snapshot_json.len() as u64 > MAX_QUICK_COMMANDS_FILE_BYTES {
        return QuickCommandImportResult {
            imported: 0,
            skipped: 0,
            errors: vec!["Quick Commands snapshot exceeds size limit".to_string()],
        };
    }
    let incoming = decode_snapshot_json(snapshot_json)
        .and_then(sanitize_snapshot)
        .and_then(validate_imported_templates);
    let Ok(incoming) = incoming else {
        return QuickCommandImportResult {
            imported: 0,
            skipped: 0,
            errors: vec![
                incoming
                    .err()
                    .unwrap_or_else(|| "invalid snapshot".to_string()),
            ],
        };
    };
    let path = quick_commands_path(settings_path);
    let current = load_snapshot_from_path(&path)
        .ok()
        .flatten()
        .unwrap_or_else(default_snapshot);
    let merge = merge_snapshot(&current, incoming, strategy);
    if let Err(error) = save_snapshot_to_path(&path, &merge.snapshot) {
        return QuickCommandImportResult {
            imported: 0,
            skipped: merge.skipped,
            errors: vec![error],
        };
    }
    QuickCommandImportResult {
        imported: merge.imported,
        skipped: merge.skipped,
        errors: Vec::new(),
    }
}

fn validate_imported_templates(
    snapshot: QuickCommandsSnapshot,
) -> Result<QuickCommandsSnapshot, String> {
    for command in &snapshot.commands {
        if validate_quick_command_template(&command.command, &command.parameters).is_err() {
            return Err(format!(
                "Quick Command {} contains an invalid template",
                command.id
            ));
        }
    }
    Ok(snapshot)
}

fn default_snapshot() -> QuickCommandsSnapshot {
    QuickCommandsSnapshot {
        version: QUICK_COMMANDS_SCHEMA_VERSION,
        categories: default_quick_command_categories(),
        commands: default_quick_commands(),
        updated_at: now_ms(),
    }
}

fn load_snapshot_from_path(path: &Path) -> Result<Option<QuickCommandsSnapshot>, String> {
    #[cfg(target_family = "wasm")]
    let contents = match SNAPSHOTS.with_borrow(|store| store.get(path).cloned()) {
        Some(bytes) => String::from_utf8(bytes).map_err(|e| e.to_string())?,
        None => return Ok(None),
    };
    #[cfg(not(target_family = "wasm"))]
    let contents = {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("failed to stat Quick Commands file: {error}")),
        };
        if metadata.len() > MAX_QUICK_COMMANDS_FILE_BYTES {
            return Err("Quick Commands file exceeds size limit".to_string());
        }
        fs::read_to_string(path)
            .map_err(|error| format!("failed to read Quick Commands file: {error}"))?
    };
    if contents.trim().is_empty() {
        return Ok(None);
    }
    decode_snapshot_json(&contents)
        .map_err(|error| format!("failed to parse Quick Commands file: {error}"))
        .and_then(sanitize_snapshot)
        .map(Some)
}

fn save_snapshot_to_path(path: &Path, snapshot: &QuickCommandsSnapshot) -> Result<(), String> {
    let snapshot = sanitize_snapshot(snapshot.clone())?;
    #[cfg(not(target_family = "wasm"))]
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create Quick Commands directory: {error}"))?;
    }
    let json = encode_snapshot_json(&snapshot)
        .map_err(|error| format!("failed to serialize Quick Commands: {error}"))?
        .into_bytes();
    if json.len() as u64 > MAX_QUICK_COMMANDS_FILE_BYTES {
        return Err("Quick Commands snapshot exceeds size limit".to_string());
    }
    atomic_write_file(path, &json)
        .map_err(|error| format!("failed to replace Quick Commands file: {error}"))?;
    Ok(())
}

#[cfg(target_family = "wasm")]
fn atomic_write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() as u64 > MAX_QUICK_COMMANDS_FILE_BYTES {
        return Err(io::Error::other(
            "Quick Commands snapshot exceeds size limit",
        ));
    }
    SNAPSHOTS.with_borrow_mut(|store| store.insert(path.to_owned(), bytes.to_vec()));
    Ok(())
}

#[cfg(target_family = "wasm")]
fn remove_file_if_present(path: &Path) -> io::Result<()> {
    SNAPSHOTS.with_borrow_mut(|store| store.remove(path));
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn atomic_write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    durable_write_with_before_replace(path, bytes, fail_before_atomic_replace_for_tests)
}

#[cfg(not(target_family = "wasm"))]
fn remove_file_if_present(path: &Path) -> io::Result<()> {
    fail_before_checkpoint_removal_for_tests()?;
    durable_remove(path)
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

#[cfg(not(any(test, target_family = "wasm")))]
fn fail_before_atomic_replace_for_tests() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
fn fail_before_checkpoint_removal_for_tests() -> io::Result<()> {
    FAIL_NEXT_CHECKPOINT_REMOVAL.with(|fail| {
        if fail.replace(false) {
            Err(io::Error::other(
                "injected failure before checkpoint removal",
            ))
        } else {
            Ok(())
        }
    })
}

#[cfg(not(any(test, target_family = "wasm")))]
fn fail_before_checkpoint_removal_for_tests() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
fn inject_atomic_replace_failure() {
    FAIL_NEXT_ATOMIC_REPLACE.with(|fail| fail.set(true));
}

#[cfg(test)]
fn inject_checkpoint_removal_failure() {
    FAIL_NEXT_CHECKPOINT_REMOVAL.with(|fail| fail.set(true));
}

struct MergeResult {
    snapshot: QuickCommandsSnapshot,
    imported: usize,
    skipped: usize,
}

fn merge_snapshot(
    current: &QuickCommandsSnapshot,
    incoming: QuickCommandsSnapshot,
    strategy: QuickCommandImportStrategy,
) -> MergeResult {
    let now = now_ms();
    let mut imported = 0;
    let mut skipped = 0;
    let mut categories = current.categories.clone();
    let mut commands = current.commands.clone();
    let mut category_remap = HashMap::new();

    for incoming_category in incoming.categories {
        let conflict = categories
            .iter()
            .find(|category| {
                category.id == incoming_category.id
                    || category
                        .name
                        .trim()
                        .eq_ignore_ascii_case(incoming_category.name.trim())
            })
            .cloned();
        match (conflict, strategy) {
            (None, _) => {
                category_remap.insert(incoming_category.id.clone(), incoming_category.id.clone());
                categories.push(incoming_category);
            }
            (Some(conflict), QuickCommandImportStrategy::Rename)
                if is_builtin_category_id(&incoming_category.id) =>
            {
                // Built-in category ids are stable containers, not importable user records.
                // Reusing the local container prevents .oxide round-trips from creating
                // duplicate System/Network/Files groups when the global strategy is Rename.
                category_remap.insert(incoming_category.id, conflict.id);
                skipped += 1;
            }
            (Some(conflict), QuickCommandImportStrategy::Skip) => {
                category_remap.insert(incoming_category.id, conflict.id);
                skipped += 1;
            }
            (Some(_), QuickCommandImportStrategy::Rename) => {
                let renamed = QuickCommandCategory {
                    id: new_quick_category_id(),
                    name: unique_category_name(
                        &categories,
                        &format!("{} (Imported)", incoming_category.name),
                    ),
                    icon: incoming_category.icon,
                    icon_color: incoming_category.icon_color,
                    sort_order: next_category_sort_order(&categories),
                };
                category_remap.insert(incoming_category.id, renamed.id.clone());
                categories.push(renamed);
                imported += 1;
            }
            (
                Some(conflict),
                QuickCommandImportStrategy::Replace | QuickCommandImportStrategy::Merge,
            ) => {
                category_remap.insert(incoming_category.id, conflict.id.clone());
                for category in &mut categories {
                    if category.id == conflict.id {
                        category.name = incoming_category.name.clone();
                        category.icon = incoming_category.icon;
                        category.icon_color = incoming_category.icon_color.clone();
                        category.sort_order = incoming_category.sort_order;
                    }
                }
                imported += 1;
            }
        }
    }

    let category_ids = categories
        .iter()
        .map(|category| category.id.clone())
        .collect::<HashSet<_>>();
    for mut incoming_command in incoming.commands {
        incoming_command.category = category_remap
            .get(&incoming_command.category)
            .cloned()
            .unwrap_or(incoming_command.category);
        if !category_ids.contains(&incoming_command.category) {
            incoming_command.category = "custom".to_string();
        }
        let conflict = commands
            .iter()
            .find(|command| {
                command.id == incoming_command.id
                    || (command.category == incoming_command.category
                        && command
                            .name
                            .trim()
                            .eq_ignore_ascii_case(incoming_command.name.trim()))
            })
            .cloned();
        match (conflict, strategy) {
            (None, _) => {
                commands.push(incoming_command);
                imported += 1;
            }
            (Some(_), QuickCommandImportStrategy::Skip) => skipped += 1,
            (Some(conflict), QuickCommandImportStrategy::Rename)
                if same_command_content(&conflict, &incoming_command) =>
            {
                // Rename preserves distinct user commands, but exact snapshot round-trips
                // should not duplicate the same command under a reused built-in category.
                skipped += 1;
            }
            (Some(_), QuickCommandImportStrategy::Rename) => {
                incoming_command.id = new_quick_command_id();
                incoming_command.name = unique_command_name(
                    &commands,
                    &incoming_command.category,
                    &format!("{} (Imported)", incoming_command.name),
                );
                commands.push(incoming_command);
                imported += 1;
            }
            (
                Some(conflict),
                QuickCommandImportStrategy::Replace | QuickCommandImportStrategy::Merge,
            ) => {
                for command in &mut commands {
                    if command.id == conflict.id {
                        let created_at = if matches!(strategy, QuickCommandImportStrategy::Merge) {
                            conflict.created_at
                        } else {
                            incoming_command.created_at
                        };
                        *command = QuickCommand {
                            id: conflict.id.clone(),
                            created_at,
                            updated_at: now,
                            ..incoming_command.clone()
                        };
                    }
                }
                imported += 1;
            }
        }
    }

    MergeResult {
        snapshot: QuickCommandsSnapshot {
            version: QUICK_COMMANDS_SCHEMA_VERSION,
            categories,
            commands,
            updated_at: now,
        },
        imported,
        skipped,
    }
}

pub fn is_builtin_category_id(id: &str) -> bool {
    BUILTIN_CATEGORY_IDS.contains(&id)
}

fn same_command_content(a: &QuickCommand, b: &QuickCommand) -> bool {
    a.id == b.id
        && a.name.trim() == b.name.trim()
        && a.command == b.command
        && a.category == b.category
        && a.description.as_deref().map(str::trim) == b.description.as_deref().map(str::trim)
        && a.parameters == b.parameters
        && a.availability == b.availability
        && a.confirmation == b.confirmation
        && a.send_enter == b.send_enter
        && a.sort_order == b.sort_order
}

fn sanitize_snapshot(snapshot: QuickCommandsSnapshot) -> Result<QuickCommandsSnapshot, String> {
    if snapshot.version != QUICK_COMMANDS_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported Quick Commands schema version {}",
            snapshot.version
        ));
    }
    if snapshot.categories.len() > MAX_CATEGORIES {
        return Err(format!(
            "Quick Commands category count exceeds limit {MAX_CATEGORIES}"
        ));
    }
    if snapshot.commands.len() > MAX_COMMANDS {
        return Err(format!(
            "Quick Commands command count exceeds limit {MAX_COMMANDS}"
        ));
    }
    let mut categories = snapshot
        .categories
        .into_iter()
        .map(sanitize_category)
        .collect::<Result<Vec<_>, _>>()?;
    categories.sort_by_key(|category| category.sort_order);
    let category_ids = categories
        .iter()
        .map(|category| category.id.clone())
        .collect::<HashSet<_>>();
    let mut commands = snapshot
        .commands
        .into_iter()
        .map(|command| sanitize_command(command, &category_ids))
        .collect::<Result<Vec<_>, _>>()?;
    commands.sort_by_key(|command| command.sort_order);
    Ok(QuickCommandsSnapshot {
        version: QUICK_COMMANDS_SCHEMA_VERSION,
        categories,
        commands,
        updated_at: snapshot.updated_at,
    })
}

fn sanitize_category(category: QuickCommandCategory) -> Result<QuickCommandCategory, String> {
    let icon_color = category
        .icon_color
        .map(|value| {
            crate::parse_icon_color(&value)
                .map(|color| format!("#{color:06x}"))
                .ok_or_else(|| {
                    "Invalid category icon color: expected six hexadecimal digits".to_string()
                })
        })
        .transpose()?;
    Ok(QuickCommandCategory {
        id: bounded_required(category.id, "category.id", MAX_ID_LEN)?,
        name: bounded_required(category.name, "category.name", MAX_NAME_LEN)?,
        icon: category.icon,
        icon_color,
        sort_order: category.sort_order,
    })
}

/// Applies the same field limits and normalization to edit previews as to saved commands.
pub fn sanitize_command(
    command: QuickCommand,
    category_ids: &HashSet<String>,
) -> Result<QuickCommand, String> {
    let category = bounded_required(command.category, "command.category", MAX_ID_LEN)?;
    if command.parameters.len() > MAX_PARAMETERS_PER_COMMAND {
        return Err(format!(
            "Quick Commands parameter count exceeds limit {MAX_PARAMETERS_PER_COMMAND}"
        ));
    }
    if command.availability.host_patterns.len() > MAX_HOST_PATTERNS {
        return Err(format!(
            "Quick Commands host pattern count exceeds limit {MAX_HOST_PATTERNS}"
        ));
    }
    let mut parameter_names = HashSet::new();
    let parameters = command
        .parameters
        .into_iter()
        .map(|parameter| sanitize_parameter(parameter, &mut parameter_names))
        .collect::<Result<Vec<_>, _>>()?;
    let mut protocols = Vec::new();
    for protocol in command.availability.protocols {
        if !protocols.contains(&protocol) {
            protocols.push(protocol);
        }
    }
    let mut seen_host_patterns = HashSet::new();
    let mut host_patterns = Vec::new();
    for host_pattern in command.availability.host_patterns {
        let host_pattern = bounded_required(
            host_pattern,
            "command.availability.hostPatterns",
            MAX_HOST_PATTERN_LEN,
        )?;
        if seen_host_patterns.insert(host_pattern.clone()) {
            host_patterns.push(host_pattern);
        }
    }
    Ok(QuickCommand {
        id: bounded_required(command.id, "command.id", MAX_ID_LEN)?,
        name: bounded_required(command.name, "command.name", MAX_NAME_LEN)?,
        command: bounded_required_preserving_whitespace(
            command.command,
            "command.command",
            MAX_COMMAND_LEN,
        )?,
        category: if category_ids.contains(&category) {
            category
        } else {
            "custom".to_string()
        },
        description: bounded_optional(
            command.description,
            "command.description",
            MAX_DESCRIPTION_LEN,
        )?,
        parameters,
        availability: QuickCommandAvailability {
            match_field: command.availability.match_field,
            protocols,
            host_patterns,
        },
        confirmation: command.confirmation,
        send_enter: command.send_enter,
        sort_order: command.sort_order,
        created_at: command.created_at,
        updated_at: command.updated_at,
    })
}

fn sanitize_parameter(
    parameter: QuickCommandParameter,
    parameter_names: &mut HashSet<String>,
) -> Result<QuickCommandParameter, String> {
    let name = bounded_required(
        parameter.name,
        "command.parameters.name",
        MAX_PARAMETER_NAME_LEN,
    )?;
    if !valid_parameter_name(&name) {
        return Err(format!("Invalid Quick Commands parameter name {name}"));
    }
    if !parameter_names.insert(name.clone()) {
        return Err(format!("Duplicate Quick Commands parameter name {name}"));
    }
    if parameter.choices.len() > MAX_PARAMETER_CHOICES {
        return Err(format!(
            "Quick Commands parameter choice count exceeds limit {MAX_PARAMETER_CHOICES}"
        ));
    }
    let mut seen_choices = HashSet::new();
    let mut choices = Vec::new();
    for choice in parameter.choices {
        let choice = bounded_required(
            choice,
            "command.parameters.choices",
            MAX_PARAMETER_VALUE_LEN,
        )?;
        if seen_choices.insert(choice.clone()) {
            choices.push(choice);
        }
    }
    if parameter.kind == QuickCommandParameterKind::Choice && choices.is_empty() {
        return Err(format!(
            "Quick Commands choice parameter {name} must define at least one choice"
        ));
    }
    let default_value = bounded_optional(
        parameter.default_value,
        "command.parameters.defaultValue",
        MAX_PARAMETER_VALUE_LEN,
    )?;
    if parameter.kind == QuickCommandParameterKind::Choice
        && default_value
            .as_ref()
            .is_some_and(|value| !choices.contains(value))
    {
        return Err(format!(
            "Quick Commands choice parameter {name} has an invalid default value"
        ));
    }
    if parameter.kind == QuickCommandParameterKind::Secret
        && (default_value.is_some() || !choices.is_empty())
    {
        return Err(format!(
            "Quick Commands secret parameter {name} cannot persist defaults or choices"
        ));
    }
    Ok(QuickCommandParameter {
        name,
        label: bounded_required(
            parameter.label,
            "command.parameters.label",
            MAX_PARAMETER_LABEL_LEN,
        )?,
        kind: parameter.kind,
        default_value,
        choices,
        required: parameter.required,
    })
}

fn valid_parameter_name(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn bounded_required(value: String, field: &str, max_len: usize) -> Result<String, String> {
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        return Err(format!("Quick Commands field {field} cannot be empty"));
    }
    if trimmed.len() > max_len {
        return Err(format!(
            "Quick Commands field {field} exceeds limit {max_len}"
        ));
    }
    Ok(trimmed)
}

fn bounded_required_preserving_whitespace(
    value: String,
    field: &str,
    max_len: usize,
) -> Result<String, String> {
    if value.trim().is_empty() {
        return Err(format!("Quick Commands field {field} cannot be empty"));
    }
    if value.len() > max_len {
        return Err(format!(
            "Quick Commands field {field} exceeds limit {max_len}"
        ));
    }
    Ok(value)
}

fn bounded_optional(
    value: Option<String>,
    field: &str,
    max_len: usize,
) -> Result<Option<String>, String> {
    match value.map(|item| item.trim().to_string()) {
        Some(item) if item.is_empty() => Ok(None),
        Some(item) if item.len() > max_len => Err(format!(
            "Quick Commands field {field} exceeds limit {max_len}"
        )),
        Some(item) => Ok(Some(item)),
        None => Ok(None),
    }
}

pub fn default_quick_command_categories() -> Vec<QuickCommandCategory> {
    [
        ("system", "System", QuickCommandIcon::Server),
        ("network", "Network", QuickCommandIcon::Terminal),
        ("files", "Files", QuickCommandIcon::Folder),
        ("docker", "Docker", QuickCommandIcon::Docker),
        ("custom", "Custom", QuickCommandIcon::Zap),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (id, name, icon))| quick_category(id, name, icon, index as i64))
    .collect()
}

pub fn default_quick_commands() -> Vec<QuickCommand> {
    // Keep index 0 parameter-free and keep all built-in defaults read-only or
    // non-destructive so they run safely out of the box without risk prompts.
    let mut commands = vec![
        // System (9)
        quick_command(
            "qc-df-h",
            "Disk Usage",
            "df -hT --exclude-type=tmpfs",
            "system",
            "Show mounted filesystem usage and filesystem types.",
        ),
        quick_command(
            "qc-df-ih",
            "Inode Usage",
            "df -ih",
            "system",
            "Check inode usage across mounted filesystems.",
        ),
        quick_command(
            "qc-free-h",
            "Memory Usage",
            "free -h",
            "system",
            "Show memory and swap usage.",
        ),
        quick_command(
            "qc-uptime",
            "Uptime & Kernel",
            "uptime && uname -a",
            "system",
            "Show uptime, load average, and kernel version.",
        ),
        quick_command(
            "qc-top-cpu",
            "Top CPU Processes",
            "ps aux --sort=-%cpu | head -n 15",
            "system",
            "Show the top 15 processes by CPU usage.",
        ),
        quick_command(
            "qc-top-mem",
            "Top Memory Processes",
            "ps aux --sort=-%mem | head -n 15",
            "system",
            "Show the top 15 processes by memory usage.",
        ),
        quick_command(
            "qc-failed-services",
            "Failed Services",
            "systemctl --failed --no-pager",
            "system",
            "List systemd units currently in a failed state.",
        ),
        quick_command(
            "qc-journal-errors",
            "Recent Journal Errors",
            "journalctl -p err -n 50 --no-pager",
            "system",
            "Show the latest 50 system journal error entries.",
        ),
        quick_command_with_params(
            "qc-journal-follow",
            "Follow Service Logs",
            "journalctl -u {{param.service | sh}} -n 100 -f",
            "system",
            "Tail the last 100 log lines of a systemd service.",
            vec![required_text_param("service", "Service")],
        ),
        // Network (7)
        quick_command(
            "qc-ip-addr",
            "IP Addresses",
            "ip -br addr",
            "network",
            "Show concise network interface addresses.",
        ),
        quick_command(
            "qc-ifconfig",
            "Interface Config",
            "ifconfig",
            "network",
            "Show network interfaces on systems without iproute2.",
        ),
        quick_command(
            "qc-ss-ports",
            "Listening Ports",
            "ss -tulpn",
            "network",
            "List listening TCP and UDP sockets with owning processes.",
        ),
        quick_command(
            "qc-tcp-states",
            "TCP Connection States",
            "ss -tan | awk 'NR>1 {print $1}' | sort | uniq -c | sort -rn",
            "network",
            "Summarize active TCP connections by state.",
        ),
        quick_command_with_params(
            "qc-check-port",
            "Check Port Listener",
            "ss -tulpn | grep -F -- {{param.port | sh}}",
            "network",
            "Find which process is listening on a specific port.",
            vec![required_text_param("port", "Port")],
        ),
        quick_command(
            "qc-public-ip",
            "Public IP",
            "curl -sS ifconfig.me && echo",
            "network",
            "Query the host's outbound public IP address.",
        ),
        quick_command_with_params(
            "qc-http-headers",
            "HTTP Response Headers",
            "curl -sSI {{param.url | sh}}",
            "network",
            "Fetch HTTP response headers for a URL.",
            vec![required_text_param("url", "URL")],
        ),
        // Files (6)
        quick_command(
            "qc-largest-entries",
            "Largest Directory Entries",
            "du -sh * 2>/dev/null | sort -hr | head -n 20",
            "files",
            "Show the 20 largest files and directories in the current folder.",
        ),
        quick_command(
            "qc-large-files",
            "Files Over 100MB",
            "find . -xdev -type f -size +100M -exec ls -lh {} + 2>/dev/null | sort -k5 -hr | head -n 20",
            "files",
            "Find files larger than 100MB on the current filesystem.",
        ),
        quick_command(
            "qc-recent-files",
            "Modified in Last 24h",
            "find . -maxdepth 3 -mtime -1 -type f 2>/dev/null | head -n 30",
            "files",
            "List files modified within the last 24 hours up to 3 levels deep.",
        ),
        quick_command_with_params(
            "qc-grep-text",
            "Search Text in Files",
            "grep -rn --color=auto -- {{param.pattern | sh}} .",
            "files",
            "Recursively search for a pattern under the current directory.",
            vec![required_text_param("pattern", "Pattern")],
        ),
        quick_command(
            "qc-git-status",
            "Git Status & Log",
            "git status -sb && git log --oneline -n 8",
            "files",
            "Show short git status and recent commits.",
        ),
        quick_command_with_params(
            "qc-tar-gz",
            "Archive to tar.gz",
            "tar -czvf {{param.archive | sh}}.tar.gz {{param.target | sh}}",
            "files",
            "Compress a file or directory into a .tar.gz archive.",
            vec![
                required_text_param("archive", "Archive Name"),
                required_text_param("target", "Target Path"),
            ],
        ),
        // Docker (6)
        quick_command(
            "qc-docker-ps",
            "Running Containers",
            "docker ps --format \"table {{.Names}}\\t{{.Image}}\\t{{.Status}}\\t{{.Ports}}\"",
            "docker",
            "List running containers in a compact table.",
        ),
        quick_command(
            "qc-docker-ps-all",
            "All Containers",
            "docker ps -a --format \"table {{.Names}}\\t{{.Status}}\\t{{.Image}}\"",
            "docker",
            "List all containers including stopped ones.",
        ),
        quick_command(
            "qc-docker-stats",
            "Container Resource Usage",
            "docker stats --no-stream",
            "docker",
            "Show a one-shot snapshot of container CPU and memory usage.",
        ),
        quick_command(
            "qc-docker-df",
            "Docker Disk Usage",
            "docker system df",
            "docker",
            "Show space used by images, containers, volumes, and build cache.",
        ),
        quick_command_with_params(
            "qc-docker-logs",
            "Follow Container Logs",
            "docker logs --tail 100 -f {{param.container | sh}}",
            "docker",
            "Tail the last 100 log lines of a Docker container.",
            vec![required_text_param("container", "Container")],
        ),
        quick_command_with_params(
            "qc-docker-exec",
            "Shell Into Container",
            "docker exec -it {{param.container | sh}} sh",
            "docker",
            "Open an interactive shell inside a running container.",
            vec![required_text_param("container", "Container")],
        ),
    ];
    for (index, command) in commands.iter_mut().enumerate() {
        command.sort_order = index as i64;
    }
    commands
}

fn quick_category(
    id: &str,
    name: &str,
    icon: QuickCommandIcon,
    sort_order: i64,
) -> QuickCommandCategory {
    QuickCommandCategory {
        id: id.to_string(),
        name: name.to_string(),
        icon,
        icon_color: None,
        sort_order,
    }
}

fn quick_command(
    id: &str,
    name: &str,
    command: &str,
    category: &str,
    description: &str,
) -> QuickCommand {
    quick_command_with_params(id, name, command, category, description, Vec::new())
}

fn quick_command_with_params(
    id: &str,
    name: &str,
    command: &str,
    category: &str,
    description: &str,
    parameters: Vec<QuickCommandParameter>,
) -> QuickCommand {
    QuickCommand {
        id: id.to_string(),
        name: name.to_string(),
        command: command.to_string(),
        category: category.to_string(),
        description: Some(description.to_string()),
        parameters,
        availability: QuickCommandAvailability::default(),
        confirmation: QuickCommandConfirmationPolicy::Inherit,
        send_enter: true,
        sort_order: 0,
        created_at: 0,
        updated_at: 0,
    }
}

fn required_text_param(name: &str, label: &str) -> QuickCommandParameter {
    QuickCommandParameter {
        name: name.to_string(),
        label: label.to_string(),
        kind: QuickCommandParameterKind::Text,
        default_value: None,
        choices: Vec::new(),
        required: true,
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn new_quick_command_id() -> String {
    format!(
        "qc-{}-{}",
        now_ms(),
        QUICK_COMMAND_ID_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn new_quick_category_id() -> String {
    format!(
        "qcg-{}-{}",
        now_ms(),
        QUICK_COMMAND_ID_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn unique_category_name(categories: &[QuickCommandCategory], desired_name: &str) -> String {
    let existing = categories
        .iter()
        .map(|category| category.name.trim().to_lowercase())
        .collect::<HashSet<_>>();
    unique_name(desired_name, &existing)
}

fn next_category_sort_order(categories: &[QuickCommandCategory]) -> i64 {
    categories
        .iter()
        .map(|category| category.sort_order)
        .max()
        .unwrap_or(-1)
        .saturating_add(1)
}

fn unique_command_name(commands: &[QuickCommand], category: &str, desired_name: &str) -> String {
    let existing = commands
        .iter()
        .filter(|command| command.category == category)
        .map(|command| command.name.trim().to_lowercase())
        .collect::<HashSet<_>>();
    unique_name(desired_name, &existing)
}

fn unique_name(desired_name: &str, existing_lower_names: &HashSet<String>) -> String {
    if !existing_lower_names.contains(&desired_name.trim().to_lowercase()) {
        return desired_name.to_string();
    }
    for index in 2..1000 {
        let candidate = format!("{desired_name} ({index})");
        if !existing_lower_names.contains(&candidate.trim().to_lowercase()) {
            return candidate;
        }
    }
    format!("{desired_name} ({})", now_ms())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_settings_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxideterm-quick-commands-{name}-{}", now_ms()));
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn category_colors_survive_import_strategies_and_reject_invalid_values() {
        let settings_path = temp_settings_path("category-colors");
        let current = QuickCommandsSnapshot {
            version: QUICK_COMMANDS_SCHEMA_VERSION,
            categories: vec![QuickCommandCategory {
                icon_color: Some("#112233".into()),
                ..quick_category("ops", "Ops", QuickCommandIcon::Server, 0)
            }],
            commands: Vec::new(),
            updated_at: 1,
        };
        let incoming = r##"{"version":2,"collections":[{"id":"ops","name":"Ops","icon":"server","iconColor":"#22D3EE","sortOrder":0}],"commands":[],"updatedAt":2}"##;
        for (strategy, expected) in [
            (QuickCommandImportStrategy::Merge, vec!["#22d3ee"]),
            (QuickCommandImportStrategy::Replace, vec!["#22d3ee"]),
            (QuickCommandImportStrategy::Skip, vec!["#112233"]),
            (
                QuickCommandImportStrategy::Rename,
                vec!["#112233", "#22d3ee"],
            ),
        ] {
            save_snapshot(&settings_path, &current).unwrap();
            let result = apply_snapshot_json(&settings_path, incoming, strategy);
            assert!(result.errors.is_empty(), "{:?}", result.errors);
            let exported = export_snapshot_json(&settings_path).unwrap();
            let value: serde_json::Value = serde_json::from_str(&exported).unwrap();
            assert_eq!(
                value["collections"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| c["iconColor"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
        }
        save_snapshot(&settings_path, &current).unwrap();
        let invalid = incoming.replace("#22D3EE", "#12345678");
        let result = apply_snapshot_json(
            &settings_path,
            &invalid,
            QuickCommandImportStrategy::Replace,
        );
        assert!(!result.errors.is_empty());
        assert_eq!(
            load_snapshot(&settings_path).unwrap().categories[0]
                .icon_color
                .as_deref(),
            Some("#112233")
        );
        fs::remove_dir_all(settings_path.parent().unwrap()).unwrap();
    }

    #[test]
    fn apply_snapshot_persists_imported_commands() {
        let settings_path = temp_settings_path("apply");
        let incoming = QuickCommandsSnapshot {
            version: QUICK_COMMANDS_SCHEMA_VERSION,
            categories: vec![quick_category("ops", "Ops", QuickCommandIcon::Zap, 0)],
            commands: vec![quick_command(
                "ops-uptime",
                "Ops Uptime",
                "uptime",
                "ops",
                "Check uptime",
            )],
            updated_at: 1,
        };
        let json = serde_json::to_string(&incoming).unwrap();

        let result = apply_snapshot_json(&settings_path, &json, QuickCommandImportStrategy::Merge);
        let loaded = load_snapshot(&settings_path).unwrap();

        assert_eq!(result.imported, 1);
        assert!(result.errors.is_empty());
        let imported = loaded
            .commands
            .iter()
            .find(|command| command.id == "ops-uptime")
            .unwrap();
        assert_eq!(
            (
                imported.name.as_str(),
                imported.command.as_str(),
                imported.category.as_str()
            ),
            ("Ops Uptime", "uptime", "ops")
        );
    }

    #[test]
    fn change_summary_counts_edits_without_command_body() {
        let previous = QuickCommandsSnapshot {
            version: QUICK_COMMANDS_SCHEMA_VERSION,
            categories: vec![quick_category("ops", "Ops", QuickCommandIcon::Zap, 0)],
            commands: vec![quick_command(
                "ops-check",
                "Check",
                "echo safe",
                "ops",
                "Check",
            )],
            updated_at: 1,
        };
        let mut current = previous.clone();
        current.updated_at = 2;
        current.commands[0].updated_at = 2;
        assert!(quick_commands_unchanged(&previous, &current));
        current.commands[0].command = "printf token-for-test".to_string();
        assert!(!quick_commands_unchanged(&previous, &current));
        let summary = quick_command_change_summary(Some(&previous), &current);
        assert_eq!(
            summary,
            "commands_created=0,commands_edited=1,commands_deleted=0,categories_created=0,categories_edited=0,categories_deleted=0"
        );
        assert!(!summary.contains("token-for-test"));
    }

    #[test]
    fn invalid_imported_template_is_rejected_without_replacing_current_state() {
        let settings_path = temp_settings_path("invalid-import-template");
        save_snapshot(&settings_path, &default_snapshot()).unwrap();
        let path = quick_commands_path(&settings_path);
        let previous = fs::read(&path).unwrap();
        let mut incoming = default_snapshot();
        incoming.commands[0].command = "echo {{param.missing}}".to_string();
        let json = serde_json::to_string(&incoming).unwrap();

        let result =
            apply_snapshot_json(&settings_path, &json, QuickCommandImportStrategy::Replace);

        assert_eq!(result.imported, 0);
        assert_eq!(result.errors.len(), 1);
        assert_eq!(fs::read(&path).unwrap(), previous);
    }

    #[test]
    fn oversized_import_is_rejected_before_parsing() {
        let settings_path = temp_settings_path("oversized-import");
        let oversized = " ".repeat(MAX_QUICK_COMMANDS_FILE_BYTES as usize + 1);

        let result = apply_snapshot_json(
            &settings_path,
            &oversized,
            QuickCommandImportStrategy::Rename,
        );

        assert_eq!(result.imported, 0);
        assert_eq!(result.errors.len(), 1);
        assert!(!quick_commands_path(&settings_path).exists());
    }

    #[test]
    fn secret_parameter_defaults_are_rejected_before_persistence() {
        let settings_path = temp_settings_path("secret-default");
        let mut snapshot = default_snapshot();
        snapshot.commands[0].parameters = vec![QuickCommandParameter {
            name: "password".to_string(),
            label: "Password".to_string(),
            kind: QuickCommandParameterKind::Secret,
            default_value: Some("must-not-persist".to_string()),
            choices: Vec::new(),
            required: true,
        }];

        assert!(save_snapshot(&settings_path, &snapshot).is_err());
        assert!(!quick_commands_path(&settings_path).exists());
    }

    #[test]
    fn failed_atomic_save_preserves_present_and_missing_file_states() {
        for (name, existing) in [("atomic-existing", true), ("atomic-missing", false)] {
            let settings_path = temp_settings_path(name);
            let path = quick_commands_path(&settings_path);
            let mut snapshot = default_snapshot();
            let previous = if existing {
                save_snapshot(&settings_path, &snapshot).unwrap();
                Some(fs::read(&path).unwrap())
            } else {
                None
            };
            snapshot.updated_at = snapshot.updated_at.saturating_add(1);
            inject_atomic_replace_failure();

            assert!(
                save_snapshot(&settings_path, &snapshot).is_err(),
                "existing={existing}"
            );
            match previous {
                Some(bytes) => assert_eq!(fs::read(&path).unwrap(), bytes),
                None => assert!(!path.exists()),
            }
            assert_no_temporary_files(path.parent().unwrap());
        }
    }

    #[test]
    fn checkpoint_restores_exact_present_or_missing_file_state() {
        for (name, existing) in [("checkpoint-present", true), ("checkpoint-missing", false)] {
            let settings_path = temp_settings_path(name);
            let path = quick_commands_path(&settings_path);
            let original = b"{ not a parsed snapshot, but exact persisted state }";
            if existing {
                fs::write(&path, original).unwrap();
            }
            let checkpoint = capture_checkpoint(&settings_path).unwrap();
            if existing {
                fs::write(&path, b"replacement").unwrap();
            } else {
                save_snapshot(&settings_path, &default_snapshot()).unwrap();
            }
            restore_checkpoint(&settings_path, &checkpoint).unwrap();
            if existing {
                assert_eq!(fs::read(&path).unwrap(), original);
                fs::remove_dir_all(path.parent().unwrap()).unwrap();
                restore_checkpoint(&settings_path, &checkpoint).unwrap();
                assert_eq!(fs::read(&path).unwrap(), original);
            } else {
                assert!(!path.exists());
            }
        }
    }

    #[test]
    fn failed_checkpoint_restore_preserves_current_file_for_both_states() {
        for (name, existing) in [
            ("checkpoint-present-failure", true),
            ("checkpoint-missing-failure", false),
        ] {
            let settings_path = temp_settings_path(name);
            let path = quick_commands_path(&settings_path);
            if existing {
                fs::write(&path, b"checkpoint").unwrap();
            }
            let checkpoint = capture_checkpoint(&settings_path).unwrap();
            let current = b"current state";
            fs::write(&path, current).unwrap();
            if existing {
                inject_atomic_replace_failure();
            } else {
                inject_checkpoint_removal_failure();
            }

            assert!(
                restore_checkpoint(&settings_path, &checkpoint).is_err(),
                "existing={existing}"
            );
            assert_eq!(fs::read(&path).unwrap(), current, "existing={existing}");
            assert_no_temporary_files(path.parent().unwrap());
        }
    }

    #[test]
    fn missing_store_defaults_export_and_rename_import_without_duplicates() {
        let source_settings_path = temp_settings_path("roundtrip-source");
        let target_settings_path = temp_settings_path("roundtrip-target");
        let json = export_snapshot_json(&source_settings_path).unwrap();
        let defaults = serde_json::from_str::<QuickCommandsSnapshot>(&json).unwrap();
        assert_eq!(defaults.version, QUICK_COMMANDS_SCHEMA_VERSION);
        assert!(!defaults.categories.is_empty());
        assert!(!defaults.commands.is_empty());

        let result = apply_snapshot_json(
            &target_settings_path,
            &json,
            QuickCommandImportStrategy::Rename,
        );
        let exported = export_snapshot_json(&target_settings_path).unwrap();
        let snapshot = serde_json::from_str::<QuickCommandsSnapshot>(&exported).unwrap();

        assert_eq!(result.errors, Vec::<String>::new());
        assert_eq!(result.imported, 0);
        assert_eq!(
            snapshot.categories.len(),
            default_quick_command_categories().len()
        );
        assert_eq!(snapshot.commands.len(), default_quick_commands().len());
        assert_eq!(
            snapshot
                .categories
                .iter()
                .filter(|category| category.id == "system")
                .count(),
            1
        );

        let _ = fs::remove_dir_all(source_settings_path.parent().unwrap());
        let _ = fs::remove_dir_all(target_settings_path.parent().unwrap());
    }

    #[test]
    fn default_quick_commands_have_unique_ids_valid_categories_and_valid_templates() {
        use std::collections::BTreeMap;
        use zeroize::Zeroizing;

        use crate::{
            QuickCommandContextValues, QuickCommandTargetContext, QuickCommandTargetProtocol,
            prepare_quick_command,
        };

        let categories = default_quick_command_categories();
        let category_ids = categories
            .iter()
            .map(|category| category.id.as_str())
            .collect::<HashSet<_>>();
        let commands = default_quick_commands();

        assert!(!commands.is_empty());
        assert!(
            commands[0].parameters.is_empty(),
            "first default command must stay parameter-free"
        );

        let target = [QuickCommandTargetContext {
            target_id: "pane-1".to_string(),
            label: "demo".to_string(),
            protocol: Some(QuickCommandTargetProtocol::Ssh),
            values: QuickCommandContextValues::default(),
        }];
        let mut seen_ids = HashSet::new();

        for command in &commands {
            assert!(
                seen_ids.insert(command.id.as_str()),
                "duplicate default quick command id: {}",
                command.id
            );
            assert!(
                category_ids.contains(command.category.as_str()),
                "unknown category {} on {}",
                command.category,
                command.id
            );
            validate_quick_command_template(&command.command, &command.parameters)
                .unwrap_or_else(|errors| panic!("invalid template for {}: {errors:?}", command.id));

            let values = command
                .parameters
                .iter()
                .map(|parameter| {
                    (
                        parameter.name.clone(),
                        Zeroizing::new("my value; id".to_string()),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let prepared = prepare_quick_command(command, &target, &values)
                .unwrap_or_else(|errors| panic!("prepare failed for {}: {errors:?}", command.id));
            let rendered = prepared.targets[0].command.as_str();

            assert_eq!(
                prepared.targets[0].risk, None,
                "built-in default {} should stay non-destructive",
                command.id
            );
            if !command.parameters.is_empty() {
                assert!(
                    rendered.contains("'my value; id'"),
                    "parameterized default {} must shell-quote arguments: {rendered}",
                    command.id
                );
            }
            if command.id == "qc-docker-ps" {
                assert_eq!(
                    rendered,
                    "docker ps --format \"table {{.Names}}\\t{{.Image}}\\t{{.Status}}\\t{{.Ports}}\""
                );
            }
        }
    }

    fn assert_no_temporary_files(directory: &Path) {
        let has_temporary_file = fs::read_dir(directory).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        });
        assert!(!has_temporary_file);
    }
}
