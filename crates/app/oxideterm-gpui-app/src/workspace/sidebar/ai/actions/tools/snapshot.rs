use oxideterm_ai::tool_resources::{
    AiActionResultLite, AiActiveNodeCapture, AiAppSurface, AiApplicationTool, AiLiveToolServices,
    AiOrchestratorRuntimeSnapshot, AiRuntimeHealthCapture, AiSshNodeTargetInput, AiTargetCapture,
    ai_preference_saved, ai_read_stable_resource, ai_remember_preference_payload,
    capture_live_transfers, finish_ai_target_discovery, finish_ai_workspace_snapshot,
    plan_ai_settings_write, save_ai_user_preference,
};
use oxideterm_gpui_ai::conversation::runtime::{AiToolHost, WorkspaceToolRequest};
use oxideterm_workspace::ActiveSessionReadiness;

fn ai_node_readiness(node: &WorkspaceSshNode) -> ActiveSessionReadiness {
    match node.readiness {
        NodeReadiness::Ready => ActiveSessionReadiness::Ready,
        NodeReadiness::Connecting => ActiveSessionReadiness::Connecting,
        NodeReadiness::Error => ActiveSessionReadiness::Error,
        NodeReadiness::Disconnected => ActiveSessionReadiness::Disconnected,
    }
}

impl WorkspaceApp {
    fn ai_orchestrator_snapshot(&self, cx: &mut Context<Self>) -> AiOrchestratorRuntimeSnapshot {
        self.ai_orchestrator_snapshot_for_tool_session(None, cx)
    }
}

impl AiToolHost for WorkspaceApp {
    fn ai_orchestrator_snapshot_for_tool_session(
        &self,
        tool_session_id: Option<&ToolSessionId>,
        cx: &mut Context<Self>,
    ) -> AiOrchestratorRuntimeSnapshot {
        let mut targets = Vec::new();
        targets.extend(
            self.connection_store
                .connections()
                .iter()
                .map(AiTargetCapture::saved_connection),
        );
        let tabs = self.tab_host.read(cx);
        targets.extend(
            self.tabs(cx)
                .iter()
                .map(|tab| AiTargetCapture::surface(tab, tabs.surface_is_visible(tab.id))),
        );

        for (node_id, node) in &self.ssh_nodes {
            let resolved_connection = self.node_router.resolve_connection_now(node_id).ok();
            let sftp_session_id = resolved_connection
                .as_ref()
                .filter(|_| self.node_allows_sftp(node_id))
                .and_then(|resolved| resolved.sftp_session_id.clone());
            targets.push(AiTargetCapture::SshNode {
                target: AiSshNodeTargetInput {
                    node_id: &node_id.0,
                    connection_id: node.saved_connection_id.as_deref(),
                    readiness: ai_node_readiness(node),
                    host: &node.endpoint.host,
                    port: node.endpoint.port,
                    username: &node.endpoint.username,
                    title: &node.title,
                    terminal_ids: &node.terminal_ids,
                    sftp_session_id: None,
                },
                sftp_session_id,
            });
        }

        for node_id in self
            .sftp_tab_nodes
            .values()
            .filter(|id| self.node_allows_sftp(id))
        {
            let Some(node) = self.ssh_nodes.get(node_id) else {
                continue;
            };
            let Some(sftp_session_id) = self
                .node_router
                .resolve_connection_now(node_id)
                .ok()
                .and_then(|resolved| resolved.sftp_session_id)
            else {
                continue;
            };
            targets.push(AiTargetCapture::Sftp(oxideterm_ai::AiSftpTargetInput {
                node_id: node_id.0.clone(),
                session_id: sftp_session_id,
                connection_id: node.saved_connection_id.clone(),
                host: node.endpoint.host.clone(),
            }));
        }

        for ide_target in self.ide_workspace.read(cx).target_snapshots(cx) {
            if !self.node_allows_ide(&ide_target.node_id) {
                continue;
            }
            let Some(node) = self.ssh_nodes.get(&ide_target.node_id) else {
                continue;
            };
            targets.push(AiTargetCapture::Ide {
                tab_id: ide_target.tab_id,
                target: oxideterm_ai::AiIdeTargetInput {
                    node_id: ide_target.node_id.0,
                    connection_id: node.saved_connection_id.clone(),
                    active_editor_tab_id: ide_target.active_editor_tab_id,
                    project_root_path: ide_target.project_root_path,
                    project_name: ide_target.project_name,
                },
            });
        }

        let scoped = self.ai_panes(cx).append_terminal_targets(
            &mut targets,
            &self.ai.conversations,
            tool_session_id,
            &self.serial_terminal_configs,
            |id| self.terminal_pane_label(id, cx),
            cx,
        );
        let (targets, runtime_handles) = self.ai.authority.update(cx, |authority, _| {
            finish_ai_target_discovery(authority, tool_session_id, targets, |id| {
                NodeId::new(id.to_owned())
            })
        });
        if scoped {
            return AiOrchestratorRuntimeSnapshot {
                targets,
                runtime_handles,
                ..AiOrchestratorRuntimeSnapshot::background_result_projection()
            };
        }
        let active_tab = self
            .active_content_tab(cx)
            .map(|tab| (tab.kind.clone(), tab.title.clone()));
        let active_node = self.active_ssh_node_id.as_ref().and_then(|id| {
            self.ssh_nodes.get(id).map(|node| AiActiveNodeCapture {
                host: &node.endpoint.host,
                username: &node.endpoint.username,
                readiness: ai_node_readiness(node),
            })
        });
        let recent_events = oxideterm_ai::tool_resources::recent_runtime_health(
            self.notification_center
                .event_log
                .entries
                .iter()
                .map(|entry| {
                    (
                        entry.timestamp,
                        match entry.severity {
                            WorkspaceEventSeverity::Warn => Some(false),
                            WorkspaceEventSeverity::Error => Some(true),
                            _ => None,
                        },
                    )
                }),
        );
        let mut snapshot = AiOrchestratorRuntimeSnapshot::background_result_projection();
        snapshot.targets = targets;
        snapshot.runtime_handles = runtime_handles;
        finish_ai_workspace_snapshot(
            snapshot,
            active_tab
                .as_ref()
                .map(|(kind, title)| (kind, title.as_str())),
            active_node,
            self.ai_active_terminal_session_id(cx),
            self.active_content_tab_id(cx),
            self.active_ssh_node_id
                .as_ref()
                .map(|node_id| node_id.0.as_str()),
            self.settings_store.settings(),
            capture_live_transfers(&self.sftp_transfer_manager),
            AiRuntimeHealthCapture {
                open_tabs: self.tabs(cx).len(),
                has_active_tab: self.active_tab_id(cx).is_some(),
                pane_count: self.tab_host.read(cx).panes().len(),
                local_session_count: self.visible_local_terminal_session_count(cx)
                    + self.detached_local_terminals.len(),
                node_states: self.ssh_nodes.values().map(ai_node_readiness),
                recent_events,
            },
        )
    }

