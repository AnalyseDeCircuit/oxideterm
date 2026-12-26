use super::*;
use crate::workspace::terminal_command_bar::clear_saved_console_history;
use oxideterm_remote_desktop::RemoteDesktopSecret;

impl WorkspaceApp {
    fn update_catalog_groups(
        &mut self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut CatalogGroups<'_>, &mut App),
    ) {
        let tunnels = self.saved_ssh_tunnels();
        let mut groups = CatalogGroups {
            manager: &self.connections.session_manager,
            store: &mut self.connection_store,
            i18n: &self.i18n,
            tunnels,
            forward_store: self.forwarding_service.registry().saved_store(),
            wrote: false,
        };
        update(&mut groups, cx);
        let wrote = groups.wrote;
        let group_manual_order = &self.connections.session_manager.read(cx).group_manual_order;
        if self
            .settings_store
            .settings()
            .sidebar_ui
            .catalog_group_manual_order
            != *group_manual_order
        {
            self.settings_store
                .settings_mut()
                .sidebar_ui
                .catalog_group_manual_order
                .clone_from(group_manual_order);
            self.persist_sidebar_settings_store(cx);
        }
        if wrote {
            self.queue_cloud_sync_dirty_refresh(cx);
        }
    }
    pub(in crate::workspace) fn close_session_row_menus(&mut self, cx: &mut Context<Self>) -> bool {
        self.connections
            .session_manager
            .update(cx, |session_manager, cx| {
                let changed = close_session_menu_state(session_manager);
                if changed {
                    cx.notify();
                }
                changed
            })
    }

    pub(in crate::workspace) fn clear_session_selection_for_invisible_rows(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let state = self.connections.session_manager.read(cx);
        if state.selected_items.is_empty() && state.selection_anchor.is_none() {
            return;
        }
        let visible = self.session_manager_catalog_environment(true, cx);
        self.connections.session_manager.update(cx, |manager, cx| {
            visible.retain_selection(manager, cx);
        });
    }

    pub(super) fn submit_session_group_editor(&mut self, cx: &mut Context<Self>) {
        self.update_catalog_groups(cx, |catalog, cx| catalog.submit_session_group_editor(cx));
    }

    pub(in crate::workspace) fn close_session_group_manager(&mut self, cx: &mut Context<Self>) {
        self.connections
            .session_manager
            .update(cx, SessionManagerState::close_session_group_manager);
        self.ime_marked_text = None;
    }

    fn delete_session_group(&mut self, group: &str, cx: &mut Context<Self>) {
        self.update_catalog_groups(cx, |catalog, cx| catalog.delete_session_group(group, cx));
    }

    pub(super) fn confirm_session_manager_delete(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self
            .connections
            .session_manager
            .update(cx, SessionManagerState::take_catalog_deletion)
        else {
            return;
        };
        let target = match confirm {
            CatalogDeletion::Single(target) => target,
            CatalogDeletion::Batch(targets) => {
                return self.delete_selected_session_items(targets, cx);
            }
            CatalogDeletion::Group(group) => return self.delete_session_group(&group, cx),
        };
        let result = self.delete_catalog_targets(std::slice::from_ref(&target), cx);
        self.connections
            .session_manager
            .update(cx, |state, cx| match result {
                Ok((deleted, _, false)) => {
                    state.finish_single_delete(target, Ok(deleted > 0), &self.i18n, cx);
                }
                Ok(_) => {
                    state.set_status(Some(self.i18n.t("sessionManager.toast.cleanup_failed")), cx)
                }
                Err(_) => {
                    state.set_status(Some(self.i18n.t("sessionManager.toast.delete_failed")), cx)
                }
            });
    }

