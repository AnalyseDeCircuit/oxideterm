use gpui::{App, Context};
use oxideterm_gpui_ai::floating_approval::ExternalFloatingApproval;
use oxideterm_public_mcp::{
    ApprovalRef, ApprovalStatus, ClientRef, DomainRequest, PublicToolCall, ToolEnvelope,
};
use oxideterm_public_mcp_host::{
    PublicMcpClientChange, PublicMcpClientEffect, PublicMcpHostEffect,
    PublicMcpPendingTerminalOpen, PublicMcpTerminalRecord, PublicMcpWindowDelivery,
    PublicMcpWindowRequest, finish_serialized,
};

use super::{NodeId, WorkspaceApp};

mod addons;
mod cloud_sync;
mod connections;
pub(in crate::workspace) mod desktops;
mod discovery;
mod quick_commands;
mod terminal_directory;
pub(in crate::workspace) mod terminals;
pub(in crate::workspace) use oxideterm_gpui_public_mcp::PublicMcpWorkspaceBridge;
use oxideterm_gpui_public_mcp::{Delivery, LiveSessions, SessionLookup};
impl SessionLookup for WorkspaceApp {
    fn pane(
        &self,
        id: oxideterm_workspace::TerminalSessionId,
        cx: &App,
    ) -> Option<gpui::Entity<oxideterm_gpui_terminal::TerminalPane>> {
        self.terminal_pane_for_session(id, cx)
    }
    fn desktop(
        &self,
        id: oxideterm_workspace::TabId,
        cx: &App,
    ) -> Option<gpui::Entity<oxideterm_gpui_remote_desktop::RemoteDesktopSessionEntity>> {
        self.remote_desktop_session_entity(id, cx)
    }
}
impl WorkspaceApp {
    fn live_sessions(&self) -> LiveSessions<'_> {
        LiveSessions {
            public_mcp: &self.public_mcp,
            lookup: self,
            forwarding_runtime: &self.forwarding_runtime,
        }
    }
}
pub(in crate::workspace) enum PublicMcpNodeWindowEffect {
    Disconnect(DomainRequest),
}

impl PublicMcpNodeWindowEffect {
    pub(in crate::workspace) fn finish_without_window(self) {
        let Self::Disconnect(request) = self;
        request.finish(ToolEnvelope::failed(
            "A live OxideTerm window is required to disconnect a node",
        ));
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn start_public_mcp_delivery(&mut self, cx: &mut Context<Self>) {
        if !self.public_mcp.is_running() {
            return;
        }
        self.start_public_mcp_delivery_pump(cx);
    }

    pub(in crate::workspace::public_mcp) fn start_public_mcp_delivery_pump(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.weak_entity();
        self.public_mcp
            .start_delivery(self.app_lock.locked, cx, move |delivery, cx| {
                workspace
                    .update(cx, |workspace, cx| match delivery {
                        Delivery::Window(message) => match message {
                            PublicMcpWindowDelivery::Request { request, accepted } => {
                                workspace.handle_public_mcp_request(request, cx);
                                if let Some(accepted) = accepted {
                                    let _ = accepted.send(());
                                }
                            }
                            PublicMcpWindowDelivery::StateChanged => {
                                workspace.settings_workspace.update(cx, |_, cx| cx.notify());
                                cx.notify();
                            }
                        },
                        Delivery::Effect(effect) => match effect {
                            PublicMcpHostEffect::SavedForwardsChanged => {
                                workspace.queue_cloud_sync_dirty_refresh(cx)
                            }
                        },
                    })
                    .is_ok()
            });
    }

    fn public_mcp_settings_visible(&self, cx: &App) -> bool {
        let settings_tab_visible = self.active_surface == super::ActiveSurface::Settings
            && self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == oxideterm_workspace::TabKind::Settings);
        if !settings_tab_visible {
            return false;
        }
        let route = self.settings_workspace.read(cx).route_snapshot();
        route.active_tab == oxideterm_settings_model::SettingsTab::Ai
            && route.ai_page == oxideterm_settings_model::AiSettingsPage::Mcp
    }

