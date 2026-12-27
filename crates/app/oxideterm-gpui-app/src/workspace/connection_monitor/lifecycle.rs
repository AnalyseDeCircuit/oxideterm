use super::*;

fn is_host_tools_tab_kind(tab_kind: &TabKind) -> bool {
    matches!(
        tab_kind,
        TabKind::ConnectionPool | TabKind::Topology | TabKind::Runtime
    )
}

fn host_tools_visibility(
    main_tab_visible: bool,
    detached_tab_visible: bool,
    sidebar_visible: bool,
) -> HostToolsVisibility {
    HostToolsVisibility::from_mounts(main_tab_visible, sidebar_visible, detached_tab_visible)
}

impl WorkspaceApp {
    pub(in crate::workspace) fn host_tools_visibility(&self, cx: &App) -> HostToolsVisibility {
        if self.app_lock.locked {
            return HostToolsVisibility::Hidden;
        }
        let main_visible = self.window_registry.is_main_window_visible();
        let tab_host = self.tab_host.read(cx);
        let main_tab_visible = main_visible
            && self.tabs(cx).iter().any(|tab| {
                is_host_tools_tab_kind(&tab.kind)
                    && tab_host.surface_is_visible(tab.id)
                    && !tab_host.is_detached(tab.id)
            });
        let detached_tab_visible = self.tabs(cx).iter().any(|tab| {
            is_host_tools_tab_kind(&tab.kind)
                && tab_host.is_detached(tab.id)
                && self.window_registry.is_detached_tab_visible(tab.id)
        });
        let sidebar_open = self.context_sidebar_visible()
            && self.rails.context_panel == ContextSidebarPanel::HostTools;
        if sidebar_open && !main_visible {
            return HostToolsVisibility::OccludedSidebar {
                detached_window: detached_tab_visible,
            };
        }

        host_tools_visibility(main_tab_visible, detached_tab_visible, sidebar_open)
    }

    pub(in crate::workspace) fn handle_window_visibility_change(
        &mut self,
        window_id: gpui::WindowId,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        let main_was_visible = self.window_registry.is_main_window_visible();
        let changed = self.window_registry.set_window_visible(window_id, visible);
        if !changed {
            return;
        }
        self.sync_host_tools_lifecycle(false, cx);
        self.sync_forwarding_sampling_visibility(cx);
        self.sync_window_frame_delivery(cx);
        if main_was_visible != self.window_registry.is_main_window_visible() {
            self.sync_main_window_activity(cx);
            if visible
                && let Some(pane) = self.active_pane_id(cx)
                && self
                    .tab_host
                    .update(cx, |host, _| host.take_missed_output(pane))
            {
                self.schedule_privilege_prompt_sync(cx);
            }
        }
        if visible {
            self.settings_workspace
                .update(cx, |settings, cx| settings.check_external_stores(cx));
        }
        let runtime_visible = self.window_registry.any_window_visible() && !self.app_lock.locked;
        self.workspace_runtime.update(cx, |runtime, cx| {
            runtime.set_window_visible(runtime_visible, cx);
        });
    }

    pub(in crate::workspace) fn sync_main_window_activity(&mut self, cx: &mut Context<Self>) {
        let visible = self.window_registry.is_main_window_visible() && !self.app_lock.locked;
        if !visible {
            self.privilege_prompt_sync_task = None;
            self.workspace_runtime
                .update(cx, |runtime, cx| runtime.clear_latency_demand(cx));
        }
        self.sync_active_terminal_metadata_context(cx);
        self.sync_active_terminal_recording_elapsed_tick(cx);
        self.terminal
            .update(cx, |terminal, cx| terminal.set_cast_visible(visible, cx));
        self.sync_plugin_overlay_visibility(cx);
    }

    pub(in crate::workspace) fn handle_window_activation_change(
        &mut self,
        active: bool,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        if !active || !visible {
            self.finish_settings_slider_drag(cx);
        }
        let unlocked = !self.app_lock.locked;
        self.window_registry.main_active = active && visible;
        self.sync_plugin_overlay_visibility(cx);
        self.host_tools.update(cx, |host_tools, cx| {
            host_tools.set_window_active(active && unlocked, cx);
        });
        self.workspace_input.update(cx, |input, cx| {
            input.set_window_active_and_visible(active && visible, cx);
        });
    }

    pub(in crate::workspace) fn set_connection_runtime_section(
        &mut self,
        section: ConnectionRuntimeSection,
        cx: &mut Context<Self>,
    ) {
        self.host_tools.update(cx, |host_tools, _cx| {
            host_tools.set_runtime_section(section);
        });
    }

