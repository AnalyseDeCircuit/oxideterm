use super::*;
use oxideterm_gpui_ui::select::{BrowserSelectKeyDirection, browser_select_next_index};

mod ai;
mod capture;
mod docker_actions;

use gpui::Task;
#[cfg(not(target_family = "wasm"))]
use oxideterm_connection_monitor::ResourceSampler;
use oxideterm_connection_monitor::multiplexer::Multiplexer;
use oxideterm_editor_core::utf16::replace_utf16;
use oxideterm_topology::ConnectionTopologySnapshot;

#[cfg(not(target_family = "wasm"))]
mod audit;
#[cfg(not(target_family = "wasm"))]
use audit::{AuditCaptureKind, HostAudit};
#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(not(target_family = "wasm"))]
use desktop::DesktopHost;

struct PendingHostCapture {
    target: HostCaptureTarget,
    #[cfg(not(target_family = "wasm"))]
    audit: Option<HostAudit>,
}

impl PendingHostCapture {
    async fn run_command_capture(
        self,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
    ) -> Result<HostCommandOutput, ()> {
        let result = self
            .target
            .run_command_capture(command, timeout, max_output_size)
            .await;
        #[cfg(not(target_family = "wasm"))]
        if let Some(audit) = self.audit {
            audit.finish_capture(&result);
        }
        result
    }
}

enum HostBackend {
    #[cfg(not(target_family = "wasm"))]
    Desktop(DesktopHost),
    Bridge(Box<dyn HostToolsBridge>),
}

/// Owns Host Tools sampling state independently from WorkspaceApp and SSH nodes.
pub struct HostToolsEntity {
    // This handle is private to the Entity. Host Tools exposes snapshots and
    // sampler acquisition only; page code cannot disconnect shared nodes.
    backend: HostBackend,
    pub(crate) updates: HostSamplerUpdates,
    bridge_gpu: Option<String>,
    #[cfg(not(target_family = "wasm"))]
    pub profiler_registry: ProfilerRegistry,
    pub(crate) sampler_delivery_wake: oxideterm_workspace::delivery::ActiveDeliveryWake,
    pub(crate) sampler_delivery_rx:
        std::sync::mpsc::Receiver<super::delivery::HostToolsSamplerDelivery>,
    // Reliable user-action results have their own wake and budget so sampler
    // traffic cannot delay a completed Host Tools operation.
    pub(crate) reliable_delivery_wake: oxideterm_workspace::delivery::ActiveDeliveryWake,
    pub(crate) reliable_delivery_tx: oxideterm_workspace::delivery::ActiveDeliverySender<
        super::delivery::HostToolsReliableDelivery,
    >,
    pub(crate) reliable_delivery_rx:
        std::sync::mpsc::Receiver<super::delivery::HostToolsReliableDelivery>,
    // Search, list, expansion, and dialog state belongs to the shared Host
    // Tools surface rather than whichever workspace mount renders it.
    pub ui: HostToolsUiState,
    pub(crate) host_process_actions: HostProcessActionsState,
    pub(crate) host_docker_operations: HostDockerOperationsState,
    pub host_container: HostContainerState,
    pub(crate) host_services: HostServicesState,
    pub host_redis: HostRedisState,
    pub(crate) host_tmux: HostTmuxState,
    pub(crate) host_gpu: HostGpuViewState,
    pub(crate) host_logs: HostLogsState,
    pub(crate) host_ports: HostPortsState,
    pub(crate) host_filesystems: FilesystemPanel,
    pub(crate) host_packages: HostPackagesState,
    pub(crate) host_schedules: HostSchedulesState,
    pub active_runtime_section: ConnectionRuntimeSection,
    pub previous_runtime_section: ConnectionRuntimeSection,
    selected_connection_id: Option<String>,
    selector_open: bool,
    selector_highlighted_index: Option<usize>,
    selector_focus_origin: Option<BrowserFocusOrigin>,
    selector_scroll_handle: gpui::ScrollHandle,
    // Tool state survives sidebar navigation and visibility changes.
    active_tool: ContextSidebarTool,
    // Visibility is an Entity lifecycle input. It controls only page-scoped
    // sampling and never owns or releases shared SSH transports.
    pub visibility: HostToolsVisibility,
    // These inputs let the Entity refresh its own samplers after an action.
    // The runtime handle has no registry release or disconnect capability.
    pub(crate) lifecycle_runtime: Option<HostToolsRuntime>,
    pub(crate) sampling_config: oxideterm_connection_monitor::ResourceSamplingConfig,
    // Host Tools receives one read-only settings snapshot. Persistent writes
    // remain owned by SettingsStore and are applied back through lifecycle.
    pub monitoring: oxideterm_settings::HostToolsSettings,
    connection_labels: HashMap<String, String>,
    pub(crate) messages: Option<HostToolsMessages>,
    pub(crate) lifecycle_refresh_task: Option<Task<()>>,
    pub(crate) running_config: Option<oxideterm_connection_monitor::ResourceSamplingConfig>,
    pub(crate) snapshot_failures: u32,
    #[cfg(not(target_family = "wasm"))]
    snapshot_tasks: std::cell::RefCell<Vec<capture::SnapshotTask>>,
    pub(crate) snapshot_poll_task: Option<Task<()>>,
    pub(crate) snapshot_poll_key: Option<(ContextSidebarTool, String, u64, bool)>,
    pub(crate) window_active: bool,
    #[cfg(all(test, not(target_family = "wasm")))]
    test_resource_sampler: Option<Arc<dyn ResourceSampler>>,
    #[cfg(test)]
    test_snapshot_dispatches: Option<Vec<ContextSidebarTool>>,
    pool_stats: Option<ConnectionPoolMonitorStats>,
    pool_summaries: Vec<ConnectionPoolEntrySummary>,
    topology_snapshot: Option<ConnectionTopologySnapshot>,
    last_pool_refresh: Option<Instant>,
    // Topology interactions belong to the shared Host Tools surface, not to
    // the workspace window that happens to render the graph.
    pub topology_transform: TopologyTransform,
    pub(crate) topology_drag: Option<TopologyDragState>,
    pub topology_menu: Option<TopologyNodeMenuState>,
    pub(crate) runtime_canvas: crate::topology::RuntimeCanvasState,
    compact_monitor_list_state: ListState,
    compact_monitor_list_cache: RefCell<VirtualListSignatureCache>,
    monitor_expanded_cpu_connections: RefCell<HashSet<String>>,
}

impl HostToolsEntity {
    #[cfg(not(target_family = "wasm"))]
    fn desktop_registry(&self) -> Option<&SshConnectionRegistry> {
        match &self.backend {
            HostBackend::Desktop(host) => Some(&host.registry),
            HostBackend::Bridge(_) => None,
        }
    }

