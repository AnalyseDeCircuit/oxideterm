use super::*;
use gpui::{App, Context, Entity};
use oxideterm_connections::ConnectionStore;
use oxideterm_forwarding::{PersistedForward, SavedForwardStore};
use oxideterm_i18n::I18n;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SessionManagerMoveInteraction {
    BatchMenu,
    DragDrop,
}

fn tunnel_group_paths(tunnels: &[PersistedForward]) -> impl Iterator<Item = &str> {
    tunnels
        .iter()
        .filter_map(|forward| forward.tunnel.as_ref()?.group.as_deref())
}

pub(super) fn group_membership(
    store: &ConnectionStore,
    tunnels: &[PersistedForward],
    include_counts: bool,
) -> (HashMap<String, usize>, HashSet<String>) {
    // The dialog still needs Connect Group eligibility without loading rows.
    // Tunnels count toward folder totals but use their own StartTunnels batch.
    let mut counts = HashMap::new();
    let mut openable = HashSet::new();
    let members = saved_member_group_paths(store).map(|path| (path, true));
    let tunnels =
        tunnel_group_paths(if include_counts { tunnels } else { &[] }).map(|path| (path, false));
    for (mut path, can_open) in members.chain(tunnels) {
        while !path.is_empty() {
            if include_counts {
                *counts.entry(path).or_insert(0) += 1;
            }
            if can_open {
                openable.insert(path);
            }
            let Some((parent, _)) = path.rsplit_once('/') else {
                break;
            };
            path = parent;
        }
    }
    (
        counts
            .into_iter()
            .map(|(path, count)| (path.to_owned(), count))
            .collect(),
        openable.into_iter().map(str::to_owned).collect(),
    )
}

fn saved_member_group_paths<'a>(store: &'a ConnectionStore) -> impl Iterator<Item = &'a str> {
    store
        .connections()
        .iter()
        .filter_map(|connection| connection.group.as_deref())
        .chain(
            store
                .serial_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .ble_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .local_terminal_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .telnet_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .ftp_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .mosh_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .et_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .standalone_sftp_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .remote_desktop_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .plugin_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
        .chain(
            store
                .container_profiles()
                .iter()
                .filter_map(|p| p.group.as_deref()),
        )
}

pub fn session_group_tree(
    store: &ConnectionStore,
    tunnels: &[PersistedForward],
) -> (Vec<String>, HashMap<String, Vec<String>>) {
    session_group_tree_with_order(store, tunnels, &[])
}

pub fn session_group_tree_with_order(
    store: &ConnectionStore,
    tunnels: &[PersistedForward],
    group_manual_order: &[String],
) -> (Vec<String>, HashMap<String, Vec<String>>) {
    group_tree_with_members(
        store,
        tunnels,
        group_manual_order,
        saved_member_group_paths(store),
    )
}

pub(super) fn group_tree_with_members<'a>(
    store: &ConnectionStore,
    tunnels: &'a [PersistedForward],
    group_manual_order: &[String],
    members: impl Iterator<Item = &'a str>,
) -> (Vec<String>, HashMap<String, Vec<String>>) {
    let mut paths = HashSet::new();
    for group in store.groups() {
        add_group_path_segments(group, &mut paths);
    }
    for group in members.chain(tunnel_group_paths(tunnels)) {
        add_group_path_segments(group, &mut paths);
    }

    super::catalog::group_tree_from_paths_with_order(paths, group_manual_order)
}