    pub(in crate::workspace) fn open_connection_runtime_tab(
        &mut self,
        section: ConnectionRuntimeSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_connection_runtime_section(section, cx);
        let tab_id = if let Some(tab) = self
            .tabs(cx)
            .iter()
            .find(|tab| tab.kind == TabKind::Runtime)
        {
            tab.id
        } else {
            let tab_id = self.alloc_tab_id(cx);
            self.insert_tab(
                Tab {
                    id: tab_id,
                    kind: TabKind::Runtime,
                    title: self.i18n.t("sidebar.panels.runtime"),
                    title_source: TabTitleSource::I18nKey("sidebar.panels.runtime"),
                    root_pane: None,
                    active_pane_id: None,
                },
                cx,
            );
            tab_id
        };
        self.set_active_tab(tab_id, window, cx);
        self.sync_host_tools_lifecycle(true, cx);
    }

    pub(in crate::workspace) fn open_connection_pool_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_connection_runtime_tab(ConnectionRuntimeSection::Overview, window, cx);
    }

    pub(in crate::workspace) fn open_topology_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_connection_runtime_tab(ConnectionRuntimeSection::Topology, window, cx);
    }

    fn host_tools_connection_labels(&self, cx: &App) -> HashMap<String, String> {
        let host = self.host_tools.read(cx);
        self.ssh_nodes
            .iter()
            .filter_map(|(node_id, node)| {
                let title = node.title.trim();
                if title.is_empty() {
                    return None;
                }
                let connection_id = self.node_router.connection_id_for_node(node_id)?;
                (host.node_for_connection(&connection_id).as_ref() == Some(node_id))
                    .then(|| (connection_id, title.to_owned()))
            })
            .collect()
    }

    pub(in crate::workspace) fn sync_host_tools_lifecycle(
        &mut self,
        force_pool_refresh: bool,
        cx: &mut App,
    ) {
        let visibility = self.host_tools_visibility(cx);
        let monitoring = self.settings_store.settings().host_tools.clone();
        let local = &self.settings_store.settings().local_host_tools;
        self.node_router
            .runtime_store()
            .set_host_tool_defaults(&monitoring);
        let sampling_config = self.resource_sampling_config();
        let runtime = self.forwarding_runtime.handle().clone();
        let connection_labels = visibility
            .sidebar_is_visible()
            .then(|| self.host_tools_connection_labels(cx));
        self.host_tools.update(cx, |host_tools, cx| {
            if let Some(labels) = connection_labels {
                host_tools.set_connection_labels(labels, cx);
            }
            host_tools.set_local_host_overrides(local);
            host_tools.update_lifecycle(
                visibility,
                monitoring,
                sampling_config,
                runtime,
                force_pool_refresh,
                cx,
            );
        });
    }

    pub(in crate::workspace) fn apply_host_tool_monitoring_settings(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let visibility = self.host_tools_visibility(cx);
        let monitoring = self.settings_store.settings().host_tools.clone();
        let local = &self.settings_store.settings().local_host_tools;
        self.node_router
            .runtime_store()
            .set_host_tool_defaults(&monitoring);
        let sampling_config = self.resource_sampling_config();
        let runtime = self.forwarding_runtime.handle().clone();
        let messages = HostToolsMessages::from_i18n(&self.i18n);
        let connection_labels = visibility
            .sidebar_is_visible()
            .then(|| self.host_tools_connection_labels(cx));
        self.host_tools.update(cx, |host_tools, cx| {
            host_tools.set_messages(messages);
            if let Some(labels) = connection_labels {
                host_tools.set_connection_labels(labels, cx);
            }
            host_tools.set_local_host_overrides(local);
            host_tools.apply_monitoring_settings(
                visibility,
                monitoring,
                sampling_config,
                runtime,
                cx,
            );
        });
    }

    fn resource_sampling_config(&self) -> oxideterm_connection_monitor::ResourceSamplingConfig {
        let host_tools = &self.settings_store.settings().host_tools;
        oxideterm_connection_monitor::ResourceSamplingConfig {
            sample_interval_secs: host_tools.monitor_sampling_interval_secs,
            processes_interval_secs: host_tools.processes_sampling_interval_secs,
            system: host_tools.monitor_enabled,
            // The detailed GPU page owns its own task; this probe only feeds Monitor summaries.
            gpu: host_tools.monitor_enabled && host_tools.gpu_enabled,
            processes: host_tools.processes_enabled,
            docker: host_tools.docker_enabled,
            // Inventory sampling shares the Docker setting; the panel power
            // toggle writes `docker_enabled`.
            containers: host_tools.docker_enabled,
            container_interval_secs: host_tools.container_sampling_interval_secs,
        }
    }
}
