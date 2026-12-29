// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::workspace::{
    TerminalLaunchOrigin, TerminalSessionId, WorkspaceNotificationKind, WorkspaceNotificationScope,
    WorkspaceNotificationSeverity,
};
use oxideterm_connections::LaunchProfile;
use oxideterm_gpui_connections::profiles::{SavedSshOpen, prepare_saved_ssh_open};
use oxideterm_gpui_terminal::TerminalNoticeVariant;

use oxideterm_gpui_connections::{
    desktop_flow::{self, ProfileOpen},
    verified::Transport,
};
impl WorkspaceApp {
    pub(super) fn report_saved_next_hop_error(&mut self, i18n_key: &str, cx: &mut Context<Self>) {
        self.report_saved_next_hop_message(self.i18n.t(i18n_key), cx);
    }

    pub(super) fn report_saved_next_hop_message(
        &mut self,
        message: String,
        cx: &mut Context<Self>,
    ) {
        self.connections.report_connection_error(message, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn open_save_runtime_node_form(
        &mut self,
        node_id: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_runtime_node_form(node_id, true, window, cx);
    }

    pub(in crate::workspace) fn cancel_new_connection_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(op) = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .and_then(|form| form.discovery_origin.as_ref())
            .and_then(|origin| {
                self.public_mcp
                    .discovery_open_for_instance(&origin.instance_id)
            })
        {
            op.cancel();
        }
        self.close_new_connection_form(window, cx);
    }

    pub(in crate::workspace) fn close_new_connection_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        if !self.connections.flow.update(cx, |connection_flow, cx| {
            connection_flow.begin_connection_form_exit(delay, cx)
        }) {
            return;
        }
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn submit_new_connection_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = self.connections.flow.read(cx).default_submit_action();
        self.submit_new_connection_form_with_action(action, window, cx);
    }

