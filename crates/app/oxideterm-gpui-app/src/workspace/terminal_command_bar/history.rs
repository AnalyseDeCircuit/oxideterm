use super::*;
pub(in crate::workspace) use oxideterm_gpui_connections::session_manager::SavedConsoleProfileKind;
use oxideterm_terminal_tools::completion::saved_console_history_identity;

pub(in crate::workspace) fn delete_saved_console_profile(
    connections: &mut ConnectionStore,
    terminal_history_store: &TerminalHistoryStore,
    profile_kind: SavedConsoleProfileKind,
    id: &str,
) -> anyhow::Result<bool> {
    let deleted = match profile_kind {
        SavedConsoleProfileKind::Telnet => connections.delete_telnet_profile(id),
        SavedConsoleProfileKind::Mosh => connections.delete_mosh_profile(id),
        SavedConsoleProfileKind::Et => connections.delete_et_profile(id),
        SavedConsoleProfileKind::Serial => connections.delete_serial_profile(id),
    }?;
    if deleted {
        clear_saved_console_history(terminal_history_store, profile_kind, id)?;
    }
    Ok(deleted)
}

pub(in crate::workspace) fn clear_saved_console_history(
    terminal_history_store: &TerminalHistoryStore,
    profile_kind: SavedConsoleProfileKind,
    id: &str,
) -> anyhow::Result<()> {
    let mut history_prefix = serde_json::to_string(&(profile_kind.connection_kind(), id))?;
    // Keep the JSON field boundary so similar IDs cannot match; targets may have changed.
    history_prefix.pop();
    history_prefix.push(',');
    terminal_history_store.remove_scopes_with_prefix(&history_prefix);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_connections::{
        ConnectionStoreData, MoshProfile, SavedAuth, SavedEtProfile, SerialProfile, TelnetProfile,
    };

    use oxideterm_terminal_triggers::SavedConnectionRef;
    #[test]
    fn deleting_a_saved_console_profile_retires_all_its_target_histories() {
        let kinds = [
            SavedConsoleProfileKind::Telnet,
            SavedConsoleProfileKind::Mosh,
            SavedConsoleProfileKind::Et,
            SavedConsoleProfileKind::Serial,
        ];
        for (deleted_index, deleted_kind) in kinds.into_iter().enumerate() {
            let directory = tempfile::tempdir().unwrap();
            let connections_path = directory.path().join("connections.json");
            let mut telnet = TelnetProfile::new("Telnet", "telnet.test", 23);
            let mut mosh = MoshProfile::new("Mosh", "mosh.test", 22, "deploy", SavedAuth::Agent);
            let mut et = SavedEtProfile::new(
                "Eternal Terminal",
                "et.test",
                22,
                "deploy",
                SavedAuth::Agent,
            );
            let mut serial = SerialProfile::new("Serial", "COM3");
            for id in [&mut telnet.id, &mut mosh.id, &mut et.id, &mut serial.id] {
                *id = "shared-profile-id".into();
            }
            let data = ConnectionStoreData {
                telnet_profiles: vec![telnet],
                mosh_profiles: vec![mosh],
                et_profiles: vec![et],
                serial_profiles: vec![serial],
                ..ConnectionStoreData::default()
            };
            std::fs::write(&connections_path, serde_json::to_vec(&data).unwrap()).unwrap();
            let mut connections = ConnectionStore::load(connections_path).unwrap();
            let (terminal_history_store, _updates) =
                TerminalHistoryStore::new(directory.path().join("history.sqlite")).unwrap();
            let scopes = kinds.map(|kind| {
                let scope = saved_console_history_identity(
                    &connections,
                    &SavedConnectionRef {
                        kind: kind.connection_kind(),
                        id: "shared-profile-id".into(),
                    },
                )
                .unwrap()
                .0;
                let _history = terminal_history_store
                    .history(scope.clone(), format!("{:?}", kind.connection_kind()));
                scope
            });
            let previous_scopes = [
                r#"["telnet","shared-profile-id","previous.test",2323]"#,
                r#"["mosh","shared-profile-id","previous.test",2222,"previous-user"]"#,
                r#"["et","shared-profile-id","previous.test",2222,"previous-user"]"#,
                r#"["serial","shared-profile-id","COM2"]"#,
            ];
            for scope in previous_scopes {
                terminal_history_store.history(scope.into(), "Previous target".into());
            }
            let other_profile_scope = serde_json::json!([
                deleted_kind.connection_kind(),
                "shared-profile-id-extra",
                "other-target"
            ])
            .to_string();
            terminal_history_store.history(other_profile_scope.clone(), "Other profile".into());

            assert!(
                delete_saved_console_profile(
                    &mut connections,
                    &terminal_history_store,
                    deleted_kind,
                    "shared-profile-id",
                )
                .unwrap()
            );
            assert!(match deleted_kind {
                SavedConsoleProfileKind::Telnet => connections
                    .telnet_profiles()
                    .iter()
                    .all(|profile| profile.id != "shared-profile-id"),
                SavedConsoleProfileKind::Mosh =>
                    connections.get_mosh_profile("shared-profile-id").is_none(),
                SavedConsoleProfileKind::Et =>
                    connections.get_et_profile("shared-profile-id").is_none(),
                SavedConsoleProfileKind::Serial => connections
                    .serial_profiles()
                    .iter()
                    .all(|profile| profile.id != "shared-profile-id"),
            });

            let remaining_scopes = terminal_history_store
                .histories()
                .into_iter()
                .map(|(scope, _, _)| scope)
                .collect::<HashSet<_>>();
            let expected_scopes = scopes
                .iter()
                .enumerate()
                .filter(|(scope_index, _)| *scope_index != deleted_index)
                .flat_map(|(scope_index, scope)| {
                    [scope.clone(), previous_scopes[scope_index].to_owned()]
                })
                .chain([other_profile_scope])
                .collect::<HashSet<_>>();
            assert_eq!(remaining_scopes, expected_scopes);
        }
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn bind_saved_console_command_history(
        &self,
        session_id: TerminalSessionId,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.terminal_saved_connection_refs.get(&session_id) else {
            return;
        };
        let Some((scope, label)) =
            saved_console_history_identity(&self.connection_store, connection)
        else {
            return;
        };
        let pane = {
            let host = self.tab_host.read(cx);
            host.terminal_location(session_id)
                .and_then(|location| host.panes().get(&location.pane_id).cloned())
        };
        if let Some(pane) = pane {
            let history = self.terminal_history_store.history(scope, label);
            pane.update(cx, |pane, cx| pane.set_command_history(history, cx));
        }
    }

    pub(in crate::workspace) fn open_command_history_clear_confirm(
        &mut self,
        all: bool,
        cx: &mut Context<Self>,
    ) {
        self.overlay.update(cx, |overlay, cx| {
            overlay.open_confirm(
                overlay::WorkspaceOverlayConfirmKind::CommandHistoryClear { all },
                cx,
            );
        });
    }
    pub(in crate::workspace) fn ssh_command_history(
        &self,
        node_id: &NodeId,
    ) -> Option<SharedTerminalCommandHistory> {
        let node = self.ssh_nodes.get(node_id)?;
        if let Some(saved_id) = &node.saved_connection_id {
            // Renames keep history; changing the endpoint or account selects a different scope.
            let scope = serde_json::to_string(&(
                saved_id,
                &node.endpoint.host,
                node.endpoint.port,
                &node.endpoint.username,
            ))
            .ok()?;
            Some(
                self.terminal_history_store
                    .history(scope, node.title.clone()),
            )
        } else {
            self.ssh_terminal_command_histories.get(node_id).cloned()
        }
    }

    pub(in crate::workspace) fn active_command_history(
        &self,
        cx: &App,
    ) -> Option<SharedTerminalCommandHistory> {
        self.active_pane(cx)
            .map(|pane| pane.read(cx).command_history())
    }

    pub(in crate::workspace) fn remove_history_suggestion(
        &mut self,
        command: &str,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_history_all_connections {
            self.terminal_history_store.remove_from_all(command);
        }
        if let Some(history) = self.active_command_history(cx) {
            history.remove(command);
        }
        self.terminal_command_sender
            .update(cx, |sender, cx| sender.show_compact_history(cx));
        cx.notify();
    }
}
