// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_connections::ConnectionStore;
use oxideterm_sftp::{FileType as RemotePathFileType, ListFilter, SortOrder};
use oxideterm_ssh::{NodeId, NodeRouter};
use oxideterm_terminal::{
    command_completion::{TerminalCommandSuggestion, TerminalPathEntry, cached_fig_suggestions},
    tokenize_terminal_command_line,
};
use oxideterm_terminal_triggers::{SavedConnectionKind, SavedConnectionRef};

pub fn saved_console_history_identity(
    connections: &ConnectionStore,
    connection: &SavedConnectionRef,
) -> Option<(String, String)> {
    // Scope uses connection metadata only. Credentials and transport tuning never enter the key.
    let (scope, label) = match connection.kind {
        SavedConnectionKind::Telnet => {
            let profile = connections
                .telnet_profiles()
                .iter()
                .find(|p| p.id == connection.id)?;
            (
                serde_json::json!([connection.kind, profile.id, profile.host, profile.port]),
                &profile.name,
            )
        }
        SavedConnectionKind::Mosh => {
            let profile = connections.get_mosh_profile(&connection.id)?;
            (
                serde_json::json!([
                    connection.kind,
                    profile.id,
                    profile.host,
                    profile.ssh_port,
                    profile.username
                ]),
                &profile.name,
            )
        }
        SavedConnectionKind::Et => {
            let profile = connections.get_et_profile(&connection.id)?;
            (
                serde_json::json!([
                    connection.kind,
                    profile.id,
                    profile.host,
                    profile.ssh_port,
                    profile.username
                ]),
                &profile.name,
            )
        }
        SavedConnectionKind::Serial => {
            let profile = connections
                .serial_profiles()
                .iter()
                .find(|p| p.id == connection.id)?;
            (
                serde_json::json!([connection.kind, profile.id, profile.port_path]),
                &profile.name,
            )
        }
        SavedConnectionKind::Ble => {
            let profile = connections
                .ble_profiles()
                .iter()
                .find(|p| p.id == connection.id)?;
            (
                serde_json::json!([connection.kind, profile.id, profile.service_uuid]),
                &profile.name,
            )
        }
        SavedConnectionKind::Ssh => return None,
    };
    Some((scope.to_string(), label.clone()))
}
fn parse_input(input: &str, cursor: usize) -> Option<oxideterm_terminal::TerminalShellParseResult> {
    if input.trim().is_empty() || input.contains(['\n', '\r']) {
        return None;
    }
    let parsed = tokenize_terminal_command_line(input, cursor);
    parsed.reliable.then_some(parsed)
}

/// Standalone callers do not own a GPUI refresh task.
pub fn spec_suggestions(
    path: &std::path::Path,
    input: &str,
    cursor: usize,
) -> Vec<TerminalCommandSuggestion> {
    use oxideterm_terminal::command_completion::{
        terminal_command_fig_suggestions, terminal_fig_specs,
    };
    let Some(parsed) = parse_input(input, cursor) else {
        return Vec::new();
    };
    terminal_command_fig_suggestions(&parsed, &terminal_fig_specs(path))
}

pub fn cached_spec_suggestions(
    path: &std::path::Path,
    input: &str,
    cursor: usize,
) -> Vec<TerminalCommandSuggestion> {
    let Some(parsed) = parse_input(input, cursor) else {
        return Vec::new();
    };
    cached_fig_suggestions(path, &parsed)
}

