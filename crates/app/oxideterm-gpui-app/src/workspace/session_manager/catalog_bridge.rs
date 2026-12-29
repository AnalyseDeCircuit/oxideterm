// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_settings::{CatalogSortDirection, CatalogSortField};

fn session_sort_field_from_settings(field: CatalogSortField) -> SessionSortField {
    match field {
        CatalogSortField::Custom => SessionSortField::Custom,
        CatalogSortField::Name => SessionSortField::Name,
        CatalogSortField::Host => SessionSortField::Host,
        CatalogSortField::Port => SessionSortField::Port,
        CatalogSortField::Username => SessionSortField::Username,
        CatalogSortField::AuthType => SessionSortField::AuthType,
        CatalogSortField::Group => SessionSortField::Group,
        CatalogSortField::LastUsed => SessionSortField::LastUsed,
    }
}

fn session_sort_field_to_settings(field: SessionSortField) -> CatalogSortField {
    match field {
        SessionSortField::Custom => CatalogSortField::Custom,
        SessionSortField::Name => CatalogSortField::Name,
        SessionSortField::Host => CatalogSortField::Host,
        SessionSortField::Port => CatalogSortField::Port,
        SessionSortField::Username => CatalogSortField::Username,
        SessionSortField::AuthType => CatalogSortField::AuthType,
        SessionSortField::Group => CatalogSortField::Group,
        SessionSortField::LastUsed => CatalogSortField::LastUsed,
    }
}

fn session_sort_direction_from_settings(direction: CatalogSortDirection) -> SortDirection {
    match direction {
        CatalogSortDirection::Asc => SortDirection::Asc,
        CatalogSortDirection::Desc => SortDirection::Desc,
    }
}