    fn delete_catalog_targets(
        &mut self,
        targets: &[SessionManagerSelectionTarget],
        cx: &mut Context<Self>,
    ) -> anyhow::Result<(usize, usize, bool)> {
        use SessionManagerSelectionTarget as Target;
        let profiles = targets
            .iter()
            .filter_map(Target::deletion)
            .collect::<Vec<_>>();
        let removed = self.connection_store.delete_profiles(&profiles)?;
        let deleted = removed.iter().filter(|&&changed| changed).count();
        if deleted > 0 {
            self.queue_cloud_sync_dirty_refresh(cx);
        }
        let mut owners = HashSet::new();
        let mut failed = false;
        let mut outcomes = removed.into_iter();
        for target in targets {
            if let Target::Tunnel(id) = target {
                // The tunnel job reports completion and schedules its own sync.
                self.stop_ssh_tunnel(id, true, cx);
                continue;
            }
            if outcomes.next() != Some(true) && targets.len() != 1 {
                continue;
            }
            if let Some((kind, id)) = target.console_history() {
                failed |=
                    clear_saved_console_history(&self.terminal_history_store, kind, id).is_err();
            }
            match target {
                Target::Connection(id) => {
                    owners.insert(id.as_str());
                    self.release_ide_runtime_for_saved_connection(id, cx);
                }
                Target::LocalTerminal(id) => self.cancel_local_starts(id, cx),
                Target::StandaloneSftp(id) => self
                    .connections
                    .flow
                    .update(cx, |flow, _| flow.cancel_saved_sftp_open(id)),
                _ => {}
            }
        }
        if !owners.is_empty() {
            if let Some(store) = self.forwarding_service.registry().saved_store() {
                match store.delete_forwards_for_owners(&owners) {
                    Ok(count) if count > 0 && deleted == 0 => {
                        self.queue_cloud_sync_dirty_refresh(cx)
                    }
                    Err(_) => failed = true,
                    _ => {}
                }
            }
            self.sync_saved_ssh_tools(cx);
        }
        Ok((deleted, profiles.len() - deleted, failed))
    }

    pub(super) fn cancel_session_manager_delete(&mut self, cx: &mut Context<Self>) {
        self.connections
            .session_manager
            .update(cx, SessionManagerState::cancel_delete);
    }

    pub(super) fn request_session_manager_row_delete(
        &mut self,
        target: SessionManagerRowActionTarget,
        cx: &mut Context<Self>,
    ) {
        self.connections.session_manager.update(cx, |state, cx| {
            state.request_row_delete(target, &self.connection_store, cx)
        });
    }

