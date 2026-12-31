use super::*;
use crate::workspace::new_connection::{BleOpenRequest, BleStandaloneTarget, BleTraceTarget};
pub(super) use oxideterm_gpui_connections::standalone::*;
impl WorkspaceApp {
    pub(in crate::workspace) fn disconnect_standalone_connection(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let surface = self
            .standalone_connections
            .record(connection_id)
            .and_then(|record| record.surface);
        if let Some(surface) = surface {
            // Explicit disconnect tears down the current surface but retains its logical record.
            self.close_standalone_connection_surface(surface, window, cx);
        } else {
            // Pending asynchronous launches observe this state before mounting a surface.
            self.standalone_connections.mark_disconnected(connection_id);
            self.sync_session_retention(cx);
            cx.notify();
        }
    }

    pub(in crate::workspace) fn standalone_connection_id_for_terminal_session(
        &self,
        session_id: TerminalSessionId,
    ) -> Option<String> {
        self.standalone_connections
            .records()
            .iter()
            .find(|record| {
                matches!(
                    record.surface,
                    Some(StandaloneConnectionSurface::Terminal(id)) if id == session_id
                )
            })
            .map(|record| record.id.clone())
    }

    pub(in crate::workspace) fn reconnect_standalone_connection_with_term_override(
        &mut self,
        connection_id: &str,
        term_override: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reconnect_standalone_connection_inner(connection_id, Some(term_override), window, cx);
    }

    pub(in crate::workspace) fn reconnect_standalone_connection(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reconnect_standalone_connection_inner(connection_id, None, window, cx);
    }