fn session_sort_direction_to_settings(direction: SortDirection) -> CatalogSortDirection {
    match direction {
        SortDirection::Asc => CatalogSortDirection::Asc,
        SortDirection::Desc => CatalogSortDirection::Desc,
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn session_manager_catalog_environment(
        &self,
        include_items: bool,
        cx: &App,
    ) -> CatalogEnvironment {
        let settings = self.settings_store.settings();
        let catalog = CatalogEnvironment::desktop_frame(
            self.connections.session_manager.read(cx),
            &self.connection_store,
            self.forwarding_service.registry().saved_store(),
            include_items,
            Some(&self.connections.session_icons),
            self.privacy_mode,
            settings.sidebar_ui.show_connection_type_badges,
        );
        let tunnel_status = if include_items && catalog.has_tunnels {
            self.catalog_tunnel_statuses()
        } else {
            Default::default()
        };
        let horizontal_chrome_width = self.rails.left.occupied_width(&self.tokens)
            + self.rails.right.occupied_width(&self.tokens);
        CatalogEnvironment {
            tunnel_status: tunnel_status.into(),
            horizontal_chrome_width,
            chrome_divider: self.workspace_chrome_divider(),
            has_background: self.background_surface_active("session_manager"),
            ui_font: settings_ui_font_family(&settings.appearance.ui_font_family),
            sidebar_background: self
                .rail_surface_background(RailSide::Left, self.tokens.ui.shell_bg()),
            sidebar_sort_anchor: self
                .select_anchors
                .get(&SelectAnchorId::SessionManagerSidebarSort)
                .copied(),
            show_protocol_badges: settings.sidebar_ui.show_connection_type_badges,
            sftp_console_enabled: settings.sftp.console_enabled,
            privacy_mode: self.privacy_mode,
            ..catalog
        }
    }

    // Applies the sidebar_ui host-list preferences (group expansion and custom
    // sort order) to the shared session-manager state without wiping explicit
    // per-group disclosure overrides.
    pub(in crate::workspace) fn apply_host_list_expand_groups_default(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let sidebar = &self.settings_store.settings().sidebar_ui;
        let expand_by_default = sidebar.expand_groups_by_default;
        let sort_field = session_sort_field_from_settings(sidebar.catalog_sort_field);
        let sort_direction = session_sort_direction_from_settings(sidebar.catalog_sort_direction);
        let manual_order = &sidebar.catalog_manual_order;
        let group_manual_order = &sidebar.catalog_group_manual_order;
        self.connections.session_manager.update(cx, |manager, cx| {
            manager.set_expand_groups_by_default(expand_by_default, cx);
            manager.set_sort_preferences(
                sort_field,
                sort_direction,
                manual_order,
                group_manual_order,
                cx,
            );
        });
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
            CatalogAction::SetSort { field, direction } => {
                let sidebar = &mut self.settings_store.settings_mut().sidebar_ui;
                sidebar.catalog_sort_field = session_sort_field_to_settings(field);
                sidebar.catalog_sort_direction = session_sort_direction_to_settings(direction);
                self.persist_sidebar_settings_store(cx);
                return;
            }
            CatalogAction::Reorder {
                targets,
                target,
                group,
                placement,
                visible_siblings,
            } => {
                self.move_dragged_sessions_to_group(&targets, group.as_deref(), cx);
                let moved_keys = targets
                    .iter()
                    .map(SessionManagerSelectionTarget::order_key)
                    .collect::<Vec<_>>();
                let target_key = target.order_key();
                let changed = {
                    let sidebar = &mut self.settings_store.settings_mut().sidebar_ui;
                    let order_changed =
                        oxideterm_gpui_connections::session_manager::reorder_manual_keys(
                            &mut sidebar.catalog_manual_order,
                            &visible_siblings,
                            &moved_keys,
                            &target_key,
                            placement,
                        );
                    let field_changed = sidebar.catalog_sort_field != CatalogSortField::Custom;
                    sidebar.catalog_sort_field = CatalogSortField::Custom;
                    order_changed || field_changed
                };
                if changed {
                    self.apply_host_list_expand_groups_default(cx);
                    self.persist_sidebar_settings_store(cx);
                }
                return;
            }
            CatalogAction::ReorderGroup {
                source,
                target,
                placement,
                visible_siblings,
            } => {
                let changed = {
                    let sidebar = &mut self.settings_store.settings_mut().sidebar_ui;
                    let order_changed =
                        oxideterm_gpui_connections::session_manager::reorder_manual_keys(
                            &mut sidebar.catalog_group_manual_order,
                            &visible_siblings,
                            &[source],
                            &target,
                            placement,
                        );
                    order_changed
                };
                if changed {
                    self.apply_host_list_expand_groups_default(cx);
                    self.persist_sidebar_settings_store(cx);
                }
                return;
            }
            CatalogAction::StopTunnel(id) => {
                self.stop_ssh_tunnel(&id, false, cx);
                return;
            }
            CatalogAction::ShowBatchAdd => return self.open_batch_add_dialog(cx),
            CatalogAction::TogglePrivacyMode => return self.toggle_privacy_mode(cx),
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
            CatalogAction::OpenSftpConsole(target) => {
                self.open_sftp_console_from_catalog_target(target, window, cx)
            }
            CatalogAction::EditSelected(targets) => {
                let Some(first) = targets.first().cloned() else {
                    return;
                };
                if targets.len() == 1 {
                    return self.open_saved_target_editor(first, window, cx);
                }
                match first {
                    SessionManagerOpenTarget::Tunnel(_) => {
                        self.edit_tunnel_selection(targets, window, cx)
                    }
                    SessionManagerOpenTarget::Plugin(_) => {
                        self.edit_plugin_selection(targets, window, cx)
                    }
                    _ => {
                        let Some(form) = oxideterm_gpui_connections::batch_edit::open(
                            &self.connection_store,
                            targets,
                            &self.i18n,
                        ) else {
                            return;
                        };
                        self.open_new_connection_form(window, cx);
                        self.connections.flow.update(cx, |flow, cx| {
                            flow.replace_form(form, cx);
                            if let SessionManagerOpenTarget::Connection(id) = &first {
                                flow.form.editing_saved_connection_id = Some(id.clone());
                            }
                        });
                        match first {
                            SessionManagerOpenTarget::Serial(_) => self.refresh_serial_ports(cx),
                            SessionManagerOpenTarget::Ble(_) => self.refresh_ble_adapters(cx),
                            SessionManagerOpenTarget::Container(_) => {
                                self.refresh_container_engines(cx)
                            }
                            _ => {}
                        }
                        cx.notify();
                    }
                }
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

    /// Executes a Connect Group click. Members are planned statically by
    /// `plan_group_connect` so a batch never touches single-slot interactive
    /// state (shared forms, host-key and auth dialogs, the route plan lock);
    /// members that would prompt are reported once by name.
    pub(in crate::workspace) fn connect_session_group(
        &mut self,
        group: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The index is loaded per click so known-hosts edits between clicks apply.
        let known_hosts = KnownHostsIndex::load();
        let decisions = plan_group_connect(
            &self.connection_store,
            self.settings_store.settings(),
            &self.i18n,
            group,
            &known_hosts,
            &|id| {
                self.standalone_sftp_sessions.get(id).is_some_and(|s| {
                    s.handle.has_open_transport()
                        && matches!(
                            s.handle.state(),
                            oxideterm_ssh::ConnectionState::Active
                                | oxideterm_ssh::ConnectionState::Idle
                        )
                })
            },
        );
        let mut skipped: Vec<String> = Vec::new();
        for decision in decisions {
            match decision {
                GroupConnectDecision::Open(launch) => {
                    self.execute_group_connect_launch(launch, window, cx);
                }
                GroupConnectDecision::ReuseOrSkip {
                    id,
                    name,
                    connection,
                    open_sftp_on_connect,
                } => {
                    // Manual-click parity: focus the terminal already owned by
                    // this exact saved route. The password modal cannot be
                    // batch-opened, so members without a live terminal are
                    // reported instead.
                    if !self.try_reuse_active_saved_connection_terminal(
                        &id,
                        &connection,
                        open_sftp_on_connect,
                        window,
                        cx,
                    ) {
                        skipped.push(name);
                    }
                }
                GroupConnectDecision::Skip { name } => skipped.push(name),
            }
        }
        if skipped.is_empty() {
            return;
        }
        let title = self.i18n.t_count(
            "sessionManager.toast.connect_group_skipped",
            skipped.len() as u64,
        );
        // Bound the name list: a wide group would overflow the toast.
        let shown = skipped.len().min(5);
        let preview = skipped[..shown].join(", ");
        let description = if skipped.len() > shown {
            let remaining = (skipped.len() - shown).to_string();
            format!(
                "{preview}, {}",
                self.i18n.t_with(
                    "sessionManager.toast.connect_group_skipped_more",
                    &[("count", remaining.as_str())],
                )
            )
        } else {
            preview
        };
        self.push_command_palette_toast(
            title,
            Some(description),
            TerminalNoticeVariant::Warning,
            cx,
        );
    }

    /// Runs one planned launch. The connections crate prepared every SSH
    /// config once, so these branches must not re-read stored secrets.
    fn execute_group_connect_launch(
        &mut self,
        launch: GroupConnectLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_remote_desktop::RemoteDesktopSecret;

        match launch {
            GroupConnectLaunch::Ssh {
                id,
                config,
                title,
                open_sftp_on_connect,
            } => {
                self.start_saved_connection_flow(
                    id,
                    // A group click is a manual user action, matching a
                    // single-row Connect.
                    TerminalLaunchOrigin::Manual,
                    config,
                    title,
                    None,
                    open_sftp_on_connect,
                    window,
                    cx,
                );
            }
            GroupConnectLaunch::Mosh {
                config,
                title,
                options,
            } => {
                self.start_ssh_preflight(config, title, SshConnectionIntent::Mosh(options), cx);
            }
            GroupConnectLaunch::Et {
                config,
                title,
                options,
            } => {
                self.start_ssh_preflight(config, title, SshConnectionIntent::Et(options), cx);
            }
            GroupConnectLaunch::Desktop { profile, password } => {
                let secret =
                    password.map(|secret| RemoteDesktopSecret::from(secret.into_zeroizing()));
                if let Some(tab_id) = self.open_remote_desktop_connection_for_connection(
                    profile, secret, None, None, window, cx,
                ) {
                    // Background tabs never render before activation, so seed
                    // a default viewport for the layout probe; the first real
                    // measurement overwrites it and resizes after connect.
                    if let Some(session) = self.remote_desktop_session_entity(tab_id, cx) {
                        session.update(cx, |session, cx| {
                            session.seed_background_initial_viewport(cx);
                        });
                    }
                }
            }
            GroupConnectLaunch::SftpExisting { id, title, path } => {
                self.open_standalone_sftp_tab_surface(id, title, path, cx);
            }
            GroupConnectLaunch::Plain(target) => {
                self.open_session_manager_target_with_sftp(target, false, window, cx);
            }
        }
    }
}
