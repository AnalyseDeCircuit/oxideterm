// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_connections::{
    ConnectionInfo, ConnectionStore, SavedAuth, SavedConnectionsConflictStrategy,
    SavedConnectionsSyncSnapshot, SavedProxyHop, SshConfigExportSummary,
    export_connections_to_ssh_config, validate_group_name, write_connections_to_ssh_config_file,
};
use serde::Serialize;
use serde_json::Value;
use std::{fs, path::Path};

use crate::{
    args::{
        ConnectionCreateArgs, ConnectionEditArgs, ConnectionOpenArgs, ConnectionSearchArgs,
        ConnectionShowArgs, ConnectionsAction, ConnectionsApplyStrategy, ConnectionsCommand,
        ConnectionsExportArgs, ConnectionsExportFormat, ConnectionsGroupAction,
        ConnectionsGroupCommand, JsonArgs, WriteArgs,
    },
    connections_validate,
    error::{CliError, CliResult, runtime_error},
    output::{self, OutputFormat},
    paths::default_connections_path,
    write_guard::{self, WriteGuardPlan},
};

mod batch;
mod spec;

#[cfg(test)]
pub(crate) mod tests;

use spec::{connection_request_from_spec, connection_spec_from_direct_args, read_connection_spec};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionsListResponse {
    path: String,
    count: usize,
    connections: Vec<ConnectionInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionGroupsResponse {
    path: String,
    count: usize,
    groups: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionShowResponse {
    path: String,
    connection: ConnectionInfo,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionOpenResponse {
    launch_requested: bool,
    connection_id: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RawSafeConnectionsExportResponse {
    path: String,
    format: &'static str,
    count: usize,
    groups: Vec<String>,
    connections: Vec<ConnectionInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionsWriteResponse {
    path: String,
    applied: bool,
    dry_run: bool,
    backup_path: Option<String>,
    backup_size_bytes: Option<u64>,
    changes: Vec<ConnectionsChange>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionsChange {
    action: &'static str,
    target: String,
    before: Option<String>,
    after: Option<String>,
}

pub fn run(command: ConnectionsCommand) -> CliResult<i32> {
    match command.action {
        ConnectionsAction::List(args) => {
            list_connections(args)?;
            Ok(0)
        }
        ConnectionsAction::Show(args) => {
            show_connection(args)?;
            Ok(0)
        }
        ConnectionsAction::Open(args) => open_connection(args),
        ConnectionsAction::Groups(args) => {
            list_groups(args)?;
            Ok(0)
        }
        ConnectionsAction::Search(args) => {
            search_connections(args)?;
            Ok(0)
        }
        ConnectionsAction::Export(args) => {
            export_connections(args)?;
            Ok(0)
        }
        ConnectionsAction::Diff(args) => diff_connections_snapshot(args),
        ConnectionsAction::Validate(args) => connections_validate::run(args),
        ConnectionsAction::Create(args) => create_connection(args),
        ConnectionsAction::BatchCreate(args) => batch::batch_create(args),
        ConnectionsAction::Edit(args) => edit_connection(args),
        ConnectionsAction::Delete(args) => delete_connection(args.query, args.write),
        ConnectionsAction::Rename(args) => rename_connection(args.query, args.name, args.write),
        ConnectionsAction::Import(args) | ConnectionsAction::ApplySnapshot(args) => {
            apply_connections_snapshot(args.path, args.strategy, args.write)
        }
        ConnectionsAction::Group(command) => run_group_command(command),
    }
}

fn open_connection(args: ConnectionOpenArgs) -> CliResult<i32> {
    if crate::paths::has_cli_path_override() {
        return Err(CliError::new(
            "native_connection_profile_unsupported",
            "connections open targets the native application's active data directory; remove --config-dir and --profile",
            args.json,
        ));
    }
    let store = load_connection_store(args.json)?;
    let connection = find_connection(&store.connection_infos(), &args.query, args.json)?;

    // The native app resolves the stable id again so the handoff never copies
    // connection options, credential references, or runtime node identities.
    crate::ssh::launch_saved_connection(connection.id.clone()).map_err(|error| {
        // Preserve structured output for this command without changing the
        // existing text-only `oxideterm ssh` launch surface.
        CliError::new(error.code, error.message, args.json)
    })?;
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&ConnectionOpenResponse {
            launch_requested: true,
            connection_id: connection.id,
            name: connection.name,
        })?,
        OutputFormat::Text => output::write_text(format!(
            "Opening saved connection: {} ({})",
            connection.name, connection.id
        )),
    }
    Ok(0)
}

fn create_connection(args: ConnectionCreateArgs) -> CliResult<i32> {
    let spec = read_connection_input(args.spec_path, args.direct, args.write.json)?;
    let store = load_connection_store(args.write.json)?;
    let request = connection_request_from_spec(spec, None, &store, args.write.json)?;
    let connection_name = request.name.clone();
    let change = ConnectionsChange {
        action: "create",
        target: connection_name,
        before: None,
        after: Some(format!(
            "{}@{}:{}",
            request.username, request.host, request.port
        )),
    };
    finish_connections_write(args.write, vec![change], |store| {
        store.upsert(request).map(|_| ())
    })
}

fn edit_connection(args: ConnectionEditArgs) -> CliResult<i32> {
    let spec = read_connection_input(args.spec_path, args.direct, args.write.json)?;
    let store = load_connection_store(args.write.json)?;
    let connection = find_connection(&store.connection_infos(), &args.query, args.write.json)?;
    let existing = store.get(&connection.id).ok_or_else(|| {
        CliError::new(
            "connection_not_found",
            format!("connection '{}' was not found", args.query),
            args.write.json,
        )
    })?;
    let request = connection_request_from_spec(spec, Some(existing), &store, args.write.json)?;
    let revision = existing.profile_revision();
    let mut changes = Vec::new();
    for (action, before, after) in [
        (
            "editTotpCredential",
            existing.options.totp_credential_id.as_deref(),
            request.totp_credential_id.as_deref(),
        ),
        (
            "name",
            Some(existing.name.as_str()),
            Some(request.name.as_str()),
        ),
        (
            "host",
            Some(existing.host.as_str()),
            Some(request.host.as_str()),
        ),
        (
            "username",
            Some(existing.username.as_str()),
            Some(request.username.as_str()),
        ),
        (
            "editGroup",
            existing.group.as_deref(),
            request.group.as_deref(),
        ),
    ] {
        push_connection_field_change(&mut changes, &connection.id, action, before, after);
    }
    if existing.port != request.port {
        changes.push(ConnectionsChange {
            action: "editPort",
            target: connection.id.clone(),
            before: Some(existing.port.to_string()),
            after: Some(request.port.to_string()),
        });
    }
    push_auth_changes(
        &mut changes,
        &connection.id,
        Some(&existing.auth),
        Some(&request.auth),
    );
    if existing.proxy_chain.len() != request.proxy_chain.len() {
        changes.push(ConnectionsChange {
            action: "editProxyChain",
            target: connection.id.clone(),
            before: Some(existing.proxy_chain.len().to_string()),
            after: Some(request.proxy_chain.len().to_string()),
        });
    }
    let endpoint = |hop: &SavedProxyHop| format!("{}@{}:{}", hop.username, hop.host, hop.port);
    for index in 0..existing.proxy_chain.len().max(request.proxy_chain.len()) {
        let old = existing.proxy_chain.get(index);
        let new = request.proxy_chain.get(index);
        let target = format!("{}.proxyChain[{index}]", connection.id);
        if old
            .zip(new)
            .is_none_or(|(a, b)| (&a.host, a.port, &a.username) != (&b.host, b.port, &b.username))
        {
            changes.push(ConnectionsChange {
                action: "editProxyEndpoint",
                target: target.clone(),
                before: old.map(endpoint),
                after: new.map(endpoint),
            });
        }
        push_auth_changes(
            &mut changes,
            &target,
            old.map(|h| &h.auth),
            new.map(|h| &h.auth),
        );
        push_connection_field_change(
            &mut changes,
            &target,
            "editTotpCredential",
            old.and_then(|h| h.totp_credential_id.as_deref()),
            new.and_then(|h| h.totp_credential_id.as_deref()),
        );
        for (action, before, after) in [
            (
                "editAgentForwarding",
                old.is_some_and(|h| h.agent_forwarding),
                new.is_some_and(|h| h.agent_forwarding),
            ),
            (
                "editLegacySshCompatibility",
                old.is_some_and(|h| h.legacy_ssh_compatibility),
                new.is_some_and(|h| h.legacy_ssh_compatibility),
            ),
        ] {
            if before != after {
                changes.push(ConnectionsChange {
                    action,
                    target: target.clone(),
                    before: old.map(|_| before.to_string()),
                    after: new.map(|_| after.to_string()),
                });
            }
        }
    }
    finish_connections_write(args.write, changes, |store| {
        store.update_ssh_at_revision(request, revision).map(|_| ())
    })
}

fn read_connection_input(
    spec_path: Option<String>,
    direct: crate::args::ConnectionDirectArgs,
    json: bool,
) -> CliResult<spec::ConnectionSpec> {
    let file_spec = match spec_path {
        Some(path) => Some(read_connection_spec(&path, json)?),
        None => None,
    };
    let direct_spec = connection_spec_from_direct_args(direct, json)?;
    match (file_spec, direct_spec) {
        (Some(_), Some(_)) => Err(CliError::new(
            "connection_input_conflict",
            "use either --spec or direct connection parameters, not both",
            json,
        )),
        (Some(spec), None) | (None, Some(spec)) => Ok(spec),
        (None, None) => Err(CliError::new(
            "connection_input_missing",
            "provide --spec or direct connection parameters such as --name --host --user",
            json,
        )),
    }
}

fn delete_connection(query: String, write: WriteArgs) -> CliResult<i32> {
    let store = load_connection_store(write.json)?;
    let connection = find_connection(&store.connection_infos(), &query, write.json)?;
    let change = ConnectionsChange {
        action: "delete",
        target: connection.id.clone(),
        before: Some(connection.name.clone()),
        after: None,
    };
    finish_connections_write(write, vec![change], |store| {
        store.delete(&connection.id).map(|_| ())
    })
}

fn rename_connection(query: String, name: String, write: WriteArgs) -> CliResult<i32> {
    let store = load_connection_store(write.json)?;
    let connection = find_connection(&store.connection_infos(), &query, write.json)?;
    let changes = if connection.name == name {
        Vec::new()
    } else {
        vec![ConnectionsChange {
            action: "rename",
            target: connection.id.clone(),
            before: Some(connection.name.clone()),
            after: Some(name.clone()),
        }]
    };
    finish_connections_write(write, changes, |store| {
        store.rename_connection(&connection.id, name).map(|_| ())
    })
}

fn run_group_command(command: ConnectionsGroupCommand) -> CliResult<i32> {
    match command.action {
        ConnectionsGroupAction::Add(args) => group_add(args.name, args.write),
        ConnectionsGroupAction::Remove(args) => group_remove(args.name, args.write),
        ConnectionsGroupAction::Rename(args) => {
            group_rename(args.old_name, args.new_name, args.write)
        }
    }
}

pub(crate) fn apply_connections_snapshot(
    path: String,
    strategy: ConnectionsApplyStrategy,
    write: WriteArgs,
) -> CliResult<i32> {
    let snapshot = read_connections_snapshot(&path, write.json)?;
    let changes = connections_snapshot_changes(&snapshot);
    finish_connections_write(write, changes, |store| {
        store
            .apply_saved_connections_snapshot(snapshot, saved_connections_strategy(strategy))
            .map(|_| ())
    })
}

fn group_add(name: String, write: WriteArgs) -> CliResult<i32> {
    validate_group_name(&name).map_err(|error| runtime_error(error, write.json))?;
    let store = load_connection_store(write.json)?;
    let changes = if store.groups().contains(&name) {
        Vec::new()
    } else {
        vec![ConnectionsChange {
            action: "groupAdd",
            target: name.clone(),
            before: None,
            after: Some(name.clone()),
        }]
    };
    finish_connections_write(write, changes, |store| store.create_group(name).map(|_| ()))
}

fn group_remove(name: String, write: WriteArgs) -> CliResult<i32> {
    let store = load_connection_store(write.json)?;
    let affected = store
        .connection_infos()
        .iter()
        .filter(|connection| connection.group.as_deref() == Some(name.as_str()))
        .count();
    let changes = if !store.groups().contains(&name) && affected == 0 {
        Vec::new()
    } else {
        vec![ConnectionsChange {
            action: "groupRemove",
            target: name.clone(),
            before: Some(format!("connections={affected}")),
            after: None,
        }]
    };
    finish_connections_write(write, changes, |store| {
        store.delete_group(&name).map(|_| ())
    })
}

fn group_rename(old_name: String, new_name: String, write: WriteArgs) -> CliResult<i32> {
    validate_group_name(&new_name).map_err(|error| runtime_error(error, write.json))?;
    let store = load_connection_store(write.json)?;
    let affected = store
        .connection_infos()
        .iter()
        .filter(|connection| connection.group.as_deref() == Some(old_name.as_str()))
        .count();
    let changes = if old_name == new_name || (!store.groups().contains(&old_name) && affected == 0)
    {
        Vec::new()
    } else {
        vec![ConnectionsChange {
            action: "groupRename",
            target: old_name.clone(),
            before: Some(format!("{old_name} connections={affected}")),
            after: Some(new_name.clone()),
        }]
    };
    finish_connections_write(write, changes, |store| {
        store.rename_group(&old_name, new_name).map(|_| ())
    })
}

fn push_auth_changes(
    changes: &mut Vec<ConnectionsChange>,
    target: &str,
    old: Option<&SavedAuth>,
    new: Option<&SavedAuth>,
) {
    if old == new {
        return;
    }
    let mode = |auth: &SavedAuth| {
        if auth.uses_empty_password() {
            "empty-password"
        } else {
            auth.auth_type().as_str()
        }
    };
    let before_policy = old.and_then(SavedAuth::gssapi_options);
    let after_policy = new.and_then(SavedAuth::gssapi_options);
    let method = if before_policy.is_some() && after_policy.is_some() {
        "editKerberosFallback"
    } else {
        "editAuth"
    };
    for (action, before, after) in [
        (method, old.map(mode), new.map(mode)),
        (
            "editLoginCredential",
            old.and_then(SavedAuth::shared_credential_id),
            new.and_then(SavedAuth::shared_credential_id),
        ),
        (
            "editKeyPath",
            old.and_then(SavedAuth::key_path),
            new.and_then(SavedAuth::key_path),
        ),
        (
            "editCertPath",
            old.and_then(SavedAuth::cert_path),
            new.and_then(SavedAuth::cert_path),
        ),
    ] {
        push_connection_field_change(changes, target, action, before, after);
    }
    if before_policy != after_policy {
        let policy = |(identity, delegate): (Option<&str>, bool)| {
            format!("{} (delegate={delegate})", identity.unwrap_or_default())
        };
        changes.push(ConnectionsChange {
            action: "editKerberos",
            target: target.to_owned(),
            before: before_policy.map(policy),
            after: after_policy.map(policy),
        });
    }
    // Secret replacements must trigger a write without exposing either value or the store reference.
    if matches!(
        new.map(SavedAuth::conventional_fallback),
        Some(
            SavedAuth::Password {
                plaintext_password: Some(_),
                ..
            } | SavedAuth::Key {
                plaintext_passphrase: Some(_),
                ..
            } | SavedAuth::Certificate {
                plaintext_passphrase: Some(_),
                ..
            }
        )
    ) {
        changes.push(ConnectionsChange {
            action: "editAuthSecret",
            target: target.to_owned(),
            before: None,
            after: None,
        });
    }
}

fn push_connection_field_change(
    changes: &mut Vec<ConnectionsChange>,
    target: &str,
    action: &'static str,
    before: Option<&str>,
    after: Option<&str>,
) {
    if before != after {
        changes.push(ConnectionsChange {
            action,
            target: target.to_owned(),
            before: before.map(str::to_owned),
            after: after.map(str::to_owned),
        });
    }
}

fn finish_connections_write<E: std::fmt::Display>(
    write: WriteArgs,
    changes: Vec<ConnectionsChange>,
    apply: impl FnOnce(&mut ConnectionStore) -> Result<(), E>,
) -> CliResult<i32> {
    let mut guard = write_guard::prepare_write(&write, !changes.is_empty())?;
    if !write.dry_run && !changes.is_empty() {
        let mut store = load_connection_store_for_write(write.json)?;
        apply(&mut store).map_err(|error| runtime_error(error, write.json))?;
        write_guard::mark_applied(&mut guard);
    }
    let response = connections_write_response(
        default_connections_path().display().to_string(),
        guard,
        changes,
    );
    let ok = response.applied || response.dry_run || response.changes.is_empty();
    match output::format_from_flag(write.json) {
        OutputFormat::Json => output::write_json_with_ok(&response, ok),
        OutputFormat::Text => {
            output::write_text(format_connections_write_text(&response));
            Ok(())
        }
    }?;
    Ok(if ok { 0 } else { 1 })
}

fn read_connections_snapshot(path: &str, json: bool) -> CliResult<SavedConnectionsSyncSnapshot> {
    let contents = fs::read_to_string(path).map_err(|error| {
        CliError::new(
            "connections_import_read_failed",
            format!("failed to read connections snapshot {path}: {error}"),
            json,
        )
    })?;
    let value = serde_json::from_str::<Value>(&contents).map_err(|error| {
        CliError::new(
            "connections_import_parse_failed",
            format!("failed to parse connections snapshot {path}: {error}"),
            json,
        )
    })?;
    let snapshot_value = value.get("snapshot").cloned().unwrap_or(value);
    serde_json::from_value::<SavedConnectionsSyncSnapshot>(snapshot_value).map_err(|error| {
        CliError::new(
            "connections_import_parse_failed",
            format!("failed to decode connections snapshot {path}: {error}"),
            json,
        )
    })
}

fn saved_connections_strategy(
    strategy: ConnectionsApplyStrategy,
) -> SavedConnectionsConflictStrategy {
    match strategy {
        ConnectionsApplyStrategy::Skip => SavedConnectionsConflictStrategy::Skip,
        ConnectionsApplyStrategy::Replace => SavedConnectionsConflictStrategy::Replace,
        ConnectionsApplyStrategy::Merge => SavedConnectionsConflictStrategy::Merge,
    }
}

fn connections_snapshot_changes(snapshot: &SavedConnectionsSyncSnapshot) -> Vec<ConnectionsChange> {
    // This is a preview of incoming records; final conflict counts come from the core store apply path.
    snapshot
        .records
        .iter()
        .map(|record| ConnectionsChange {
            action: if record.deleted {
                "snapshotDelete"
            } else {
                "snapshotUpsert"
            },
            target: record.id.clone(),
            before: None,
            after: record
                .payload
                .as_ref()
                .map(|connection| connection.name.clone()),
        })
        .chain(
            snapshot
                .plugin_profiles
                .iter()
                .map(|profile| ConnectionsChange {
                    action: "snapshotUpsert",
                    target: profile.id.clone(),
                    before: None,
                    after: Some(profile.name.clone()),
                }),
        )
        .chain(
            snapshot
                .plugin_tombstones
                .iter()
                .map(|profile| ConnectionsChange {
                    action: "snapshotDelete",
                    target: profile.id.clone(),
                    before: None,
                    after: None,
                }),
        )
        .collect()
}

fn list_connections(args: JsonArgs) -> CliResult<()> {
    let store = load_connection_store(args.json)?;
    let connections = store.connection_infos();
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&ConnectionsListResponse {
            path: store.path().display().to_string(),
            count: connections.len(),
            connections,
        }),
        OutputFormat::Text => {
            if connections.is_empty() {
                output::write_text("No saved connections");
            } else {
                for connection in connections {
                    output::write_text(format_connection_row(&connection));
                }
            }
            Ok(())
        }
    }
}

fn list_groups(args: JsonArgs) -> CliResult<()> {
    let store = load_connection_store(args.json)?;
    let groups = store.groups().to_vec();
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&ConnectionGroupsResponse {
            path: store.path().display().to_string(),
            count: groups.len(),
            groups,
        }),
        OutputFormat::Text => {
            if groups.is_empty() {
                output::write_text("No connection groups");
            } else {
                for group in groups {
                    output::write_text(group);
                }
            }
            Ok(())
        }
    }
}

