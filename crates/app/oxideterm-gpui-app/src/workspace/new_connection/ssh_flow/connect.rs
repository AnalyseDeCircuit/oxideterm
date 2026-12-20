// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::VecDeque;

use super::*;
use crate::workspace::new_connection::BleConnectionWorkerResult;
use crate::workspace::tabs::SshOpenPreflight;
use gpui::AppContext;

impl WorkspaceApp {
    pub(in crate::workspace) fn ssh_worker_sender(
        &self,
        cx: &App,
    ) -> ActiveDeliverySender<SshConnectionWorkerResult> {
        self.connections.flow.read(cx).ssh_worker_sender()
    }

    pub(in crate::workspace) fn apply_connection_flow_worker_delivery(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Secret-bearing worker results stay in ConnectionFlowEntity until the
        // registry supplies a live native window for their root adapter.
        let ssh_results = self.connections.flow.update(cx, |connection_flow, _cx| {
            connection_flow.take_worker_results()
        });
        self.apply_ssh_worker_results(ssh_results, window, cx);

        let ble_results = self.connections.flow.update(cx, |connection_flow, _cx| {
            connection_flow.take_ble_worker_results()
        });
        self.apply_ble_worker_results(ble_results, window, cx);
    }

    pub(super) fn apply_ble_worker_results(
        &mut self,
        results: VecDeque<BleConnectionWorkerResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Delivery polls also run with nothing drained; skip the repaint in
        // that case. Worker results mutate standalone records (bind/mark/
        // cancel), and the sidebar only refreshes when the workspace entity
        // notifies.
        if results.is_empty() {
            return;
        }
        for result in results {
            self.handle_ble_worker_result(result, window, cx);
        }
        cx.notify();
    }

    fn apply_ssh_worker_results(
        &mut self,
        results: VecDeque<SshConnectionWorkerResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for result in results {
            if let SshConnectionWorkerResult::Preflight { config, status, .. } = &result
                && let Some(origin) = &config.discovery_origin
            {
                // A late host-key response must never replace a newer user's prompt.
                if !origin.can_handshake() {
                    continue;
                }
                if let Some(op) = self
                    .public_mcp
                    .discovery_open_for_instance(&origin.instance_id)
                {
                    if op.is_finished() {
                        continue;
                    }
                    if matches!(
                        status,
                        HostKeyStatus::Unknown { .. } | HostKeyStatus::Changed { .. }
                    ) && self.public_discovery_prompt_busy(window, Some(&origin.instance_id), cx)
                    {
                        op.fail("The workspace is busy with another prompt");
                        continue;
                    }
                    if matches!(status, HostKeyStatus::Error { .. }) {
                        op.fail("The discovery SSH host key could not be verified");
                        continue;
                    }
                }
            }
            let discovery_prompt = match &result {
                SshConnectionWorkerResult::KeyboardInteractivePrompt {
                    discovery_instance, ..
                }
                | SshConnectionWorkerResult::SecurityKeyPrompt {
                    discovery_instance, ..
                }
                | SshConnectionWorkerResult::PasswordPrompt {
                    discovery_instance, ..
                } => discovery_instance.clone(),
                _ => None,
            };
            if let Some(instance) = &discovery_prompt {
                // A late challenge carries its original operation identity even after revocation.
                let Some(op) = self.public_mcp.discovery_open_for_instance(instance) else {
                    continue;
                };
                if op.is_finished() || !op.target.is_current() {
                    continue;
                }
                if self.public_discovery_prompt_busy(window, Some(instance), cx) {
                    op.fail("The workspace is busy with another prompt");
                    continue;
                }
                op.set_stage("waiting_for_user");
            }
            let request = self.connections.flow.update(cx, |flow, cx| {
                flow.apply_ssh_worker_result(result, &self.i18n, cx)
            });
            if let Some(request) = request {
                self.dispatch_connections_request(request, Some(window), cx);
                if let Some(instance) = discovery_prompt {
                    self.connections.flow.update(cx, |flow, _| {
                        flow.set_keyboard_interactive_discovery_instance(instance);
                    });
                }
            }
        }
    }

