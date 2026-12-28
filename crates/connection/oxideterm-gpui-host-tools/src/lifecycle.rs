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
        #[cfg(not(target_family = "wasm"))]
        self.stop_docker_monitor();
        self.host_container.capture_epoch = self.host_container.capture_epoch.wrapping_add(1);
        self.clear_container_discovery_state(cx);
        self.host_container.snapshot = None;
        self.host_container.snapshot_inventory_at = None;
        self.host_container.snapshot_connection_id = None;
        self.host_container.snapshot_running = false;
        self.host_container.stats = None;
        self.host_container.stats_at = None;
        self.host_container.rows.take();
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
            self.host_container.stats_at = None;
            self.host_container.rows.take();
            self.host_container.stats_error = None;
            self.host_container.stats_running = false;
            self.host_container.registries = None;
            self.host_container.registries_error = None;
            self.host_container.registries_running = false;
        }
        cx.notify();
    }

    pub fn retire_connection_for_policy(&mut self, id: &str, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        self.retire_ai_reads();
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
            ContextSidebarTool::Packages => self.host_packages.snapshot_in_flight,
            ContextSidebarTool::Schedules => self.host_schedules.snapshot_in_flight,
            ContextSidebarTool::Tmux => {
                self.host_tmux.snapshot_in_flight || self.host_tmux.mux.snapshot_running.is_some()
            }
            ContextSidebarTool::Redis => {
                self.host_redis.snapshot_in_flight || self.host_redis.keys_in_flight
            }
            ContextSidebarTool::Container => {
                self.host_container.discovery_running
                    || self.host_container.snapshot_running
                    || self.host_container.registries_running
            }
            _ => false,
        }
    }

    fn snapshot_interval(&self, tool: ContextSidebarTool) -> Option<u64> {
        tool.sampling_interval_secs(&self.monitoring)
            .map(oxideterm_settings::clamp_snapshot_sampling_interval_secs)
            .filter(|secs| *secs > 0)
    }

    fn poll_period(secs: u64, active: bool) -> Duration {
        Duration::from_secs(if active { secs } else { secs.saturating_mul(3) })
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn snapshot_idle_timeout(&self, tool: ContextSidebarTool) -> Duration {
        // Background windows poll less often. Expiring at the next tick
        // would force a fresh login on every background capture.
        match self.snapshot_interval(tool) {
            Some(secs) if tool.supports_optional_snapshot_polling() => {
                Self::poll_period(secs, self.window_active) * 3
            }
            _ => Duration::from_secs(30),
        }
    }

    fn snapshot_poll_target(&self) -> Option<(ContextSidebarTool, &str, u64, bool)> {
        let tool = self.active_tool();
        if !self.visibility.sidebar_is_visible()
            || self.commands_paused()
            || !tool.supports_optional_snapshot_polling()
            || !tool.monitoring_enabled(&self.monitoring)
        {
            return None;
        }
        let secs = self.snapshot_interval(tool)?;
        let connection_id = self.selected_connection_id()?;
        Some((tool, connection_id, secs, self.window_active))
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
        if self.poll_failure().stopped {
            return;
        }
        let interval = Self::poll_period(secs, active);
        let mut next = self.retry_delay_remaining().unwrap_or(interval);
        let executor = cx.background_executor().clone();
        self.snapshot_poll_task = Some(cx.spawn(async move |host_tools, cx| {
            loop {
                executor.timer(next).await;
                next = interval;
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
            self.global_monitoring().clone(),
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
        let was_visible = self.visibility.sidebar_is_visible();
        let canvas_opened = visibility.canvas_is_visible() && !self.visibility.canvas_is_visible();
        let enabled = self.active_tool().monitoring_enabled(&self.monitoring);
        self.set_page_visibility(visibility);
        self.set_monitoring_defaults(monitoring, cx);
        self.sampling_config = sampling_config;
        self.lifecycle_runtime = Some(runtime.clone());
        self.sync_lifecycle_refresh_task(cx);
        self.sync_snapshot_polling(cx);
        self.retire_foreign_container_state(cx);

        let stale = self.pool_refresh_is_stale(MONITOR_POOL_REFRESH_INTERVAL);
        // A previously displayed pool still owns retirement bookkeeping.
        // An unopened hidden panel has no such state to reconcile.
        if force_pool_refresh
            || canvas_opened
            || (stale && (visibility.is_visible() || self.last_pool_refresh.is_some()))
        {
            self.refresh_pool_snapshot(cx);
        }
        if !visibility.sidebar_is_visible() {
            // Runtime tabs only need pool and topology snapshots. Resource
            // samplers belong to the mounted Host Tools sidebar.
            if was_visible {
                // Other views may need to resume their own sampling after the page releases it.
                cx.notify();
                let tool = self.active_tool();
                if !self.resumed_read
                    && self.poll_in_flight(tool)
                    && !self.snapshot_exists()
                    && tool
                        .sampling_interval_secs(&self.monitoring)
                        .unwrap_or_default()
                        == 0
                {
                    self.resume_read = self.selected_connection_id_owned().map(|id| (id, tool));
                }
                self.cancel_page_prompts(cx);
            }
            self.stop_page_sampling();
            self.pause_page_reads(cx);
            return;
        }

        let connections = self.monitor_connection_ids();
        let first = self.prepare_page_selection(cx);
        self.sync_live_connections(connections, sampling_config, runtime, cx);
        let resume = self.resume_read.take().is_some_and(|(id, tool)| {
            Some(id.as_str()) == self.selected_connection_id()
                && tool == self.active_tool()
                && !self.snapshot_exists()
        });
        if resume {
            self.resumed_read = true;
        }
        if (first || resume || !enabled)
            && self.active_tool().monitoring_enabled(&self.monitoring)
            && !matches!(
                self.active_tool(),
                ContextSidebarTool::Monitor
                    | ContextSidebarTool::Processes
                    | ContextSidebarTool::Gpu
                    | ContextSidebarTool::Container
            )
        {
            self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
        }
    }

    pub(crate) fn sync_live_connections(
        &mut self,
        live_connection_ids: Vec<String>,
        sampling_config: oxideterm_connection_monitor::ResourceSamplingConfig,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) {
        let gone = |id: &str| !live_connection_ids.iter().any(|live| live == id);
        let container_owner_gone = self
            .host_container
            .discovery_connection_id
            .as_deref()
            .is_some_and(gone)
            || self
                .host_container
                .snapshot_connection_id
                .as_deref()
                .is_some_and(gone);
        if container_owner_gone {
            // Disconnected monitor entries no longer have a live route. A
            // fresh session with the same ID must start with no old inventory.
            self.reset_container_connection_state(cx);
        }
        if live_connection_ids.is_empty() {
            self.take_selected_connection(cx);
            self.stop_page_sampling();
            return;
        }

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
        let settings = &self.monitoring;
        let selected = self.selected_tool_overrides();
        use oxideterm_settings::HostToolId;
        if let Some(enabled) = selected.get(HostToolId::Monitor).enabled {
            config.system = enabled;
            config.gpu = enabled && settings.gpu_enabled;
        }
        if let Some(enabled) = selected.get(HostToolId::Gpu).enabled {
            config.gpu = config.system && enabled;
        }
        if let Some(enabled) = selected.get(HostToolId::Processes).enabled {
            config.processes = enabled;
        }
        if let Some(enabled) = selected.get(HostToolId::Container).enabled {
            config.docker = enabled;
            config.containers = enabled;
        }
        config.sample_interval_secs = settings.monitor_sampling_interval_secs;
        config.processes_interval_secs = settings.processes_sampling_interval_secs;
        config.container_interval_secs = settings.container_sampling_interval_secs;
        let tool = self.active_tool();
        let enabled =
            self.visibility.sidebar_is_visible() && tool.monitoring_enabled(&self.monitoring);
        config.system &= enabled && tool == Monitor;
        config.gpu &= enabled && tool == Monitor;
        config.docker &= enabled && tool == Monitor;
        config.processes &= enabled && tool == Processes;
        config.containers &= enabled && tool == Container;
        // Ignore intervals for inactive paths when comparing the live sampler configuration.
        let defaults = oxideterm_connection_monitor::ResourceSamplingConfig::default();
        if !config.system {
            config.sample_interval_secs = defaults.sample_interval_secs;
        }
        if !config.processes {
            config.processes_interval_secs = defaults.processes_interval_secs;
        }
        if !config.containers {
            config.container_interval_secs = defaults.container_interval_secs;
        }
        config
    }

    pub(crate) fn sync_selected_sampling(&mut self, cx: &mut Context<Self>) {
        self.sync_page_transport(cx);
        if self.waiting_for_transport() || self.commands_paused() {
            self.stop_page_sampling();
            return;
        }
        let selected = self.selected_connection_id_owned();
        #[cfg(not(target_family = "wasm"))]
        if self.sync_docker_monitor() {
            return;
        }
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
        let was_enabled = self.active_tool().monitoring_enabled(&self.monitoring);
        self.set_page_visibility(visibility);
        self.set_monitoring_defaults(monitoring, cx);
        self.sampling_config = sampling_config;
        self.lifecycle_runtime = Some(runtime);
        if !was_enabled && self.active_tool().monitoring_enabled(&self.monitoring) {
            self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
        }
        if !visibility.sidebar_is_visible()
            || !self.active_tool().monitoring_enabled(&self.monitoring)
        {
            self.pause_page_reads(cx);
        }
        self.sync_selected_sampling(cx);
        self.sync_snapshot_polling(cx);
    }
}