    fn backend_runtime(&self) -> &Arc<tokio::runtime::Runtime> {
        &self.forwarding_runtime
    }

    fn saved_connection_name(&self, id: &str) -> Option<&str> {
        self.connection_store
            .get(id)
            .map(|connection| connection.name.as_str())
    }

    fn saved_connection_node(&self, id: &str) -> Option<NodeId> {
        self.indexed_saved_ssh_node_for_connection(id, self.connection_store.get(id)?)
    }

    fn live_tool_services(&self) -> AiLiveToolServices {
        AiLiveToolServices {
            node_router: self.node_router.clone(),
            sftp_transfer_manager: self.sftp_transfer_manager.clone(),
            backend_runtime: self.forwarding_runtime.clone(),
        }
    }

    fn ide_owner(&self, node: &NodeId, tab: TabId, cx: &App) -> Option<NodeAgentIdeFileSystem> {
        if !self.node_allows_ide(node) {
            return None;
        }
        self.ide_workspace.read(cx).ai_owner_file_system(tab, cx)
    }
    fn sftp_allowed(&self, node: &NodeId) -> bool {
        self.node_allows_sftp(node)
    }

    fn connection_state(&self, node: &NodeId) -> Option<ConnectionState> {
        let id = self.node_router.connection_id_for_node(node)?;
        self.ssh_registry
            .get(&id)
            .map(|connection| connection.state())
    }
    fn observe_session_changes(
        &self,
        mut changed: impl FnMut() + 'static,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.observe(&self.workspace_runtime, move |_, _, _| changed())
    }

    fn ai_terminal_pane_for_session(
        &self,
        session: TerminalSessionId,
        cx: &App,
    ) -> Option<Entity<TerminalPane>> {
        let tabs = self.tab_host.read(cx);
        let location = tabs.terminal_location(session)?;
        tabs.panes().get(&location.pane_id).cloned()
    }
    fn ai_terminal_node(&self, session: TerminalSessionId, cx: &App) -> Option<NodeId> {
        self.workspace_runtime
            .read(cx)
            .ssh_terminal_nodes()
            .into_iter()
            .find_map(|(id, node)| (id == session).then_some(node))
    }