    pub(crate) fn profiler_current(
        &self,
        id: &str,
    ) -> Option<(
        Option<ResourceMetrics>,
        oxideterm_connection_monitor::ProfilerState,
    )> {
        match &self.backend {
            HostBackend::Bridge(b) => b.profiler_snapshot(id).map(|s| (s.metrics, s.state)),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => self.profiler_registry.current(id),
        }
    }
    pub(crate) fn profiler_failure(
        &self,
        id: &str,
    ) -> Option<oxideterm_connection_monitor::ProfilerFailure> {
        match &self.backend {
            HostBackend::Bridge(b) => b.profiler_snapshot(id).and_then(|s| s.failure),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => self.profiler_registry.failure(id),
        }
    }
    pub(crate) fn profiler_trend_history(
        &self,
        id: &str,
    ) -> Vec<oxideterm_connection_monitor::ResourceTrendSample> {
        match &self.backend {
            HostBackend::Bridge(b) => b
                .profiler_snapshot(id)
                .into_iter()
                .flat_map(|s| s.history)
                .map(|m| oxideterm_connection_monitor::ResourceTrendSample {
                    timestamp_ms: m.timestamp_ms,
                    cpu_percent: m.cpu_percent,
                    rx_bytes_per_sec: m.net_rx_bytes_per_sec,
                    tx_bytes_per_sec: m.net_tx_bytes_per_sec,
                })
                .collect(),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => self.profiler_registry.trend_history(id),
        }
    }
    fn cancel_bridge_captures(&self, id: Option<&str>) {
        match &self.backend {
            HostBackend::Bridge(b) => b.cancel_captures(id),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => {}
        }
    }
    pub(crate) fn stop_page_sampling(&mut self) {
        self.stop_profiler_sampling();
        match &self.backend {
            HostBackend::Bridge(b) => {
                if let Some(id) = self.bridge_gpu.take() {
                    b.stop_gpu(&id);
                }
                b.cancel_captures(None);
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => {
                if let Some(task) = self.host_gpu.sampling_task.take() {
                    task.stop();
                }
            }
        }
    }
    pub(crate) fn is_local_target(&self, id: &str) -> bool {
        match &self.backend {
            HostBackend::Bridge(b) => b.is_local(id),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => id == LOCAL_HOST_CONNECTION_ID,
        }
    }
    pub(crate) fn active_gpu_id(&self) -> Option<&str> {
        match &self.backend {
            HostBackend::Bridge(_) => self.bridge_gpu.as_deref(),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => self
                .host_gpu
                .sampling_task
                .as_ref()
                .map(|task| task.connection_id()),
        }
    }
    pub fn window_modal_snapshot(&self) -> Option<HostToolsWindowModalSnapshot> {
        if self.host_schedules.logs_dialog.is_some() {
            Some(HostToolsWindowModalSnapshot::ScheduleLogs)
        } else if let Some(confirm) = self.host_schedules.pending_confirm.as_ref() {
            Some(HostToolsWindowModalSnapshot::ScheduleConfirm(
                confirm.presence.phase(),
            ))
        } else if self.host_tmux.mux.read.is_some() {
            Some(HostToolsWindowModalSnapshot::MuxRead)
        } else if self.ui.host_mux_input_dialog.is_some() {
            Some(HostToolsWindowModalSnapshot::MuxInput)
        } else if let Some(confirm) = self.host_tmux.mux.confirm.as_ref() {
            Some(HostToolsWindowModalSnapshot::MuxConfirm(
                confirm.presence.phase(),
            ))
        } else if self.ui.host_tmux_input_dialog.is_some() {
            Some(HostToolsWindowModalSnapshot::TmuxInput)
        } else if let Some(confirm) = self.host_tmux.pending_confirm.as_ref() {
            Some(HostToolsWindowModalSnapshot::TmuxConfirm(
                confirm.presence.phase(),
            ))
        } else if self.host_services.logs_dialog.is_some() {
            Some(HostToolsWindowModalSnapshot::ServiceLogs)
        } else if let Some(confirm) = self.host_services.pending_confirm.as_ref() {
            Some(HostToolsWindowModalSnapshot::ServiceConfirm(
                confirm.presence.phase(),
            ))
        } else if self.ui.host_container_input_dialog.is_some() {
            Some(HostToolsWindowModalSnapshot::ContainerInput)
        } else if self.host_container.text_dialog.is_some() {
            Some(HostToolsWindowModalSnapshot::ContainerText)
        } else if let Some(confirm) = self.host_container.confirm.as_ref() {
            Some(HostToolsWindowModalSnapshot::ContainerConfirm(
                confirm.presence.phase(),
            ))
        } else if let Some(confirm) = self.host_packages.pending_confirm.as_ref() {
            Some(HostToolsWindowModalSnapshot::PackageConfirm(
                confirm.presence.phase(),
            ))
        } else {
            self.host_process_actions
                .pending_confirm
                .as_ref()
                .map(|confirm| {
                    HostToolsWindowModalSnapshot::ProcessConfirm(confirm.presence.phase())
                })
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn new(
        profiler_update_tx: tokio::sync::mpsc::Sender<()>,
        profiler_update_rx: tokio::sync::mpsc::Receiver<()>,
        ssh_registry: SshConnectionRegistry,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::initialize(
            HostBackend::Desktop(DesktopHost::new(ssh_registry, profiler_update_tx)),
            Some(profiler_update_rx),
            cx,
        )
    }

    pub fn with_bridge(bridge: Box<dyn HostToolsBridge>, cx: &mut Context<Self>) -> Self {
        Self::initialize(
            HostBackend::Bridge(bridge),
            #[cfg(not(target_family = "wasm"))]
            None,
            cx,
        )
    }

    fn initialize(
        backend: HostBackend,
        #[cfg(not(target_family = "wasm"))] profiler_update_rx: Option<
            tokio::sync::mpsc::Receiver<()>,
        >,
        cx: &mut Context<Self>,
    ) -> Self {
        let sampler_delivery_wake = oxideterm_workspace::delivery::ActiveDeliveryWake::default();
        let (sampler_delivery_tx, sampler_delivery_rx) =
            oxideterm_workspace::delivery::ActiveDeliverySender::channel_with_wake(
                sampler_delivery_wake.clone(),
            );
        #[cfg(not(target_family = "wasm"))]
        let (gpu_update_tx, gpu_update_rx) = tokio::sync::mpsc::unbounded_channel();
        let reliable_delivery_wake = oxideterm_workspace::delivery::ActiveDeliveryWake::default();
        let (reliable_delivery_tx, reliable_delivery_rx) =
            oxideterm_workspace::delivery::ActiveDeliverySender::channel_with_wake(
                reliable_delivery_wake.clone(),
            );
        let entity = Self {
            backend,
            updates: HostSamplerUpdates(sampler_delivery_tx),
            bridge_gpu: None,
            #[cfg(not(target_family = "wasm"))]
            profiler_registry: ProfilerRegistry::new(),
            sampler_delivery_wake,
            sampler_delivery_rx,
            reliable_delivery_wake,
            reliable_delivery_tx,
            reliable_delivery_rx,
            ui: HostToolsUiState::new(),
            host_process_actions: HostProcessActionsState::new(),
            host_docker_operations: HostDockerOperationsState::new(),
            host_container: HostContainerState::new(),
            host_services: HostServicesState::new(),
            host_redis: HostRedisState::new(),
            host_tmux: HostTmuxState::new(),
            host_gpu: HostGpuViewState::new(
                #[cfg(not(target_family = "wasm"))]
                gpu_update_tx,
            ),
            host_logs: HostLogsState::new(),
            host_ports: HostPortsState::new(),
            host_filesystems: FilesystemPanel::default(),
            host_packages: HostPackagesState::new(),
            host_schedules: HostSchedulesState::new(),
            active_runtime_section: ConnectionRuntimeSection::Overview,
            previous_runtime_section: ConnectionRuntimeSection::Overview,
            selected_connection_id: None,
            selector_open: false,
            selector_highlighted_index: None,
            selector_focus_origin: None,
            selector_scroll_handle: gpui::ScrollHandle::new(),
            active_tool: ContextSidebarTool::Monitor,
            visibility: HostToolsVisibility::Hidden,
            lifecycle_runtime: None,
            sampling_config: oxideterm_connection_monitor::ResourceSamplingConfig::default(),
            monitoring: oxideterm_settings::HostToolsSettings::default(),
            connection_labels: HashMap::new(),
            messages: None,
            lifecycle_refresh_task: None,
            running_config: None,
            snapshot_failures: 0,
            #[cfg(not(target_family = "wasm"))]
            snapshot_tasks: Default::default(),
            snapshot_poll_task: None,
            snapshot_poll_key: None,
            window_active: true,
            #[cfg(all(test, not(target_family = "wasm")))]
            test_resource_sampler: None,
            #[cfg(test)]
            test_snapshot_dispatches: None,
            pool_stats: None,
            pool_summaries: Vec::new(),
            topology_snapshot: None,
            last_pool_refresh: None,
            topology_transform: TopologyTransform::default(),
            topology_drag: None,
            topology_menu: None,
            runtime_canvas: crate::topology::RuntimeCanvasState::default(),
            compact_monitor_list_state: tauri_virtual_list_state(
                0,
                ListAlignment::Top,
                TauriVirtualListSpec::new(
                    px(COMPACT_MONITOR_LIST_ESTIMATED_ROW_HEIGHT),
                    COMPACT_MONITOR_LIST_OVERSCAN,
                ),
            ),
            compact_monitor_list_cache: RefCell::new(VirtualListSignatureCache::default()),
            monitor_expanded_cpu_connections: RefCell::new(HashSet::new()),
        };
        #[cfg(not(target_family = "wasm"))]
        if let Some(rx) = profiler_update_rx {
            entity.forward_desktop_updates(rx, gpu_update_rx, cx);
        }
        entity.schedule_sampler_delivery(cx);
        entity.schedule_reliable_delivery(cx);
        entity
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn set_ssh_consumer_context(
        &mut self,
        node_router: NodeRouter,
        prompt_handler: Arc<dyn SshPromptHandler>,
        managed_key_resolver: ManagedKeyResolver,
    ) {
        if let HostBackend::Desktop(host) = &mut self.backend {
            host.set_consumer_context(node_router, prompt_handler, managed_key_resolver);
        }
    }

    pub fn focused_input_value(&self, input: HostToolsTextInput) -> Option<&str> {
        if input == HostToolsTextInput::FilesystemSearch {
            self.filesystem_search_value()
        } else {
            self.ui.input_value(input)
        }
    }
    pub fn filesystem_search_value(&self) -> Option<&str> {
        self.ui
            .input_is_focused(HostToolsTextInput::FilesystemSearch)
            .then(|| self.host_filesystems.query())
    }

    pub fn blur_input(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ui.focused_input.is_none() {
            return false;
        }
        self.ui.clear_input_focus();
        cx.notify();
        true
    }

    pub fn replace_text_input(
        &mut self,
        input: HostToolsTextInput,
        replacement_range: Option<std::ops::Range<usize>>,
        text: &str,
    ) -> bool {
        if input == HostToolsTextInput::FilesystemSearch {
            if !self.ui.input_is_focused(input) {
                return false;
            }
            self.host_filesystems.replace_query(replacement_range, text);
            return true;
        }
        let Some(value) = self.ui.input_value_mut(input) else {
            return false;
        };
        replace_utf16(value, replacement_range, text);
        // Search edits invalidate expansion identities owned by the same
        // surface; command inputs preserve their surrounding action state.
        match input {
            HostToolsTextInput::ProcessSearch => self.ui.host_process_expanded_pid = None,
            HostToolsTextInput::ServiceSearch => self.ui.host_service_expanded_id = None,
            HostToolsTextInput::LogSearch => self.host_logs.expanded_index = None,
            HostToolsTextInput::TmuxSearch => {
                self.ui.host_tmux_expanded_session_id = None;
                self.ui.host_tmux_expanded_window_id = None;
            }
            // The multiplexer tree reveals search matches without mutating the
            // click-managed expansion set, so an edit needs no reset here.
            HostToolsTextInput::PortSearch => self.host_ports.expanded_index = None,
            HostToolsTextInput::ScheduleSearch => self.host_schedules.expanded_index = None,
            HostToolsTextInput::PackageSearch => self.host_packages.expanded_index = None,
            // The container search and dialog inputs own no expansion state.
            HostToolsTextInput::ContainerSearch
            | HostToolsTextInput::ContainerDialog
            | HostToolsTextInput::ContainerDialogRegistry
            | HostToolsTextInput::ContainerRunName
            | HostToolsTextInput::ContainerRunPorts
            | HostToolsTextInput::ContainerRunVolumes
            | HostToolsTextInput::ContainerRunCommand
            | HostToolsTextInput::MuxDialog => {}
            HostToolsTextInput::ProcessRenice
            | HostToolsTextInput::FilesystemSearch
            | HostToolsTextInput::TmuxDialog
            | HostToolsTextInput::RedisPassword
            | HostToolsTextInput::RedisRename
            | HostToolsTextInput::RedisSetValue
            | HostToolsTextInput::RedisSetValueField
            | HostToolsTextInput::RedisCreateKeyName
            | HostToolsTextInput::RedisCreateKeyValue
            | HostToolsTextInput::RedisCreateKeyField
            | HostToolsTextInput::RedisCreateKeyTtl
            | HostToolsTextInput::RedisTtl
            | HostToolsTextInput::RedisSearch => {}
        }
        true
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        self.sync_snapshot_polling(cx);
        #[cfg(not(target_family = "wasm"))]
        {
            let throttled = !active;
            self.profiler_registry.set_background_throttled(throttled);
            if let Some(task) = self.host_gpu.sampling_task.as_ref() {
                task.set_background_throttled(throttled);
            }
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn profiler_registry(&self) -> &ProfilerRegistry {
        &self.profiler_registry
    }

    pub fn refresh_pool_snapshot(&mut self, cx: &mut Context<Self>) {
        let mut reset_container = false;
        match &mut self.backend {
            HostBackend::Bridge(bridge) => {
                let pool = bridge.pool_snapshot();
                self.pool_stats = pool.stats;
                self.pool_summaries = pool.summaries;
                self.topology_snapshot = pool.topology;
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => {
                self.pool_stats = Some(host.registry.monitor_stats());
                self.pool_summaries = host.registry.list_connection_summaries();
                // A reconnect can complete between pool ticks without changing the logical ID.
                host.profiler_transports.retain(|id, expected| {
                    use oxideterm_ssh::ConnectionState;
                    let live = host.registry.get(id).is_some_and(|handle| {
                        matches!(
                            handle.state(),
                            ConnectionState::Active
                                | ConnectionState::Idle
                                | ConnectionState::Connecting
                        ) && handle.has_open_transport()
                            && handle.transport_identity().as_ref() == Some(&*expected)
                    });
                    if !live {
                        self.profiler_registry.remove(id);
                    }
                    live
                });
                if let Some((id, expected)) = host.container_discovery_transport.as_ref() {
                    use oxideterm_ssh::ConnectionState;
                    let live = host.registry.get(id).is_some_and(|handle| {
                        matches!(
                            handle.state(),
                            ConnectionState::Active
                                | ConnectionState::Idle
                                | ConnectionState::Connecting
                        ) && handle.has_open_transport()
                            && handle.transport_identity().as_ref() == Some(expected)
                    });
                    if !live {
                        host.container_discovery_transport = None;
                        reset_container = true;
                    }
                }
                self.topology_snapshot = Some(host.registry.connection_topology_snapshot());
            }
        }
        if reset_container {
            self.reset_container_connection_state(cx);
        }
        self.retire_stale_docker_action();
        self.last_pool_refresh = Some(Instant::now());
        cx.notify();
    }

    pub(crate) fn pool_refresh_is_stale(&self, interval: Duration) -> bool {
        self.last_pool_refresh
            .is_none_or(|last_refresh| last_refresh.elapsed() >= interval)
    }

    pub fn pool_stats_snapshot(&self) -> Option<ConnectionPoolMonitorStats> {
        self.pool_stats.clone()
    }

    pub fn pool_summaries_snapshot(&self) -> Vec<ConnectionPoolEntrySummary> {
        // Runtime views receive an immutable projection instead of borrowing
        // the registry-owned cache across GPUI rendering callbacks.
        self.pool_summaries.clone()
    }

    pub fn topology_snapshot(&self) -> Option<ConnectionTopologySnapshot> {
        self.topology_snapshot.clone()
    }

    pub fn set_connection_labels(
        &mut self,
        labels: HashMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        if self.connection_labels != labels {
            self.connection_labels = labels;
            cx.notify();
        }
    }

    pub fn monitor_connections(&self) -> Vec<MonitorConnectionOption> {
        match &self.backend {
            HostBackend::Bridge(bridge) => {
                let mut options = bridge.connections();
                apply_connection_labels(&mut options, &self.connection_labels);
                options
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => host.monitor_connections(
                &self.pool_summaries,
                self.messages.as_ref(),
                &self.connection_labels,
            ),
        }
    }

    pub(crate) fn connection_os_type(&self, connection_id: &str) -> Option<String> {
        match &self.backend {
            HostBackend::Bridge(bridge) => bridge.os_type(connection_id),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => host.connection_os_type(connection_id),
        }
    }

    /// Resolves the execution target for one Host Tools connection. The local
    /// target runs the same generated command lines without an SSH node.
    pub(crate) fn host_command_target(&self, connection_id: &str) -> Option<HostCaptureTarget> {
        match &self.backend {
            HostBackend::Bridge(bridge) => bridge.target(connection_id),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => host.host_command_target(connection_id),
        }
    }

    fn capture_target(
        &self,
        id: &str,
        #[cfg(not(target_family = "wasm"))] audit: Option<HostAudit>,
    ) -> Option<PendingHostCapture> {
        let Some(target) = self.host_command_target(id) else {
            #[cfg(not(target_family = "wasm"))]
            if let Some(audit) = audit {
                audit.unavailable();
            }
            return None;
        };
        Some(PendingHostCapture {
            target,
            #[cfg(not(target_family = "wasm"))]
            audit,
        })
    }

    pub(crate) fn remote_env_detection_running(&self, connection_id: &str) -> bool {
        match &self.backend {
            HostBackend::Bridge(bridge) => bridge.detecting_os(connection_id),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => host.remote_env_detection_running(connection_id),
        }
    }

    pub(crate) fn compact_monitor_list_state(&self) -> ListState {
        self.compact_monitor_list_state.clone()
    }

    pub(crate) fn sync_compact_monitor_list_signatures(&self, identity: &str, signatures: &[u64]) {
        sync_tauri_variable_list_state_by_signatures(
            &self.compact_monitor_list_state,
            &mut self.compact_monitor_list_cache.borrow_mut(),
            identity,
            signatures,
            TauriVirtualListSpec::new(
                px(COMPACT_MONITOR_LIST_ESTIMATED_ROW_HEIGHT),
                COMPACT_MONITOR_LIST_OVERSCAN,
            ),
        );
    }

    pub fn request_profiler_refresh(&mut self, connection_id: String, cx: &mut Context<Self>) {
        let config = self.effective_sampling_config();
        if self.selected_connection_id() != Some(connection_id.as_str()) || config.is_empty() {
            return;
        }
        match &self.backend {
            HostBackend::Bridge(bridge) => {
                if self.visibility.sidebar_is_visible() && !self.sampling_config.is_empty() {
                    bridge.refresh_profiler(&connection_id);
                    cx.notify();
                }
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => {
                if !host.connection_allows_host_tools(&connection_id) {
                    return;
                }
                if host
                    .registry
                    .get(&connection_id)
                    .is_some_and(|handle| handle.remote_env().is_none())
                {
                    host.registry.retry_remote_env_detection(&connection_id);
                    cx.notify();
                    return;
                }
                if self.profiler_registry.request_refresh(&connection_id) {
                    return;
                }
                let Some(runtime) = self.lifecycle_runtime.clone() else {
                    return;
                };
                self.start_profiler(connection_id, config, runtime, cx);
            }
        }
    }

    pub fn set_runtime_section(&mut self, section: ConnectionRuntimeSection) -> bool {
        if self.active_runtime_section == section {
            return false;
        }
        self.previous_runtime_section = self.active_runtime_section;
        self.active_runtime_section = section;
        true
    }

    pub fn reset_runtime_section(&mut self) {
        self.active_runtime_section = ConnectionRuntimeSection::Overview;
        self.previous_runtime_section = ConnectionRuntimeSection::Overview;
    }

    pub fn selected_connection_id(&self) -> Option<&str> {
        self.selected_connection_id.as_deref()
    }

    pub fn active_tool(&self) -> ContextSidebarTool {
        self.active_tool
    }

    pub fn select_tool(&mut self, tool: ContextSidebarTool, cx: &mut Context<Self>) -> bool {
        if tool == ContextSidebarTool::Container {
            // Opening the panel is the on-demand re-probe trigger for hosts that
            // released their sampling shell because no engine was found.
            if let Some(connection_id) = self.selected_connection_id_owned() {
                self.request_container_sampling_refresh(&connection_id);
            }
        }
        if self.active_tool == tool {
            return false;
        }
        self.cancel_page_reads(cx);
        self.snapshot_failures = 0;
        self.active_tool = tool;
        self.sync_selected_sampling(cx);
        self.sync_snapshot_polling(cx);
        cx.notify();
        true
    }

    /// Wake the background container sampler without restarting the profiler.
    /// Kept on the entity so every caller compiles on wasm, where the desktop
    /// profiler registry does not exist.
    pub(crate) fn request_container_sampling_refresh(&self, connection_id: &str) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.profiler_registry
                .request_container_refresh(connection_id)
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = connection_id;
            false
        }
    }

    pub(crate) fn spawn_redis_snapshot_capture(
        &self,
        command: String,
        request: HostRedisSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.host_command_target(&request.connection_id) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Probe output stays inside the Entity and is parsed before render.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let result = target
                .run_command_capture(&command, timeout, max_output_size)
                .await
                .map_err(|_| ());
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::RedisSnapshot(
                HostRedisSnapshotDelivery { request, result },
            ));
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Redis, &task);
        true
    }

    pub(crate) fn spawn_redis_keys_capture(
        &self,
        command: String,
        request: HostRedisKeysRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.host_command_target(&request.connection_id) else {
            return false;
        };
        // The password travels on the exec channel's stdin: never in argv, the
        // command text, an audit record, or a Debug formatter.
        let pattern = request.pattern.clone().unwrap_or_default();
        let Some(payload) = redis_stdin_payload(&request.password, &[&pattern]) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Browse output stays inside the Entity and is parsed before render.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let result = target
                .run_secret_command_capture_with_stdin(&command, payload, timeout, max_output_size)
                .await
                .map_err(|_| ());
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::RedisKeys(
                HostRedisKeysDelivery { request, result },
            ));
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Redis, &task);
        true
    }

    pub(crate) fn spawn_redis_value_capture(
        &self,
        command: String,
        request: HostRedisValueRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.host_command_target(&request.connection_id) else {
            return false;
        };
        // Password, database index and key ride the exec channel's stdin,
        // never the command line.
        let database = request.database.to_string();
        let Some(payload) = redis_stdin_payload(&request.password, &[&database, &request.key])
        else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let result = target
                .run_secret_command_capture_with_stdin(&command, payload, timeout, max_output_size)
                .await
                .map_err(|_| ());
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::RedisValue(
                HostRedisValueDelivery { request, result },
            ));
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Redis, &task);
        true
    }

    pub(crate) fn spawn_redis_set_value_capture(
        &self,
        command: String,
        request: HostRedisSetValueRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.host_command_target(&request.connection_id) else {
            return false;
        };
        // Password, database and key are lines; the replacement value follows
        // verbatim and is piped to `redis-cli -x`, never put in argv.
        let database = request.database.to_string();
        let Some(payload) = redis_stdin_payload_with_body(
            &request.password,
            &[&database, &request.key],
            request.value.as_str(),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            let result = target
                .run_secret_command_capture_with_stdin(&command, payload, timeout, max_output_size)
                .await
                .map_err(|_| ());
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::RedisSetValue(
                HostRedisSetValueDelivery { request, result },
            ));
        });
        true
    }

    pub(crate) fn spawn_redis_create_key_capture(
        &self,
        command: String,
        request: HostRedisCreateKeyRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.host_command_target(&request.connection_id) else {
            return false;
        };
        // Password, database and key are lines; the value follows verbatim and
        // is piped to `redis-cli -x`, never put in argv.
        let database = request.database.to_string();
        let Some(payload) = redis_stdin_payload_with_body(
            &request.password,
            &[&database, &request.key],
            request.value.as_str(),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            let result = target
                .run_secret_command_capture_with_stdin(&command, payload, timeout, max_output_size)
                .await
                .map_err(|_| ());
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::RedisCreateKey(
                HostRedisCreateKeyDelivery { request, result },
            ));
        });
        true
    }

    pub(crate) fn spawn_redis_mutation_capture(
        &self,
        command: String,
        request: HostRedisMutationRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.host_command_target(&request.connection_id) else {
            return false;
        };
        let database = request.database.to_string();
        let ttl = request.ttl_seconds.map(|seconds| seconds.to_string());
        let values: Vec<&str> = match request.kind {
            HostRedisMutationKind::DeleteMany => {
                let mut values = Vec::with_capacity(1 + request.keys.len());
                values.push(database.as_str());
                values.extend(request.keys.iter().map(String::as_str));
                values
            }
            HostRedisMutationKind::Expire => vec![
                database.as_str(),
                request.key.as_str(),
                ttl.as_deref().unwrap_or("0"),
            ],
            HostRedisMutationKind::Persist => vec![database.as_str(), request.key.as_str()],
            _ => match request.new_key.as_deref() {
                Some(new_key) => vec![database.as_str(), request.key.as_str(), new_key],
                None => vec![database.as_str(), request.key.as_str()],
            },
        };
        let Some(payload) = redis_stdin_payload(&request.password, &values) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            let result = target
                .run_secret_command_capture_with_stdin(&command, payload, timeout, max_output_size)
                .await
                .map_err(|_| ());
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::RedisMutation(
                HostRedisMutationDelivery { request, result },
            ));
        });
        true
    }

    pub(crate) fn spawn_container_capture(
        &mut self,
        command: String,
        request: HostContainerCaptureRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        self.spawn_container_capture_handle(command, request, timeout, max_output_size, runtime)
            .is_some()
    }

    /// Same capture, but hands back the task handle so a superseded probe
    /// (a 40s discovery run) can be aborted instead of delaying the next host.
    pub(crate) fn spawn_container_capture_handle(
        &mut self,
        command: String,
        request: HostContainerCaptureRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> Option<HostCaptureTask> {
        let target = self.host_command_target(&request.connection_id)?;
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Capture output stays inside the Entity and is parsed before render.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let result = target
                .run_command_capture(&command, timeout, max_output_size)
                .await
                .map_err(|_| ());
            let _ = delivery_tx.send(
                super::delivery::HostToolsReliableDelivery::ContainerCapture(
                    HostContainerCaptureDelivery { request, result },
                ),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Container, &task);
        Some(task)
    }

    /// Stops the running container discovery probe. Its delivery is dropped
    /// with the aborted task, so the panel never sees the old host's engines.
    pub(crate) fn cancel_container_discovery(&mut self) {
        if let Some(task) = self.host_container.discovery_task.take() {
            task.abort();
        }
        self.host_container.discovery_running = false;
        self.host_container.discovery_generation =
            self.host_container.discovery_generation.wrapping_add(1);
    }

    pub(crate) fn clear_container_discovery_transport(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        if let HostBackend::Desktop(host) = &mut self.backend {
            host.container_discovery_transport = None;
        }
    }

    pub(crate) fn track_container_discovery_transport(&mut self, connection_id: &str) {
        #[cfg(not(target_family = "wasm"))]
        if let HostBackend::Desktop(host) = &mut self.backend {
            host.container_discovery_transport = host
                .registry
                .get(connection_id)
                .and_then(|handle| handle.transport_identity())
                .map(|identity| (connection_id.to_owned(), identity));
        }
    }

    /// Audits the action class only; the composed command never reaches the record.
    pub(crate) fn spawn_container_action(
        &self,
        command: String,
        request: HostContainerConfirmRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target(
            &request.connection_id,
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Action,
                &request.connection_id,
                "container_action",
                Some(&format!("resource={:?}", request.kind)),
            )),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            let result = target
                .run_command_capture(&command, timeout, max_output_size)
                .await
                .map(|mut output| {
                    zeroize::Zeroize::zeroize(&mut output.stdout);
                    zeroize::Zeroize::zeroize(&mut output.stderr);
                    output
                })
                .map_err(|_| ());
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::ContainerAction(
                HostContainerConfirmDelivery { request, result },
            ));
        });
        true
    }

    /// Starts one bounded session-list capture and returns its handle, which
    /// the panel aborts when the request is superseded or its host changes.
    /// Output stays inside this delivery boundary and is matched against the
    /// request identity before anything is rendered.
    /// Audits the provider and the target label only; user-authored labels and
    /// run commands never enter the audit record.
    pub fn select_sidebar_tool(
        &mut self,
        tool: ContextSidebarTool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.select_tool(tool, cx) {
            // Re-clicking the active tool retries a page snapshot that never
            // started, for example while the connection was still coming up.
            self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
            return false;
        }
        self.ui.retain_input_focus_for_tool(tool);
        if tool != ContextSidebarTool::Processes {
            self.dismiss_process_confirm(cx);
        }
        if tool != ContextSidebarTool::Container {
            self.dismiss_container_confirm(cx);
            // Leaving the panel cancels the capture it opened.
            self.invalidate_container_text_dialog(cx);
        }
        if tool != ContextSidebarTool::Services {
            self.dismiss_service_confirm(cx);
            self.pause_service_refreshes();
        }
        if tool != ContextSidebarTool::Tmux {
            self.dismiss_tmux_confirm(cx);
            self.dismiss_tmux_input_dialog(cx);
            self.dismiss_mux_confirm(cx);
            self.dismiss_mux_input_dialog(cx);
            self.dismiss_mux_read_dialog(cx);
        }
        if tool != ContextSidebarTool::Schedules {
            self.dismiss_schedule_confirm(cx);
        }
        if tool != ContextSidebarTool::Redis {
            // The Redis password is a credential: it lives only while that tool
            // is on screen, and the buffer zeroizes on drop.
            self.ui.host_redis_password = zeroize::Zeroizing::new(String::new());
        }

        self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
        cx.emit(HostToolsEvent::ToolSelected);
        true
    }

    pub fn selected_connection_id_owned(&self) -> Option<String> {
        self.selected_connection_id.clone()
    }

    pub fn selector_open(&self) -> bool {
        self.selector_open
    }

    pub(crate) fn selector_highlighted_index(&self) -> Option<usize> {
        self.selector_highlighted_index
    }

    pub(crate) fn selector_focus_origin(&self) -> Option<BrowserFocusOrigin> {
        self.selector_focus_origin
    }

    pub(crate) fn selector_scroll_handle(&self) -> &gpui::ScrollHandle {
        &self.selector_scroll_handle
    }

    pub fn close_selector(&mut self, clear_focus: bool, cx: &mut Context<Self>) -> bool {
        let changed = self.selector_open
            || self.selector_highlighted_index.is_some()
            || (clear_focus && self.selector_focus_origin.is_some());
        self.selector_open = false;
        self.selector_highlighted_index = None;
        if clear_focus {
            self.selector_focus_origin = None;
        }
        if changed {
            cx.notify();
        }
        changed
    }

    pub(crate) fn toggle_selector_from_pointer(
        &mut self,
        selected_index: usize,
        cx: &mut Context<Self>,
    ) {
        self.selector_focus_origin = Some(BrowserFocusOrigin::Pointer);
        if self.selector_open {
            self.selector_open = false;
            self.selector_highlighted_index = None;
        } else {
            self.selector_open = true;
            self.selector_highlighted_index = Some(selected_index);
            self.selector_scroll_handle.scroll_to_item(selected_index);
        }
        cx.notify();
    }

    pub(crate) fn highlight_selector_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.selector_highlighted_index != Some(index) {
            self.selector_highlighted_index = Some(index);
            cx.notify();
        }
    }

    fn focus_selector_trigger(&mut self, cx: &mut Context<Self>) {
        self.selector_focus_origin = Some(BrowserFocusOrigin::Keyboard);
        cx.notify();
    }

    fn open_selector_from_keyboard(&mut self, selected_index: usize, cx: &mut Context<Self>) {
        self.selector_open = true;
        self.selector_highlighted_index = Some(selected_index);
        self.selector_focus_origin = Some(BrowserFocusOrigin::Keyboard);
        self.selector_scroll_handle.scroll_to_item(selected_index);
        cx.notify();
    }

    fn close_selector_to_keyboard_trigger(&mut self, cx: &mut Context<Self>) {
        self.selector_open = false;
        self.selector_highlighted_index = None;
        self.selector_focus_origin = Some(BrowserFocusOrigin::Keyboard);
        cx.notify();
    }

    fn highlight_selector_from_keyboard(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selector_highlighted_index = Some(index);
        self.selector_focus_origin = Some(BrowserFocusOrigin::Keyboard);
        self.selector_scroll_handle.scroll_to_item(index);
        cx.notify();
    }

    pub fn handle_connection_selector_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        if keystroke.modifiers.platform || keystroke.modifiers.control {
            return false;
        }
        let connections = self.monitor_connections();
        if !monitor_connection_can_switch(&connections) {
            self.close_selector(true, cx);
            return false;
        }
        let selected_id = self
            .selected_connection_id
            .as_deref()
            .unwrap_or(&connections[0].connection_id);
        let selected_index = monitor_connection_selected_index(&connections, selected_id);
        let key = keystroke.key.as_str();
        let has_focus = self.selector_focus_origin.is_some();

        if !self.selector_open {
            match key {
                "tab" => self.focus_selector_trigger(cx),
                "enter" | "space" | " " | "arrowdown" | "down" if has_focus => {
                    self.open_selector_from_keyboard(selected_index, cx);
                }
                "escape" if has_focus => {
                    self.close_selector(true, cx);
                }
                _ => return false,
            }
            return true;
        }

        let current = self.selector_highlighted_index.unwrap_or(selected_index);
        let count = connections.len();
        match key {
            "escape" => self.close_selector_to_keyboard_trigger(cx),
            "tab" => {
                self.close_selector(true, cx);
            }
            "arrowdown" | "down" => self.highlight_selector_from_keyboard(
                browser_select_next_index(current, count, BrowserSelectKeyDirection::Next),
                cx,
            ),
            "arrowup" | "up" => self.highlight_selector_from_keyboard(
                browser_select_next_index(current, count, BrowserSelectKeyDirection::Previous),
                cx,
            ),
            "home" => self.highlight_selector_from_keyboard(0, cx),
            "end" => self.highlight_selector_from_keyboard(count - 1, cx),
            "enter" | "space" | " " => self.select_connection_for_active_tool(
                connections[current.min(count - 1)].connection_id.clone(),
                Some(BrowserFocusOrigin::Keyboard),
                cx,
            ),
            _ => return false,
        }
        true
    }

    pub(crate) fn select_connection(
        &mut self,
        connection_id: String,
        focus_origin: Option<BrowserFocusOrigin>,
        cx: &mut Context<Self>,
    ) {
        if self.selected_connection_id.as_deref() != Some(connection_id.as_str()) {
            if let Some(id) = self.selected_connection_id_owned() {
                self.cancel_page_reads(cx);
                self.stop_page_sampling();
                self.snapshot_failures = 0;
                self.retire_docker_action(&id);
            }
            self.host_tmux.mux.clear_host();
            // The Redis password belongs to the host it was typed for: never
            // send it to the next host, and drop the old host's key tree so a
            // refresh cannot act on it either.
            self.ui.host_redis_password = zeroize::Zeroizing::new(String::new());
            self.host_redis.keys = None;
            self.host_redis.keys_connection_id = None;
            self.host_redis.keys_endpoint = None;
            self.host_redis.keys_cache_endpoint = None;
            // Queued reads were made against the old host: starting one now
            // would read the old node and install its tree under the new host.
            self.host_redis.keys_pending = None;
            // A delivery already queued for the old node must not update the new tree.
            self.host_redis.keys_running = None;
            self.host_redis.keys_in_flight = false;
            self.host_redis.collapsed_databases.clear();
            self.host_redis.expanded_segments.clear();
        }
        self.selected_connection_id = Some(connection_id);
        self.sync_snapshot_polling(cx);
        self.selector_open = false;
        self.selector_highlighted_index = None;
        self.selector_focus_origin = focus_origin;
        cx.notify();
    }

    pub fn select_connection_for_active_tool(
        &mut self,
        connection_id: String,
        focus_origin: Option<BrowserFocusOrigin>,
        cx: &mut Context<Self>,
    ) {
        self.select_connection(connection_id, focus_origin, cx);
        self.dismiss_process_confirm(cx);
        self.dismiss_container_confirm(cx);
        // Switching hosts also cancels a running capture: its output belongs
        // to the host that was selected when it was requested.
        self.invalidate_container_text_dialog(cx);
        self.dismiss_service_confirm(cx);
        self.dismiss_tmux_input_dialog(cx);
        self.dismiss_tmux_confirm(cx);
        self.dismiss_mux_confirm(cx);
        self.dismiss_mux_input_dialog(cx);
        self.dismiss_mux_read_dialog(cx);
        self.dismiss_schedule_confirm(cx);

        let Some(runtime) = self.lifecycle_runtime.clone() else {
            return;
        };
        // Reuse the Entity lifecycle transition so a connection switch
        // replaces page samplers without releasing the registry-owned node.
        self.update_lifecycle(
            self.visibility,
            self.monitoring.clone(),
            self.sampling_config,
            runtime,
            true,
            cx,
        );
        self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
    }

    pub fn request_active_tool_snapshot(
        &mut self,
        feedback: HostSnapshotFeedback,
        cx: &mut Context<Self>,
    ) {
        if feedback.should_toast() {
            self.reset_poll_failures(cx);
        }
        if !self.visibility.sidebar_is_visible()
            || !self.active_tool.monitoring_enabled(&self.monitoring)
        {
            return;
        }
        let Some(runtime) = self.lifecycle_runtime.clone() else {
            return;
        };
        let Some(messages) = self.messages.clone() else {
            return;
        };
        let connection_id = match self.selected_connection_id_owned() {
            Some(connection_id) => connection_id,
            None => {
                // The panel falls back to the first monitor connection; the
                // request must target that same connection or its delivery is
                // filtered out as belonging to another node.
                let Some(connection) = self.monitor_connections().into_iter().next() else {
                    return;
                };
                self.selected_connection_id = Some(connection.connection_id.clone());
                self.sync_snapshot_polling(cx);
                cx.notify();
                connection.connection_id
            }
        };
        #[cfg(test)]
        if let Some(dispatches) = self.test_snapshot_dispatches.as_mut()
            && !matches!(
                self.active_tool,
                ContextSidebarTool::Monitor
                    | ContextSidebarTool::Gpu
                    | ContextSidebarTool::Processes
                    | ContextSidebarTool::Container
            )
        {
            // Tests record the command boundary without opening a real SSH channel.
            dispatches.push(self.active_tool);
            return;
        }
        let polling = self.active_tool.supports_optional_snapshot_polling()
            && !self.poll_in_flight(self.active_tool);
        let notices = match self.active_tool {
            ContextSidebarTool::Services => {
                self.request_service_snapshot(
                    connection_id,
                    runtime,
                    messages.service_connection_missing,
                    messages.service_action_failed,
                    cx,
                );
                Vec::new()
            }
            ContextSidebarTool::Logs => self.request_log_snapshot(
                connection_id,
                feedback,
                self.monitoring.logs_enabled,
                runtime,
                messages.log_unknown_error,
                cx,
            ),
            ContextSidebarTool::Tmux if self.host_tmux.mux.provider.is_some() => {
                self.refresh_mux_sessions(connection_id, feedback, cx);
                Vec::new()
            }
            ContextSidebarTool::Tmux => self.request_tmux_snapshot(
                connection_id,
                feedback,
                self.ui.host_tmux_search_query.clone(),
                messages.tmux_unknown_error,
                messages.tmux_unavailable,
                runtime,
                cx,
            ),
            ContextSidebarTool::Ports => self.request_port_snapshot(
                connection_id,
                feedback,
                self.monitoring.ports_enabled,
                runtime,
                messages.port_unknown_error,
                cx,
            ),
            ContextSidebarTool::Schedules => self.request_schedule_snapshot(
                connection_id,
                feedback,
                self.monitoring.schedules_enabled,
                runtime,
                messages.schedule_unknown_error,
                cx,
            ),
            ContextSidebarTool::Filesystems => self.request_filesystem_snapshot(
                connection_id,
                feedback,
                self.monitoring.filesystems_enabled,
                runtime,
                messages.filesystem_unknown_error,
                cx,
            ),
            ContextSidebarTool::Packages => self.request_package_snapshot(
                connection_id,
                feedback,
                self.monitoring.packages_enabled,
                runtime,
                messages.package_unknown_error,
                cx,
            ),
            ContextSidebarTool::Redis => {
                self.request_redis_snapshot(
                    connection_id,
                    runtime,
                    messages.redis_connection_missing,
                    messages.redis_probe_failed,
                    cx,
                );
                Vec::new()
            }
            ContextSidebarTool::Container => {
                self.request_container_discovery(connection_id, feedback, cx);
                Vec::new()
            }
            ContextSidebarTool::Monitor
            | ContextSidebarTool::Gpu
            | ContextSidebarTool::Processes => Vec::new(),
        };
        if polling
            && !self.poll_in_flight(self.active_tool)
            && let Some(id) = self.selected_connection_id_owned()
        {
            // Missing routes and command construction errors have no asynchronous delivery.
            self.record_poll_result(self.active_tool, &id, false, cx);
        }
        for notice in notices {
            cx.emit(HostToolsEvent::ShowNotice(notice));
        }
    }

    pub fn take_selected_connection(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.ui.host_redis_password = zeroize::Zeroizing::default();
        self.cancel_page_reads(cx);
        self.snapshot_failures = 0;
        let selected = self.selected_connection_id.take();
        self.sync_snapshot_polling(cx);
        if let Some(id) = selected.as_deref() {
            self.retire_docker_action(id);
        }
        self.close_selector(true, cx);
        selected
    }

    pub fn ensure_selected_connection(
        &mut self,
        live_connection_ids: &[String],
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if live_connection_ids.is_empty() {
            self.take_selected_connection(cx);
            return None;
        }
        let selected_is_live = self
            .selected_connection_id
            .as_ref()
            .is_some_and(|selected| {
                live_connection_ids
                    .iter()
                    .any(|connection_id| connection_id == selected)
            });
        if !selected_is_live {
            self.host_tmux.mux.clear_host();
            // The dialog carries typed text bound to the host that just went
            // away; keeping it open would let that value be submitted against
            // the fallback connection.
            self.dismiss_mux_input_dialog(cx);
            if let Some(next) = live_connection_ids.first() {
                self.select_connection(next.clone(), None, cx);
            }
            cx.notify();
        }
        self.selected_connection_id.clone()
    }

    pub(crate) fn stop_profiler_sampling(&mut self) {
        match &mut self.backend {
            HostBackend::Bridge(bridge) => {
                for id in bridge.profiler_ids() {
                    bridge.stop_profiler(&id);
                }
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => {
                host.profiler_transports.clear();
                self.profiler_registry.stop_all();
            }
        }
    }

    pub(crate) fn profiler_connection_ids(&self) -> Vec<String> {
        match &self.backend {
            HostBackend::Bridge(bridge) => bridge.profiler_ids(),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => self.profiler_registry.connection_ids(),
        }
    }

    pub(crate) fn remove_profiler_connection(&mut self, connection_id: &str) {
        match &mut self.backend {
            HostBackend::Bridge(b) => b.stop_profiler(connection_id),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => {
                host.profiler_transports.remove(connection_id);
                self.profiler_registry.remove(connection_id);
            }
        }
        self.monitor_expanded_cpu_connections
            .borrow_mut()
            .remove(connection_id);
    }

    pub(crate) fn monitor_cpu_cores_expanded(&self, connection_id: &str) -> bool {
        self.monitor_expanded_cpu_connections
            .borrow()
            .contains(connection_id)
    }

    pub(crate) fn toggle_monitor_cpu_cores(
        &mut self,
        connection_id: String,
        cx: &mut Context<Self>,
    ) {
        let expanded = self.monitor_expanded_cpu_connections.get_mut();
        if !expanded.remove(&connection_id) {
            expanded.insert(connection_id);
        }
        cx.notify();
    }

    pub(crate) fn profiler_connection_missing(&self, connection_id: &str) -> bool {
        match &self.backend {
            HostBackend::Bridge(bridge) => {
                !bridge.profiler_ids().iter().any(|id| id == connection_id)
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => self.profiler_registry.state(connection_id).is_none(),
        }
    }

    pub(crate) fn start_profiler(
        &mut self,
        connection_id: String,
        sampling_config: oxideterm_connection_monitor::ResourceSamplingConfig,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) {
        self.running_config = Some(sampling_config);
        match &self.backend {
            HostBackend::Bridge(bridge) => {
                let _ = runtime;
                bridge.start_profiler(&connection_id, sampling_config, self.updates.clone());
                cx.notify();
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => {
                let Some((sampler, os_type)) = self.desktop_sampler(host, &connection_id) else {
                    return;
                };
                let transport = host
                    .registry
                    .get(&connection_id)
                    .and_then(|handle| handle.transport_identity());
                if self.profiler_registry.start_with_sampler_on_config(
                    connection_id.clone(),
                    sampler,
                    os_type,
                    sampling_config,
                    Some(host.profiler_update_tx.clone()),
                    runtime,
                ) && let HostBackend::Desktop(host) = &mut self.backend
                    && let Some(transport) = transport
                {
                    host.profiler_transports.insert(connection_id, transport);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn sync_gpu_sampling(
        &mut self,
        enabled_and_visible: bool,
        selected_connection_id: Option<String>,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) {
        match &self.backend {
            HostBackend::Bridge(bridge) => {
                let _ = runtime;
                let next = selected_connection_id.filter(|_| enabled_and_visible);
                if self.bridge_gpu == next {
                    return;
                }
                if let Some(old) = self.bridge_gpu.take() {
                    bridge.stop_gpu(&old);
                }
                if let Some(id) = next {
                    self.host_gpu.snapshot_connection_id = Some(id.clone());
                    self.host_gpu.snapshot = None;
                    self.host_gpu.expanded_uuid = None;
                    if bridge.start_gpu(&id, self.updates.clone()) {
                        self.bridge_gpu = Some(id);
                    }
                    cx.notify();
                }
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => {
                if !enabled_and_visible {
                    if let Some(task) = self.host_gpu.sampling_task.take() {
                        task.stop();
                    }
                    return;
                }

                let Some(connection_id) = selected_connection_id else {
                    return;
                };
                let interval_secs = oxideterm_connection_monitor::gpu::clamp_gpu_interval_secs(
                    self.monitoring.gpu_sampling_interval_secs,
                );
                if self.host_gpu.sampling_task.as_ref().is_some_and(|task| {
                    task.connection_id() == connection_id && task.interval_secs() == interval_secs
                }) {
                    return;
                }
                if let Some(task) = self.host_gpu.sampling_task.take() {
                    task.stop();
                }
                let Some((sampler, os_type)) = self.desktop_sampler(host, &connection_id) else {
                    return;
                };
                if self.host_gpu.snapshot_connection_id.as_deref() != Some(connection_id.as_str()) {
                    self.host_gpu.snapshot_connection_id = Some(connection_id.clone());
                    self.host_gpu.snapshot = None;
                    self.host_gpu.expanded_uuid = None;
                }
                // The Entity owns only the page sampler shell; the registry retains the shared node.
                let task = start_gpu_sampling_on_with_interval(
                    connection_id,
                    sampler,
                    os_type,
                    interval_secs,
                    self.host_gpu.update_tx.clone(),
                    runtime,
                );
                if !self.window_active {
                    task.set_background_throttled(true);
                }
                self.host_gpu.sampling_task = Some(task);
                cx.notify();
            }
        }
    }

    pub(crate) fn gpu_snapshot_for(&self, connection_id: &str) -> Option<GpuSnapshot> {
        self.host_gpu
            .snapshot
            .as_ref()
            .filter(|_| self.host_gpu.snapshot_connection_id.as_deref() == Some(connection_id))
            .cloned()
    }

    pub(crate) fn gpu_sampling_is_running(&self, connection_id: &str) -> bool {
        match &self.backend {
            HostBackend::Bridge(bridge) => {
                self.bridge_gpu.as_deref() == Some(connection_id)
                    && bridge.gpu_running(connection_id)
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => {
                self.host_gpu.sampling_task.as_ref().is_some_and(|task| {
                    task.connection_id() == connection_id && !task.is_finished()
                })
            }
        }
    }

    pub(crate) fn gpu_list_state(&self) -> ListState {
        self.host_gpu.list_state.clone()
    }

    pub(crate) fn toggle_gpu_device(&mut self, device_uuid: String, cx: &mut Context<Self>) {
        if self.host_gpu.expanded_uuid.as_deref() == Some(device_uuid.as_str()) {
            self.host_gpu.expanded_uuid = None;
        } else {
            self.host_gpu.expanded_uuid = Some(device_uuid);
        }
        cx.notify();
    }

    pub(crate) fn gpu_device_is_expanded(&self, device_uuid: &str) -> bool {
        self.host_gpu.expanded_uuid.as_deref() == Some(device_uuid)
    }

    pub(crate) fn sync_gpu_list_state(
        &self,
        devices: &[GpuDevice],
        snapshot: Option<&GpuSnapshot>,
        selected_connection_id: &str,
    ) {
        let signatures = devices
            .iter()
            .map(|device| {
                let process_count = snapshot
                    .map(|snapshot| snapshot.processes_for(device).count())
                    .unwrap_or_default();
                gpu_device_row_signature(
                    device,
                    process_count,
                    self.gpu_device_is_expanded(&device.uuid),
                )
            })
            .collect::<Vec<_>>();
        sync_tauri_variable_list_state_by_signatures(
            &self.host_gpu.list_state,
            &mut self.host_gpu.list_cache.borrow_mut(),
            &format!("host-gpu:{selected_connection_id}"),
            &signatures,
            TauriVirtualListSpec::new(px(HOST_GPU_LIST_ESTIMATED_ROW_HEIGHT), 8),
        );
    }

    pub(crate) fn request_gpu_refresh(&mut self, connection_id: String, cx: &mut Context<Self>) {
        let enabled_and_visible = self.monitoring.gpu_enabled
            && self.visibility.sidebar_is_visible()
            && self.active_tool() == ContextSidebarTool::Gpu;
        let selected_connection_id = self.selected_connection_id_owned();
        let Some(runtime) = self.lifecycle_runtime.clone() else {
            return;
        };
        self.restart_gpu_sampling(
            connection_id,
            enabled_and_visible,
            selected_connection_id,
            runtime,
            cx,
        );
    }

    pub(crate) fn restart_gpu_sampling(
        &mut self,
        connection_id: String,
        enabled_and_visible: bool,
        selected_connection_id: Option<String>,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) {
        match &self.backend {
            HostBackend::Bridge(bridge) => {
                if self.bridge_gpu.as_deref() == Some(connection_id.as_str()) {
                    bridge.stop_gpu(&connection_id);
                    self.bridge_gpu = None;
                }
            }
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => {
                if self
                    .host_gpu
                    .sampling_task
                    .as_ref()
                    .is_some_and(|task| task.connection_id() == connection_id)
                    && let Some(task) = self.host_gpu.sampling_task.take()
                {
                    task.stop();
                }
            }
        }
        self.host_gpu.snapshot = None;
        self.sync_gpu_sampling(enabled_and_visible, selected_connection_id, runtime, cx);
    }
}

impl HostToolsEntity {
    /// The dialog epoch also rejects completions queued just before cancellation.
    pub(crate) fn invalidate_container_text_dialog(&mut self, cx: &mut Context<Self>) {
        if self.host_container.invalidate_container_text_dialog() {
            cx.notify();
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