    pub(in crate::workspace) fn open_saved_serial_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_console_profile(DirectConsoleProfileKind::Serial, id, window, cx);
    }

    pub(in crate::workspace) fn open_saved_telnet_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_console_profile(DirectConsoleProfileKind::Telnet, id, window, cx);
    }

    /// Opens a saved container profile. Container ids are volatile, so the
    /// current container is resolved by name through the engine listing
    /// before the terminal pane mounts.
    pub(in crate::workspace) fn open_saved_container_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Re-resolve names on every independent open: engines can replace containers
        // under the same name. Concurrent clicks share the already running lookup.
        use crate::workspace::standalone_connections::{
            SavedContainerResolveError, StandaloneConnectionKind as Kind,
            StandaloneConnectionLaunch as Launch, StandaloneConnectionSurface as Surface,
            container_launch_config_from_profile, resolve_saved_container_launch,
            saved_container_error_label,
        };
        use oxideterm_connections::UsageKind;
        if self
            .tab_host
            .read(cx)
            .container_reopens
            .get(id)
            .is_some_and(|task| !task.is_ready())
        {
            return;
        }
        let mut candidate = None;
        for record in self.standalone_connections.records() {
            if let Launch::SavedContainer {
                profile_id, config, ..
            } = &record.launch
                && profile_id == id
            {
                if record.surface.is_none()
                    && record.readiness == oxideterm_workspace::ActiveSessionReadiness::Connecting
                {
                    return;
                }
                if let Some(Surface::Terminal(session)) = record.surface
                    && self
                        .terminal_pane_for_session(session, cx)
                        .is_some_and(|p| p.read(cx).lifecycle().is_running())
                {
                    candidate = Some((session, config.clone()));
                    break;
                }
            }
        }
        let epoch = self.app_lock.lock_enter_gen;
        let Some(profile) = self.connection_store.get_container_profile(id).cloned() else {
            return;
        };
        let title = profile.name.clone();
        let terminal_options = profile.terminal.clone();
        // Mirror the BLE revive: a released row for this profile is rebound to
        // the new attempt instead of stacking a second active-session row.
        let revision = profile.updated_at;
        let attempt_id = candidate.is_none().then(|| {
            self.standalone_connections
                .released_saved_container_record(id)
                .and_then(|record_id| self.begin_standalone_reconnect(&record_id, cx))
                .unwrap_or_else(|| {
                    self.standalone_connections.insert_pending(
                        Kind::Container,
                        title.clone(),
                        Launch::SavedContainer {
                            profile_id: id.to_owned(),
                            config: container_launch_config_from_profile(&profile),
                            terminal_options: terminal_options.clone(),
                        },
                    )
                })
        });
        let profile_id = id.to_owned();
        // bollard requires a Tokio context; the engine listing must run on the
        // workspace task runtime, not the GPUI background executor.
        let task_runtime = self.workspace_runtime.read(cx).task_runtime();
        let reopening = candidate.is_some();
        let owner = attempt_id.clone();
        let task = cx.spawn_in(window, async move |workspace, cx| {
            let resolved = tokio_util::task::AbortOnDropHandle::new(
                task_runtime.spawn(async move { resolve_saved_container_launch(profile).await }),
            )
            .await
            .unwrap_or_else(|join_error| {
                Err(SavedContainerResolveError::Engine(
                    oxideterm_docker::ContainerError::Engine(join_error.to_string()),
                ))
            });
            let _ = workspace.update_in(cx, |this, window, cx| {
                if !this.accepts_launch(epoch, cx)
                    || this
                        .connection_store
                        .get_container_profile(&profile_id)
                        .is_none_or(|p| p.updated_at != revision)
                {
                    if let Some(id) = attempt_id.as_deref() {
                        this.standalone_connections.cancel_attempt(id);
                    }
                    return;
                }
                if attempt_id
                    .as_ref()
                    .is_some_and(|id| !this.standalone_connections.is_connecting_attempt(id))
                {
                    return;
                }
                match resolved {
                    Ok(config) => {
                        if let Some((session, prior)) = candidate
                            && prior.launch_identity() == config.launch_identity()
                            && this
                                .terminal_pane_for_session(session, cx)
                                .is_some_and(|p| p.read(cx).lifecycle().is_running())
                            && this.focus_terminal_session(session, window, cx)
                        {
                            this.record_profile_usage(UsageKind::Container, profile_id, cx);
                            return;
                        }
                        let attempt_id = attempt_id.unwrap_or_else(|| {
                            this.standalone_connections.insert_pending(
                                Kind::Container,
                                title.clone(),
                                Launch::SavedContainer {
                                    profile_id: profile_id.clone(),
                                    config: config.clone(),
                                    terminal_options: terminal_options.clone(),
                                },
                            )
                        });
                        let opened = this.create_container_terminal_tab_for_connection(
                            config,
                            terminal_options,
                            title,
                            Some(attempt_id.clone()),
                            window,
                            cx,
                        );
                        if opened.is_ok() {
                            this.record_profile_usage(UsageKind::Container, profile_id, cx);
                        }
                    }
                    Err(error) => {
                        if let Some(id) = attempt_id.as_deref() {
                            this.standalone_connections.mark_attempt_error(id);
                        }
                        this.connections.session_manager.update(cx, |state, cx| {
                            state.set_status(
                                Some(saved_container_error_label(error, &this.i18n)),
                                cx,
                            );
                        });
                    }
                }
                cx.notify();
            });
        });
        if reopening {
            self.tab_host.update(cx, |host, _| {
                host.container_reopens.retain(|_, task| !task.is_ready());
                host.container_reopens.insert(id.to_owned(), task);
            });
        } else {
            self.standalone_connections
                .track_start(owner.as_deref(), task);
        }
    }

    fn open_saved_console_profile(
        &mut self,
        kind: DirectConsoleProfileKind,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(launch) = prepare_saved_console_launch(&self.connection_store, kind, id) else {
            return;
        };
        use oxideterm_gpui_connections::standalone::StandaloneConnectionKind as Console;
        let transport = match kind {
            DirectConsoleProfileKind::Serial => Console::Serial,
            DirectConsoleProfileKind::Telnet => Console::Telnet,
        };
        if let Some(record) = self
            .standalone_connections
            .released_saved_record(transport, id)
        {
            self.reconnect_standalone_connection(&record, window, cx);
            return;
        }
        let result = match launch {
            SavedConsoleLaunch::Serial {
                config,
                title,
                terminal,
            } => {
                let saved = self
                    .connection_store
                    .serial_profiles()
                    .iter()
                    .find(|p| p.id == id)
                    .cloned();
                let id = id.to_owned();
                self.preflight_serial(config, window, cx, move |app, result, window, cx| {
                    if !saved.is_some_and(|previous| {
                        app.connection_store
                            .serial_profiles()
                            .iter()
                            .any(|p| p == &previous)
                    }) {
                        return;
                    }
                    let result = result.and_then(|checked| {
                        app.create_serial_terminal_tab(checked, &title, terminal, window, cx)
                    });
                    app.finish_saved_console_launch(kind, &id, result, cx);
                });
                return;
            }
            SavedConsoleLaunch::Telnet {
                config,
                proxy,
                terminal,
            } => self.create_telnet_terminal_tab(config, proxy, terminal, window, cx),
        };
        self.finish_saved_console_launch(kind, id, result, cx);
    }
    fn finish_saved_console_launch(
        &mut self,
        kind: DirectConsoleProfileKind,
        id: &str,
        result: anyhow::Result<TerminalSessionId>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(session_id) => {
                if kind == DirectConsoleProfileKind::Telnet {
                    self.telnet_terminal_profile_ids
                        .insert(session_id, id.to_owned());
                }
                self.register_terminal_saved_connection(
                    session_id,
                    kind.connection_kind(),
                    id.to_owned(),
                    cx,
                );
            }
            Err(error) => {
                self.connections.session_manager.update(cx, |state, cx| {
                    state.report_console_open_failure(kind, &error, &self.i18n, cx);
                });
            }
        }
    }

    pub(in crate::workspace) fn open_saved_remote_desktop_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_remote_desktop_profile_for_connection(id, None, window, cx);
    }

    pub(in crate::workspace) fn open_saved_remote_desktop_profile_for_connection(
        &mut self,
        id: &str,
        runtime_connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::submission::prepare_saved_desktop_open;
        let reader = self
            .connection_store
            .launch_reader(oxideterm_connections::LaunchProfile::Desktop(id));
        let id = id.to_owned();
        let epoch = self.app_lock.lock_enter_gen;
        let settings = self.settings_store.snapshot();
        let i18n = self.i18n.clone();
        let load = cx.background_executor().spawn(async move {
            let revision = reader.get_remote_desktop_profile(&id).map(|p| p.updated_at);
            let plan = prepare_saved_desktop_open(&reader, &settings, &id, &i18n);
            (id, revision, plan)
        });
        let owner = runtime_connection_attempt_id.clone();
        let task = cx.spawn_in(window, async move |weak, cx| {
            let (id, revision, plan) = load.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                if !this.accepts_launch(epoch, cx)
                    || this
                        .connection_store
                        .get_remote_desktop_profile(&id)
                        .map(|p| p.updated_at)
                        != revision
                {
                    if let Some(attempt) = runtime_connection_attempt_id.as_deref() {
                        this.standalone_connections.cancel_attempt(attempt);
                    }
                    return;
                }
                if runtime_connection_attempt_id
                    .as_ref()
                    .is_some_and(|id| !this.standalone_connections.is_connecting_attempt(id))
                {
                    return;
                }
                this.finish_desktop_open(plan, runtime_connection_attempt_id, window, cx);
            });
        });
        self.standalone_connections
            .track_start(owner.as_deref(), task);
    }

    fn finish_desktop_open(
        &mut self,
        plan: Result<Option<oxideterm_gpui_connections::submission::SavedDesktopOpen>, String>,
        runtime_connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::submission::SavedDesktopOpen;
        match plan {
            Ok(Some(SavedDesktopOpen::Launch {
                profile,
                password,
                gateway,
            })) => {
                self.open_remote_desktop_connection_for_connection(
                    profile,
                    password.map(|secret| RemoteDesktopSecret::from(secret.into_zeroizing())),
                    gateway,
                    runtime_connection_attempt_id,
                    window,
                    cx,
                );
            }
            other => {
                if let Some(attempt) = runtime_connection_attempt_id.as_deref() {
                    self.standalone_connections.mark_attempt_error(attempt);
                }
                match other {
                    Ok(Some(SavedDesktopOpen::Prompt(saved))) => {
                        use oxideterm_gpui_connections::form_state::form_from_remote_desktop_profile;
                        let mut form = form_from_remote_desktop_profile(&saved, String::new());
                        form.error = Some(
                            self.i18n
                                .t("modals.new_connection.remote_desktop_password_required"),
                        );
                        form.focused_field =
                            oxideterm_gpui_connections::NewConnectionField::Password;
                        let reconnect_id =
                            runtime_connection_attempt_id
                                .as_deref()
                                .and_then(|attempt| {
                                    self.standalone_connections
                                        .connection_id_for_attempt(attempt)
                                });
                        self.open_new_connection_form(window, cx);
                        self.connections.flow.update(cx, |flow, cx| {
                            flow.open_desktop_reconnect_form(form, reconnect_id, cx)
                        });
                    }
                    Err(status) => {
                        self.connections.session_manager.update(cx, |manager, cx| {
                            manager.set_status(Some(status), cx);
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn delete_selected_session_items(
        &mut self,
        targets: Vec<SessionManagerSelectionTarget>,
        cx: &mut Context<Self>,
    ) {
        let result = self.delete_catalog_targets(&targets, cx);
        self.connections.session_manager.update(cx, |manager, cx| {
            let Ok((deleted, skipped, failed)) = result else {
                manager.set_status(Some(self.i18n.t("sessionManager.toast.delete_failed")), cx);
                return;
            };
            manager.finish_batch_delete(deleted, &self.i18n, cx);
            if failed || skipped > 0 {
                let mut parts = vec![connections_deleted_label(&self.i18n, deleted)];
                if skipped > 0 {
                    parts.push(self.i18n_replace(
                        "sessionManager.toast.delete_skipped",
                        &[("count", skipped.to_string())],
                    ));
                }
                if failed {
                    parts.push(self.i18n.t("sessionManager.toast.cleanup_failed"));
                }
                manager.set_status(Some(parts.join(" · ")), cx);
            }
        });
    }

    pub(super) fn open_catalog_profile_editor(
        &mut self,
        target: SessionManagerOpenTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = saved_catalog_profile_form(&self.connection_store, &target, &self.i18n)
        else {
            return;
        };
        self.open_new_connection_form(window, cx);
        self.connections
            .flow
            .update(cx, |flow, cx| flow.replace_form(form, cx));
        // Refresh discovery without replacing the persisted device selected for editing.
        match target {
            SessionManagerOpenTarget::Serial(_) => self.refresh_serial_ports(cx),
            SessionManagerOpenTarget::Ble(_) => self.refresh_ble_adapters(cx),
            // The backfill needs the engine list to pre-select the saved engine.
            SessionManagerOpenTarget::Container(_) => self.refresh_container_engines(cx),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn duplicate_connection(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = duplicate_catalog_connection_form(&self.connection_store, id) else {
            return;
        };

        self.prepare_modal_interaction_boundary(cx);
        self.connections
            .flow
            .update(cx, |flow, cx| flow.open_duplicate_form(form, id, cx));
        self.close_session_row_menus(cx);
        self.show_active_input_caret(cx);
        self.needs_active_pane_focus = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn test_connection(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match prepare_saved_ssh_test(
            &self.connection_store,
            self.settings_store.settings(),
            id,
            &self.i18n,
        ) {
            SavedSshTest::Missing(status) => self.connections.show_catalog_status(status, cx),
            SavedSshTest::Prompt(message) => {
                self.open_saved_connection_prompt(
                    id,
                    SavedConnectionPromptAction::Test,
                    Some(message),
                    window,
                    cx,
                );
            }
            SavedSshTest::Run { config, title } => self.start_ssh_test_flow(config, title, cx),
        }
    }

    pub(super) fn move_selected_connections(
        &mut self,
        group: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.update_catalog_groups(cx, |catalog, cx| {
            catalog.move_selected_connections(group, cx)
        });
    }

    pub(super) fn move_dragged_sessions_to_group(
        &mut self,
        targets: &[SessionManagerSelectionTarget],
        group: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.update_catalog_groups(cx, |catalog, cx| {
            catalog.move_dragged_sessions_to_group(targets, group, cx)
        });
    }
}