fn search_connections(args: ConnectionSearchArgs) -> CliResult<()> {
    let store = load_connection_store(args.json)?;
    let connections = filter_connections(&store.connection_infos(), &args.query);
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&ConnectionsListResponse {
            path: store.path().display().to_string(),
            count: connections.len(),
            connections,
        }),
        OutputFormat::Text => {
            if connections.is_empty() {
                output::write_text("No matching connections");
            } else {
                for connection in connections {
                    output::write_text(format_connection_row(&connection));
                }
            }
            Ok(())
        }
    }
}

fn show_connection(args: ConnectionShowArgs) -> CliResult<()> {
    let store = load_connection_store(args.json)?;
    let connection = find_connection(&store.connection_infos(), &args.query, args.json)?;
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&ConnectionShowResponse {
            path: store.path().display().to_string(),
            connection,
        }),
        OutputFormat::Text => {
            output::write_text(format_connection_details(&connection));
            Ok(())
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SshConfigConnectionsExportResponse {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_path: Option<String>,
    format: &'static str,
    #[serde(flatten)]
    summary: SshConfigExportSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
}

fn export_connections(args: ConnectionsExportArgs) -> CliResult<()> {
    let store = load_connection_store(args.json)?;
    match args.format {
        ConnectionsExportFormat::RawSafe => return export_raw_safe_connections(args, &store),
        ConnectionsExportFormat::SshConfig => return export_ssh_config_connections(args, &store),
        ConnectionsExportFormat::Sync => {}
    }
    // Sync export mirrors cloud-sync payload shape and omits credential material.
    let snapshot = store
        .export_saved_connections_snapshot()
        .map_err(|error| runtime_error(error, args.json))?;
    if let Some(output_path) = args.output {
        let pretty = serde_json::to_string_pretty(&snapshot)
            .map_err(|error| CliError::new("serialization_failed", error.to_string(), args.json))?;
        write_export_file(&output_path, &pretty, args.json)?;
        return match output::format_from_flag(args.json) {
            OutputFormat::Json => output::write_json(&serde_json::json!({
                "path": store.path().display().to_string(),
                "outputPath": output_path,
                "format": "sync",
                "revision": snapshot.revision,
                "exportedAt": snapshot.exported_at,
                "count": snapshot.records.len(),
            })),
            OutputFormat::Text => {
                output::write_text(format!(
                    "Exported {} connection record(s) to {output_path}.",
                    snapshot.records.len()
                ));
                Ok(())
            }
        };
    }
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&serde_json::json!({
            "path": store.path().display().to_string(),
            "format": "sync",
            "revision": snapshot.revision,
            "exportedAt": snapshot.exported_at,
            "count": snapshot.records.len(),
            "snapshot": snapshot,
        })),
        OutputFormat::Text => {
            output::write_text(serde_json::to_string_pretty(&snapshot).map_err(|error| {
                CliError::new("serialization_failed", error.to_string(), args.json)
            })?);
            Ok(())
        }
    }
}