    fn reconnect_standalone_connection_inner(
        &mut self,
        connection_id: &str,
        term_override: Option<Option<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_restored_standalone_form(connection_id, window, cx) {
            return;
        }
        let Some((title, surface, plan)) = self
            .standalone_connections
            .reconnect_plan(connection_id, &self.connection_store)
        else {
            return;
        };
        let Some(connection_attempt_id) = self.begin_standalone_reconnect(connection_id, cx) else {
            return;
        };
        tracing::debug!(
            connection_id,
            attempt_id = %connection_attempt_id,
            "reconnecting standalone connection"
        );
        let mut retiring_ble = None;
        if let Some(surface) = surface {
            // CRT exit retains the old pane for animation, not the device lease.
            if matches!(&plan, StandaloneReconnectPlan::Serial { .. })
                && let StandaloneConnectionSurface::Terminal(session) = &surface
                && let Some(pane) = self.terminal_pane_for_session(*session, cx)
                && pane.read(cx).is_serial_transport()
            {
                pane.update(cx, |pane, _| pane.shutdown());
            }
            if matches!(&plan, StandaloneReconnectPlan::Ble { .. })
                && let StandaloneConnectionSurface::Terminal(session) = &surface
                && let Some(pane) = self.terminal_pane_for_session(*session, cx)
            {
                retiring_ble = pane.read(cx).shared_session().lock().ble_gatt_handle();
                pane.update(cx, |pane, _| pane.shutdown());
            }
            self.close_standalone_connection_surface(surface, window, cx);
        }

        let result = match plan {
            StandaloneReconnectPlan::Serial {
                config,
                terminal_options,
                saved_profile_id,
            } => {
                let saved = saved_profile_id
                    .as_ref()
                    .and_then(|id| {
                        self.connection_store
                            .serial_profiles()
                            .iter()
                            .find(|p| &p.id == id)
                    })
                    .cloned();
                self.preflight_serial(config, window, cx, move |app, result, window, cx| {
                    if !app
                        .standalone_connections
                        .is_connecting_attempt(&connection_attempt_id)
                    {
                        return;
                    }
                    // A deleted profile may already have been absent when the
                    // reconnect plan selected its retained device settings.
                    if saved_profile_id.as_ref().is_some_and(|id| {
                        app.connection_store
                            .serial_profiles()
                            .iter()
                            .find(|p| &p.id == id)
                            != saved.as_ref()
                    }) {
                        app.standalone_connections
                            .mark_attempt_error(&connection_attempt_id);
                        cx.notify();
                        return;
                    }
                    match result.and_then(|checked| {
                        app.create_serial_terminal_tab_for_connection(
                            checked,
                            terminal_options,
                            title,
                            Some(connection_attempt_id.clone()),
                            window,
                            cx,
                        )
                    }) {
                        Ok(session_id) => {
                            if let Some(profile_id) = saved_profile_id {
                                app.register_terminal_saved_connection(
                                    session_id,
                                    oxideterm_terminal_triggers::SavedConnectionKind::Serial,
                                    profile_id,
                                    cx,
                                );
                            }
                        }
                        Err(_) => app
                            .standalone_connections
                            .mark_attempt_error(&connection_attempt_id),
                    }
                    cx.notify();
                });
                cx.notify();
                return;
            }
            StandaloneReconnectPlan::Telnet {
                mut config,
                upstream_proxy,
                mut terminal_options,
                saved_profile_id,
            } => {
                if let Some(override_term) = term_override {
                    config.term_type = override_term.clone();
                    terminal_options.term_type = override_term;
                }
                self.create_telnet_terminal_tab_for_connection(
                    config,
                    upstream_proxy,
                    None,
                    terminal_options,
                    title,
                    Some(connection_attempt_id.clone()),
                    window,
                    cx,
                )
                .map(|session_id| {
                    if let Some(profile_id) = saved_profile_id {
                        self.telnet_terminal_profile_ids
                            .insert(session_id, profile_id.clone());
                        self.register_terminal_saved_connection(
                            session_id,
                            oxideterm_terminal_triggers::SavedConnectionKind::Telnet,
                            profile_id,
                            cx,
                        );
                    }
                    self.mark_manual_terminal_created(session_id, cx);
                })
            }
            StandaloneReconnectPlan::Container {
                mut config,
                mut terminal_options,
                saved_profile_id,
            } => {
                if let Some(override_term) = term_override.clone() {
                    config.term_type = override_term.clone();
                    terminal_options.term_type = override_term;
                }
                match saved_profile_id {
                    None => self
                        .create_container_terminal_tab_for_connection(
                            config,
                            terminal_options,
                            title,
                            Some(connection_attempt_id.clone()),
                            window,
                            cx,
                        )
                        .map(|_| ()),
                    Some(profile_id) => {
                        let profile = self
                            .connection_store
                            .get_container_profile(&profile_id)
                            .cloned();
                        match profile {
                            // Profile deleted meanwhile: the cached config holds
                            // the last resolved identity and still reconnects.
                            None => self
                                .create_container_terminal_tab_for_connection(
                                    config,
                                    terminal_options,
                                    title,
                                    Some(connection_attempt_id.clone()),
                                    window,
                                    cx,
                                )
                                .map(|_| ()),
                            Some(mut profile) => {
                                if let Some(override_term) = term_override {
                                    profile.terminal.term_type = override_term;
                                }
                                let attempt_id = connection_attempt_id.clone();
                                // bollard requires a Tokio context; the engine
                                // listing must run on the workspace task runtime.
                                let task_runtime = self.workspace_runtime.read(cx).task_runtime();
                                let epoch = self.app_lock.lock_enter_gen;
                                let profile_id = profile.id.clone();
                                let revision = profile.updated_at;
                                let task = cx.spawn_in(window, async move |workspace, cx| {
                                    let resolved = tokio_util::task::AbortOnDropHandle::new(
                                        task_runtime.spawn(async move {
                                            resolve_saved_container_launch(profile).await
                                        }),
                                    )
                                    .await
                                    .unwrap_or_else(|join_error| {
                                        Err(SavedContainerResolveError::Engine(
                                            oxideterm_docker::ContainerError::Engine(
                                                join_error.to_string(),
                                            ),
                                        ))
                                    });
                                    let _ = workspace.update_in(cx, |this, window, cx| {
                                        if !this
                                            .standalone_connections
                                            .is_connecting_attempt(&attempt_id)
                                        {
                                            return;
                                        }
                                        if !this.accepts_launch(epoch, cx)
                                            || this
                                                .connection_store
                                                .get_container_profile(&profile_id)
                                                .is_none_or(|p| p.updated_at != revision)
                                        {
                                            this.standalone_connections.cancel_attempt(&attempt_id);
                                            return;
                                        }
                                        match resolved {
                                            Ok(config) => {
                                                let _ = this
                                                    .create_container_terminal_tab_for_connection(
                                                        config,
                                                        terminal_options,
                                                        title,
                                                        Some(attempt_id.clone()),
                                                        window,
                                                        cx,
                                                    );
                                            }
                                            Err(error) => {
                                                this.standalone_connections
                                                    .mark_attempt_error(&attempt_id);
                                                this.connections.session_manager.update(
                                                    cx,
                                                    |state, cx| {
                                                        state.set_status(
                                                            Some(saved_container_error_label(
                                                                error, &this.i18n,
                                                            )),
                                                            cx,
                                                        );
                                                    },
                                                );
                                            }
                                        }
                                    });
                                });
                                self.standalone_connections
                                    .track_start(Some(&connection_attempt_id), task);
                                Ok(())
                            }
                        }
                    }
                }
            }
            StandaloneReconnectPlan::Ble {
                clues,
                terminal_options,
                saved_profile_id,
            } => {
                // BLE never mounts a terminal directly: the resolver must scan
                // and match the device again, and it reports through the same
                // trace card as a saved-profile open.
                let saved_profile = saved_profile_id.as_deref().and_then(|id| {
                    self.connection_store
                        .ble_profiles()
                        .iter()
                        .find(|p| p.id == id)
                });
                let runtime_options = saved_profile
                    .map(|profile| {
                        crate::workspace::new_connection::terminal_serial_runtime_options_from_ble_profile(profile)
                    })
                    .unwrap_or_default();
                let mtu = saved_profile.and_then(|profile| profile.mtu);
                let request = BleOpenRequest {
                    target: BleTraceTarget {
                        node_id: connection_id.to_string(),
                        label: title.clone(),
                        endpoint: clues
                            .device_name
                            .clone()
                            .or_else(|| clues.device_mac.clone()),
                    },
                    adapter_guard: None,
                    selected_device: None,
                    adapter_mac: clues.adapter_mac,
                    device_mac: clues.device_mac,
                    device_name: clues.device_name,
                    platform_identifier: clues.platform_identifier,
                    service_uuid: clues.service_uuid,
                    title: format!("BLE {title}"),
                    terminal_options,
                    runtime_options,
                    mtu,
                    // Saved profiles carry the user's preference; unsaved
                    // clues fall back to the lower-latency default.
                    write_without_response: saved_profile
                        .map(|profile| profile.write_without_response)
                        .unwrap_or(true),
                    pre_connect_command: saved_profile
                        .and_then(|profile| profile.pre_connect_command.clone())
                        .or_else(|| clues.pre_connect_command.clone()),
                    profile_id: saved_profile_id,
                    form_id: None,
                    standalone: BleStandaloneTarget::Reconnect {
                        attempt_id: connection_attempt_id.clone(),
                    },
                };
                if let Some(retiring) = retiring_ble {
                    let epoch = self.app_lock.lock_enter_gen;
                    let expected = saved_profile.cloned();
                    let owner = connection_attempt_id.clone();
                    let task = cx.spawn(async move |weak, cx| {
                        retiring.wait_for_release().await;
                        let _ = weak.update(cx, |app, cx| {
                            if !app.standalone_connections.is_connecting_attempt(&owner) {
                                return;
                            }
                            if !app.accepts_launch(epoch, cx)
                                || request.profile_id.as_ref().is_some_and(|id| {
                                    app.connection_store
                                        .ble_profiles()
                                        .iter()
                                        .find(|p| &p.id == id)
                                        != expected.as_ref()
                                })
                            {
                                app.standalone_connections.cancel_attempt(&owner);
                                cx.notify();
                                return;
                            }
                            app.start_ble_open_flow(request, cx);
                        });
                    });
                    self.standalone_connections
                        .track_start(Some(&connection_attempt_id), task);
                } else {
                    self.start_ble_open_flow(request, cx);
                }
                Ok(())
            }
            StandaloneReconnectPlan::MoshPreflight {
                config,
                mut options,
            } => {
                options.runtime_connection_attempt_id = Some(connection_attempt_id.clone());
                self.start_ssh_preflight(config, title, SshConnectionIntent::Mosh(options), cx);
                Ok(())
            }
            StandaloneReconnectPlan::SavedMosh { profile_id } => {
                self.open_saved_mosh_profile_for_connection(
                    &profile_id,
                    Some(connection_attempt_id.clone()),
                    window,
                    cx,
                );
                Ok(())
            }
            StandaloneReconnectPlan::EtPreflight {
                config,
                mut options,
            } => {
                if let Some(override_term) = term_override {
                    options.terminal.term_type = override_term;
                }
                options.runtime_connection_attempt_id = Some(connection_attempt_id.clone());
                self.start_ssh_preflight(config, title, SshConnectionIntent::Et(options), cx);
                Ok(())
            }
            StandaloneReconnectPlan::SavedEt { profile_id } => {
                self.open_saved_et_profile_for_connection_with_term(
                    &profile_id,
                    Some(connection_attempt_id.clone()),
                    term_override,
                    window,
                    cx,
                );
                Ok(())
            }
            StandaloneReconnectPlan::RemoteDesktop {
                profile,
                provider,
                password,
                ssh_gateway_connection_id,
            } => {
                if profile.pre_connect_command.is_some() || ssh_gateway_connection_id.is_some() {
                    self.open_remote_desktop_connection_for_connection(
                        profile,
                        password,
                        ssh_gateway_connection_id,
                        Some(connection_attempt_id.clone()),
                        window,
                        cx,
                    );
                } else {
                    self.open_remote_desktop_tab_for_connection(
                        profile,
                        provider,
                        title,
                        password,
                        None,
                        None,
                        Some(connection_attempt_id.clone()),
                        window,
                        cx,
                    );
                }
                Ok(())
            }
            StandaloneReconnectPlan::SavedRemoteDesktop { profile_id } => {
                self.open_saved_remote_desktop_profile_for_connection(
                    &profile_id,
                    Some(connection_attempt_id.clone()),
                    window,
                    cx,
                );
                Ok(())
            }
            StandaloneReconnectPlan::Sqlite {
                path,
                read_only,
                saved_profile_id,
            } => {
                let mode = if read_only {
                    oxideterm_sqlite::SqliteOpenMode::ReadOnly
                } else {
                    oxideterm_sqlite::SqliteOpenMode::ReadWrite
                };
                self.open_sqlite_tab_with_origin(
                    path,
                    Some(title),
                    mode,
                    None,
                    None,
                    saved_profile_id,
                    Some(connection_attempt_id.clone()),
                    window,
                    cx,
                );
                Ok(())
            }
        };
        if result.is_err() {
            self.standalone_connections
                .mark_attempt_error(&connection_attempt_id);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn disconnect_and_remove_standalone_connection(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.standalone_connections.record(connection_id).is_none() {
            return;
        }
        self.disconnect_standalone_connection(connection_id, window, cx);
        self.expanded_standalone_connections.remove(connection_id);
        self.standalone_connections.remove(connection_id);
        self.finish_removed_session_records(
            &Default::default(),
            &std::collections::HashSet::from([connection_id.to_owned()]),
            cx,
        );
        self.sync_session_retention(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn remove_standalone_connection(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target =
            oxideterm_gpui_connections::active_sessions::ActiveSessionSelectionTarget::Standalone(
                connection_id.to_owned(),
            );
        if !self
            .unfiltered_active_session_sidebar_rows(cx)
            .iter()
            .filter_map(
                oxideterm_gpui_connections::active_sessions::active_session_row_removal_target,
            )
            .any(|row| row == target)
        {
            return;
        }
        self.close_removed_standalone_surface(connection_id, window, cx);
        self.standalone_connections.remove(connection_id);
        self.finish_removed_session_records(
            &Default::default(),
            &std::collections::HashSet::from([connection_id.to_owned()]),
            cx,
        );
        self.sync_session_retention(cx);
    }

    pub(in crate::workspace) fn close_removed_standalone_surface(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let surface = self
            .standalone_connections
            .record(connection_id)
            .and_then(|record| record.surface);
        if let Some(surface) = surface {
            self.close_standalone_connection_surface(surface, window, cx);
        }
        self.expanded_standalone_connections.remove(connection_id);
    }

    fn close_standalone_connection_surface(
        &mut self,
        surface: StandaloneConnectionSurface,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match surface {
            StandaloneConnectionSurface::Terminal(session_id) => {
                self.close_terminal_session(session_id, window, cx);
            }
            StandaloneConnectionSurface::RemoteDesktop(tab_id)
            | StandaloneConnectionSurface::Sqlite(tab_id) => {
                self.request_close_tab_by_id(tab_id, window, cx);
            }
        }
    }
}
impl WorkspaceApp {
    fn open_restored_standalone_form(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = self
            .standalone_connections
            .record(id)
            .and_then(StandaloneConnectionRecord::reauthentication_form)
        else {
            return false;
        };
        self.open_new_connection_form(window, cx);
        self.update_connection_form_state(cx, |state| state.form = Some(form));
        self.sync_session_retention(cx);
        cx.notify();
        true
    }
}
