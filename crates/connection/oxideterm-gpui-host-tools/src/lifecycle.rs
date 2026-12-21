use super::*;

impl Drop for HostToolsEntity {
    fn drop(&mut self) {
        // A discovery probe can hold its SSH route for its full 40s timeout.
        // Releasing it here keeps Entity teardown from leaving that work behind.
        self.abort_snapshot_tasks(None, None);
        self.stop_page_sampling();
        self.cancel_container_discovery();
    }
}

impl HostToolsEntity {
    /// Applies the tool-specific effects after the window persists its monitoring preference.
    pub fn monitoring_toggled(
        &mut self,
        tool: ContextSidebarTool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        use ContextSidebarTool::*;
        // Apply the toggle before a pending timer or snapshot can observe stale settings.
        tool.set_monitoring_enabled(&mut self.monitoring, enabled);
        if !enabled {
            self.abort_snapshot_tasks(None, Some(tool));
            self.clear_read_slots(Some(tool), cx);
        }
        if self.active_tool() == tool {
            self.sync_selected_sampling(cx);
        }
        self.sync_snapshot_polling(cx);
        if !enabled {
            match tool {
                Container => {
                    self.host_container.discovery_failed_connection_id = None;
                    self.host_container.stats = None;
                    self.host_container.stats_error = None;
                }
                Redis => self.ui.clear_input_focus(),
                _ => {}
            }
        } else if self.active_tool() == tool {
            match tool {
                Monitor => {
                    if let Some(id) = self.selected_connection_id_owned() {
                        self.request_profiler_refresh(id, cx);
                    }
                }
                Container => self.request_container_discovery_if_needed(cx),
                Gpu | Processes => {}
                _ => self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx),
            }
        }
        cx.notify();
        !enabled && tool == Redis
    }

    fn clear_container_discovery_state(&mut self, cx: &mut Context<Self>) {
        // The marker must outlive a failed probe so an automatic caller does
        // not retry it on every lifecycle tick. Clearing it here starts a new
        // discovery cycle only after the old host or transport is gone.
        self.cancel_container_discovery();
        self.clear_container_discovery_transport();
        self.host_container.discovery_connection_id = None;
        self.host_container.discovery_failed_connection_id = None;
        self.host_container.discovery = None;
        self.host_container.selected_instance_id = None;
        self.host_container.selected_row = None;
        self.host_container.tab = HostContainerTab::Containers;
        self.dismiss_container_confirm(cx);
        self.dismiss_container_text_dialog(cx);
        self.dismiss_container_input_dialog(cx);
    }

    pub(crate) fn reset_container_connection_state(&mut self, cx: &mut Context<Self>) {
        self.host_container.capture_epoch = self.host_container.capture_epoch.wrapping_add(1);
        self.clear_container_discovery_state(cx);
        self.host_container.snapshot = None;
        self.host_container.snapshot_connection_id = None;
        self.host_container.snapshot_running = false;
        self.host_container.stats = None;
        self.host_container.stats_error = None;
        self.host_container.stats_running = false;
        self.host_container.registries = None;
        self.host_container.registries_error = None;
        self.host_container.registries_running = false;
        cx.notify();
    }

    /// Container discovery is host-scoped state. Retire the previous host's
    /// engines as soon as the selection moves, so neither a panel render nor a
    /// command builder can resolve an instance that belongs to another host,
    /// and cancel the superseded probe instead of letting it hold an SSH route
    /// for its full timeout. The task handle dies with the Entity too.
    fn retire_foreign_container_state(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_connection_id().map(str::to_owned);
        let foreign = |owner: Option<&str>| match (owner, selected.as_deref()) {
            (Some(owner), Some(selected)) => owner != selected,
            _ => false,
        };
        let discovery_foreign = foreign(self.host_container.discovery_connection_id.as_deref());
        let snapshot_foreign = foreign(self.host_container.snapshot_connection_id.as_deref());
        if !discovery_foreign && !snapshot_foreign {
            return;
        }
        self.host_container.capture_epoch = self.host_container.capture_epoch.wrapping_add(1);
        if discovery_foreign {
            // The probe belongs to another host: aborting it releases the SSH
            // route immediately, and the reset marker lets the current host
            // start from scratch.
            self.clear_container_discovery_state(cx);
        }
        if discovery_foreign || snapshot_foreign {
            self.host_container.snapshot = None;
            self.host_container.snapshot_connection_id = None;
            self.host_container.snapshot_running = false;
            self.host_container.stats = None;
            self.host_container.stats_error = None;
            self.host_container.stats_running = false;
            self.host_container.registries = None;
            self.host_container.registries_error = None;
            self.host_container.registries_running = false;
        }
        cx.notify();
    }

    pub fn retire_connection_for_policy(&mut self, id: &str, cx: &mut Context<Self>) {
        self.remove_profiler_connection(id);
        if self.selected_connection_id() == Some(id) {
            self.stop_page_sampling();
            self.take_selected_connection(cx);
        } else {
            for tool in self.abort_snapshot_tasks(Some(id), None) {
                self.clear_read_slots(Some(tool), cx);
            }
        }
        if self.host_gpu.snapshot_connection_id.as_deref() == Some(id) {
            self.host_gpu.snapshot = None;
        }
        if self.host_container.discovery_connection_id.as_deref() == Some(id)
            || self.host_container.snapshot_connection_id.as_deref() == Some(id)
        {
            self.reset_container_connection_state(cx);
        }
        cx.notify();
    }

    pub(crate) fn poll_in_flight(&self, tool: ContextSidebarTool) -> bool {
        match tool {
            ContextSidebarTool::Services => self.host_services.snapshot_in_flight,
            ContextSidebarTool::Logs => self.host_logs.snapshot_in_flight,
            ContextSidebarTool::Ports => self.host_ports.snapshot_in_flight,
            ContextSidebarTool::Filesystems => self.host_filesystems.refresh_in_flight(),
            _ => false,
        }
    }

    pub(crate) fn reset_poll_failures(&mut self, cx: &mut Context<Self>) {
        if self.snapshot_failures != 0 {
            self.snapshot_failures = 0;
            self.snapshot_poll_key = None;
            self.sync_snapshot_polling(cx);
        }
    }

    pub(crate) fn record_poll_result(
        &mut self,
        tool: ContextSidebarTool,
        id: &str,
        success: bool,
        cx: &mut Context<Self>,
    ) {
        if self.active_tool() != tool || self.selected_connection_id() != Some(id) {
            return;
        }
        if success {
            self.reset_poll_failures(cx);
        } else {
            self.snapshot_failures = (self.snapshot_failures + 1).min(3);
            self.snapshot_poll_key = None;
            self.sync_snapshot_polling(cx);
        }
    }

    fn snapshot_poll_target(&self) -> Option<(ContextSidebarTool, &str, u64, bool)> {
        let tool = self.active_tool();
        if !self.visibility.sidebar_is_visible()
            || !tool.supports_optional_snapshot_polling()
            || !tool.monitoring_enabled(&self.monitoring)
        {
            return None;
        }
        let secs = oxideterm_settings::clamp_snapshot_sampling_interval_secs(
            tool.sampling_interval_secs(&self.monitoring)?,
        );
        let connection_id = self.selected_connection_id()?;
        (secs > 0).then_some((tool, connection_id, secs, self.window_active))
    }

    pub(crate) fn sync_snapshot_polling(&mut self, cx: &mut Context<Self>) {
        let target = self
            .snapshot_poll_target()
            .map(|(tool, id, secs, active)| (tool, id.to_owned(), secs, active));
        if self.snapshot_poll_key == target {
            return;
        }
        self.snapshot_poll_task = None;
        self.snapshot_poll_key = target.clone();
        let Some((tool, connection_id, secs, active)) = target else {
            return;
        };
        if self.snapshot_failures >= 3 {
            return;
        }
        let base = if active { secs } else { secs.saturating_mul(3) };
        let interval = Duration::from_secs(if self.snapshot_failures == 0 {
            base
        } else {
            base.saturating_mul(1_u64 << self.snapshot_failures)
                .min(base.max(120))
        });
        let executor = cx.background_executor().clone();
        self.snapshot_poll_task = Some(cx.spawn(async move |host_tools, cx| {
            loop {
                executor.timer(interval).await;
                let keep_polling = host_tools.update(cx, |host_tools, cx| {
                    if host_tools.snapshot_poll_target()
                        != Some((tool, connection_id.as_str(), secs, active))
                    {
                        host_tools.snapshot_poll_task = None;
                        host_tools.snapshot_poll_key = None;
                        return false;
                    }
                    // Never queue another automatic request behind a slow capture.
                    if !host_tools.poll_in_flight(tool) {
                        host_tools.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
                    }
                    true
                });
                if !matches!(keep_polling, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(crate) fn sync_lifecycle_refresh_task(&mut self, cx: &mut Context<Self>) {
        if !self.visibility.is_visible() {
            // Hidden or occluded Host Tools must not wake on a background timer.
            self.lifecycle_refresh_task = None;
            return;
        }
        if self.lifecycle_refresh_task.is_none() {
            self.schedule_lifecycle_refresh(cx);
        }
    }

    pub(crate) fn schedule_lifecycle_refresh(&mut self, cx: &mut Context<Self>) {
        // Pool/topology freshness belongs to Host Tools and runs only while visible.
        let executor = cx.background_executor().clone();
        self.lifecycle_refresh_task = Some(cx.spawn(async move |host_tools, cx| {
            loop {
                executor.timer(MONITOR_POOL_REFRESH_INTERVAL).await;
                let should_continue = host_tools
                    .update(cx, |host_tools, cx| {
                        if !host_tools.visibility.is_visible() {
                            host_tools.lifecycle_refresh_task = None;
                            return false;
                        }
                        host_tools.refresh_lifecycle_tick(cx);
                        host_tools.visibility.is_visible()
                    })
                    .unwrap_or(false);
                if !should_continue {
                    break;
                }
            }
        }));
    }

    pub(crate) fn refresh_lifecycle_tick(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.lifecycle_runtime.clone() else {
            return;
        };
        if !self.visibility.is_visible() {
            // Hidden pages keep shared nodes and long-running work, but do not
            // sample or repaint page-only snapshots.
            return;
        }
        self.update_lifecycle(
            self.visibility,
            self.monitoring.clone(),
            self.sampling_config,
            runtime,
            false,
            cx,
        );
    }

    pub fn set_messages(&mut self, messages: HostToolsMessages) {
        self.messages = Some(messages);
    }

    pub fn update_lifecycle(
        &mut self,
        visibility: HostToolsVisibility,
        monitoring: oxideterm_settings::HostToolsSettings,
        sampling_config: oxideterm_connection_monitor::ResourceSamplingConfig,
        runtime: HostToolsRuntime,
        force_pool_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        self.visibility = visibility;
        self.monitoring = monitoring;
        self.sampling_config = sampling_config;
        self.lifecycle_runtime = Some(runtime.clone());
        self.sync_lifecycle_refresh_task(cx);
        self.sync_snapshot_polling(cx);
        self.retire_foreign_container_state(cx);

        let stale = self.pool_refresh_is_stale(MONITOR_POOL_REFRESH_INTERVAL);
        if force_pool_refresh || stale {
            self.refresh_pool_snapshot(cx);
        }
        if !visibility.sidebar_is_visible() {
            // Runtime tabs only need pool and topology snapshots. Resource
            // samplers belong to the mounted Host Tools sidebar.
            self.stop_page_sampling();
            self.cancel_page_reads(cx);
            return;
        }

        let connections = self.monitor_connections();
        let selected_missing = self.selected_connection_id().is_none_or(|selected| {
            !connections
                .iter()
                .any(|connection| connection.connection_id == selected)
        });
        self.sync_live_connections(connections, sampling_config, runtime, cx);
        if selected_missing
            && self.active_tool() == ContextSidebarTool::Tmux
            && self.host_tmux.mux.provider.is_some()
        {
            self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
        }
    }

    pub(crate) fn sync_live_connections(
        &mut self,
        connections: Vec<MonitorConnectionOption>,
        sampling_config: oxideterm_connection_monitor::ResourceSamplingConfig,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) {
        let live_connection_ids = connections
            .iter()
            .map(|connection| connection.connection_id.as_str())
            .collect::<HashSet<_>>();
        let container_owner_gone = self
            .host_container
            .discovery_connection_id
            .as_deref()
            .is_some_and(|id| !live_connection_ids.contains(id))
            || self
                .host_container
                .snapshot_connection_id
                .as_deref()
                .is_some_and(|id| !live_connection_ids.contains(id));
        if container_owner_gone {
            // Disconnected monitor entries no longer have a live route. A
            // fresh session with the same ID must start with no old inventory.
            self.reset_container_connection_state(cx);
        }
        if connections.is_empty() {
            self.take_selected_connection(cx);
            self.stop_page_sampling();
            return;
        }

        let live_connection_ids = connections
            .into_iter()
            .map(|connection| connection.connection_id)
            .collect::<Vec<_>>();
        let Some(_) = self.ensure_selected_connection(&live_connection_ids, cx) else {
            return;
        };
        // The selection can move here when the previous host disappears, which
        // happens after the lifecycle refresh already retired container state.
        // Retire again before the probe flips the discovery marker to this
        // connection, otherwise the previous host's engines would be shown as
        // this host's until the new result lands.
        self.retire_foreign_container_state(cx);
        self.sampling_config = sampling_config;
        self.lifecycle_runtime = Some(runtime);
        self.sync_selected_sampling(cx);
    }

    pub(crate) fn effective_sampling_config(
        &self,
    ) -> oxideterm_connection_monitor::ResourceSamplingConfig {
        use ContextSidebarTool::*;
        let mut config = self.sampling_config;
        let tool = self.active_tool();
        let enabled =
            self.visibility.sidebar_is_visible() && tool.monitoring_enabled(&self.monitoring);
        config.system &= enabled && tool == Monitor;
        config.gpu &= enabled && tool == Monitor;
        config.docker &= enabled && tool == Monitor;
        config.processes &= enabled && tool == Processes;
        config.containers &= enabled && tool == Container;
        config
    }

    pub(crate) fn sync_selected_sampling(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_connection_id_owned();
        let config = self.effective_sampling_config();
        for id in self.profiler_connection_ids() {
            if selected.as_deref() != Some(id.as_str())
                || config.is_empty()
                || self.running_config != Some(config)
            {
                self.remove_profiler_connection(&id);
            }
        }
        let Some(runtime) = self.lifecycle_runtime.clone() else {
            return;
        };
        let gpu = self.active_tool() == ContextSidebarTool::Gpu
            && self.visibility.sidebar_is_visible()
            && self.monitoring.gpu_enabled
            && selected.is_some();
        self.sync_gpu_sampling(gpu, selected.clone(), runtime.clone(), cx);
        let Some(connection_id) = selected.filter(|_| !config.is_empty()) else {
            return;
        };
        if self.profiler_connection_missing(&connection_id) {
            self.start_profiler(connection_id, config, runtime, cx);
        }
        if self.active_tool() == ContextSidebarTool::Container && self.monitoring.docker_enabled {
            // Detection is one-shot per connection; the panel refreshes it on
            // demand and after every mutation.
            self.request_container_discovery_if_needed(cx);
        }
    }

    pub fn apply_monitoring_settings(
        &mut self,
        visibility: HostToolsVisibility,
        monitoring: oxideterm_settings::HostToolsSettings,
        sampling_config: oxideterm_connection_monitor::ResourceSamplingConfig,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) {
        self.visibility = visibility;
        self.monitoring = monitoring;
        self.sampling_config = sampling_config;
        self.lifecycle_runtime = Some(runtime);
        if !visibility.sidebar_is_visible()
            || !self.active_tool().monitoring_enabled(&self.monitoring)
        {
            self.cancel_page_reads(cx);
        }
        self.sync_selected_sampling(cx);
        self.sync_snapshot_polling(cx);
    }
}