fn export_ssh_config_connections(
    args: ConnectionsExportArgs,
    store: &ConnectionStore,
) -> CliResult<()> {
    let response = build_ssh_config_export_response(store, args.output.as_deref(), args.json)?;
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&response),
        OutputFormat::Text => {
            if let Some(output_path) = &response.output_path {
                output::write_text(format_ssh_config_export_file_text(
                    output_path,
                    &response.summary,
                ));
            } else if let Some(content) = &response.content {
                print!("{content}");
            }
            Ok(())
        }
    }
}

fn build_ssh_config_export_response(
    store: &ConnectionStore,
    output_path: Option<&str>,
    json: bool,
) -> CliResult<SshConfigConnectionsExportResponse> {
    if let Some(output_path) = output_path {
        let summary = write_connections_to_ssh_config_file(
            Path::new(output_path),
            store.connections(),
            store.ssh_login_credentials(),
        )
        .map_err(|error| runtime_error(error, json))?;
        return Ok(SshConfigConnectionsExportResponse {
            path: store.path().display().to_string(),
            output_path: Some(output_path.to_owned()),
            format: "ssh-config",
            summary,
            content: None,
        });
    }
    let exported =
        export_connections_to_ssh_config(store.connections(), store.ssh_login_credentials());
    Ok(SshConfigConnectionsExportResponse {
        path: store.path().display().to_string(),
        output_path: None,
        format: "ssh-config",
        summary: exported.summary,
        content: Some(exported.content),
    })
}