    fn invoke_workspace_tool(
        &mut self,
        operation: WorkspaceToolRequest<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        use AiApplicationTool::*;
        let (request, tool_session_id, args, snapshot) = operation.into_parts();
        let result = match request {
            ConnectTarget => return self.execute_ai_connect_target(args, window, cx),
            ReadResource => return self.execute_ai_read_stable_resource(args, cx),
            WriteResource => return self.execute_ai_write_settings_resource(args, window, cx),
            OpenAppSurface => {
                return self.execute_ai_open_app_surface(tool_session_id, args, window, cx);
            }
            GetState => return self.execute_ai_get_state(tool_session_id, args, cx),
            InspectHostTools => self.execute_ai_inspect_host_tools(tool_session_id, args, cx),
            ControlHostTool => self.execute_ai_control_host_tool(tool_session_id, args, cx),
            ListForwards => self.execute_ai_list_forwards(tool_session_id, args, cx),
            ManageForward => self.execute_ai_manage_forward(tool_session_id, args, cx),
            ListPlugins => Ok(self.execute_ai_list_plugins(cx)),
            ManagePlugin => self.execute_ai_manage_plugin(args, window, cx),
            ListTransportProfiles => Ok(self.execute_ai_list_transport_profiles()),
            OpenTransportProfile => self.execute_ai_open_transport_profile(args, window, cx),
            ListRemoteDesktopSessions => Ok(self.execute_ai_list_remote_desktop_sessions(cx)),
            ManageRemoteDesktopSession => {
                self.execute_ai_manage_remote_desktop_session(args, window, cx)
            }
            GetCloudSyncState => Ok(self.execute_ai_get_cloud_sync_state(cx)),
            ConfigureCloudSync => self.execute_ai_configure_cloud_sync(args, cx),
            ManageCloudSync => self.execute_ai_manage_cloud_sync(args, window, cx),
            ListCredentials => self.execute_ai_list_credentials(args),
            ManageCredential => self.execute_ai_manage_credential(args, window, cx),
            ListMemoryEntries => Ok(self.execute_ai_list_memory_entries(args)),
            ManageMemoryEntry => self.execute_ai_manage_memory_entry(args, cx),
            RememberPreference => return self.execute_ai_remember_preference(args, cx),
            _ => Err("Tool is not a workspace operation.".to_owned()),
        };
        request.result(snapshot, result)
    }
}

impl WorkspaceApp {
    fn execute_ai_read_stable_resource(
        &self,
        args: &serde_json::Value,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        let snapshot = self.ai_orchestrator_snapshot(cx);
        ai_read_stable_resource(&snapshot, args, || self.ai.state.read(cx).rag_store())
    }

    fn execute_ai_get_state(
        &self,
        tool_session_id: &ToolSessionId,
        args: &serde_json::Value,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        let snapshot = self.ai_orchestrator_snapshot(cx);
        oxideterm_ai::tool_resources::ai_target_state(
            &snapshot,
            self.ai.authority.read(cx),
            tool_session_id,
            args,
            |id| self.connection_store.get(id).is_some(),
        )
    }

    fn execute_ai_connect_target(
        &mut self,
        args: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        let snapshot = self.ai_orchestrator_snapshot(cx);
        let resource_ref = match snapshot.plan_saved_connection(args) {
            Ok(resource) => resource,
            Err(result) => return *result,
        };
        let Some(connection) = self.connection_store.get(resource_ref.id()).cloned() else {
            return snapshot.saved_connection_removed();
        };
        let open_sftp_on_connect =
            self.resolve_open_sftp_on_connect(Some(resource_ref.id()), false);
        let Some(config) = oxideterm_session_adapter::ssh_config_from_saved_connection(
            &self.connection_store,
            self.settings_store.settings(),
            &connection,
        ) else {
            if self.try_reuse_active_saved_connection_terminal(
                resource_ref.id(),
                &connection,
                open_sftp_on_connect,
                window,
                cx,
            ) {
                return snapshot.saved_connection_opened(resource_ref, true);
            }
            return snapshot.saved_connection_credentials_required(&resource_ref);
        };
        let title = oxideterm_ai::tool_resources::ai_connection_title(
            &connection.name,
            &connection.username,
            &connection.host,
        );
        self.start_saved_connection_flow(
            resource_ref.id().to_string(),
            TerminalLaunchOrigin::Other,
            config,
            title,
            None,
            open_sftp_on_connect,
            window,
            cx,
        );
        snapshot.saved_connection_opened(resource_ref, false)
    }

