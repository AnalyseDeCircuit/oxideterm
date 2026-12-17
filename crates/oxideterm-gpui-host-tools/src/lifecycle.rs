use super::*;

impl Drop for HostToolsEntity {
    fn drop(&mut self) {
        // A discovery probe can hold its SSH route for its full 40s timeout.
        // Releasing it here keeps Entity teardown from leaving that work behind.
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
        self.sync_snapshot_polling(cx);
        if !enabled {
            match tool {
                Container => {
                    self.cancel_container_discovery();
                    self.host_container.capture_epoch =
                        self.host_container.capture_epoch.wrapping_add(1);
                    // The bump retires the dialog's queued delivery as well, so
                    // close an in-flight dialog instead of leaving it loading.
                    if self.host_container.text_dialog_running.is_some() {
                        self.dismiss_container_text_dialog(cx);
                    }
                    self.host_container.discovery_failed_connection_id = None;
                    self.host_container.snapshot_running = false;
                    self.host_container.stats_running = false;
                    self.host_container.registries_running = false;
                    self.host_container.stats = None;
                    self.host_container.stats_error = None;
                }
                Services => self.pause_service_refreshes(),
                Redis => {
                    // Dropping queued and running reads makes their deliveries stale.
                    self.ui.clear_input_focus();
                    self.host_redis.snapshot_pending = None;
                    self.host_redis.keys_pending = None;
                    self.host_redis.snapshot_running = None;
                    self.host_redis.snapshot_in_flight = false;
                    self.host_redis.keys_running = None;
                    self.host_redis.keys_in_flight = false;
                }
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
        let interval = Duration::from_secs(if active { secs } else { secs.saturating_mul(3) });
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
                    host_tools.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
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
        let gpu_visible = self.monitoring.gpu_enabled
            && visibility.sidebar_is_visible()
            && self.active_tool() == ContextSidebarTool::Gpu;
        let selected_connection_id = self.selected_connection_id_owned();
        self.sync_gpu_sampling(gpu_visible, selected_connection_id, runtime.clone(), cx);

        let stale = self.pool_refresh_is_stale(MONITOR_POOL_REFRESH_INTERVAL);
        if force_pool_refresh || stale {
            self.refresh_pool_snapshot(cx);
        }
        if !visibility.sidebar_is_visible() {
            // Runtime tabs only need pool and topology snapshots. Resource
            // samplers belong to the mounted Host Tools sidebar.
            self.stop_profiler_sampling();
            self.pause_service_refreshes();
            return;
        }

        let connections = self.monitor_connections();
        let selected_missing = self.selected_connection_id().is_none_or(|selected| {
            !connections
                .iter()
                .any(|connection| connection.connection_id == selected)
        });
        let profiler_missing = self
            .selected_connection_id()
            .is_some_and(|connection_id| self.profiler_connection_missing(connection_id));
        if force_pool_refresh || stale || selected_missing || profiler_missing {
            // Re-showing Host Tools must restart the page profiler even when
            // the selected connection and cached pool snapshot stayed stable.
            self.sync_live_connections(connections, sampling_config, runtime, cx);
            if selected_missing
                && self.active_tool() == ContextSidebarTool::Tmux
                && self.host_tmux.mux.provider.is_some()
            {
                self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
            }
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
        for connection_id in self.profiler_connection_ids() {
            if !live_connection_ids.contains(connection_id.as_str()) {
                self.remove_profiler_connection(&connection_id);
            }
        }
        if connections.is_empty() {
            if let Some(connection_id) = self.take_selected_connection(cx) {
                self.remove_profiler_connection(&connection_id);
            }
            return;
        }

        let live_connection_ids = connections
            .into_iter()
            .map(|connection| connection.connection_id)
            .collect::<Vec<_>>();
        let Some(connection_id) = self.ensure_selected_connection(&live_connection_ids, cx) else {
            return;
        };
        // The selection can move here when the previous host disappears, which
        // happens after the lifecycle refresh already retired container state.
        // Retire again before the probe flips the discovery marker to this
        // connection, otherwise the previous host's engines would be shown as
        // this host's until the new result lands.
        self.retire_foreign_container_state(cx);
        if !self.visibility.sidebar_is_visible() || sampling_config.is_empty() {
            self.stop_profiler_sampling();
            return;
        }
        if self.profiler_connection_missing(&connection_id) {
            self.start_profiler(connection_id, sampling_config, runtime, cx);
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
        self.lifecycle_runtime = Some(runtime.clone());
        if sampling_config.is_empty() || !visibility.sidebar_is_visible() {
            self.stop_profiler_sampling();
        } else {
            for connection_id in self.profiler_connection_ids() {
                self.start_profiler(connection_id, sampling_config, runtime.clone(), cx);
            }
            self.sync_live_connections(
                self.monitor_connections(),
                sampling_config,
                runtime.clone(),
                cx,
            );
        }

        let gpu_visible = self.monitoring.gpu_enabled
            && visibility.sidebar_is_visible()
            && self.active_tool() == ContextSidebarTool::Gpu;
        let selected_connection_id = self.selected_connection_id_owned();
        self.sync_gpu_sampling(gpu_visible, selected_connection_id, runtime, cx);
        self.sync_snapshot_polling(cx);
    }
}