fn format_ssh_config_export_file_text(
    output_path: &str,
    summary: &SshConfigExportSummary,
) -> String {
    let mut parts = vec![format!(
        "Exported {} SSH host(s) to {output_path} (without passwords).",
        summary.exported_hosts
    )];
    if summary.managed_key_hosts > 0 {
        parts.push(format!(
            "{} host(s) use managed keys (not exported)",
            summary.managed_key_hosts
        ));
    }
    if summary.omitted_proxy_commands > 0 {
        parts.push(format!(
            "{} ProxyCommand entry/entries omitted",
            summary.omitted_proxy_commands
        ));
    }
    if summary.skipped_invalid > 0 {
        parts.push(format!(
            "{} connection(s) skipped (invalid host or port)",
            summary.skipped_invalid
        ));
    }
    parts.join(" · ")
}

fn write_export_file(output_path: &str, contents: &str, json: bool) -> CliResult<()> {
    let path = Path::new(output_path);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| CliError::new("write_failed", error.to_string(), json))?;
    }
    fs::write(path, contents)
        .map_err(|error| CliError::new("write_failed", error.to_string(), json))
}

fn diff_connections_snapshot(args: crate::args::ConnectionsDiffArgs) -> CliResult<i32> {
    let snapshot = read_connections_snapshot(&args.path, args.json)?;
    let response = ConnectionsWriteResponse {
        path: default_connections_path().display().to_string(),
        applied: false,
        dry_run: true,
        backup_path: None,
        backup_size_bytes: None,
        changes: connections_snapshot_changes(&snapshot),
    };
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&response),
        OutputFormat::Text => {
            output::write_text(format_connections_write_text(&response));
            Ok(())
        }
    }?;
    Ok(0)
}