    pub(in crate::workspace) fn submit_new_connection_form_with_action(
        &mut self,
        action: NewConnectionSubmitAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::submission::ConnectionSubmissionEffect as Effect;

        let Some(result) = self.connections.submit_desktop_form(
            action,
            &self.discovery,
            &mut self.connection_store,
            self.settings_store.settings(),
            &self.i18n,
            &self.node_router,
            &self.standalone_connections,
            cx,
        ) else {
            return;
        };
        if result.persisted {
            self.sync_saved_ssh_tools(cx);
            self.apply_host_tool_monitoring_settings(cx);
            self.queue_cloud_sync_dirty_refresh(cx);
        }
        if let Some(warning) = result.warning {
            self.push_command_palette_toast(warning, None, TerminalNoticeVariant::Warning, cx);
        }
        match result.effect {
            None => {}
            Some(Effect::Ftp) => self.submit_ftp_connection_form(action, cx),
            Some(Effect::LocalTerminal(plan)) => {
                self.open_local_terminal_from_form(plan, window, cx)
            }
            Some(Effect::Sqlite(plan)) => self.open_sqlite_from_form(plan, window, cx),
            Some(Effect::Console(open)) => self.open_console_from_form(open, window, cx),
            Some(Effect::Ble(open)) => {
                self.start_ble_open_flow(open, cx);
                cx.notify();
            }
            Some(Effect::Container(open)) => {
                self.close_new_connection_form(window, cx);
                // config.label already carries "<engine> <container>" so the
                // tab and the active-session list share one name.
                let title = open.config.label.clone();
                // Pane initialization failures surface inside the pane like the
                // other local transports; nothing extra to roll back here.
                let _ = self.create_container_terminal_tab_for_connection(
                    open.config,
                    open.terminal_options,
                    title,
                    None,
                    window,
                    cx,
                );
                cx.notify();
            }
            Some(Effect::Mosh(mut open, reconnect_id)) => {
                if let Some(id) = reconnect_id {
                    let Some(attempt) = self.begin_standalone_reconnect(&id, cx) else {
                        return;
                    };
                    open.options.runtime_connection_attempt_id = Some(attempt);
                }
                let mut intent = SshConnectionIntent::Mosh(open.options);
                self.standalone_connections.register_preflight(
                    &open.config,
                    &open.title,
                    &mut intent,
                );
                if let SshConnectionIntent::Mosh(options) = &intent
                    && let Some(id) = &options.runtime_connection_attempt_id
                {
                    self.connections
                        .flow
                        .update(cx, |flow, _| flow.own_transport_form(id));
                }
                self.dispatch_ssh_preflight(open.config, open.title, intent, cx);
                cx.notify();
            }
            Some(Effect::Et(mut open, reconnect_id)) => {
                if let Some(id) = reconnect_id {
                    let Some(attempt) = self.begin_standalone_reconnect(&id, cx) else {
                        return;
                    };
                    open.options.runtime_connection_attempt_id = Some(attempt);
                }
                let mut intent = SshConnectionIntent::Et(open.options);
                self.standalone_connections.register_preflight(
                    &open.config,
                    &open.title,
                    &mut intent,
                );
                if let SshConnectionIntent::Et(options) = &intent
                    && let Some(id) = &options.runtime_connection_attempt_id
                {
                    self.connections
                        .flow
                        .update(cx, |flow, _| flow.own_transport_form(id));
                }
                self.dispatch_ssh_preflight(open.config, open.title, intent, cx);
                cx.notify();
            }
            Some(Effect::Desktop(open)) => {
                let attempt = if let Some(id) = open.reconnect_id {
                    let Some(attempt) = self.begin_standalone_reconnect(&id, cx) else {
                        return;
                    };
                    Some(attempt)
                } else {
                    None
                };
                let password = open
                    .password
                    .map(|secret| RemoteDesktopSecret::from(secret.into_zeroizing()));
                self.open_remote_desktop_connection_for_connection(
                    open.profile,
                    password,
                    open.gateway,
                    attempt,
                    window,
                    cx,
                );
                cx.notify();
            }
            Some(Effect::WslGraphics) => {
                self.close_new_connection_form(window, cx);
                self.open_graphics_tab(window, cx);
            }
            Some(Effect::SavedAuthentication(launch)) => {
                self.launch_saved_connection_prompt(launch, window, cx);
            }
            Some(Effect::SavedEdit { id, next }) => self.apply_saved_edit(id, next, window, cx),
            Some(Effect::Duplicate { status }) => {
                self.connections.show_catalog_status(status, cx);
                self.focus_active_pane(window, cx);
                cx.notify();
            }
            Some(Effect::Preflight((config, title, intent))) => {
                self.start_connection_preflight_plan(config, title, intent, false, window, cx);
            }
            Some(Effect::ConfirmBatch {
                generation,
                details,
            }) => {
                let title = self.i18n.t("sessionManager.batch.confirm");
                let cancel = self.i18n.t("common.actions.cancel");
                let save = self.i18n.t("sessionManager.edit_properties.save");
                let prompt = window.prompt(
                    gpui::PromptLevel::Warning,
                    &title,
                    Some(&details),
                    &[cancel.as_str(), save.as_str()],
                    cx,
                );
                cx.spawn_in(window, async move |workspace, cx| {
                    let accept = matches!(prompt.await, Ok(1));
                    let _ = workspace.update_in(cx, |this, window, cx| {
                        if this.connections.flow.update(cx, |flow, cx| {
                            cx.notify();
                            flow.confirm_batch(generation, accept)
                        }) {
                            this.submit_new_connection_form_with_action(
                                NewConnectionSubmitAction::Save,
                                window,
                                cx,
                            );
                        }
                    });
                })
                .detach();
            }
            Some(Effect::CloseForm) => self.close_new_connection_form(window, cx),
            Some(Effect::ReportSaveError(error)) => self.report_saved_next_hop_message(error, cx),
        }
    }