    pub(in crate::workspace::new_connection) fn adopt_connected_sftp(
        &mut self,
        sftp: oxideterm_gpui_connections::views::SftpConnected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut adopt = |endpoint: oxideterm_gpui_connections::views::SftpConnectedEndpoint| {
            self.standalone_sftp_sessions.insert(
                endpoint.id.clone(),
                crate::workspace::sftp::StandaloneSftpRuntime {
                    connection_id: endpoint.handle.connection_id().to_string(),
                    consumer: endpoint.consumer,
                    handle: endpoint.handle,
                    title: sftp.title.clone(),
                },
            );
            (endpoint.id, endpoint.path)
        };
        let (primary, primary_path) = adopt(sftp.primary);
        let secondary = sftp.secondary.map(adopt);
        let open_in_console = sftp
            .saved_profile_id
            .as_deref()
            .is_some_and(|id| self.pending_sftp_console_standalone_profiles.remove(id))
            || self
                .pending_sftp_console_standalone_profiles
                .remove(&primary);
        if let Some(profile_id) = sftp.saved_profile_id {
            let _ = self
                .connection_store
                .mark_standalone_sftp_profile_used(&profile_id);
        }
        self.set_connection_status(None, cx);
        if open_in_console && secondary.is_none() {
            self.open_sftp_console_for_standalone(primary, sftp.title, primary_path, window, cx);
            return;
        }
        if let Some((secondary, secondary_path)) = secondary {
            self.open_standalone_sftp_pair_tab_surface(
                primary,
                secondary,
                sftp.title,
                primary_path,
                secondary_path,
                cx,
            );
        } else {
            self.open_standalone_sftp_tab_surface(primary, sftp.title, primary_path, cx);
        }
    }

    pub(in crate::workspace::new_connection) fn set_connection_status(
        &self,
        message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.connections
            .session_manager
            .update(cx, |manager, cx| manager.set_status(message, cx));
    }

    pub(super) fn start_proxy_session_tree_connect(
        &mut self,
        mut config: SshConfig,
        title: String,
        mut intent: SshConnectionIntent,
        save: Option<SaveConnectionWithSftpPolicy>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !config.pre_connect_completed
            && let Some(command) = config.pre_connect_command.clone()
        {
            let window_handle = window.window_handle();
            let i18n = self.i18n.clone();
            let attempt = intent.preflight_attempt_id().map(str::to_owned);
            let (gate, window_close) = self.spawn_window_pre_connect(command, window, cx);
            cx.spawn(async move |workspace, cx| {
                let _window_close = window_close;
                let result = gate.await;
                // Retire ownership even when the window closed while the gate was running.
                let Ok(true) =
                    workspace.update(cx, |this, cx| this.claim_proxy_preflight(&mut intent, cx))
                else {
                    return;
                };
                let Ok(result) = result else {
                    if let Some(id) = attempt {
                        let _ = workspace
                            .update(cx, |this, cx| this.finish_ssh_preflight_card(&id, None, cx));
                    }
                    return;
                };
                let failure = result.err();
                let delivery = cx.update_window(window_handle, |_, window, cx| {
                    let _ = workspace.update(cx, |this, cx| {
                        if let Some(failure) = failure {
                            let message = oxideterm_terminal::pre_connect_failure_message(
                                Some(&i18n),
                                failure,
                            );
                            this.fail_proxy_preflight(attempt.as_deref(), message, cx);
                            return;
                        }
                        config.pre_connect_completed = true;
                        this.start_proxy_session_tree_connect_after_gate(
                            config, title, intent, save, window, cx,
                        );
                    });
                });
                if delivery.is_err()
                    && let Some(id) = attempt
                {
                    let _ = workspace
                        .update(cx, |this, cx| this.finish_ssh_preflight_card(&id, None, cx));
                }
            })
            .detach();
            return;
        }
        if self.claim_proxy_preflight(&mut intent, cx) {
            self.start_proxy_session_tree_connect_after_gate(
                config, title, intent, save, window, cx,
            );
        }
    }

    fn claim_proxy_preflight(
        &mut self,
        intent: &mut SshConnectionIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Err(id) = self
            .connections
            .flow
            .update(cx, |flow, _| flow.claim_terminal_preflight(intent))
        {
            self.finish_ssh_preflight_card(&id, None, cx);
            return false;
        }
        true
    }