fn export_raw_safe_connections(
    args: ConnectionsExportArgs,
    store: &ConnectionStore,
) -> CliResult<()> {
    // Raw-safe means user-facing connection metadata only; no keychain or password values are read.
    let response = RawSafeConnectionsExportResponse {
        path: store.path().display().to_string(),
        format: "raw-safe",
        count: store.connections().len(),
        groups: store.groups().to_vec(),
        connections: store.connection_infos(),
    };
    if let Some(output_path) = args.output {
        let pretty = serde_json::to_string_pretty(&response)
            .map_err(|error| CliError::new("serialization_failed", error.to_string(), args.json))?;
        write_export_file(&output_path, &pretty, args.json)?;
        return match output::format_from_flag(args.json) {
            OutputFormat::Json => output::write_json(&serde_json::json!({
                "path": response.path,
                "outputPath": output_path,
                "format": response.format,
                "count": response.count,
            })),
            OutputFormat::Text => {
                output::write_text(format!(
                    "Exported {} connection(s) to {output_path}.",
                    response.count
                ));
                Ok(())
            }
        };
    }
    match output::format_from_flag(args.json) {
        OutputFormat::Json => output::write_json(&response),
        OutputFormat::Text => {
            output::write_text(serde_json::to_string_pretty(&response).map_err(|error| {
                CliError::new("serialization_failed", error.to_string(), args.json)
            })?);
            Ok(())
        }
    }
}