    pub(in crate::workspace) fn pending_public_mcp_floating_approvals(
        &self,
        cx: &App,
    ) -> Vec<ExternalFloatingApproval> {
        if self.public_mcp_settings_visible(cx) {
            return Vec::new();
        }
        let clients: std::collections::HashMap<_, _> = self
            .public_mcp
            .clients()
            .into_iter()
            .map(|client| (client.client_ref, client.label))
            .collect();
        let title = self.i18n.t("settings_view.network.approval_notice_title");
        let approve_label = self.i18n.t("settings_view.network.approve_action");
        let reject_label = self.i18n.t("settings_view.network.reject_action");
        self.public_mcp
            .approvals()
            .into_iter()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
            .map(|approval| {
                let source_badge = clients
                    .get(&approval.client_ref)
                    .cloned()
                    .unwrap_or_else(|| approval.client_ref.to_string());
                let target_label = self.public_mcp_target_label(
                    &approval.client_ref,
                    approval.review_target(),
                    cx,
                );
                let mut detail_lines = Vec::new();
                let preview_text = if let Some(input) = approval.review.terminal_input() {
                    detail_lines.push(zeroize::Zeroizing::new(
                        oxideterm_gpui_settings_view::mcp_page::terminal_input_description(
                            input, &self.i18n,
                        ),
                    ));
                    Some(input.preview.clone())
                } else {
                    approval.review.command().map(|command| {
                        std::sync::Arc::new(zeroize::Zeroizing::new(command.to_owned()))
                    })
                };
                if let Some(working_directory) = approval.review.working_directory() {
                    detail_lines.push(zeroize::Zeroizing::new(
                        self.i18n
                            .t("settings_view.network.approval_working_directory")
                            .replace("{{directory}}", working_directory),
                    ));
                }
                ExternalFloatingApproval {
                    id: approval.approval_ref.as_str().to_owned(),
                    title: title.clone(),
                    source_badge,
                    target_label: (!target_label.is_empty()).then_some(target_label),
                    tool_name: approval.tool_name,
                    preview_text,
                    detail_lines,
                    approve_label: approve_label.clone(),
                    reject_label: reject_label.clone(),
                }
            })
            .collect()
    }