    fn start_proxy_session_tree_connect_after_gate(
        &mut self,
        mut config: SshConfig,
        title: String,
        mut intent: SshConnectionIntent,
        mut save: Option<SaveConnectionWithSftpPolicy>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::proxy_launch::{CHAIN_LOCK_BUSY, ProxyExpansion};
        let attempt = intent.preflight_attempt_id().map(str::to_owned);
        if self
            .connections
            .flow
            .read(cx)
            .has_active_proxy_connect_run()
        {
            return self.fail_proxy_preflight(attempt.as_deref(), CHAIN_LOCK_BUSY.to_owned(), cx);
        }
        // Compare the complete route before prepare takes the upstream proxy.
        if let SshConnectionIntent::ConnectSaved {
            id,
            origin,
            auth_save_target,
            open_sftp_on_connect,
            ..
        } = &mut intent
            && let Some((node_id, node_config)) =
                oxideterm_gpui_ssh_runtime::nodes::prepare_saved_proxy_reuse(
                    &mut self.saved_ssh_nodes,
                    &mut self.ssh_nodes,
                    &self.node_router,
                    &self.connection_store,
                    id,
                    &config,
                    &title,
                )
        {
            self.associate_existing_node_with_saved_connection(&node_id, id);
            self.sync_saved_ssh_tools(cx);
            self.arm_saved_auth_save(&node_id, auth_save_target.take());
            let open_sftp = self.resolve_open_sftp_on_connect(Some(id), *open_sftp_on_connect);
            let (id, origin) = (id.clone(), *origin);
            // An exited terminal still has a tab. Offline routes must pass the
            // existing per-hop host-key checks before restoring its shell.
            if !self.node_is_ready_for_terminal(&node_id)
                && self.start_existing_session_tree_connect(
                    node_id.clone(),
                    title.clone(),
                    intent,
                    &mut save,
                    window,
                    cx,
                )
            {
                return;
            }
            self.connections.finish_verified_saved_form(cx);
            let result = self.queue_ssh_terminal_tab_for_node_with_mark_used(
                origin,
                node_id,
                SshOpenPreflight::Verified(attempt.as_deref()),
                config.post_connect_command.take(),
                node_config,
                title,
                Some(id.clone()),
                Some(id),
                save,
                open_sftp,
                window,
                cx,
            );
            self.finish_verified_launch(attempt, result, false, cx);
            return;
        }
        let request = ProxyExpansion::prepare(&mut config, title, intent, save);
        let expansion = match self.expand_ssh_connection_tree(
            request.saved_connection_id(),
            config,
            request.title().to_owned(),
        ) {
            Ok(expansion) => expansion,
            Err(error) => {
                return self.fail_proxy_preflight(attempt.as_deref(), error.to_string(), cx);
            }
        };
        let result = self.connections.flow.update(cx, |flow, cx| {
            flow.stage_proxy_expansion(request, &expansion, cx)
        });
        match result {
            Ok(consent) => self.arm_saved_auth_save(&expansion.target_node_id, consent),
            Err(error) => return self.fail_proxy_preflight(attempt.as_deref(), error, cx),
        }
        self.continue_active_proxy_session_tree_connect(window, cx);
    }

    pub(in crate::workspace) fn start_existing_session_tree_connect(
        &mut self,
        target: NodeId,
        title: String,
        intent: SshConnectionIntent,
        save: &mut Option<SaveConnectionWithSftpPolicy>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let runtime = self.workspace_runtime.read(cx);
        let chain_locked = runtime.has_active_connection_chain();
        let node_locks = runtime.connecting_node_locks().clone();
        let attempt = intent.preflight_attempt_id().map(str::to_owned);
        let result = self.connections.flow.update(cx, |flow, cx| {
            flow.stage_existing_proxy_chain(
                &self.node_router,
                target,
                title,
                intent,
                save,
                chain_locked,
                |nodes| nodes.iter().any(|node| node_locks.contains(node)),
                |id| {
                    self.ssh_nodes.get(id).map(|node| {
                        NativeSessionTreeConnectEndpoint::new(
                            node.endpoint.host.clone(),
                            node.endpoint.port,
                        )
                    })
                },
                cx,
            )
        });
        match result {
            Ok(false) => false,
            Ok(true) => {
                self.sync_session_retention(cx);
                self.continue_active_proxy_session_tree_connect(window, cx);
                true
            }
            Err(error) => {
                self.fail_proxy_preflight(attempt.as_deref(), error, cx);
                true
            }
        }
    }

    pub(in crate::workspace) fn continue_active_proxy_session_tree_connect(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (previous, request) = self.connections.flow.update(cx, |flow, cx| {
            let previous = flow.active_proxy_step().map(|(_, id)| id);
            let request = flow.next_proxy_chain_request(
                &self.node_router,
                &self.connection_store,
                &self.i18n,
                cx,
            );
            (previous, request)
        });
        let flow = self.connections.flow.read(cx);
        let step = flow.active_proxy_step();
        // A hop can become ready independently while its host key is being checked.
        let retired = previous.filter(|old| step.as_ref().is_none_or(|(_, id)| id != old));
        if let Some((step, attempt_id)) = step
            && (!step.can_connect_without_preflight() || step.has_accepted_host_key())
            && let Some(node) = self.ssh_nodes.get(&step.node_id)
        {
            let mut event = oxideterm_gpui_connections::preflight::terminal_preflight_event(
                flow.active_proxy_preflight_target()
                    .unwrap_or_else(|| step.node_id.clone()),
                attempt_id,
                node.title.clone(),
                format!("{}@{}:{}", node.endpoint.username, step.host, step.port),
                self.i18n.t(if step.has_accepted_host_key() {
                    "connections.trace.stage.preparing"
                } else {
                    "ssh.form.checking_host_key"
                }),
            );
            if let Some((index, total)) = flow.active_proxy_position() {
                event.step_index = Some(index);
                event.total_steps = Some(total);
            }
            self.apply_workspace_runtime_connection_trace_event(event, cx);
        }
        if let Some(id) = retired {
            self.finish_ssh_preflight_card(&id, None, cx);
        }
        if let Some(request) = request {
            self.dispatch_connections_request(request, Some(window), cx);
        }
    }