fn load_connection_store(json: bool) -> CliResult<ConnectionStore> {
    ConnectionStore::load_read_only(default_connections_path())
        .map_err(|error| runtime_error(error, json))
}

fn load_connection_store_for_write(json: bool) -> CliResult<ConnectionStore> {
    ConnectionStore::load(default_connections_path()).map_err(|error| runtime_error(error, json))
}

fn connections_write_response(
    path: String,
    guard: WriteGuardPlan,
    changes: Vec<ConnectionsChange>,
) -> ConnectionsWriteResponse {
    ConnectionsWriteResponse {
        path,
        applied: guard.applied,
        dry_run: guard.dry_run,
        backup_path: guard.backup_path,
        backup_size_bytes: guard.backup_size_bytes,
        changes,
    }
}

fn format_connections_write_text(response: &ConnectionsWriteResponse) -> String {
    let mut lines = vec![format!(
        "applied: {} dryRun={} changes={} backup={}",
        response.applied,
        response.dry_run,
        response.changes.len(),
        response.backup_path.as_deref().unwrap_or("-")
    )];
    for change in &response.changes {
        lines.push(format!(
            "{}\t{}\t{}\t=>\t{}",
            change.action,
            change.target,
            change.before.as_deref().unwrap_or("-"),
            change.after.as_deref().unwrap_or("-")
        ));
    }
    lines.join("\n")
}