pub async fn remote_paths(
    node_router: NodeRouter,
    node_id: NodeId,
    directory: String,
) -> Option<Vec<TerminalPathEntry>> {
    tokio::time::timeout(std::time::Duration::from_millis(800), async {
        let shared = node_router
            .acquire_sftp(&node_id)
            .await
            .map_err(|error| error.to_string())?;
        let first_result = {
            let sftp = shared.lock().await;
            sftp.list_dir_with_cwd(
                &directory,
                Some(ListFilter {
                    show_hidden: true,
                    pattern: None,
                    sort: SortOrder::Name,
                }),
            )
            .await
        };
        let (_, entries) = match first_result {
            Ok(entries) => entries,
            Err(error) if error.is_channel_recoverable() => {
                // Remote completion uses the same read-only SFTP
                // semantics as Tauri node_sftp_list_dir: rebuild a
                // stale channel once before dropping suggestions.
                let rebuilt = node_router
                    .invalidate_and_reacquire_sftp(&node_id)
                    .await
                    .map_err(|route_error| route_error.to_string())?;
                let sftp = rebuilt.lock().await;
                sftp.list_dir_with_cwd(
                    &directory,
                    Some(ListFilter {
                        show_hidden: true,
                        pattern: None,
                        sort: SortOrder::Name,
                    }),
                )
                .await
                .map_err(|retry_error| retry_error.to_string())?
            }
            Err(error) => return Err(error.to_string()),
        };
        Ok::<Vec<TerminalPathEntry>, String>(
            entries
                .into_iter()
                .map(|entry| TerminalPathEntry {
                    name: entry.name,
                    path: entry.path,
                    is_directory: entry.file_type == RemotePathFileType::Directory,
                })
                .collect(),
        )
    })
    .await
    .ok()
    .and_then(Result::ok)
}
#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_connections::{
        ConnectionStoreData, MoshProfile, SavedAuth, SerialProfile, TelnetProfile,
    };

    #[test]
    fn saved_console_history_follows_protocol_target_and_account() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        let mut telnet = TelnetProfile::new("Console", "device.test", 23);
        let mut mosh = MoshProfile::new("Console", "device.test", 22, "deploy", SavedAuth::Agent);
        let mut serial = SerialProfile::new("Console", "COM3");
        for id in [&mut telnet.id, &mut mosh.id, &mut serial.id] {
            *id = "same-profile-id".into();
        }
        let data = ConnectionStoreData {
            telnet_profiles: vec![telnet],
            mosh_profiles: vec![mosh],
            serial_profiles: vec![serial],
            ..ConnectionStoreData::default()
        };
        let identity = |data: &ConnectionStoreData, kind| {
            std::fs::write(&path, serde_json::to_vec(data).unwrap()).unwrap();
            let connections = ConnectionStore::load_read_only(&path).unwrap();
            saved_console_history_identity(
                &connections,
                &SavedConnectionRef {
                    kind,
                    id: "same-profile-id".into(),
                },
            )
            .unwrap()
        };
        let telnet_scope = identity(&data, SavedConnectionKind::Telnet).0;
        let mosh_scope = identity(&data, SavedConnectionKind::Mosh).0;
        let serial_scope = identity(&data, SavedConnectionKind::Serial).0;
        assert_ne!(telnet_scope, mosh_scope);
        assert_ne!(telnet_scope, serial_scope);
        assert_ne!(mosh_scope, serial_scope);

        let mut renamed = data.clone();
        renamed.mosh_profiles[0].name = "Renamed".into();
        renamed.mosh_profiles[0].auth = SavedAuth::KeyboardInteractive;
        assert_eq!(
            identity(&renamed, SavedConnectionKind::Mosh),
            (mosh_scope.clone(), "Renamed".into())
        );

        for change in ["host", "port", "account"] {
            let mut changed = data.clone();
            match change {
                "host" => changed.mosh_profiles[0].host = "another.test".into(),
                "port" => changed.mosh_profiles[0].ssh_port = 2222,
                "account" => changed.mosh_profiles[0].username = "admin".into(),
                _ => unreachable!(),
            }
            assert_ne!(
                identity(&changed, SavedConnectionKind::Mosh).0,
                mosh_scope,
                "{change}"
            );
        }
        let mut changed = data;
        changed.telnet_profiles[0].port = 2323;
        changed.serial_profiles[0].port_path = "COM4".into();
        assert_ne!(
            identity(&changed, SavedConnectionKind::Telnet).0,
            telnet_scope
        );
        assert_ne!(
            identity(&changed, SavedConnectionKind::Serial).0,
            serial_scope
        );
    }
}