    fn open_console_from_form(
        &mut self,
        open: oxideterm_gpui_connections::submission::ConsoleFormOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::submission::{ConsoleFormOpen, ConsoleProfileAfterOpen};
        use oxideterm_terminal_triggers::SavedConnectionKind;
        let (session, profile, kind) = match open {
            ConsoleFormOpen::Serial(open) => {
                let token = uuid::Uuid::new_v4();
                let path = open.config.port_path.clone();
                self.update_connection_form_state(cx, |s| {
                    if let Some(form) = s.form.as_mut() {
                        form.serial_open = Some(token);
                        form.pending = true;
                    }
                });
                self.preflight_serial(open.config, window, cx, move |app, result, window, cx| {
                    if !app.update_connection_form_state(cx, |s| {
                        let Some(form) = s.form.as_mut() else {
                            return false;
                        };
                        if form.serial_open != Some(token) {
                            return false;
                        }
                        form.serial_open = None;
                        form.pending = false;
                        form.transport == NewConnectionTransport::Serial
                            && form.serial_port_path.trim() == path.trim()
                    }) {
                        return;
                    }
                    let session = result.and_then(|checked| {
                        app.create_serial_terminal_tab(
                            checked,
                            &open.title,
                            open.terminal,
                            window,
                            cx,
                        )
                    });
                    app.finish_console_launch(
                        session,
                        ConsoleProfileAfterOpen::Serial(open.edited_profile),
                        SavedConnectionKind::Serial,
                        cx,
                    );
                });
                return;
            }
            ConsoleFormOpen::Telnet(open) => (
                self.create_telnet_terminal_tab(open.config, open.proxy, open.terminal, window, cx),
                ConsoleProfileAfterOpen::Telnet(open.edited_profile, open.profile_id),
                SavedConnectionKind::Telnet,
            ),
        };
        self.finish_console_launch(session, profile, kind, cx);
    }
    fn finish_console_launch(
        &mut self,
        session: anyhow::Result<TerminalSessionId>,
        profile: oxideterm_gpui_connections::submission::ConsoleProfileAfterOpen,
        kind: oxideterm_terminal_triggers::SavedConnectionKind,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_terminal_triggers::SavedConnectionKind;
        let result = self.connections.finish_console_open(
            session.as_ref().map(|_| ()).map_err(ToString::to_string),
            profile,
            &mut self.connection_store,
            &self.i18n,
            cx,
        );
        if let (Ok(session), Some(result)) = (session, result) {
            if result.persisted {
                self.queue_cloud_sync_dirty_refresh(cx);
            }
            if let Some(id) = result.open {
                if matches!(kind, SavedConnectionKind::Telnet) {
                    self.telnet_terminal_profile_ids.insert(session, id.clone());
                }
                self.register_terminal_saved_connection(session, kind, id, cx);
            }
            cx.notify();
        }
    }

    pub(in crate::workspace) fn start_new_connection_flow(
        &mut self,
        intent: SshConnectionIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let launch = self.connections.flow.update(cx, |flow, cx| {
            flow.prepare_ssh_launch(
                &self.connection_store,
                self.settings_store.settings(),
                &self.i18n,
                intent,
                cx,
            )
        });
        if let Some((config, title, intent)) = launch {
            self.start_connection_preflight_plan(config, title, intent, false, window, cx);
        }
    }

    pub(in crate::workspace) fn connect_discovery_with_preset(
        &mut self,
        form: oxideterm_gpui_connections::NewConnectionForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match desktop_flow::discovery_preset(
            &self.discovery,
            form,
            &self.connection_store,
            self.settings_store.settings(),
            &self.i18n,
        ) {
            Ok(None) => self.report_discovery_open_failure(
                oxideterm_discovery::DiscoveryFailure::StaleTarget,
                cx,
            ),
            Ok(Some((config, title, intent))) => {
                self.start_connection_preflight_plan(config, title, intent, true, window, cx)
            }
            Err(message) => self.report_discovery_open_error(message, cx),
        }
    }
    fn join_saved_terminal_open(
        &self,
        profile: &oxideterm_connections::SavedConnection,
        open_sftp: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.connections.join_saved_open(
            profile,
            open_sftp,
            || self.indexed_saved_ssh_node_for_connection(&profile.id, profile),
            cx,
        )
    }
    pub(in crate::workspace) fn try_interactive_once(
        &mut self,
        saved: Option<&str>,
        node: &NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use desktop_flow::InteractiveRetry;
        let plan = desktop_flow::interactive_retry(
            &self.connection_store,
            self.settings_store.settings(),
            &self.node_router,
            saved,
            node,
            || {
                let live = self.ssh_nodes.get(node)?;
                Some((
                    live.title.clone(),
                    SshTerminalConnectionOptions {
                        terminal: live.terminal_options.clone(),
                        dedicated_new_terminal_connection: live.dedicated_new_terminal_connection,
                        ssh_channel_strategy: live.ssh_channel_strategy,
                        ..Default::default()
                    },
                ))
            },
        );
        match plan {
            Some(InteractiveRetry::Edit(id)) => {
                self.open_saved_connection_editor(&id, None, window, cx)
            }
            Some(InteractiveRetry::Launch((config, title, intent))) => {
                self.start_connection_preflight_plan(config, title, intent, true, window, cx)
            }
            None => {}
        }
    }