fn filter_connections(connections: &[ConnectionInfo], query: &str) -> Vec<ConnectionInfo> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return connections.to_vec();
    }
    connections
        .iter()
        .filter(|connection| {
            connection.id.to_ascii_lowercase().contains(&query)
                || connection.name.to_ascii_lowercase().contains(&query)
                || connection.host.to_ascii_lowercase().contains(&query)
                || connection.username.to_ascii_lowercase().contains(&query)
                || connection
                    .group
                    .as_ref()
                    .is_some_and(|group| group.to_ascii_lowercase().contains(&query))
                || connection
                    .tags
                    .iter()
                    .any(|tag| tag.to_ascii_lowercase().contains(&query))
        })
        .cloned()
        .collect()
}

enum LookupError {
    Missing,
    Ambiguous,
}

fn match_by_id_or_name<'a, T>(
    items: &'a [T],
    query: &str,
    fields: impl Fn(&T) -> (&str, &str),
) -> Result<&'a T, LookupError> {
    if let Some(item) = items.iter().find(|item| fields(item).0 == query) {
        return Ok(item);
    }
    let mut matches = items
        .iter()
        .filter(|item| fields(item).1.eq_ignore_ascii_case(query));
    match (matches.next(), matches.next()) {
        (Some(item), None) => Ok(item),
        (None, _) => Err(LookupError::Missing),
        _ => Err(LookupError::Ambiguous),
    }
}