    pub(in crate::workspace::new_connection) fn finish_proxy_session_tree_connect(
        &mut self,
        plan: NativeSessionTreeConnectPlan,
        terminal: Option<oxideterm_gpui_connections::proxy_launch::ReadyProxyTerminal>,
        report: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.release_proxy_session_tree_locks(&plan, cx);
        if let Some(report) = report {
            self.sync_session_retention(cx);
            return self.report_proxy_session_tree_error(report, cx);
        }
        let Some(terminal) = terminal else {
            self.sync_session_retention(cx);
            return;
        };
        let global = self.settings_store.settings().sftp.auto_open_on_connect;
        let open_sftp = self.node_allows_sftp(&terminal.node_id)
            && (terminal.force_open_sftp
                || terminal.options.as_ref().map_or(global, |options| {
                    options.resolves_open_sftp_on_connect(global)
                }));
        if let Some(options) = terminal.options
            && let Some(node) = self.ssh_nodes.get_mut(&terminal.node_id)
        {
            node.terminal_options = options.terminal;
            node.dedicated_new_terminal_connection = options.dedicated_new_terminal_connection;
            node.ssh_channel_strategy = options.ssh_channel_strategy;
        }
        if terminal.saved_id.is_some() {
            self.set_connection_status(None, cx);
        }
        let post_connect_command = if plan.cleanup_root_node_id().is_none() {
            self.ssh_node_post_connect_command(&terminal.node_id)
        } else {
            terminal.config.post_connect_command.clone()
        };
        let _ = self.queue_ssh_terminal_tab_for_node_with_mark_used(
            terminal.origin,
            terminal.node_id,
            SshOpenPreflight::Verified(None),
            post_connect_command,
            terminal.config,
            terminal.title,
            terminal.saved_id.clone(),
            terminal.saved_id,
            terminal.save_after_open,
            open_sftp,
            window,
            cx,
        );
        self.sync_session_retention(cx);
    }

    pub(in crate::workspace) fn active_proxy_connect_waits_for_node(
        &self,
        node_id: &NodeId,
        cx: &App,
    ) -> bool {
        self.connections
            .flow
            .read(cx)
            .active_proxy_connect_waits_for_node(node_id)
    }

    pub(in crate::workspace) fn advance_active_proxy_connect_after_node_connected(
        &mut self,
        node_id: &NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let advanced = self.connections.flow.update(cx, |connection_flow, cx| {
            connection_flow.advance_active_proxy_connect_after_node_connected(node_id, cx)
        });
        if !advanced {
            return;
        }
        self.continue_active_proxy_session_tree_connect(window, cx);
    }

    pub(in crate::workspace) fn fail_active_proxy_connect_for_node(
        &mut self,
        node_id: &NodeId,
        error: String,
        cx: &mut Context<Self>,
    ) {
        if self.active_proxy_connect_waits_for_node(node_id, cx) {
            self.cancel_active_proxy_connect_run(cx);
            self.report_proxy_session_tree_error(error, cx);
        }
    }

    pub(in crate::workspace) fn accept_active_proxy_connect_host_key(
        &mut self,
        persist: bool,
        fingerprint: String,
        replacement: Option<oxideterm_ssh::HostKeyReplacement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.connections.flow.update(cx, |connection_flow, cx| {
            connection_flow.accept_active_proxy_connect_host_key(
                persist,
                fingerprint,
                replacement,
                cx,
            )
        });
        if let Err(error) = result {
            self.report_proxy_session_tree_error(error, cx);
            return;
        }
        self.continue_active_proxy_session_tree_connect(window, cx);
    }

    pub(in crate::workspace) fn cancel_proxy_connect_for_nodes(
        &mut self,
        nodes: &[NodeId],
        cx: &mut Context<Self>,
    ) {
        if nodes
            .iter()
            .any(|id| self.active_proxy_connect_waits_for_node(id, cx))
        {
            self.cancel_active_proxy_connect_run(cx);
            self.set_connection_status(None, cx);
        }
    }