    fn start_connection_preflight_plan(
        &mut self,
        config: SshConfig,
        title: String,
        intent: SshConnectionIntent,
        show_session_status: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::preflight::{RoutePreflight, SshPreflightPlan};
        let mut intent = intent;
        let origin = match &mut intent {
            SshConnectionIntent::Connect(options)
            | SshConnectionIntent::DrillDown {
                terminal_options: options,
                ..
            } => Some(&mut options.origin),
            SshConnectionIntent::ConnectSaved { origin, .. } => Some(origin),
            _ => None,
        };
        if let Some(origin) = origin
            && *origin == TerminalLaunchOrigin::Manual
        {
            *origin = self.manual_sidebar_origin();
        }
        let discovery = config.discovery_origin.is_some();

        let Some((event, plan)) = self.connections.plan_terminal_open(
            &self.connection_store,
            config,
            title,
            intent,
            show_session_status,
            &self.i18n,
            |profile| self.indexed_saved_ssh_node_for_connection(&profile.id, profile),
            cx,
        ) else {
            return;
        };
        let attempt = event.map(|event| {
            let id = event.attempt_id.clone();
            self.apply_workspace_runtime_connection_trace_event(event, cx);
            id
        });
        let SshPreflightPlan {
            route,
            config,
            title,
            intent,
        } = match plan {
            Ok(plan) => plan,
            Err((message, inline)) => {
                if let Some(id) = attempt {
                    self.finish_ssh_preflight_card(&id, Some(&message), cx);
                }
                if !inline {
                    self.report_ssh_preflight_error(message, discovery, cx);
                }
                return;
            }
        };
        if show_session_status {
            self.set_connection_status(Some(self.i18n.t("ssh.form.checking_host_key")), cx);
        }
        match route {
            RoutePreflight::Test => return self.start_ssh_test_flow(config, title, cx),
            RoutePreflight::AlreadyVerified => {
                return self.continue_verified_ssh_flow(config, title, intent, window, cx);
            }
            RoutePreflight::Routed => {
                self.start_proxy_session_tree_connect(config, title, intent, None, window, cx)
            }
            RoutePreflight::Direct => self.start_ssh_preflight(config, title, intent, cx),
        }
        cx.notify();
    }

    pub(crate) fn open_saved_connection(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_connection_with_sftp(id, false, TerminalLaunchOrigin::Manual, window, cx);
    }

