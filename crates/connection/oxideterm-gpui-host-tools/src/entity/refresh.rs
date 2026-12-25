use super::*;
#[cfg(not(target_family = "wasm"))]
use oxideterm_connection_monitor::{SamplingTarget, container::ContainerEngine};

#[derive(Clone, Copy, Default)]
pub(crate) struct PollFailure {
    count: u32,
    deadline: Option<gpui::Instant>,
    pub(crate) stopped: bool,
}

impl HostToolsEntity {
    pub(crate) fn channel_ready(&self, id: &str) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.tool_channel_state(id) == oxideterm_ssh::CommandChannelState::Available
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = id;
            true
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn tool_channel_state(&self, id: &str) -> oxideterm_ssh::CommandChannelState {
        use oxideterm_ssh::CommandChannelState::*;
        let HostBackend::Desktop(host) = &self.backend else {
            return Available;
        };
        if id == LOCAL_HOST_CONNECTION_ID {
            return Available;
        }
        let Some(handle) = host.registry.get(id) else {
            return Unknown;
        };
        if !matches!(
            handle.state(),
            oxideterm_ssh::ConnectionState::Active | oxideterm_ssh::ConnectionState::Idle
        ) {
            return Unknown;
        }
        match handle.command_channel_state() {
            Unknown if handle.remote_env_detection_running() => Probing,
            state => state,
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn page_command_handle(&self) -> Option<oxideterm_ssh::SshConnectionHandle> {
        self.desktop_registry()?.get(self.selected_connection_id()?)
    }

    pub(crate) fn commands_paused(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        if let Some(handle) = self.page_command_handle() {
            return handle.command_channel_state().blocked() || handle.remote_env().is_none();
        }
        false
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn command_channels_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.visibility.sidebar_is_visible() {
            return;
        }
        if self.selected_connection_id() != Some(id) {
            if self.selector_open() {
                cx.notify();
            }
            return;
        }
        self.sync_snapshot_polling(cx);
        if self.commands_paused() {
            if self.page_command_handle().is_some_and(|h| {
                h.command_channel_state().blocked() || h.remote_env_diagnostics().is_some()
            }) {
                self.stop_page_sampling();
                self.cancel_page_reads(cx);
            }
        } else {
            self.expanded_probe_connection = None;
            self.sync_selected_sampling(cx);
            if !self.snapshot_exists()
                && !self.poll_in_flight(self.active_tool())
                && self.sampler_target().is_none()
            {
                self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn waiting_for_transport(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        if let HostBackend::Desktop(host) = &self.backend
            && let Some(id) = self.selected_connection_id()
            && let Some(handle) = host.registry.get(id)
        {
            use oxideterm_ssh::ConnectionState::*;
            return matches!(
                handle.state(),
                Connecting | LinkDown | Reconnecting | Disconnecting | Disconnected | Error(_)
            );
        }
        false
    }

    pub(crate) fn snapshot_allowed(&self, retry_stopped: bool) -> bool {
        let status = self.refresh_state();
        !status.busy && status.retry_after_secs == 0 && (!status.stopped || retry_stopped)
    }

    pub(crate) fn snapshot_exists(&self) -> bool {
        use ContextSidebarTool::*;
        match self.active_tool() {
            Services => self.host_services.snapshot.is_some(),
            Logs => self.host_logs.snapshot.is_some(),
            Ports => self.host_ports.snapshot.is_some(),
            Filesystems => self
                .selected_connection_id()
                .is_some_and(|id| self.host_filesystems.snapshot_for(id).is_some()),
            Packages => self.host_packages.snapshot.is_some(),
            Schedules => self.host_schedules.snapshot.is_some(),
            Tmux if self.host_tmux.mux.provider.is_some() => self.host_tmux.mux.snapshot.is_some(),
            Tmux => self.host_tmux.snapshot.is_some(),
            Redis => self.host_redis.snapshot.is_some(),
            _ => false,
        }
    }

    fn poll_key(&self, id: &str) -> (String, ContextSidebarTool, Option<Multiplexer>) {
        let tool = self.active_tool();
        let provider = if tool == ContextSidebarTool::Tmux {
            self.host_tmux.mux.provider
        } else {
            None
        };
        (id.to_owned(), tool, provider)
    }

    pub(crate) fn poll_failure(&self) -> PollFailure {
        self.selected_connection_id()
            .and_then(|id| self.poll_failures.get(&self.poll_key(id)).copied())
            .unwrap_or_default()
    }

    pub(crate) fn retry_delay_remaining(&self) -> Option<Duration> {
        self.poll_failure()
            .deadline
            .map(|at| at.saturating_duration_since(self.clock.now()))
    }

    pub(crate) fn record_poll_result(
        &mut self,
        tool: ContextSidebarTool,
        id: &str,
        success: bool,
        cx: &mut Context<Self>,
    ) {
        if self.active_tool() != tool
            || self.selected_connection_id() != Some(id)
            || self.commands_paused()
        {
            return;
        }
        use ContextSidebarTool::*;
        let unavailable = match tool {
            Logs => self
                .host_logs
                .snapshot
                .as_ref()
                .is_some_and(|s| matches!(s.status, ResourceLogStatus::Unavailable)),
            Ports => self
                .host_ports
                .snapshot
                .as_ref()
                .is_some_and(|s| matches!(s.status, ResourcePortStatus::Unavailable)),
            Services => self
                .host_services
                .snapshot
                .as_ref()
                .is_some_and(|s| matches!(s.status, ResourceServiceStatus::Unavailable)),
            Filesystems => self
                .host_filesystems
                .snapshot_for(id)
                .is_some_and(|s| matches!(s.status, ResourceFilesystemStatus::Unavailable)),
            Schedules => self
                .host_schedules
                .snapshot
                .as_ref()
                .is_some_and(|s| matches!(s.status, ResourceScheduledTaskStatus::Unavailable)),
            Packages => self
                .host_packages
                .snapshot
                .as_ref()
                .is_some_and(|s| matches!(s.status, ResourcePackageStatus::Unavailable)),
            Tmux if self.host_tmux.mux.provider.is_some() => {
                self.host_tmux.mux.snapshot.as_ref().is_some_and(|s| {
                    matches!(
                        s.status,
                        oxideterm_connection_monitor::multiplexer::MuxStatus::Unavailable
                    )
                })
            }
            Tmux => self
                .host_tmux
                .snapshot
                .as_ref()
                .is_some_and(|s| matches!(s.status, ResourceTmuxStatus::Unavailable)),
            Redis => self
                .host_redis
                .snapshot
                .as_ref()
                .is_some_and(|s| matches!(s.status, ResourceRedisStatus::Unavailable)),
            _ => false,
        };
        let key = self.poll_key(id);
        let interval = tool
            .sampling_interval_secs(&self.monitoring)
            .unwrap_or_default();
        if success {
            if self.poll_failures.remove(&key).is_none() {
                return;
            }
        } else if unavailable {
            self.poll_failures.insert(
                key,
                PollFailure {
                    stopped: true,
                    ..Default::default()
                },
            );
        } else if interval > 0 && tool.supports_optional_snapshot_polling() {
            let entry = self.poll_failures.entry(key).or_default();
            if entry.stopped {
                return;
            }
            entry.count += 1;
            entry.stopped = entry.count >= 3;
            let base = if self.window_active {
                interval
            } else {
                interval.saturating_mul(3)
            };
            entry.deadline = (!entry.stopped).then(|| {
                self.clock.now()
                    + Duration::from_secs(base.saturating_mul(1 << entry.count).min(base.max(120)))
            });
        } else {
            return;
        }
        self.snapshot_poll_key = None;
        self.sync_snapshot_polling(cx);
        cx.notify();
    }

    #[cfg(not(target_family = "wasm"))]
    fn sampler_target(&self) -> Option<SamplingTarget> {
        use ContextSidebarTool::*;
        Some(match self.active_tool() {
            Monitor => SamplingTarget::Monitor,
            Processes => SamplingTarget::Processes,
            Gpu => SamplingTarget::Gpu,
            Container => SamplingTarget::Containers,
            _ => return None,
        })
    }

    #[cfg(not(target_family = "wasm"))]
    fn stopped_parts(&self, id: &str) -> Vec<SamplingTarget> {
        use SamplingTarget::*;
        let mut parts = Vec::new();
        let mut collect = |target| {
            if self.profiler_registry.sampling_status(id, target).stopped {
                parts.push(target);
            }
        };
        match self.active_tool() {
            ContextSidebarTool::Monitor => {
                if self.monitoring.gpu_enabled {
                    collect(MonitorGpu);
                }
                if self.monitoring.docker_enabled {
                    collect(MonitorDocker);
                }
            }
            ContextSidebarTool::Container => {
                for engine in ContainerEngine::ALL {
                    collect(Engine(engine));
                }
            }
            _ => {}
        }
        parts
    }

    pub fn refresh_state(&self) -> HostToolRefreshState {
        let mut state = HostToolRefreshState {
            busy: self.poll_in_flight(self.active_tool()) || self.waiting_for_transport(),
            ..Default::default()
        };
        #[cfg(not(target_family = "wasm"))]
        let Some(id) = self.selected_connection_id() else {
            return state;
        };
        #[cfg(not(target_family = "wasm"))]
        if let Some(handle) = self.page_command_handle() {
            if handle.remote_env_diagnostics().is_some() && self.channel_ready(id) {
                state.stopped = true;
                return state;
            }
            if self.commands_paused() {
                state.busy = true;
                return state;
            }
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(session) = self.docker_monitor() {
            state.busy = session.sample.as_ref().is_none_or(Result::is_err);
            return state;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(target) = self.sampler_target() {
            let status = self.profiler_registry.sampling_status(id, target);
            state.stopped = status.stopped;
            state.partial_stop = !self.stopped_parts(id).is_empty();
            state.busy |= status.in_flight;
            state.failures = status.failures;
            state.retry_after_secs = status.retry_after.as_secs_f64().ceil() as u64;
            return state;
        }
        let failure = self.poll_failure();
        state.failures = failure.count;
        state.stopped = failure.stopped;
        state.retry_after_secs = self
            .retry_delay_remaining()
            .unwrap_or_default()
            .as_secs_f64()
            .ceil() as u64;
        state
    }

    pub fn refresh_current_tool(&mut self, retry_stopped: bool, cx: &mut Context<Self>) {
        let Some(id) = self.selected_connection_id_owned() else {
            return;
        };
        let tool = self.active_tool();
        if !self.visibility.sidebar_is_visible()
            || !tool.monitoring_enabled(&self.monitoring)
            || !self.snapshot_allowed(retry_stopped)
        {
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        if retry_stopped
            && self.channel_ready(&id)
            && self
                .page_command_handle()
                .is_some_and(|handle| handle.remote_env_diagnostics().is_some())
            && let HostBackend::Desktop(host) = &self.backend
        {
            self.expanded_probe_connection = None;
            host.registry.retry_remote_env_detection(&id);
            cx.notify();
            return;
        }
        if retry_stopped {
            let state = self.refresh_state();
            #[cfg(not(target_family = "wasm"))]
            if let Some(target) = self.sampler_target() {
                if state.stopped {
                    if self.profiler_registry.request_reprobe(&id, target)
                        && tool == ContextSidebarTool::Gpu
                    {
                        self.request_gpu_refresh(id, cx);
                    }
                } else {
                    self.profiler_registry
                        .request_reprobes(&id, &self.stopped_parts(&id));
                }
                cx.notify();
                return;
            }
            if state.stopped {
                self.request_snapshot(HostSnapshotFeedback::Toast, true, cx);
            }
            return;
        }
        use ContextSidebarTool::*;
        match tool {
            Monitor | Processes => self.request_profiler_refresh(id, cx),
            Gpu => {
                #[cfg(not(target_family = "wasm"))]
                if matches!(self.backend, HostBackend::Desktop(_)) {
                    self.profiler_registry.request_gpu_refresh(&id);
                    return;
                }
                self.request_gpu_refresh(id, cx);
            }
            Container => self.refresh_host_container(id, cx),
            _ => self.request_active_tool_snapshot(HostSnapshotFeedback::Toast, cx),
        }
    }
}