    pub(in crate::workspace) fn cancel_active_proxy_connect_run(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.connections.flow.update(cx, |connection_flow, cx| {
            connection_flow.take_active_proxy_connect_run(cx)
        }) else {
            return;
        };
        self.cleanup_proxy_session_tree_run(&run, cx);
    }

    pub(in crate::workspace) fn cleanup_cancelled_proxy_connect_runs(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let runs = self.connections.flow.update(cx, |connection_flow, _cx| {
            connection_flow.take_cancelled_proxy_connect_runs()
        });
        for run in runs {
            self.cleanup_proxy_session_tree_run(&run, cx);
        }
    }

    pub(super) fn cleanup_proxy_session_tree_run(
        &mut self,
        run: &NativeProxyConnectRun,
        cx: &mut Context<Self>,
    ) {
        self.finish_ssh_preflight_card(&run.current_attempt_id(), None, cx);
        self.cleanup_proxy_session_tree_plan(&run.plan, cx);
    }

    pub(super) fn cleanup_proxy_session_tree_plan(
        &mut self,
        plan: &NativeSessionTreeConnectPlan,
        cx: &mut Context<Self>,
    ) {
        self.release_proxy_session_tree_locks(plan, cx);
        if let Some(cleanup_root) = plan.cleanup_root_node_id() {
            self.cleanup_temporary_session_tree_node(&cleanup_root, cx);
            self.persist_session_tree_snapshot();
        }
        self.sync_session_retention(cx);
    }

    pub(super) fn release_proxy_session_tree_locks(
        &mut self,
        plan: &NativeSessionTreeConnectPlan,
        cx: &mut Context<Self>,
    ) {
        self.workspace_runtime.update(cx, |runtime, _cx| {
            for step in &plan.steps {
                runtime.unlock_connecting_node(&step.node_id);
            }
        });
    }

    fn fail_proxy_preflight(
        &mut self,
        attempt: Option<&str>,
        error: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = attempt {
            self.finish_ssh_preflight_card(id, Some(&error), cx);
        }
        self.report_proxy_session_tree_error(error, cx);
    }