    pub(in crate::workspace) fn resolve_public_mcp_floating_approval(
        &mut self,
        approval_ref: &str,
        approved: bool,
        cx: &mut Context<Self>,
    ) {
        let Ok(approval_ref) = approval_ref.parse::<ApprovalRef>() else {
            return;
        };
        let status = if approved {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        };
        if let Err(error) = self.public_mcp.set_approval_status(&approval_ref, status) {
            self.public_mcp.record_action_error(error);
        }
        self.settings_workspace.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(in crate::workspace) fn change_public_mcp_client(
        &mut self,
        client: &ClientRef,
        change: PublicMcpClientChange,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let admission = self.public_mcp.admission();
        let _dispatch = admission.lock();
        let background = self.public_mcp.background().clone();
        let effects = self.public_mcp.change_client(&background, client, change)?;
        self.apply_public_mcp_client_effects(client, effects, cx);
        Ok(())
    }

    fn apply_public_mcp_client_effects(
        &mut self,
        client: &ClientRef,
        effects: Vec<PublicMcpClientEffect>,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_public_mcp::routing::ClientCleanup;
        for effect in effects {
            match self.live_sessions().apply_client_effect(client, effect, cx) {
                Some(ClientCleanup::Terminals {
                    sessions: ids,
                    revoke_pending,
                }) => {
                    if revoke_pending {
                        self.public_mcp.revoke_pending_terminal_opens(client);
                    }
                    if !ids.is_empty() {
                        let _ = self.enqueue_public_mcp_terminal_window_effect(
                            terminals::PublicMcpTerminalWindowEffect::Revoke(ids),
                            cx,
                        );
                    }
                }
                Some(ClientCleanup::Desktops(ids)) if !ids.is_empty() => {
                    let _ = self.enqueue_public_mcp_desktop_window_effect(
                        desktops::PublicMcpDesktopWindowEffect::Revoke(ids),
                        cx,
                    );
                }
                _ => {}
            }
        }
    }

    pub(in crate::workspace) fn public_mcp_target_label(
        &self,
        client_ref: &ClientRef,
        target: &str,
        cx: &App,
    ) -> String {
        if let Some(label) = self.public_mcp_visible_terminal_label(client_ref, target, cx) {
            return label;
        }
        let plugin_registry = self.plugin_entity.read(cx).registry_snapshot();
        self.public_mcp.target_label(
            client_ref,
            target,
            &self.connection_store,
            &self.node_router,
            &plugin_registry,
            &self.forwarding_service,
        )
    }

    pub(in crate::workspace) fn suspend_public_mcp_runtime(&mut self, cx: &mut Context<Self>) {
        self.public_mcp.set_suspended(true);
        self.public_mcp.dismiss_revealed_credential();
        self.close_public_mcp_client_editor(cx);
        for client in self.public_mcp.clients() {
            let effects = self
                .public_mcp
                .suspend_client_policy(self.public_mcp.background(), &client.client_ref);
            self.apply_public_mcp_client_effects(&client.client_ref, effects, cx);
        }
    }

    fn handle_public_mcp_request(
        &mut self,
        delivery: PublicMcpWindowRequest,
        cx: &mut Context<Self>,
    ) {
        delivery.with_admission(
            self.public_mcp.admission(),
            self.app_lock.locked,
            |delivery| {
                let request = match delivery {
                    PublicMcpWindowRequest::ConnectionDirectory(request) => {
                        self.handle_public_mcp_connection_directory(*request);
                        return;
                    }
                    PublicMcpWindowRequest::InstallAddon { request, package } => {
                        self.handle_public_mcp_addons_install(*request, package, cx);
                        return;
                    }
                    PublicMcpWindowRequest::Call(request) => *request,
                };
                let Some(request) = self.live_sessions().dispatch_session(request, cx) else {
                    return;
                };
                let Some(request) = self.dispatch_public_store_request(request, cx) else {
                    return;
                };
                match &request.call {
                    PublicToolCall::RequestAccess(_) | PublicToolCall::RevokeAccess(_) => {
                        let background = self.public_mcp.background().clone();
                        match self
                            .public_mcp
                            .change_requested_access(&background, &request)
                        {
                            Ok((effects, response)) => {
                                self.apply_public_mcp_client_effects(
                                    &request.client_ref,
                                    effects,
                                    cx,
                                );
                                finish_serialized(request, response);
                                cx.notify();
                            }
                            Err(error) => request.finish(ToolEnvelope::failed(error)),
                        }
                    }

                    PublicToolCall::SyncStatus(_)
                    | PublicToolCall::SyncPullPreview(_)
                    | PublicToolCall::SyncPublishPreview(_)
                    | PublicToolCall::SyncApplyPlan(_)
                    | PublicToolCall::SyncRestore(_) => self.handle_public_mcp_sync(request, cx),
                    PublicToolCall::ConnectNode(_) => {
                        self.handle_public_mcp_connect_node(request, cx)
                    }
                    PublicToolCall::DisconnectNode(_) => {
                        self.handle_public_mcp_disconnect_node(request, cx)
                    }
                    PublicToolCall::OpenTerminal(_) => {
                        self.handle_public_mcp_terminal_open(request, cx)
                    }
                    PublicToolCall::BrowseTerminals(_) => {
                        self.handle_public_mcp_terminal_browse(request, cx)
                    }

                    PublicToolCall::CloseTerminal(_) => {
                        self.handle_public_mcp_terminal_close(request, cx)
                    }

                    PublicToolCall::OpenDesktop(_) => {
                        self.handle_public_mcp_desktop_open(request, cx)
                    }

                    PublicToolCall::ReconnectDesktop(_) => {
                        self.handle_public_mcp_desktop_reconnect(request, cx)
                    }
                    PublicToolCall::CloseDesktop(_) => {
                        self.handle_public_mcp_desktop_close(request, cx)
                    }
                    PublicToolCall::QuickCommandsSave(_) => {
                        self.handle_public_mcp_quick_commands_save(request, cx)
                    }
                    PublicToolCall::QuickCommandsRemove(_) => {
                        self.handle_public_mcp_quick_commands_remove(request, cx)
                    }
                    PublicToolCall::QuickCommandsRun(_) => {
                        self.handle_public_mcp_quick_commands_run(request)
                    }
                    PublicToolCall::AddonsList(_) => {
                        self.handle_public_mcp_addons_list(request, cx)
                    }
                    PublicToolCall::AddonsSetEnabled(_) => {
                        self.handle_public_mcp_addons_set_enabled(request, cx)
                    }
                    PublicToolCall::AddonsRemove(_) => {
                        self.handle_public_mcp_addons_remove(request, cx)
                    }
                    PublicToolCall::WorkspaceMount(_) => {
                        let owner = self
                            .ide_workspace
                            .read(cx)
                            .automation_file_system()
                            .scoped_owner();
                        self.public_mcp
                            .background()
                            .handle_public_mcp_workspace_mount(request, owner);
                    }
                    _ => request.finish(ToolEnvelope::failed("The request has no window handler")),
                }
            },
        );
    }

    fn workspace_needs_node_connection(&self, node: &NodeId) -> bool {
        self.ssh_tunnels.has_pending_start(node)
            || self.sftp_tab_nodes.values().any(|bound| bound == node)
            || self.embedded_sftp.bound_node() == Some(node)
            || self
                .sftp_transfer_manager
                .has_unfinished_transfer_for_node(&node.0)
            || self
                .forwarding_service
                .manager_for_node(node)
                .is_some_and(|m| m.active_forward_count() > 0)
    }

    fn handle_public_mcp_connect_node(&mut self, request: DomainRequest, cx: &mut Context<Self>) {
        let (connection_id, title, config) = match self.public_mcp.prepare_node_connection(
            &request,
            &self.connection_store,
            self.settings_store.settings(),
        ) {
            Ok(prepared) => prepared,
            Err(error) => {
                request.finish(ToolEnvelope::failed(error));
                return;
            }
        };
        // An approved MCP attempt participates in the normal recent-connection ordering.
        let _ = self.connection_store.mark_used(&connection_id);
        let mut chain = None;
        let node_id = if config
            .proxy_chain
            .as_ref()
            .is_some_and(|chain| !chain.is_empty())
        {
            match self.expand_ssh_connection_tree(Some(&connection_id), config, title) {
                Ok(expansion) => {
                    let (tx, rx) = tokio::sync::watch::channel(
                        oxideterm_ssh::ConnectionChainProgress::queued(1),
                    );
                    let started = self.connect_node_with_ancestors(
                        &expansion.target_node_id,
                        oxideterm_ssh::ConnectionTraceMode::Connect,
                        Some(tx),
                        None,
                        cx,
                    );
                    let step = *rx.borrow();
                    if !started && step.status == oxideterm_ssh::ConnectionTraceStatus::Running {
                        request.finish(ToolEnvelope::failed(format!(
                            "SSH hop {} could not start during {:?}",
                            step.hop, step.stage
                        )));
                        return;
                    }
                    if step.status == oxideterm_ssh::ConnectionTraceStatus::Running {
                        self.workspace_runtime.update(cx, |runtime, cx| {
                            if runtime.connection_chain_next_step().is_some_and(|step| {
                                !step
                                    .trace_plan
                                    .node_ids
                                    .iter()
                                    .any(|id| self.workspace_needs_node_connection(id))
                            }) {
                                runtime.cancel_chain_when_unobserved(cx);
                            }
                        });
                    }
                    chain = Some(rx);
                    expansion.target_node_id
                }
                Err(_) => {
                    request.finish(ToolEnvelope::failed(
                        "The saved SSH route could not be prepared",
                    ));
                    return;
                }
            }
        } else {
            self.materialize_ssh_root_node(config, title, Some(connection_id.clone()))
        };
        if chain.is_none() {
            let started_here = !self.node_connection_is_active_or_connecting(&node_id);
            // MCP observes its own request rather than claiming a workspace start.
            if !self.ensure_node_connection_started_for_open(&node_id, None, cx) {
                request.finish(ToolEnvelope::failed(
                    "The SSH node could not start connecting",
                ));
                return;
            }
            let exclusive = started_here && !self.workspace_needs_node_connection(&node_id);
            chain = self.workspace_runtime.update(cx, |runtime, cx| {
                runtime.observe_node_attempt(&node_id, exclusive, cx)
            });
        }

        self.public_mcp
            .background()
            .acquire_node_lease(request, node_id, connection_id, chain);
    }

    fn handle_public_mcp_disconnect_node(
        &mut self,
        request: DomainRequest,
        cx: &mut Context<Self>,
    ) {
        if request.is_cancelled() {
            return;
        }
        self.enqueue_public_mcp_node_window_effect(
            PublicMcpNodeWindowEffect::Disconnect(request),
            cx,
        );
    }

    pub(in crate::workspace) fn apply_public_mcp_node_window_effect(
        &mut self,
        effect: PublicMcpNodeWindowEffect,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        match effect {
            PublicMcpNodeWindowEffect::Disconnect(request) => {
                self.apply_public_mcp_disconnect_node(request, window, cx)
            }
        }
    }

    fn apply_public_mcp_disconnect_node(
        &mut self,
        request: DomainRequest,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if request.is_cancelled() {
            return;
        }
        let PublicToolCall::DisconnectNode(args) = &request.call else {
            return;
        };
        let Some(lease) = self
            .public_mcp
            .node_lease(&request.client_ref, &args.node_ref)
        else {
            request.finish(ToolEnvelope::failed("The node handle is unavailable"));
            return;
        };
        // Reuse the product disconnect path so visible tabs, forwarding owners,
        // runtime tasks, and the physical NodeRouter subtree close together.
        let invalidated = self.disconnect_ssh_node(&lease.node_id, window, cx);
        finish_serialized(
            request,
            serde_json::json!({
                "disconnected": invalidated.is_some(),
                "invalidated_node_handles": invalidated.unwrap_or(0),
            }),
        );
    }
}