pub(super) enum GroupMember<'a> {
    Connection(&'a oxideterm_connections::SavedConnection),
    Mosh(&'a oxideterm_connections::MoshProfile),
    Et(&'a oxideterm_connections::SavedEtProfile),
    StandaloneSftp(&'a oxideterm_connections::StandaloneSftpProfile),
    RemoteDesktop(&'a oxideterm_connections::RemoteDesktopProfile),
    Ftp(&'a oxideterm_connections::FtpProfile),
    Plain(SessionManagerOpenTarget),
}

/// Openable targets displayed under `group`, covering the group itself plus
/// nested subgroups, in store order. Forwards live in the forward store, so
/// tunnels never leak into a group connect.
pub fn session_targets_in_group(
    store: &ConnectionStore,
    group: &str,
) -> Vec<SessionManagerOpenTarget> {
    group_members(store, group)
        .into_iter()
        .map(|member| match member {
            GroupMember::Connection(c) => SessionManagerOpenTarget::Connection(c.id.clone()),
            GroupMember::Mosh(p) => SessionManagerOpenTarget::Mosh(p.id.clone()),
            GroupMember::Et(p) => SessionManagerOpenTarget::Et(p.id.clone()),
            GroupMember::StandaloneSftp(p) => {
                SessionManagerOpenTarget::StandaloneSftp(p.id.clone())
            }
            GroupMember::RemoteDesktop(p) => SessionManagerOpenTarget::RemoteDesktop(p.id.clone()),
            GroupMember::Ftp(p) => SessionManagerOpenTarget::Ftp(p.id.clone()),
            GroupMember::Plain(target) => target,
        })
        .collect()
}

pub(super) fn group_members<'a>(store: &'a ConnectionStore, group: &str) -> Vec<GroupMember<'a>> {
    let mut targets = Vec::new();
    macro_rules! members {
        ($profiles:expr, $make:expr) => {
            targets.extend(
                $profiles
                    .iter()
                    .filter(|profile| {
                        profile
                            .group
                            .as_deref()
                            .is_some_and(|path| session_group_path_is_within(path, group))
                    })
                    .map($make),
            );
        };
    }
    use SessionManagerOpenTarget as Open;
    members!(store.connections(), GroupMember::Connection);
    members!(store.serial_profiles(), |p| GroupMember::Plain(
        Open::Serial(p.id.clone())
    ));
    members!(store.ble_profiles(), |p| GroupMember::Plain(Open::Ble(
        p.id.clone()
    )));
    members!(store.local_terminal_profiles(), |p| GroupMember::Plain(
        Open::LocalTerminal(p.id.clone())
    ));
    members!(store.telnet_profiles(), |p| GroupMember::Plain(
        Open::Telnet(p.id.clone())
    ));
    members!(store.ftp_profiles(), GroupMember::Ftp);
    members!(store.mosh_profiles(), GroupMember::Mosh);
    members!(store.et_profiles(), GroupMember::Et);
    members!(
        store.standalone_sftp_profiles(),
        GroupMember::StandaloneSftp
    );
    members!(store.remote_desktop_profiles(), GroupMember::RemoteDesktop);
    members!(store.plugin_profiles(), |p| GroupMember::Plain(
        Open::Plugin(p.id.clone())
    ));
    members!(store.container_profiles(), |p| GroupMember::Plain(
        Open::Container(p.id.clone())
    ));
    members!(store.sqlite_profiles(), |p| GroupMember::Plain(
        Open::Sqlite(p.id.clone())
    ));
    targets
}

pub struct CatalogGroups<'a> {
    pub manager: &'a Entity<SessionManagerState>,
    pub store: &'a mut ConnectionStore,
    pub i18n: &'a I18n,
    pub tunnels: Vec<PersistedForward>,
    pub forward_store: Option<Arc<SavedForwardStore>>,
    pub wrote: bool,
}

impl SessionManagerState {
    pub fn handle_group_editor_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> (bool, Option<crate::views::ConnectionsWindowRequest>) {
        let (handled, request) = self.group_editor_key(event, cx);
        (handled, request.map(Into::into))
    }
}

impl CatalogGroups<'_> {
    pub fn submit_session_group_editor(&mut self, cx: &mut App) {
        let (leaf_name, editor) = {
            let session_manager = self.manager.read(cx);
            (
                session_manager.group_name_draft.trim().to_string(),
                session_manager.group_editor.clone(),
            )
        };
        let Some(editor) = editor else {
            return;
        };
        let parent_path = match &editor {
            SessionManagerGroupEditor::Create { parent_path }
            | SessionManagerGroupEditor::Rename { parent_path, .. } => parent_path.as_deref(),
        };
        let Some(name) = session_group_path_from_leaf(parent_path, &leaf_name) else {
            let status = self.i18n.t("sessionManager.folder_tree.group_name_invalid");
            self.manager.update(cx, |session_manager, cx| {
                session_manager.group_editor_error = Some(status);
                cx.notify();
            });
            return;
        };
        if let SessionManagerGroupEditor::Rename { old_path, .. } = editor {
            if old_path == name {
                self.cancel_session_group_editor(cx);
                return;
            }
            self.rename_session_group(&old_path, name, cx);
            return;
        }

        match self.store.create_group(name.clone()) {
            Ok(()) => {
                self.manager.update(cx, |session_manager, cx| {
                    session_manager.expand_group_path_in_state(&name);
                    session_manager.selected_group = Some(name);
                    session_manager.group_editor = None;
                    session_manager.group_name_draft.clear();
                    session_manager.group_editor_error = None;
                    session_manager.focused_input = None;
                    session_manager.focused_basic_dialog_footer_action = None;
                    cx.notify();
                });
                self.wrote = true;
            }
            Err(error) => {
                let status = format!(
                    "{}: {error}",
                    self.i18n.t("sessionManager.toast.create_group_failed")
                );
                self.manager.update(cx, |session_manager, cx| {
                    session_manager.group_editor_error = Some(status);
                    cx.notify();
                });
            }
        }
    }

    fn rename_session_group(&mut self, old_name: &str, new_name: String, cx: &mut App) {
        let previous_tunnel_groups = match self.change_tunnel_group_path(old_name, Some(&new_name))
        {
            Ok(groups) => groups,
            Err(error) => {
                self.manager
                    .update(cx, |state, cx| state.set_status(Some(error), cx));
                return;
            }
        };
        match self.store.rename_group(old_name, new_name.clone()) {
            Ok(_) => {
                self.manager.update(cx, |session_manager, cx| {
                    session_manager.selected_group = session_manager
                        .selected_group
                        .as_deref()
                        .and_then(|group| renamed_session_group_path(group, old_name, &new_name))
                        .or_else(|| session_manager.selected_group.clone());
                    session_manager.expanded_groups = session_manager
                        .expanded_groups
                        .iter()
                        .map(|group| {
                            renamed_session_group_path(group, old_name, &new_name)
                                .unwrap_or_else(|| group.clone())
                        })
                        .collect();
                    session_manager.collapsed_groups = session_manager
                        .collapsed_groups
                        .iter()
                        .map(|group| {
                            renamed_session_group_path(group, old_name, &new_name)
                                .unwrap_or_else(|| group.clone())
                        })
                        .collect();
                    super::rename_group_in_manual_order(
                        &mut session_manager.group_manual_order,
                        old_name,
                        &new_name,
                    );
                    session_manager.expand_group_path_in_state(&new_name);
                    session_manager.group_editor = None;
                    session_manager.group_name_draft.clear();
                    session_manager.group_editor_error = None;
                    session_manager.focused_input = None;
                    session_manager.focused_basic_dialog_footer_action = None;
                    cx.notify();
                });
                // Group metadata is persisted independently from live node ownership.
                self.wrote = true;
            }
            Err(error) => {
                let status = format!(
                    "{}: {error}",
                    self.i18n.t("sessionManager.toast.rename_group_failed")
                );
                let status = match self.apply_tunnel_groups(&previous_tunnel_groups) {
                    Ok(_) => status,
                    Err(rollback) => format!("{status}: {rollback}"),
                };
                self.manager.update(cx, |session_manager, cx| {
                    session_manager.group_editor_error = Some(status);
                    cx.notify();
                });
            }
        }
    }

    pub fn delete_session_group(&mut self, group: &str, cx: &mut App) {
        let previous_tunnel_groups = match self.change_tunnel_group_path(group, None) {
            Ok(groups) => groups,
            Err(error) => {
                self.manager
                    .update(cx, |state, cx| state.set_status(Some(error), cx));
                return;
            }
        };
        match self.store.delete_group(group) {
            Ok(()) => {
                self.manager.update(cx, |session_manager, cx| {
                    if session_manager
                        .selected_group
                        .as_deref()
                        .is_some_and(|selected| session_group_path_is_within(selected, group))
                    {
                        session_manager.selected_group = None;
                    }
                    session_manager
                        .expanded_groups
                        .retain(|expanded| !session_group_path_is_within(expanded, group));
                    session_manager
                        .collapsed_groups
                        .retain(|collapsed| !session_group_path_is_within(collapsed, group));
                    super::remove_group_from_manual_order(
                        &mut session_manager.group_manual_order,
                        group,
                    );
                    session_manager.show_group_manager =
                        session_manager.reopen_group_manager_after_delete;
                    session_manager.reopen_group_manager_after_delete = false;
                    session_manager.group_manager_error = None;
                    cx.notify();
                });
                // Deleting a group only reassigns saved metadata; active nodes keep running.
                self.wrote = true;
            }
            Err(error) => {
                let status = format!(
                    "{}: {error}",
                    self.i18n.t("sessionManager.toast.delete_group_failed")
                );
                let status = match self.apply_tunnel_groups(&previous_tunnel_groups) {
                    Ok(_) => status,
                    Err(rollback) => format!("{status}: {rollback}"),
                };
                self.manager.update(cx, |session_manager, cx| {
                    let reopen_manager = session_manager.reopen_group_manager_after_delete;
                    session_manager.show_group_manager = reopen_manager;
                    session_manager.reopen_group_manager_after_delete = false;
                    if reopen_manager {
                        session_manager.group_manager_error = Some(status);
                        cx.notify();
                    } else {
                        session_manager.set_status(Some(status), cx);
                    }
                });
            }
        }
    }

    pub fn move_selected_connections(&mut self, group: Option<&str>, cx: &mut App) {
        let targets = self
            .manager
            .read(cx)
            .selected_items
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        self.move_session_targets_to_group(
            &targets,
            group,
            SessionManagerMoveInteraction::BatchMenu,
            cx,
        );
    }

    pub fn move_dragged_sessions_to_group(
        &mut self,
        targets: &[SessionManagerSelectionTarget],
        group: Option<&str>,
        cx: &mut App,
    ) {
        self.move_session_targets_to_group(
            targets,
            group,
            SessionManagerMoveInteraction::DragDrop,
            cx,
        );
    }

    fn move_session_targets_to_group(
        &mut self,
        targets: &[SessionManagerSelectionTarget],
        group: Option<&str>,
        interaction: SessionManagerMoveInteraction,
        cx: &mut App,
    ) {
        let mut connection_ids = Vec::new();
        let mut serial_profile_ids = Vec::new();
        let mut ble_profile_ids = Vec::new();
        let mut local_terminal_profile_ids = Vec::new();
        let mut telnet_profile_ids = Vec::new();
        let mut ftp_profile_ids = Vec::new();
        let mut mosh_profile_ids = Vec::new();
        let mut et_profile_ids = Vec::new();
        let mut standalone_sftp_profile_ids = Vec::new();
        let mut remote_desktop_ids = Vec::new();
        let mut plugin_ids = Vec::new();
        let mut tunnel_ids = Vec::new();
        let mut container_profile_ids = Vec::new();
        let mut sqlite_profile_ids = Vec::new();
        // Match by family and ID once. Missing targets and same-group drops are no-ops.
        macro_rules! selected_ids {
            ($kind:ident) => {
                targets
                    .iter()
                    .filter_map(|target| match target {
                        SessionManagerSelectionTarget::$kind(id) => Some(id.as_str()),
                        _ => None,
                    })
                    .collect::<HashSet<_>>()
            };
        }
        macro_rules! collect_moves {
            ($profiles:expr, $kind:ident, $ids:ident) => {
                let selected = selected_ids!($kind);
                if !selected.is_empty() {
                    $ids.extend(
                        $profiles
                            .iter()
                            .filter(|profile| {
                                profile.group.as_deref() != group
                                    && selected.contains(profile.id.as_str())
                            })
                            .map(|profile| profile.id.clone()),
                    );
                }
            };
        }
        collect_moves!(self.store.connections(), Connection, connection_ids);
        collect_moves!(self.store.serial_profiles(), Serial, serial_profile_ids);
        collect_moves!(self.store.ble_profiles(), Ble, ble_profile_ids);
        collect_moves!(
            self.store.local_terminal_profiles(),
            LocalTerminal,
            local_terminal_profile_ids
        );
        collect_moves!(self.store.telnet_profiles(), Telnet, telnet_profile_ids);
        collect_moves!(self.store.ftp_profiles(), Ftp, ftp_profile_ids);
        collect_moves!(self.store.mosh_profiles(), Mosh, mosh_profile_ids);
        collect_moves!(self.store.et_profiles(), Et, et_profile_ids);
        collect_moves!(
            self.store.standalone_sftp_profiles(),
            StandaloneSftp,
            standalone_sftp_profile_ids
        );
        collect_moves!(
            self.store.remote_desktop_profiles(),
            RemoteDesktop,
            remote_desktop_ids
        );
        collect_moves!(self.store.plugin_profiles(), Plugin, plugin_ids);
        collect_moves!(
            self.store.container_profiles(),
            Container,
            container_profile_ids
        );
        collect_moves!(self.store.sqlite_profiles(), Sqlite, sqlite_profile_ids);
        let selected = selected_ids!(Tunnel);
        for saved in &self.tunnels {
            if saved
                .tunnel
                .as_ref()
                .is_some_and(|profile| profile.group.as_deref() != group)
                && selected.contains(saved.id.as_str())
            {
                tunnel_ids.push(saved.id.clone());
            }
        }
        let has_group_changes = !connection_ids.is_empty()
            || !tunnel_ids.is_empty()
            || !plugin_ids.is_empty()
            || !ftp_profile_ids.is_empty()
            || !serial_profile_ids.is_empty()
            || !container_profile_ids.is_empty()
            || !ble_profile_ids.is_empty()
            || !local_terminal_profile_ids.is_empty()
            || !telnet_profile_ids.is_empty()
            || !mosh_profile_ids.is_empty()
            || !et_profile_ids.is_empty()
            || !standalone_sftp_profile_ids.is_empty()
            || !remote_desktop_ids.is_empty()
            || !sqlite_profile_ids.is_empty();
        if !has_group_changes {
            if interaction == SessionManagerMoveInteraction::BatchMenu {
                self.manager.update(cx, |session_manager, cx| {
                    session_manager.selected_items.clear();
                    session_manager.selection_anchor = None;
                    session_manager.show_batch_move = false;
                    cx.notify();
                });
            }
            return;
        }
        let previous_tunnel_groups = match self.move_ssh_tunnels_to_group(&tunnel_ids, group) {
            Ok(groups) => groups,
            Err(error) => {
                self.manager
                    .update(cx, |state, cx| state.set_status(Some(error), cx));
                return;
            }
        };
        match self.store.move_session_assets_to_group_with_et(
            &connection_ids,
            &serial_profile_ids,
            &ble_profile_ids,
            &local_terminal_profile_ids,
            &telnet_profile_ids,
            &mosh_profile_ids,
            &et_profile_ids,
            &standalone_sftp_profile_ids,
            &remote_desktop_ids,
            &ftp_profile_ids,
            &plugin_ids,
            group,
        ) {
            Ok(count) => {
                // Container profiles keep their own group-move save; a failure
                // only rolls back the tunnel groups above and reports through
                // the same error path.
                let container_result = self
                    .store
                    .move_container_profiles_to_group(&container_profile_ids, group);
                let Ok(container_count) = container_result else {
                    let error = container_result.unwrap_err().to_string();
                    self.manager.update(cx, |session_manager, cx| {
                        session_manager.set_status(Some(error), cx)
                    });
                    return;
                };
                let sqlite_result = self
                    .store
                    .move_sqlite_profiles_to_group(&sqlite_profile_ids, group);
                let Ok(sqlite_count) = sqlite_result else {
                    let error = sqlite_result.unwrap_err().to_string();
                    self.manager.update(cx, |session_manager, cx| {
                        session_manager.set_status(Some(error), cx)
                    });
                    return;
                };
                let count = count + container_count + sqlite_count + tunnel_ids.len();
                self.manager.update(cx, |session_manager, cx| {
                    match interaction {
                        SessionManagerMoveInteraction::BatchMenu => {
                            session_manager.status = Some(connections_moved_label(
                                &self.i18n,
                                count,
                                group_label(&self.i18n, group),
                            ));
                            session_manager.selected_items.clear();
                            session_manager.selection_anchor = None;
                            session_manager.show_batch_move = false;
                        }
                        SessionManagerMoveInteraction::DragDrop => {
                            // Keep moved rows selected and reveal their destination as direct feedback.
                            if let Some(group) = group {
                                session_manager.expand_group_path_in_state(group);
                            }
                        }
                    }
                    cx.notify();
                });
                if count > 0 {
                    self.wrote = true;
                }
            }
            Err(error) => {
                let status = error.to_string();
                let status = match self.apply_tunnel_groups(&previous_tunnel_groups) {
                    Ok(_) => status,
                    Err(rollback) => format!("{status}: {rollback}"),
                };
                self.manager.update(cx, |session_manager, cx| {
                    session_manager.set_status(Some(status), cx)
                });
            }
        }
    }

    pub fn cancel_session_group_editor(&self, cx: &mut App) {
        self.manager
            .update(cx, SessionManagerState::cancel_group_editor);
    }

    fn move_ssh_tunnels_to_group(
        &self,
        ids: &[String],
        group: Option<&str>,
    ) -> Result<Vec<(String, Option<String>)>, String> {
        let groups = ids
            .iter()
            .map(|id| (id.clone(), group.map(str::to_string)))
            .collect::<Vec<_>>();
        self.apply_tunnel_groups(&groups)
    }

    fn change_tunnel_group_path(
        &self,
        old: &str,
        new: Option<&str>,
    ) -> Result<Vec<(String, Option<String>)>, String> {
        let groups = self
            .tunnels
            .iter()
            .filter_map(|saved| {
                let group = saved.tunnel.as_ref()?.group.as_deref()?;
                let suffix = group.strip_prefix(old)?;
                if !suffix.is_empty() && !suffix.starts_with('/') {
                    return None;
                }
                Some((saved.id.clone(), new.map(|new| format!("{new}{suffix}"))))
            })
            .collect::<Vec<_>>();
        self.apply_tunnel_groups(&groups)
    }

    fn apply_tunnel_groups(
        &self,
        groups: &[(String, Option<String>)],
    ) -> Result<Vec<(String, Option<String>)>, String> {
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let store = self
            .forward_store
            .as_ref()
            .ok_or_else(|| self.i18n.t("ssh_tunnel.save_failed"))?;
        let changed = groups
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<HashSet<_>>();
        let before = self
            .tunnels
            .iter()
            .filter(|saved| changed.contains(saved.id.as_str()))
            .map(|saved| {
                (
                    saved.id.clone(),
                    saved
                        .tunnel
                        .as_ref()
                        .and_then(|profile| profile.group.clone()),
                )
            })
            .collect();
        store
            .update_tunnel_groups(groups)
            .map_err(|_| self.i18n.t("ssh_tunnel.save_failed"))?;
        Ok(before)
    }
}