    pub(in crate::workspace::new_connection) fn report_proxy_session_tree_error(
        &mut self,
        error: String,
        cx: &mut Context<Self>,
    ) {
        self.connections.report_connection_error(error, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn start_ssh_test_flow(
        &mut self,
        mut config: SshConfig,
        title: String,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::preflight::SshTestRoute;
        match self
            .connections
            .prepare_ssh_test_route(&mut config, &self.i18n, cx)
        {
            SshTestRoute::Direct => self.start_ssh_test(config, cx),
            SshTestRoute::HostKeyPreflight => {
                self.start_ssh_preflight(config, title, SshConnectionIntent::Test, cx);
                cx.notify();
            }
        }
    }

    pub(in crate::workspace) fn continue_verified_ssh_flow(
        &mut self,
        config: SshConfig,
        title: String,
        intent: SshConnectionIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            SshConnectionIntent::ConnectTemporary => {
                self.connections
                    .flow
                    .update(cx, |flow, cx| flow.clear_host_key_challenge(cx));
                if let Err(error) = self.connect_verified_temporary_ssh(config, title, cx) {
                    self.connections.session_manager.update(cx, |manager, cx| {
                        manager.set_status(Some(error.to_string()), cx);
                    });
                }
            }
            SshConnectionIntent::Connect(mut connection_options) => {
                if config.discovery_origin.is_some() {
                    self.set_connection_status(None, cx);
                }
                let attempt = connection_options.preflight_attempt_id.take();
                let discovery = config.discovery_origin.is_some();
                let result = self.open_verified_manual_ssh(
                    config,
                    title,
                    connection_options,
                    attempt.as_deref(),
                    window,
                    cx,
                );
                self.finish_verified_launch(attempt, result, discovery, cx);
            }
            SshConnectionIntent::ConnectSaved {
                preflight_attempt_id,
                origin,
                id,
                auth_save_target,
                open_sftp_on_connect,
            } => {
                self.connections.finish_verified_saved_form(cx);
                let result = self.open_or_create_saved_ssh_terminal_tab(
                    id,
                    origin,
                    config,
                    title,
                    auth_save_target,
                    open_sftp_on_connect,
                    preflight_attempt_id.as_deref(),
                    window,
                    cx,
                );
                self.finish_verified_launch(preflight_attempt_id, result, false, cx);
            }
            SshConnectionIntent::Mosh(options) => {
                let Some(executable) = self.plugin_entity.read(cx).mosh_executable() else {
                    let message =
                        self.plugin_requirement_message("com.oxideterm.terminal.mosh", "Mosh", cx);
                    self.show_required_plugin_notice("com.oxideterm.terminal.mosh", "Mosh", cx);
                    self.fail_standalone_terminal_open(
                        &SshConnectionIntent::Mosh(options),
                        message.clone(),
                    );
                    self.connections
                        .session_manager
                        .update(cx, |manager, cx| manager.set_status(Some(message), cx));
                    return;
                };
                let public_mcp_open_token = options.public_mcp_open_token.clone();
                let runtime_connection_attempt_id = options.runtime_connection_attempt_id.clone();
                if runtime_connection_attempt_id
                    .as_deref()
                    .is_some_and(|attempt_id| {
                        !self
                            .standalone_connections
                            .is_connecting_attempt(attempt_id)
                    })
                {
                    // The logical connection was cancelled while host-key work was pending.
                    return;
                }
                if public_mcp_open_token.as_deref().is_some_and(|token| {
                    self.cancel_public_mcp_terminal_open_if_request_ended(token)
                }) {
                    if let Some(attempt_id) = runtime_connection_attempt_id.as_deref() {
                        self.standalone_connections.remove_attempt(attempt_id);
                    }
                    return;
                }
                self.connections.finish_verified_saved_form(cx);

                let origin = options.origin;
                let launch = options.into_verified_terminal(config);
                let bootstrap_context = MoshBootstrapContext {
                    registry: self.ssh_registry.clone(),
                    prompt_handler: Some(
                        self.workspace_runtime.read(cx).native_ssh_prompt_handler(),
                    ),
                    managed_key_resolver: Some(managed_key_resolver_from_store(
                        &self.connection_store,
                    )),
                };
                let terminal_config = MoshTerminalConfig {
                    executable,
                    plugin_sessions: self.mosh_plugin_sessions.clone(),
                    title: title.clone(),
                    bootstrap: launch.bootstrap,
                    bootstrap_context,
                    prediction: launch.prediction,
                    task_runtime: self.workspace_runtime.read(cx).task_runtime(),
                };
                let Some(runtime_connection_attempt_id) = runtime_connection_attempt_id else {
                    return;
                };
                match self.create_mosh_terminal_tab_for_connection(
                    terminal_config,
                    launch.terminal,
                    title,
                    runtime_connection_attempt_id.clone(),
                    window,
                    cx,
                ) {
                    Ok(session_id) => {
                        if origin == crate::workspace::TerminalLaunchOrigin::Manual
                            && public_mcp_open_token.is_none()
                        {
                            self.mark_manual_terminal_created(session_id, cx);
                        }
                        if let Some(saved_profile_id) = launch.saved_profile_id {
                            self.register_terminal_saved_connection(
                                session_id,
                                oxideterm_terminal_triggers::SavedConnectionKind::Mosh,
                                saved_profile_id.clone(),
                                cx,
                            );
                            let _ = self
                                .connection_store
                                .mark_mosh_profile_used(&saved_profile_id);
                        }
                        if let Some(token) = public_mcp_open_token {
                            self.complete_public_mcp_standalone_terminal_open(
                                token,
                                "mosh",
                                Ok(session_id),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        self.standalone_connections
                            .mark_attempt_error(&runtime_connection_attempt_id);
                        let error = error.to_string();
                        if let Some(token) = public_mcp_open_token {
                            self.complete_public_mcp_standalone_terminal_open(
                                token,
                                "mosh",
                                Err(error.clone()),
                                cx,
                            );
                        }
                        self.connections
                            .session_manager
                            .update(cx, |session_manager, cx| {
                                session_manager.set_status(Some(error), cx);
                            });
                    }
                }
            }
            SshConnectionIntent::Et(options) => {
                let Some(attempt) = options.runtime_connection_attempt_id.as_deref() else {
                    self.fail_standalone_terminal_open(
                        &SshConnectionIntent::Et(options),
                        "The Eternal Terminal connection attempt is unavailable",
                    );
                    return;
                };
                if !self.standalone_connections.is_connecting_attempt(attempt) {
                    self.fail_standalone_terminal_open(
                        &SshConnectionIntent::Et(options),
                        "The Eternal Terminal connection attempt was cancelled",
                    );
                    return;
                }
                if options
                    .public_mcp_open_token
                    .as_deref()
                    .is_some_and(|token| {
                        self.cancel_public_mcp_terminal_open_if_request_ended(token)
                    })
                {
                    self.standalone_connections.remove_attempt(attempt);
                    cx.notify();
                    return;
                }
                let Some(executable) = self.plugin_entity.read(cx).et_executable() else {
                    let message = self.plugin_requirement_message(
                        "com.oxideterm.terminal.et",
                        "Eternal Terminal",
                        cx,
                    );
                    self.show_required_plugin_notice(
                        "com.oxideterm.terminal.et",
                        "Eternal Terminal",
                        cx,
                    );
                    self.fail_standalone_terminal_open(
                        &SshConnectionIntent::Et(options),
                        message.clone(),
                    );
                    self.connections
                        .session_manager
                        .update(cx, |manager, cx| manager.set_status(Some(message), cx));
                    cx.notify();
                    return;
                };
                let attempt = attempt.to_owned();
                self.connections.finish_verified_saved_form(cx);

                let origin = options.origin;
                let launch = options.into_verified_terminal(config);
                let bootstrap_context = EtBootstrapContext {
                    registry: self.ssh_registry.clone(),
                    prompt_handler: Some(
                        self.workspace_runtime.read(cx).native_ssh_prompt_handler(),
                    ),
                    managed_key_resolver: Some(managed_key_resolver_from_store(
                        &self.connection_store,
                    )),
                };
                let terminal_config = EtTerminalConfig {
                    executable,
                    plugin_sessions: self.et_plugin_sessions.clone(),
                    title: title.clone(),
                    bootstrap: launch.bootstrap,
                    bootstrap_context,
                    disconnect_timeout_secs: launch.disconnect_timeout_secs,
                    tunnels: launch.tunnels,
                    reverse_tunnels: launch.reverse_tunnels,
                    env: Default::default(),
                    post_connect_command: launch.post_connect_command,
                    default_project_directory: launch.default_project_directory,
                    task_runtime: self.workspace_runtime.read(cx).task_runtime(),
                };
                match self.create_et_terminal_tab_for_connection(
                    terminal_config,
                    launch.terminal,
                    title,
                    &attempt,
                    window,
                    cx,
                ) {
                    Ok(session_id) => {
                        if origin == crate::workspace::TerminalLaunchOrigin::Manual
                            && launch.public_mcp_open_token.is_none()
                        {
                            self.mark_manual_terminal_created(session_id, cx);
                        }
                        if let Some(saved_profile_id) = launch.saved_profile_id {
                            self.register_terminal_saved_connection(
                                session_id,
                                oxideterm_terminal_triggers::SavedConnectionKind::Et,
                                saved_profile_id.clone(),
                                cx,
                            );
                            let _ = self
                                .connection_store
                                .mark_et_profile_used(&saved_profile_id);
                        }
                        if let Some(token) = launch.public_mcp_open_token {
                            self.complete_public_mcp_standalone_terminal_open(
                                token,
                                "et",
                                Ok(session_id),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        self.standalone_connections.mark_attempt_error(&attempt);
                        let error = error.to_string();
                        if let Some(token) = launch.public_mcp_open_token {
                            self.complete_public_mcp_standalone_terminal_open(
                                token,
                                "et",
                                Err(error.clone()),
                                cx,
                            );
                        }
                        self.connections
                            .session_manager
                            .update(cx, |session_manager, cx| {
                                session_manager.set_status(Some(error), cx);
                            });
                    }
                }
            }
            intent @ (SshConnectionIntent::StandaloneSftp { .. }
            | SshConnectionIntent::StandaloneSftpSecondary { .. }) => {
                let surface = self.connections.flow.update(cx, |flow, cx| {
                    flow.open_verified_sftp(
                        config,
                        title,
                        intent,
                        |id| self.standalone_sftp_sessions.contains_key(id),
                        &self.connection_store,
                        self.ssh_registry.clone(),
                        self.forwarding_runtime.as_ref(),
                        &self.i18n,
                        cx,
                    )
                });
                if let Some(surface) = surface {
                    self.open_standalone_sftp_tab_surface(
                        surface.endpoint_id,
                        surface.title,
                        surface.path,
                        cx,
                    );
                }
            }
            SshConnectionIntent::DrillDown {
                parent_id,
                saved_prefix_count,
                saved_connection_id,
                terminal_options,
            } => {
                self.connections.flow.update(cx, |connection_flow, cx| {
                    connection_flow.clear_host_key_challenge(cx);
                });
                if !self.node_allows_drill_down(&parent_id) {
                    return;
                }
                let mut config = config;
                if let Some(profile) = saved_connection_id
                    .as_deref()
                    .and_then(|id| self.connection_store.get(id))
                {
                    config.ssh_tools = profile.options.ssh_tools;
                }
                let child_id = match self.node_router.drill_down_node(
                    parent_id.clone(),
                    config.clone(),
                    saved_connection_id.clone(),
                    saved_prefix_count,
                ) {
                    Ok(child_id) => child_id,
                    Err(error) => {
                        self.report_proxy_session_tree_error(error.to_string(), cx);
                        return;
                    }
                };
                let mut child_node = crate::workspace::WorkspaceSshNode::new(
                    saved_connection_id.clone(),
                    &config,
                    title,
                    Vec::new(),
                    NodeReadiness::Connecting,
                );
                child_node.terminal_options = terminal_options.terminal;
                child_node.dedicated_new_terminal_connection =
                    terminal_options.dedicated_new_terminal_connection;
                child_node.ssh_channel_strategy = terminal_options.ssh_channel_strategy;
                self.ssh_nodes.insert(child_id.clone(), child_node);
                if let Some(saved_connection_id) = saved_connection_id {
                    self.saved_ssh_nodes
                        .insert(saved_connection_id, child_id.clone());
                }
                self.expanded_ssh_nodes.insert(parent_id);
                self.expanded_ssh_nodes.insert(child_id.clone());
                self.active_ssh_node_id = Some(child_id.clone());
                self.connections.finish_drill_down_form(&self.i18n, cx);
                self.ensure_node_connection_started(&child_id, cx);
                self.persist_session_tree_snapshot();
            }
            SshConnectionIntent::Test => self.start_ssh_test(config, cx),
            SshConnectionIntent::TestStandaloneSftp => self.start_standalone_sftp_test(config, cx),
        }
    }

    fn finish_verified_launch(
        &mut self,
        attempt_id: Option<String>,
        result: anyhow::Result<()>,
        discovery: bool,
        cx: &mut Context<Self>,
    ) {
        let message = result.err().map(|error| error.to_string());
        // Reusing an existing terminal or joining a pending transport produces no new node trace.
        if let Some(id) = attempt_id
            && !self.workspace_runtime.read(cx).has_trace_attempt(&id)
        {
            self.finish_ssh_preflight_card(&id, message.as_deref(), cx);
        }
        if let Some(message) = message {
            self.report_ssh_preflight_error(message, discovery, cx);
        }
    }

    fn open_verified_manual_ssh(
        &mut self,
        config: SshConfig,
        title: String,
        options: SshTerminalConnectionOptions,
        preflight: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        use oxideterm_gpui_connections::preflight::VerifiedManualSshRoute;
        let route = self.connections.flow.update(cx, |flow, cx| {
            flow.prepare_verified_manual_terminal(&config, cx)
        });
        if let Some((node, _)) = config
            .discovery_origin
            .as_ref()
            .and_then(|origin| origin.reconnect_from.as_ref())
        {
            let node = NodeId::new(node.clone());
            self.restore_discovery_transport(node, config, cx);
            return Ok(());
        }
        let (node_id, direct_config) = match route {
            VerifiedManualSshRoute::Direct => (
                self.materialize_ssh_root_node(config.clone(), title.clone(), None),
                Some(config),
            ),
            VerifiedManualSshRoute::SessionTree => {
                let expansion = self.expand_ssh_connection_tree(None, config, title.clone())?;
                (expansion.target_node_id, None)
            }
        };
        let open_sftp_on_connect = options.resolves_open_sftp_on_connect(
            self.settings_store.settings().sftp.auto_open_on_connect,
        );
        if let Some(node) = self.ssh_nodes.get_mut(&node_id) {
            node.terminal_options = options.terminal;
            node.dedicated_new_terminal_connection = options.dedicated_new_terminal_connection;
            node.ssh_channel_strategy = options.ssh_channel_strategy;
        }
        let Some(config) = direct_config.or_else(|| {
            self.node_router
                .node_runtime_snapshot(&node_id)
                .map(|snapshot| snapshot.config)
        }) else {
            return Err(anyhow::anyhow!(
                self.i18n.t("ssh.form.runtime_node_missing")
            ));
        };
        let post_connect_command = config.post_connect_command.clone();
        self.queue_ssh_terminal_tab_for_node_with_mark_used(
            options.origin,
            node_id,
            SshOpenPreflight::Verified(preflight),
            post_connect_command,
            config,
            title,
            None,
            None,
            None,
            open_sftp_on_connect,
            window,
            cx,
        )
    }

    fn start_standalone_sftp_test(&mut self, config: SshConfig, cx: &mut Context<Self>) {
        self.connections.flow.update(cx, |flow, cx| {
            flow.start_standalone_sftp_test(
                config,
                &self.connection_store,
                self.ssh_registry.clone(),
                self.forwarding_runtime.as_ref(),
                &self.i18n,
                cx,
            );
        });
    }

    pub(in crate::workspace) fn start_ssh_test(
        &mut self,
        config: SshConfig,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = self.connections.flow.update(cx, |flow, cx| {
            flow.start_connection_test(config, &self.connection_store, &self.i18n, cx)
        }) {
            self.set_connection_status(Some(message), cx);
        }
    }
}
