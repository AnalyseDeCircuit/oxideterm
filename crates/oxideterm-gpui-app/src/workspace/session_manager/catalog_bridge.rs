// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceApp {
    pub(in crate::workspace) fn session_manager_catalog_environment(
        &self,
        include_items: bool,
        cx: &App,
    ) -> CatalogEnvironment {
        let catalog = CatalogEnvironment::from_store(
            self.connections.session_manager.read(cx),
            &self.connection_store,
            self.saved_ssh_tunnels(),
            include_items,
        );
        let tunnel_status = catalog
            .items
            .iter()
            .filter_map(|item| match item {
                SessionManagerDisplayItem::Tunnel(_) => {
                    Some((item.id().to_owned(), self.ssh_tunnel_status(item.id())))
                }
                _ => None,
            })
            .collect();
        let settings = self.settings_store.settings();
        let mut horizontal_chrome_width = self.context_sidebar_occupied_width();
        if !settings.sidebar_ui.zen_mode {
            horizontal_chrome_width += self.tokens.metrics.activity_bar_width;
            if !self.rails.left.collapsed() {
                horizontal_chrome_width += self.sidebar_panel_width();
            }
        }
        CatalogEnvironment {
            tunnel_status,
            horizontal_chrome_width,
            chrome_divider: self.workspace_chrome_divider(),
            has_background: self.background_surface_active("session_manager"),
            ui_font: settings_ui_font_family(&settings.appearance.ui_font_family),
            sidebar_background: self.workspace_sidebar_background(self.tokens.ui.shell_bg()),
            sidebar_sort_anchor: self
                .select_anchors
                .get(&SelectAnchorId::SessionManagerSidebarSort)
                .copied(),
            ..catalog
        }
    }

    pub(in crate::workspace) fn open_saved_target_editor(
        &mut self,
        target: SessionManagerOpenTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            SessionManagerOpenTarget::Tunnel(id) => {
                self.open_ssh_tunnel_form(Some(&id), window, cx)
            }
            SessionManagerOpenTarget::Connection(id) => {
                self.open_saved_connection_editor(&id, None, window, cx)
            }
            SessionManagerOpenTarget::Plugin(id) => self.edit_plugin_connection(&id, window, cx),
            SessionManagerOpenTarget::Ftp(id) => {
                self.open_saved_ftp_profile_editor(&id, window, cx)
            }
            SessionManagerOpenTarget::LocalTerminal(id) => {
                self.open_saved_local_terminal_profile_editor(&id, window, cx)
            }
            SessionManagerOpenTarget::SshConfig(_) | SessionManagerOpenTarget::Discovery(_) => {}
            target => self.open_catalog_profile_editor(target, window, cx),
        }
    }

    pub(in crate::workspace) fn apply_session_manager_catalog_action(
        &mut self,
        action: CatalogAction,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match action {
            CatalogAction::Open {
                target: SessionManagerOpenTarget::Plugin(id),
                ..
            } => {
                self.open_plugin_connection(&id, cx);
                return;
            }
            CatalogAction::Delete(target) => {
                return self.request_session_manager_row_delete(target, cx);
            }
            CatalogAction::ImportSshConfig(alias) => {
                return self.import_session_manager_ssh_config_host(alias, cx);
            }
            CatalogAction::OpenSshConfigImporter => {
                return self.open_settings_ssh_config_import_dialog(cx);
            }
            CatalogAction::LoadDiscovery(id) => {
                return self.discovery.request_directory(&id, false);
            }
            CatalogAction::RefreshDiscovery(id) => {
                return self.discovery.request_directory(&id, true);
            }
            CatalogAction::Move { targets, group } => {
                return self.move_dragged_sessions_to_group(&targets, group.as_deref(), cx);
            }
            CatalogAction::StopTunnel(id) => {
                self.stop_ssh_tunnel(&id, false, cx);
                return;
            }
            CatalogAction::ShowBatchAdd => return self.open_batch_add_dialog(cx),
            CatalogAction::SaveGroup => return self.submit_session_group_editor(cx),
            CatalogAction::ConfirmDelete => return self.confirm_session_manager_delete(cx),
            CatalogAction::MoveSelected(group) => {
                return self.move_selected_connections(group.as_deref(), cx);
            }
            CatalogAction::CloseSidebarSort => {
                if self
                    .connections
                    .session_manager
                    .update(cx, |manager, cx| manager.set_sidebar_sort_open(false, cx))
                {
                    cx.notify();
                }
                return;
            }
            _ => {}
        }
        let Some(window) = window else {
            return;
        };
        match action {
            CatalogAction::EditDiscoverySource(id) => {
                let Some(source) = self.discovery.source(&id) else {
                    return;
                };
                self.close_settings_select();
                self.focused_settings_input = None;
                self.clear_ime_selection();
                self.settings_workspace.update(cx, |settings, cx| {
                    settings.set_active_tab(SettingsTab::Discovery, cx);
                    settings.edit_discovery_source(source, &self.connection_store, &self.i18n, cx);
                });
                self.sync_settings_section_list_state(cx);
                self.open_settings(window, cx);
            }
            CatalogAction::Open { target, open_sftp } => {
                self.open_session_manager_target_with_sftp(target, open_sftp, window, cx)
            }
            CatalogAction::Edit(target) => self.open_saved_target_editor(target, window, cx),
            CatalogAction::Duplicate(id) => self.duplicate_connection(&id, window, cx),
            CatalogAction::Test(id) => self.test_connection(&id, window, cx),
            CatalogAction::OpenImporters => self.open_connection_importers_settings(window, cx),
            CatalogAction::StartTunnels(ids) => {
                self.start_ssh_tunnels(&ids, false, window, cx);
            }
            CatalogAction::ConnectGroup(group) => {
                self.connect_session_group(&group, window, cx);
            }
            CatalogAction::NewConnectionInGroup(group) => {
                self.open_new_connection_form(window, cx);
                self.connections
                    .flow
                    .update(cx, |flow, cx| flow.set_form_group(group, cx));
            }
            _ => {}
        }
    }

    /// Opens every catalog member of `group` through its own single-row Connect
    /// path. Families whose manual click can open an interactive form (SSH
    /// passwords, mosh, et, remote desktop) are triaged first because a batch
    /// must never stack modals; members that would prompt are reported once.
    pub(in crate::workspace) fn connect_session_group(
        &mut self,
        group: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use SessionManagerOpenTarget as Target;
        use oxideterm_gpui_connections::profiles::{SavedSshOpen, prepare_saved_ssh_open};
        use oxideterm_gpui_connections::submission::{
            SavedDesktopOpen, SavedEtOpen, SavedMoshOpen, prepare_saved_desktop_open,
            prepare_saved_et_open, prepare_saved_mosh_open,
        };

        let mut skipped: Vec<String> = Vec::new();
        for target in session_targets_in_group(&self.connection_store, group) {
            match &target {
                Target::Connection(id) => match prepare_saved_ssh_open(
                    &self.connection_store,
                    self.settings_store.settings(),
                    id,
                    false,
                ) {
                    Some((SavedSshOpen::Connect { .. }, _)) => {
                        self.open_session_manager_target_with_sftp(
                            target.clone(),
                            false,
                            window,
                            cx,
                        );
                    }
                    Some((SavedSshOpen::Authenticate(conn), _)) => {
                        // A missing password cannot be batch-prompted; an
                        // already connected terminal is focused instead, which
                        // is what a manual click on a live session does.
                        if !self.try_reuse_active_saved_connection_terminal(id, &conn, window, cx) {
                            skipped.push(conn.name.clone());
                        }
                    }
                    Some((SavedSshOpen::MissingLoginCredential, _)) => {
                        skipped.push(self.session_group_member_name(&target));
                    }
                    None => {} // Stale row: the store no longer knows this id.
                },
                Target::Mosh(id) => match prepare_saved_mosh_open(
                    &self.connection_store,
                    id,
                    None,
                    None,
                    &self.i18n,
                ) {
                    SavedMoshOpen::Connect(_) => {
                        self.open_session_manager_target_with_sftp(
                            target.clone(),
                            false,
                            window,
                            cx,
                        );
                    }
                    SavedMoshOpen::SupplyCredentials(_) | SavedMoshOpen::UnavailableCredential => {
                        skipped.push(self.session_group_member_name(&target));
                    }
                    SavedMoshOpen::Missing => {}
                },
                Target::Et(id) => {
                    match prepare_saved_et_open(&self.connection_store, id, None, None, &self.i18n)
                    {
                        SavedEtOpen::Connect(_) => {
                            self.open_session_manager_target_with_sftp(
                                target.clone(),
                                false,
                                window,
                                cx,
                            );
                        }
                        SavedEtOpen::SupplyCredentials(_) | SavedEtOpen::Invalid(_) => {
                            skipped.push(self.session_group_member_name(&target));
                        }
                        SavedEtOpen::Missing => {}
                    }
                }
                Target::RemoteDesktop(id) => match prepare_saved_desktop_open(
                    &self.connection_store,
                    self.settings_store.settings(),
                    id,
                    &self.i18n,
                ) {
                    Ok(Some(SavedDesktopOpen::Launch { .. })) => {
                        self.open_session_manager_target_with_sftp(
                            target.clone(),
                            false,
                            window,
                            cx,
                        );
                    }
                    Ok(Some(SavedDesktopOpen::Prompt(_))) | Err(_) => {
                        skipped.push(self.session_group_member_name(&target));
                    }
                    Ok(None) => {}
                },
                // Remaining families open without any interactive prompt on a
                // manual click and need no batch triage.
                _ => self.open_session_manager_target_with_sftp(target.clone(), false, window, cx),
            }
        }
        if !skipped.is_empty() {
            self.push_command_palette_toast(
                self.i18n.t_with(
                    "sessionManager.toast.connect_group_skipped",
                    &[("names", skipped.join(", ").as_str())],
                ),
                None,
                TerminalNoticeVariant::Warning,
                cx,
            );
        }
    }

    /// Display name for a skipped group member; falls back to the id when the
    /// triage variant carries no profile data or the row is already stale.
    fn session_group_member_name(&self, target: &SessionManagerOpenTarget) -> String {
        use SessionManagerOpenTarget as Target;
        let (id, name) = match target {
            Target::Connection(id) => (id, self.connection_store.get(id).map(|p| p.name.clone())),
            Target::Mosh(id) => (
                id,
                self.connection_store
                    .get_mosh_profile(id)
                    .map(|p| p.name.clone()),
            ),
            Target::Et(id) => (
                id,
                self.connection_store
                    .get_et_profile(id)
                    .map(|p| p.name.clone()),
            ),
            Target::RemoteDesktop(id) => (
                id,
                self.connection_store
                    .get_remote_desktop_profile(id)
                    .map(|p| p.name.clone()),
            ),
            _ => return String::new(),
        };
        name.unwrap_or_else(|| id.clone())
    }
}