    /// `open_sftp_on_connect_override` is the Ctrl-click escape hatch; saved
    /// connections otherwise follow their own per-connection setting.
    pub(crate) fn open_saved_connection_with_sftp(
        &mut self,
        id: &str,
        open_sftp_on_connect_override: bool,
        origin: TerminalLaunchOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.connection_store.get(id) else {
            // Saved rows can outlive an external store update. Report the
            // stale reference without exposing its identifier or connection data.
            tracing::warn!("Saved connection lookup failed before opening");
            let title = self.i18n.t("sessionManager.toast.connection_not_found");
            self.push_command_palette_toast(title.clone(), None, TerminalNoticeVariant::Error, cx);
            self.push_notification_entry(
                WorkspaceNotificationKind::Connection,
                WorkspaceNotificationSeverity::Error,
                title,
                None,
                WorkspaceNotificationScope::Global,
                Some("saved-connection-not-found".to_string()),
            );
            cx.notify();
            return;
        };
        let open_sftp = self.resolve_open_sftp_on_connect(Some(id), open_sftp_on_connect_override);
        if self.join_saved_terminal_open(profile, open_sftp, cx) {
            return;
        }
        let identity = oxideterm_session_adapter::terminal_open_identity(
            &self.connection_store,
            self.settings_store.settings(),
            profile,
        );
        if let Some(node) = self.saved_ssh_nodes.get(id)
            && identity.is_some()
            && self.node_router.runtime_store().saved_open_identity(node) == identity
            && self
                .indexed_saved_ssh_node_for_connection(id, profile)
                .as_ref()
                == Some(node)
            && self.node_is_ready_for_terminal(node)
            && self
                .node_router
                .connection_id_for_node(node)
                .and_then(|cid| self.ssh_registry.get(&cid))
                .is_some_and(|h| h.has_open_transport())
            && let Some((session, pane)) = self.saved_terminal_for_node(node, cx)
            && pane.read(cx).lifecycle().is_running()
        {
            let node = node.clone();
            if self.focus_terminal_session(session, window, cx) {
                self.queue_ssh_open_writes(vec![(node.clone(), id.to_owned())], false, cx);
                self.maybe_open_sftp_after_terminal_open(
                    origin, &node, session, open_sftp, window, cx,
                );
                return;
            }
        }
        if self.tab_host.update(cx, |host, _| {
            if let Some((pending, sftp, task)) = host.saved_starts.get_mut(id)
                && *pending == identity
                && !task.is_ready()
            {
                *sftp |= open_sftp;
                true
            } else {
                false
            }
        }) {
            return;
        }
        let reader = self.connection_store.launch_reader(LaunchProfile::Ssh(id));
        let settings = self.settings_store.snapshot();
        let target = id.to_owned();
        let prepare = cx
            .background_executor()
            .spawn(async move { prepare_saved_ssh_open(&reader, &settings, &target, false) });
        let epoch = self.app_lock.lock_enter_gen;
        let target = id.to_owned();
        let task = cx.spawn_in(window, async move |weak, cx| {
            let plan = prepare.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                let Some((_, sftp, _)) = this
                    .tab_host
                    .update(cx, |host, _| host.saved_starts.remove(&target))
                else {
                    return;
                };
                if !this.accepts_launch(epoch, cx) {
                    return;
                }
                let Some(current) = this.connection_store.get(&target) else {
                    return;
                };
                if identity
                    != oxideterm_session_adapter::terminal_open_identity(
                        &this.connection_store,
                        this.settings_store.settings(),
                        current,
                    )
                {
                    this.open_saved_connection_with_sftp(&target, sftp, origin, window, cx);
                    return;
                }
                if let Some((plan, _)) = plan {
                    this.open_prepared_ssh(&target, sftp, origin, plan, window, cx);
                }
            });
        });
        self.tab_host.update(cx, |host, _| {
            host.saved_starts.retain(|_, (_, _, task)| !task.is_ready());
            host.saved_starts
                .insert(id.to_owned(), (identity, open_sftp, task));
        });
    }

    fn open_prepared_ssh(
        &mut self,
        id: &str,
        open_sftp_on_connect: bool,
        origin: TerminalLaunchOrigin,
        plan: SavedSshOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match plan {
            SavedSshOpen::MissingLoginCredential => {
                self.push_command_palette_toast(
                    self.i18n.t("settings_view.ssh_login.unavailable"),
                    None,
                    TerminalNoticeVariant::Error,
                    cx,
                );
            }
            SavedSshOpen::Authenticate(conn) => {
                if self.join_saved_terminal_open(&conn, open_sftp_on_connect, cx)
                    || self.try_reuse_active_saved_connection_terminal(
                        id,
                        &conn,
                        open_sftp_on_connect,
                        window,
                        cx,
                    )
                {
                    return;
                }
                self.open_saved_connection_form(
                    id,
                    Some(SavedConnectionPromptAction::Connect),
                    origin,
                    Some(
                        self.i18n
                            .t("sessionManager.edit_properties.password_required"),
                    ),
                    window,
                    cx,
                );
                if open_sftp_on_connect && conn.options.ssh_tools.sftp {
                    self.connections
                        .flow
                        .update(cx, |flow, cx| flow.enable_prompt_sftp(cx));
                }
            }
            SavedSshOpen::Connect { config, title } => self.start_saved_connection_flow(
                id.to_string(),
                origin,
                config,
                title,
                None,
                open_sftp_on_connect,
                window,
                cx,
            ),
        }
    }

    pub(in crate::workspace) fn open_saved_connection_prompt(
        &mut self,
        id: &str,
        action: SavedConnectionPromptAction,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.connection_store.get(id).is_some_and(|connection| {
            oxideterm_gpui_connections::profiles::saved_ssh_login_credential_missing(
                &self.connection_store,
                connection,
            )
        }) {
            self.push_command_palette_toast(
                self.i18n.t("settings_view.ssh_login.unavailable"),
                None,
                TerminalNoticeVariant::Error,
                cx,
            );
            return;
        }
        self.open_saved_connection_form(
            id,
            Some(action),
            TerminalLaunchOrigin::Manual,
            error,
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn open_saved_connection_editor(
        &mut self,
        id: &str,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_connection_form(id, None, TerminalLaunchOrigin::Manual, error, window, cx);
    }

    fn open_saved_connection_form(
        &mut self,
        id: &str,
        prompt: Option<SavedConnectionPromptAction>,
        origin: TerminalLaunchOrigin,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.connection_store.get(id).is_none() {
            return;
        }
        self.prepare_modal_interaction_boundary(cx);
        self.connections.flow.update(cx, |flow, cx| {
            flow.open_saved_form(&self.connection_store, id, prompt, origin, error, cx)
        });
        self.focus_connection_form(window, cx);
    }

    pub(in crate::workspace) fn focus_connection_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_active_input_caret(cx);
        self.needs_active_pane_focus = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn open_saved_connection_reconnect_editor(
        &mut self,
        node_id: NodeId,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_connection_editor(id, None, window, cx);
        self.connections.flow.update(cx, |flow, cx| {
            flow.arm_reconnect_after_edit(id, node_id, cx);
        });
    }

    pub(in crate::workspace) fn open_runtime_node_reconnect_editor(
        &mut self,
        node_id: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_runtime_node_form(node_id, false, window, cx);
    }

    fn open_runtime_node_form(
        &mut self,
        node_id: NodeId,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .node_router
            .runtime_store()
            .discovery_origin(&node_id)
            .is_some()
        {
            return;
        }
        let draft = self
            .ssh_nodes
            .get(&node_id)
            .ok_or_else(|| anyhow::anyhow!(self.i18n.t("ssh.form.runtime_node_missing")))
            .and_then(|node| {
                oxideterm_gpui_connections::conversion::form_for_runtime_node(
                    &self.node_router,
                    &node_id,
                    &node.title,
                    save,
                    &self.i18n,
                )
            });
        match draft {
            Ok(draft) => {
                self.prepare_modal_interaction_boundary(cx);
                self.connections
                    .flow
                    .update(cx, |flow, cx| flow.replace_form(draft, cx));
                self.focus_connection_form(window, cx);
            }
            Err(error) if save => self.set_connection_status(Some(error.to_string()), cx),
            Err(_) => {}
        }
    }

    fn launch_saved_connection_prompt(
        &mut self,
        launch: oxideterm_gpui_connections::submission::SavedPromptLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match launch.action {
            SavedConnectionPromptAction::Test => {
                self.start_ssh_test_flow(launch.config, launch.title, cx)
            }
            SavedConnectionPromptAction::Connect => {
                self.start_saved_connection_flow(
                    launch.id,
                    launch.origin,
                    launch.config,
                    launch.title,
                    launch.auth_to_save,
                    launch.open_sftp,
                    window,
                    cx,
                );
            }
            SavedConnectionPromptAction::Tunnel => {
                let mut groups = launch.remaining_tunnels;
                if let Some((owner, ids)) = groups.pop_front()
                    && owner == launch.id
                {
                    if let Some(node) =
                        self.connect_ssh_tunnels_with_config(owner, ids, launch.config, cx)
                    {
                        self.arm_saved_auth_save(&node, launch.auth_to_save);
                    }
                    self.start_tunnel_groups(groups, false, window, cx);
                }
            }
        }
    }

    pub(super) fn sync_saved_connection_node_title(&mut self, saved_connection_id: &str) -> bool {
        let Some(title) = self
            .connection_store
            .get(saved_connection_id)
            .map(|connection| connection.name.clone())
        else {
            return false;
        };
        sync_saved_connection_node_title_for_nodes(
            &mut self.ssh_nodes,
            saved_connection_id,
            &title,
            |id| {
                let node = self.node_router.node_metadata(id)?;
                // A route rename must not replace the titles of its intermediate hosts.
                matches!(
                    node.origin,
                    oxideterm_ssh::NodeOrigin::ManualPreset {
                        is_target: false,
                        ..
                    }
                )
                .then(|| {
                    crate::workspace::saved_tree_node_title(
                        &self.connection_store,
                        &node.origin,
                        &node.username,
                        &node.host,
                    )
                })
            },
        )
    }

    pub(super) fn sync_saved_connection_x11_forwarding(&self, saved_connection_id: &str) -> bool {
        let Some(options) = self
            .connection_store
            .get(saved_connection_id)
            .map(|connection| connection.options.x11_forwarding)
        else {
            return false;
        };
        // Only the non-secret policy is updated in place. Existing shells and
        // the registry-owned physical connection retain their current owners.
        self.node_router.update_saved_connection_x11_forwarding(
            saved_connection_id,
            x11_forward_policy(options),
        ) > 0
    }

    fn apply_saved_edit(
        &mut self,
        id: String,
        next: oxideterm_gpui_connections::submission::AfterSshEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::submission::AfterSshEdit;
        self.sync_saved_connection_node_title(&id);
        self.sync_saved_connection_x11_forwarding(&id);
        self.sync_saved_ssh_tools(cx);
        self.apply_saved_connection_terminal_preferences(&id, cx);
        match next {
            AfterSshEdit::Reconnect {
                node,
                config,
                title,
                open_sftp,
            } => {
                self.remove_session_tree_for_replacement(&node, window, cx);
                self.start_saved_connection_flow(
                    id,
                    TerminalLaunchOrigin::Manual,
                    config,
                    title,
                    None,
                    open_sftp,
                    window,
                    cx,
                );
            }
            AfterSshEdit::Prompt { message } => {
                self.open_saved_connection_prompt(
                    &id,
                    SavedConnectionPromptAction::Connect,
                    Some(message),
                    window,
                    cx,
                );
            }
            AfterSshEdit::FocusPane { status } => {
                self.connections.show_catalog_status(status, cx);
                self.focus_active_pane(window, cx);
            }
        }
        cx.notify();
    }

    pub(in crate::workspace) fn start_saved_connection_flow(
        &mut self,
        id: String,
        origin: TerminalLaunchOrigin,
        config: SshConfig,
        title: String,
        auth_save_target: Option<super::super::password_prompt::SavedAuthSaveTarget>,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_connection_preflight_plan(
            config,
            title,
            SshConnectionIntent::ConnectSaved {
                preflight_attempt_id: None,
                origin,
                id,
                auth_save_target,
                open_sftp_on_connect,
            },
            true,
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn open_saved_standalone_sftp_profile(
        &mut self,
        id: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.connections.flow.update(cx, |flow, _| {
            flow.prepare_saved_sftp_open(
                id,
                &self.connection_store,
                |id| {
                    self.standalone_sftp_sessions
                        .get(id)
                        .is_some_and(|ep| ep.handle.has_open_transport())
                },
                &self.i18n,
            )
        });
        self.apply_sftp_open(id, open, cx);
    }

    fn apply_sftp_open(
        &mut self,
        id: &str,
        open: Result<Option<oxideterm_gpui_connections::submission::SavedSftpOpen>, String>,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::submission::SavedSftpOpen;
        match open {
            Ok(Some(SavedSftpOpen::Load(ticket))) => {
                let reader = self.connection_store.launch_reader(LaunchProfile::Sftp(id));
                let id = id.to_owned();
                let epoch = self.app_lock.lock_enter_gen;
                let secrets = cx.background_executor().spawn(async move {
                    let result = reader.load_standalone_sftp_profile_runtime_secrets(&id);
                    (reader, id, result)
                });
                cx.spawn(async move |weak, cx| {
                    let (reader, id, result) = secrets.await;
                    let _ = weak.update(cx, |this, cx| {
                        if !this.accepts_launch(epoch, cx)
                            || reader
                                .get_standalone_sftp_profile(&id)
                                .map(|p| p.updated_at)
                                != this
                                    .connection_store
                                    .get_standalone_sftp_profile(&id)
                                    .map(|p| p.updated_at)
                        {
                            return;
                        }
                        let open = result
                            .map_err(|error| error.to_string())
                            .and_then(|secrets| {
                                this.connections.flow.update(cx, |flow, _| {
                                    flow.finish_saved_sftp_open(
                                        &this.connection_store,
                                        this.settings_store.settings(),
                                        &id,
                                        ticket,
                                        secrets,
                                        &this.i18n,
                                    )
                                })
                            });
                        this.apply_sftp_open(&id, open, cx)
                    });
                })
                .detach();
            }
            Ok(None) => {}
            Err(error) => self.set_connection_status(Some(error), cx),
            Ok(Some(SavedSftpOpen::Existing {
                title,
                primary: (id, path),
                secondary,
            })) => {
                if let Some((secondary, secondary_path)) = secondary {
                    self.open_standalone_sftp_pair_tab_surface(
                        id,
                        secondary,
                        title,
                        path,
                        secondary_path,
                        cx,
                    );
                } else {
                    self.open_standalone_sftp_tab_surface(id, title, path, cx);
                }
            }
            Ok(Some(SavedSftpOpen::Preflight((config, title, intent)))) => {
                self.set_connection_status(Some(self.i18n.t("ssh.form.checking_host_key")), cx);
                self.start_ssh_preflight(config, title, intent, cx);
                cx.notify();
            }
        }
    }

    pub(in crate::workspace) fn open_saved_mosh_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_mosh_profile_for_connection(id, None, window, cx);
    }

    pub(in crate::workspace) fn open_saved_mosh_profile_for_connection(
        &mut self,
        id: &str,
        attempt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_transport(Transport::Mosh, id, attempt, None, window, cx);
    }
    pub(in crate::workspace) fn open_saved_et_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_et_profile_for_connection(id, None, window, cx);
    }

    pub(in crate::workspace) fn open_saved_et_profile_for_connection(
        &mut self,
        id: &str,
        attempt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_transport(Transport::Et, id, attempt, None, window, cx);
    }

    pub(in crate::workspace) fn open_saved_et_profile_for_connection_with_term(
        &mut self,
        id: &str,
        attempt: Option<String>,
        term_override: Option<Option<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_saved_transport(Transport::Et, id, attempt, term_override, window, cx);
    }

    fn open_saved_transport(
        &mut self,
        transport: Transport,
        id: &str,
        attempt: Option<String>,
        term_override: Option<Option<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reader = self.connection_store.launch_reader(match &transport {
            Transport::Mosh => LaunchProfile::Mosh(id),
            Transport::Et => LaunchProfile::Et(id),
        });
        let key = id.to_owned();
        let epoch = self.app_lock.lock_enter_gen;
        let load = cx.background_executor().spawn(async move {
            use desktop_flow::TransportSecrets;
            let (updated, secrets) = match transport {
                Transport::Mosh => (
                    reader.get_mosh_profile(&key).map(|p| p.updated_at),
                    TransportSecrets::Mosh(reader.load_mosh_profile_runtime_secrets(&key)),
                ),
                Transport::Et => (
                    reader.get_et_profile(&key).map(|p| p.updated_at),
                    TransportSecrets::Et(reader.load_et_profile_runtime_secrets(&key)),
                ),
            };
            (key, updated, secrets)
        });
        let owner = attempt.clone();
        let task = cx.spawn_in(window, async move |weak, cx| {
            let (key, updated, transport) = load.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                let id = key.as_str();
                let now = match &transport {
                    desktop_flow::TransportSecrets::Mosh(_) => this
                        .connection_store
                        .get_mosh_profile(id)
                        .map(|p| p.updated_at),
                    desktop_flow::TransportSecrets::Et(_) => this
                        .connection_store
                        .get_et_profile(id)
                        .map(|p| p.updated_at),
                };
                if !this.accepts_launch(epoch, cx) || updated != now {
                    if let Some(id) = attempt.as_deref() {
                        this.standalone_connections.cancel_attempt(id);
                    }
                    return;
                }
                if attempt
                    .as_ref()
                    .is_some_and(|id| !this.standalone_connections.is_connecting_attempt(id))
                {
                    return;
                }
                match desktop_flow::saved_terminal(
                    transport,
                    &this.connection_store,
                    &mut this.standalone_connections,
                    id,
                    attempt,
                    &this.i18n,
                ) {
                    ProfileOpen::Connect((config, title, mut intent)) => {
                        if let (Some(override_term), SshConnectionIntent::Et(options)) =
                            (term_override, &mut intent)
                        {
                            options.terminal.term_type = override_term;
                        }
                        this.set_connection_status(
                            Some(this.i18n.t("ssh.form.checking_host_key")),
                            cx,
                        );
                        this.start_ssh_preflight(config, title, intent, cx);
                        cx.notify();
                    }
                    ProfileOpen::Missing => {}
                    ProfileOpen::UnavailableCredential => {
                        this.report_saved_next_hop_error("settings_view.ssh_login.unavailable", cx)
                    }
                    ProfileOpen::Invalid(message) => this.set_connection_status(Some(message), cx),
                    ProfileOpen::Draft(draft) => {
                        this.open_new_connection_form(window, cx);
                        this.connections
                            .flow
                            .update(cx, |flow, cx| flow.replace_form(draft, cx));
                    }
                }
            });
        });
        self.standalone_connections
            .track_start(owner.as_deref(), task);
    }
    pub(in crate::workspace) fn start_ssh_preflight(
        &mut self,
        config: SshConfig,
        title: String,
        mut intent: SshConnectionIntent,
        cx: &App,
    ) {
        self.standalone_connections
            .register_preflight(&config, &title, &mut intent);
        self.dispatch_ssh_preflight(config, title, intent, cx);
    }

    pub(in crate::workspace) fn dispatch_ssh_preflight(
        &self,
        config: SshConfig,
        title: String,
        intent: SshConnectionIntent,
        cx: &App,
    ) {
        let missing = self
            .missing_terminal_transport_plugin(&intent, cx)
            .map(|(id, name)| self.plugin_requirement_message(id, name, cx));
        self.connections.send_preflight(
            self.forwarding_runtime.handle().clone(),
            intent
                .standalone_attempt()
                .and_then(|id| self.standalone_connections.preflight_cancellation(id)),
            config,
            title,
            intent,
            missing,
            &self.connection_store,
            &self.i18n,
            cx,
        );
    }
}