fn find_connection(
    connections: &[ConnectionInfo],
    query: &str,
    json: bool,
) -> CliResult<ConnectionInfo> {
    match_by_id_or_name(connections, query, |c| (&c.id, &c.name))
        .cloned()
        .map_err(|error| match error {
            LookupError::Missing => CliError::new(
                "connection_not_found",
                format!("connection '{query}' was not found"),
                json,
            ),
            LookupError::Ambiguous => CliError::new(
                "connection_name_ambiguous",
                format!(
                    "multiple saved connections are named '{query}'. Use an exact connection ID"
                ),
                json,
            ),
        })
}

fn format_connection_row(connection: &ConnectionInfo) -> String {
    format!(
        "{}\t{}@{}:{}\t{}",
        connection.name, connection.username, connection.host, connection.port, connection.id
    )
}

fn format_connection_details(connection: &ConnectionInfo) -> String {
    let group = connection.group.as_deref().unwrap_or("-");
    let notes = connection.notes.as_deref().unwrap_or("-");
    let tags = if connection.tags.is_empty() {
        "-".to_string()
    } else {
        connection.tags.join(",")
    };
    let auth = if let Some(id) = &connection.shared_credential_id {
        format!("login-credential ({id})")
    } else if connection.empty_password {
        "empty-password".to_owned()
    } else {
        format!("{:?}", connection.auth_type)
    };
    let auth = if connection.gssapi_authentication {
        format!("kerberos-preferred (fallback: {auth})")
    } else {
        auth
    };
    format!(
        "id: {}\nname: {}\ngroup: {}\nnotes: {}\nhost: {}\nport: {}\nusername: {}\nauth: {}\ntags: {}",
        connection.id,
        connection.name,
        group,
        notes,
        connection.host,
        connection.port,
        connection.username,
        auth,
        tags
    )
}