    fn execute_ai_write_settings_resource(
        &mut self,
        args: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        let snapshot = self.ai_orchestrator_snapshot(cx);
        let write = match plan_ai_settings_write(&snapshot, self.settings_store.settings(), args) {
            Ok(write) => write,
            Err(result) => return *result,
        };
        self.edit_settings(|settings| *settings = write.settings, cx);
        self.open_ai_settings_section(Some(write.section), window, cx);
        write.result
    }

    fn execute_ai_remember_preference(
        &mut self,
        args: &serde_json::Value,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        let snapshot = self.ai_orchestrator_snapshot(cx);
        let preference = match ai_remember_preference_payload(&snapshot, args) {
            Ok(preference) => preference.to_owned(),
            Err(result) => return *result,
        };
        self.edit_settings(
            move |settings| save_ai_user_preference(&mut settings.ai.memory, preference),
            cx,
        );
        ai_preference_saved(&snapshot)
    }

    fn execute_ai_open_app_surface(
        &mut self,
        tool_session_id: &ToolSessionId,
        args: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite {
        let snapshot = self.ai_orchestrator_snapshot(cx);
        if let Some(raw_handle_id) = args.get("handle_id").and_then(serde_json::Value::as_str) {
            let tab_id = match self
                .ai
                .authority
                .read(cx)
                .validate_app_surface_handle(tool_session_id, Some(raw_handle_id))
            {
                Ok(tab_id) => tab_id,
                Err(error) => {
                    return snapshot.fail(
                        "Application surface is unavailable.",
                        error.public_code(),
                        "Rediscover current application surfaces before retrying.",
                        "write",
                    );
                }
            };
            if !self.tabs(cx).iter().any(|tab| tab.id == tab_id) {
                return snapshot.fail(
                    "Application surface is unavailable.",
                    "runtime_owner_closed",
                    "The selected surface is no longer open.",
                    "write",
                );
            }
            if self.tab_host.read(cx).is_detached(tab_id) {
                self.focus_detached_tab_window(tab_id, cx);
            } else {
                self.set_main_window_active_tab(Some(tab_id), cx);
                self.sync_active_tab_surface(cx);
                self.focus_active_pane(window, cx);
                self.reveal_active_tab(window, cx);
            }
            cx.notify();
            return snapshot.ok(
                "Focused application surface.",
                "Focused the selected application surface.",
                serde_json::Value::Null,
                "write",
            );
        }
        let planned = match snapshot.plan_open_surface(args, self.active_ssh_node_id.clone()) {
            Ok(surface) => surface,
            Err(result) => return *result,
        };
        let allowed = match &planned {
            AiAppSurface::Sftp(node) => self.node_allows_sftp(node),
            AiAppSurface::Ide(node) => self.node_allows_ide(node),
            _ => true,
        };
        if !allowed {
            return snapshot.fail(
                "Application surface is unavailable.",
                "runtime_owner_closed",
                "This SSH profile has disabled the selected tool.",
                "write",
            );
        }
        match &planned {
            AiAppSurface::LocalTerminal(_) => {
                if let Err(error) = self.create_agent_local_terminal_tab(window, cx) {
                    return snapshot.fail(
                        "Failed to open local terminal.",
                        "open_local_terminal_failed",
                        error.to_string(),
                        "write",
                    );
                }
                let active_tab = self.active_tab_id(cx);
                return self
                    .ai_orchestrator_snapshot(cx)
                    .opened_surface(planned, active_tab);
            }
            AiAppSurface::Settings => self.open_ai_settings_section(
                args.get("section").and_then(serde_json::Value::as_str),
                window,
                cx,
            ),
            AiAppSurface::ConnectionManager => {
                self.open_session_manager_tab(window, cx);
            }
            AiAppSurface::Runtime => {
                self.open_connection_pool_tab(window, cx);
            }
            AiAppSurface::HostTools => {
                self.open_context_sidebar_panel(ContextSidebarPanel::HostTools, cx);
            }
            AiAppSurface::FileManager => {
                self.open_file_manager_tab(window, cx);
            }
            AiAppSurface::Sftp(node) => {
                self.open_sftp_tab(node.clone(), window, cx);
            }
            AiAppSurface::Ide(node) => {
                self.open_ide_folder_picker_tab(node.clone(), window, cx);
            }
        }
        snapshot.opened_surface(planned, None)
    }

    fn open_ai_settings_section(
        &mut self,
        section: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(section) = section {
            self.settings_workspace
                .update(cx, |settings, cx| settings.open_ai_section(section, cx));
        }
        self.open_settings_tab(window, cx);
    }
}
