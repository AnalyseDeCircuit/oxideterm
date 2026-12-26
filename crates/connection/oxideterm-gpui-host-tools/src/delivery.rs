use super::*;
use oxideterm_workspace::delivery as workspace_delivery;

pub(crate) enum HostToolsSamplerDelivery {
    GpuUpdated(GpuUpdate),
    ProfilerChanged,
}

use crate::health::snapshot::SnapshotDetails;

pub(crate) type HostReply = (u64, HostToolsReliableDelivery, SnapshotDetails);

// Workers keep the epoch they started with while a result waits in the queue.
#[derive(Clone)]
pub(crate) struct HostDeliverySender {
    channel: workspace_delivery::ActiveDeliverySender<HostReply>,
    epoch: u64,
}
impl HostDeliverySender {
    pub(crate) fn new(channel: workspace_delivery::ActiveDeliverySender<HostReply>) -> Self {
        Self { channel, epoch: 0 }
    }
    pub(crate) fn invalidate_reads(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub(crate) fn send(
        &self,
        item: HostToolsReliableDelivery,
    ) -> Result<(), std::sync::mpsc::SendError<HostReply>> {
        self.send_observed(Default::default(), item)
    }

    pub(crate) fn send_observed(
        &self,
        details: SnapshotDetails,
        item: HostToolsReliableDelivery,
    ) -> Result<(), std::sync::mpsc::SendError<HostReply>> {
        self.channel.send((self.epoch, item, details))
    }
}

pub(crate) enum HostToolsReliableDelivery {
    // Command output stays inside the Entity-owned delivery queue and never
    // crosses the typed GPUI event boundary or a Debug formatter.
    ProcessAction(HostProcessActionDelivery),
    DockerAction(HostDockerActionDelivery),
    ContainerCapture(HostContainerCaptureDelivery),
    ContainerAction(HostContainerConfirmDelivery),
    ServiceSnapshot(HostServiceSnapshotDelivery),
    ServiceAction(HostServiceActionDelivery),
    ServiceLogs(HostServiceLogsDelivery),
    TmuxSnapshot(HostTmuxSnapshotDelivery),
    TmuxAction(HostTmuxActionDelivery),
    MuxSnapshot(MuxSnapshotDelivery),
    MuxDetail(MuxDetailDelivery),
    MuxAction(MuxActionDelivery),
    MuxRead(MuxReadDelivery),
    LogSnapshot(HostLogSnapshotDelivery),
    PortSnapshot(HostPortSnapshotDelivery),
    RedisSnapshot(HostRedisSnapshotDelivery),
    RedisKeys(HostRedisKeysDelivery),
    RedisValue(HostRedisValueDelivery),
    RedisMutation(HostRedisMutationDelivery),
    RedisSetValue(HostRedisSetValueDelivery),
    RedisCreateKey(HostRedisCreateKeyDelivery),
    FilesystemSnapshot(HostFilesystemSnapshotDelivery),
    PackageSnapshot(HostPackageSnapshotDelivery),
    ScheduleSnapshot(HostScheduleSnapshotDelivery),
    ScheduleLogs(HostScheduleLogsDelivery),
    ScheduleAction(HostScheduleActionDelivery),
}

// Only the active page owns a diagnostic. Independent reads on that page can finish out of order.
#[derive(PartialEq)]
pub(crate) enum FailureSource {
    Inventory,
    RedisKeys,
    Container(HostContainerCaptureKind),
    Dialog,
}

impl HostToolsReliableDelivery {
    // Only commands with a known inventory protocol require these markers.
    // In particular, service logs and multiplexer pane reads are plain text.
    fn verify_inventory(&mut self, details: &mut SnapshotDetails) {
        use HostToolsReliableDelivery::*;
        let (output, name, error) = match self {
            LogSnapshot(d) => (&mut d.result, "HOST_LOGS", "__OXIDE_LOG_ERROR__"),
            ServiceSnapshot(d) => (&mut d.result, "SERVICES", "__OXIDE_SERVICE_ERROR__"),
            TmuxSnapshot(d) => (&mut d.result, "TMUX", "__OXIDE_TMUX_ERROR__"),
            RedisSnapshot(d) => (&mut d.result, "REDIS", "__OXIDE_REDIS_ERROR__"),
            FilesystemSnapshot(d) => (&mut d.result, "FILESYSTEMS", "__OXIDE_FILESYSTEM_ERROR__"),
            PackageSnapshot(d) => (&mut d.result, "PACKAGES", "__OXIDE_PACKAGE_ERROR__"),
            ContainerCapture(d) => {
                let section = match d.request.kind {
                    HostContainerCaptureKind::Discovery => "CONTAINER_DISCOVER",
                    HostContainerCaptureKind::Snapshot(_) => "CONTAINER",
                    HostContainerCaptureKind::Stats => "CONTAINER_STATS",
                    HostContainerCaptureKind::Registries => "CONTAINER_REGISTRIES",
                    HostContainerCaptureKind::Text { .. } => return,
                };
                (&mut d.result, section, "")
            }
            _ => return,
        };
        details.verify_inventory(output, name, error);
    }

    fn diagnostic_source(&self, host: &HostToolsEntity) -> Option<FailureSource> {
        use HostToolsReliableDelivery::*;
        let (id, current) = match self {
            ServiceSnapshot(d) => (
                &d.request.connection_id,
                host.host_services.snapshot_running.as_ref() == Some(&d.request),
            ),
            ServiceLogs(d) => (
                &d.request.connection_id,
                host.host_services
                    .logs_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.request == d.request),
            ),
            ScheduleLogs(d) => (
                &d.request.connection_id,
                host.host_schedules
                    .logs_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.request == d.request),
            ),
            TmuxSnapshot(d) => (
                &d.request.connection_id,
                host.host_tmux.snapshot_running.as_ref() == Some(&d.request),
            ),
            MuxSnapshot(d) => (
                &d.request.connection_id,
                host.host_tmux.mux.snapshot_running.as_ref() == Some(&d.request),
            ),
            MuxRead(d) => (
                &d.request.connection_id,
                host.host_tmux
                    .mux
                    .read
                    .as_ref()
                    .is_some_and(|dialog| dialog.request == d.request),
            ),
            LogSnapshot(d) => (
                &d.request.connection_id,
                host.host_logs.running.as_ref() == Some(&d.request),
            ),
            FilesystemSnapshot(d) => (
                &d.request.connection_id,
                host.host_filesystems.owns_refresh(&d.request),
            ),
            RedisSnapshot(d) => (
                &d.request.connection_id,
                host.host_redis.snapshot_running.as_ref() == Some(&d.request),
            ),
            RedisKeys(d) => (
                &d.request.connection_id,
                !host.redis_discovery_failed()
                    && host
                        .host_redis
                        .keys_running
                        .as_ref()
                        .is_some_and(|r| r.same_target(&d.request)),
            ),
            RedisValue(d) => (
                &d.request.connection_id,
                d.request.purpose == HostRedisValuePurpose::Open
                    && host
                        .host_redis
                        .value_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.matches_request(&d.request))
                    && host
                        .host_redis
                        .value_running
                        .as_ref()
                        .is_some_and(|r| r.same_target(&d.request)),
            ),
            ContainerCapture(d) => (
                &d.request.connection_id,
                d.request.capture_epoch == host.host_container.capture_epoch
                    && (!matches!(d.request.kind, HostContainerCaptureKind::Text { .. })
                        || host.owns_container_text_capture(&d.request))
                    && d.request.instance_id.as_ref().is_none_or(|id| {
                        host.host_container.selected_instance_id.as_ref() == Some(id)
                    })
                    && (!matches!(d.request.kind, HostContainerCaptureKind::Discovery)
                        || d.request.discovery_generation
                            == host.host_container.discovery_generation),
            ),
            // A mutation reports its own outcome. It must never replace the list's diagnostics.
            MuxDetail(_) | PortSnapshot(_) | ScheduleSnapshot(_) | PackageSnapshot(_)
            | ProcessAction(_) | DockerAction(_) | ContainerAction(_) | ServiceAction(_)
            | TmuxAction(_) | MuxAction(_) | ScheduleAction(_) | RedisMutation(_)
            | RedisSetValue(_) | RedisCreateKey(_) => return None,
        };
        if !current || host.selected_connection_id() != Some(id.as_str()) {
            return None;
        }
        Some(match self {
            ServiceLogs(_) | ScheduleLogs(_) | MuxRead(_) | RedisValue(_) => FailureSource::Dialog,
            RedisKeys(_) => FailureSource::RedisKeys,
            ContainerCapture(d) => match &d.request.kind {
                HostContainerCaptureKind::Text { .. } => FailureSource::Dialog,
                kind => FailureSource::Container(kind.clone()),
            },
            _ => FailureSource::Inventory,
        })
    }

    fn discard_replaced_read(&mut self) -> bool {
        use HostToolsReliableDelivery::*;
        let result = match self {
            ContainerCapture(d) => &mut d.result,
            ServiceSnapshot(d) => &mut d.result,
            ServiceLogs(d) => &mut d.result,
            TmuxSnapshot(d) => &mut d.result,
            MuxSnapshot(d) => &mut d.result,
            MuxDetail(d) => &mut d.result,
            MuxRead(d) => &mut d.result,
            LogSnapshot(d) => &mut d.result,
            PortSnapshot(d) => &mut d.result,
            RedisSnapshot(d) => &mut d.result,
            FilesystemSnapshot(d) => &mut d.result,
            PackageSnapshot(d) => &mut d.result,
            ScheduleSnapshot(d) => &mut d.result,
            ScheduleLogs(d) => &mut d.result,
            // These payloads own zeroizing buffers.
            RedisKeys(_) | RedisValue(_) => return true,
            ProcessAction(_) | DockerAction(_) | ContainerAction(_) | ServiceAction(_)
            | TmuxAction(_) | MuxAction(_) | RedisMutation(_) | RedisSetValue(_)
            | RedisCreateKey(_) | ScheduleAction(_) => return false,
        };
        if let Ok(output) = result {
            zeroize_host_snapshot_output(output);
        }
        true
    }
}

impl HostToolsEntity {
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn forward_desktop_updates(
        &self,
        mut profiler_update_rx: tokio::sync::mpsc::Receiver<()>,
        mut gpu_update_rx: tokio::sync::mpsc::UnboundedReceiver<GpuUpdate>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |weak, cx| {
            while profiler_update_rx.recv().await.is_some() {
                // This already runs on the foreground executor; do not enqueue
                // another notification that could accumulate behind slow frames.
                if weak.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();

        let gpu_delivery_tx = self.updates.0.clone();
        cx.spawn(async move |_, _| {
            while let Some(update) = gpu_update_rx.recv().await {
                if gpu_delivery_tx
                    .send(HostToolsSamplerDelivery::GpuUpdated(update))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn schedule_sampler_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.sampler_delivery_wake.clone();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |entity, _| {
            // Releasing the page owner stops sampling shells, never shared SSH nodes.
            entity.visibility = HostToolsVisibility::Dropped;
            entity.stop_page_sampling();
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if !should_drain {
                    if stopped {
                        break;
                    }
                    continue;
                }
                let backlog_remaining = weak
                    .update(cx, |entity, cx| entity.drain_sampler_deliveries(cx))
                    .unwrap_or(false);
                if backlog_remaining {
                    // One permit continues the bounded sampler queue without a timer.
                    delivery_wake.mark();
                } else if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    fn drain_sampler_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        if self.visibility.sidebar_is_visible() {
            self.sync_page_transport(cx);
        }
        let drain = workspace_delivery::drain_channel(
            &self.sampler_delivery_rx,
            workspace_delivery::LIFECYCLE_DELIVERY_BUDGET,
        );
        let mut profiler_changed = false;
        let mut latest_gpu_update = None;

        for delivery in drain.items {
            match delivery {
                HostToolsSamplerDelivery::ProfilerChanged => profiler_changed = true,
                HostToolsSamplerDelivery::GpuUpdated(update)
                    if self.accepts_gpu_update(&update) =>
                {
                    // GPU snapshots are latest-value state within one bounded batch.
                    latest_gpu_update = Some(update);
                }
                HostToolsSamplerDelivery::GpuUpdated(_) => {}
            }
        }

        let gpu_updated = latest_gpu_update.is_some();
        if let Some(update) = latest_gpu_update {
            self.host_gpu.snapshot_connection_id = Some(update.connection_id);
            self.host_gpu.snapshot = Some(Arc::new(update.snapshot));
        }
        if profiler_changed
            && self.active_tool() == ContextSidebarTool::Container
            && self.visibility.sidebar_is_visible()
        {
            self.request_container_discovery_if_needed(cx);
        }
        if gpu_updated || profiler_changed {
            cx.notify();
        }
        drain.outcome.backlog_remaining
    }

    pub(super) fn schedule_reliable_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.reliable_delivery_wake.clone();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |_, _| {
            // Page results outlive visibility changes but stop with the Entity.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if !should_drain {
                    if stopped {
                        break;
                    }
                    continue;
                }
                let backlog_remaining = weak
                    .update(cx, |entity, cx| entity.drain_reliable_deliveries(cx))
                    .unwrap_or(false);
                if backlog_remaining {
                    delivery_wake.mark();
                } else if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    fn drain_reliable_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        if self.visibility.sidebar_is_visible() {
            self.sync_page_transport(cx);
        }
        let drain = workspace_delivery::drain_channel(
            &self.reliable_delivery_rx,
            workspace_delivery::USER_ACTION_DELIVERY_BUDGET,
        );
        for (epoch, mut delivery, mut details) in drain.items {
            // A submitted mutation still owns its completion after its panel closes.
            if epoch != self.reliable_delivery_tx.epoch && delivery.discard_replaced_read() {
                continue;
            }
            delivery.verify_inventory(&mut details);
            let source = delivery.diagnostic_source(self);
            let current_report = source.is_some();
            #[cfg(not(target_family = "wasm"))]
            if details.ssh.input_unverified
                && let Some(messages) = &self.messages
            {
                use HostToolsReliableDelivery::*;
                let fallback = match &mut delivery {
                    RedisMutation(d) => Some(&mut d.request.failure_fallback),
                    RedisSetValue(d) => Some(&mut d.request.failure_fallback),
                    RedisCreateKey(d) => Some(&mut d.request.failure_fallback),
                    _ => None,
                };
                if let Some(fallback) = fallback {
                    fallback.clone_from(&messages.input_not_sent);
                }
            }
            match delivery {
                HostToolsReliableDelivery::ProcessAction(delivery) => {
                    self.finish_host_process_action(delivery, cx);
                }
                HostToolsReliableDelivery::DockerAction(delivery) => {
                    self.finish_host_docker_action(delivery, cx);
                }
                HostToolsReliableDelivery::ContainerCapture(delivery) => {
                    self.finish_host_container_capture(delivery, cx);
                }
                HostToolsReliableDelivery::ContainerAction(delivery) => {
                    self.finish_host_container_action(delivery, cx);
                }
                HostToolsReliableDelivery::ServiceSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current =
                        self.host_services.snapshot_running.as_ref() == Some(&delivery.request);
                    self.finish_host_service_snapshot(delivery, cx);
                    if current_report
                        && self.host_services.snapshot.as_ref().is_some_and(|s| {
                            matches!(
                                s.status,
                                ResourceServiceStatus::Error { .. }
                                    | ResourceServiceStatus::Unknown
                            )
                        })
                    {
                        details.unrecognized();
                    }
                    if current {
                        let success =
                            self.host_services
                                .snapshot
                                .as_ref()
                                .is_some_and(|snapshot| {
                                    matches!(
                                        snapshot.status,
                                        ResourceServiceStatus::Available { .. }
                                    )
                                });
                        self.record_poll_result(ContextSidebarTool::Services, &id, success, cx);
                    }
                }
                HostToolsReliableDelivery::ServiceAction(delivery) => {
                    self.finish_host_service_action(delivery, cx);
                }
                HostToolsReliableDelivery::ServiceLogs(delivery) => {
                    self.finish_host_service_logs(delivery, cx);
                }
                HostToolsReliableDelivery::TmuxSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current =
                        self.host_tmux.snapshot_running.as_ref() == Some(&delivery.request);
                    self.finish_host_tmux_snapshot(delivery, cx);
                    if current_report
                        && self.host_tmux.snapshot.as_ref().is_some_and(|s| {
                            matches!(
                                s.status,
                                ResourceTmuxStatus::Error { .. } | ResourceTmuxStatus::Unknown
                            )
                        })
                    {
                        details.unrecognized();
                    }
                    if current {
                        let success = self.host_tmux.snapshot.as_ref().is_some_and(|s| {
                            matches!(s.status, ResourceTmuxStatus::Available { .. })
                        });
                        self.record_poll_result(ContextSidebarTool::Tmux, &id, success, cx);
                    }
                }
                HostToolsReliableDelivery::TmuxAction(delivery) => {
                    self.finish_host_tmux_action(delivery, cx);
                }
                HostToolsReliableDelivery::MuxSnapshot(delivery) => {
                    self.finish_host_mux_snapshot(delivery, cx);
                    if current_report
                        && self.host_tmux.mux.snapshot.as_ref().is_some_and(|s| {
                            matches!(
                                s.status,
                                oxideterm_connection_monitor::multiplexer::MuxStatus::Error(_)
                            )
                        })
                    {
                        details.unrecognized();
                    }
                }
                HostToolsReliableDelivery::MuxDetail(delivery) => {
                    self.finish_host_mux_detail(delivery, cx);
                }
                HostToolsReliableDelivery::MuxAction(delivery) => {
                    self.finish_host_mux_action(
                        delivery,
                        epoch == self.reliable_delivery_tx.epoch,
                        cx,
                    );
                }
                HostToolsReliableDelivery::MuxRead(delivery) => {
                    // A pane read requires complete output and a confirmed zero exit.
                    if current_report && let Ok(output) = &delivery.result {
                        if output.truncated {
                            details.output_limit();
                        } else if output.exit_code.is_none() {
                            details.unrecognized();
                        }
                    }
                    self.finish_host_mux_read(delivery, cx);
                }
                HostToolsReliableDelivery::LogSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current = self.host_logs.running.as_ref() == Some(&delivery.request);
                    self.finish_host_logs_snapshot(delivery, cx);
                    if current_report
                        && self.host_logs.snapshot.as_ref().is_some_and(|s| {
                            matches!(
                                s.status,
                                ResourceLogStatus::Error { .. } | ResourceLogStatus::Unknown
                            )
                        })
                    {
                        details.unrecognized();
                    }
                    if current {
                        let success = self.host_logs.snapshot.as_ref().is_some_and(|snapshot| {
                            matches!(snapshot.status, ResourceLogStatus::Available { .. })
                        });
                        self.record_poll_result(ContextSidebarTool::Logs, &id, success, cx);
                    }
                }
                HostToolsReliableDelivery::PortSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current = self.host_ports.running.as_ref() == Some(&delivery.request);
                    self.finish_host_ports_snapshot(delivery, cx);
                    if current {
                        let success = self.host_ports.snapshot.as_ref().is_some_and(|snapshot| {
                            matches!(snapshot.status, ResourcePortStatus::Available { .. })
                        });
                        self.record_poll_result(ContextSidebarTool::Ports, &id, success, cx);
                    }
                }
                HostToolsReliableDelivery::RedisSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current =
                        self.host_redis.snapshot_running.as_ref() == Some(&delivery.request);
                    self.finish_host_redis_snapshot(delivery, cx);
                    if current_report && self.redis_discovery_failed() {
                        details.unrecognized();
                    }
                    if current {
                        let success =
                            self.host_redis.snapshot.as_ref().is_some_and(|s| {
                                matches!(s.status, ResourceRedisStatus::Available)
                            });
                        self.record_poll_result(ContextSidebarTool::Redis, &id, success, cx);
                    }
                }
                HostToolsReliableDelivery::RedisKeys(delivery) => {
                    self.finish_host_redis_keys(delivery, cx);
                }
                HostToolsReliableDelivery::RedisValue(delivery) => {
                    if current_report
                        && delivery
                            .result
                            .as_ref()
                            .is_ok_and(|output| output.truncated)
                    {
                        details.output_limit();
                    }
                    self.finish_host_redis_value(delivery, cx);
                }
                HostToolsReliableDelivery::RedisMutation(delivery) => {
                    self.finish_host_redis_mutation(delivery, cx);
                }
                HostToolsReliableDelivery::RedisSetValue(delivery) => {
                    self.finish_host_redis_set_value(delivery, cx);
                }
                HostToolsReliableDelivery::RedisCreateKey(delivery) => {
                    self.finish_host_redis_create_key(delivery, cx);
                }
                HostToolsReliableDelivery::FilesystemSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current = self.host_filesystems.refresh_in_flight();
                    self.finish_host_filesystems_snapshot(delivery, cx);
                    if current_report
                        && self.host_filesystems.snapshot_for(&id).is_some_and(|s| {
                            matches!(
                                s.status,
                                ResourceFilesystemStatus::Error { .. }
                                    | ResourceFilesystemStatus::Unknown
                            )
                        })
                    {
                        details.unrecognized();
                    }
                    if current && !self.host_filesystems.refresh_in_flight() {
                        let success =
                            self.host_filesystems
                                .snapshot_for(&id)
                                .is_some_and(|snapshot| {
                                    matches!(
                                        snapshot.status,
                                        ResourceFilesystemStatus::Available { .. }
                                    )
                                });
                        self.record_poll_result(ContextSidebarTool::Filesystems, &id, success, cx);
                    }
                }
                HostToolsReliableDelivery::PackageSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current = self.host_packages.running.as_ref() == Some(&delivery.request);
                    self.finish_host_packages_snapshot(delivery, details, cx);
                    if current {
                        let success = self.host_packages.snapshot.as_ref().is_some_and(|s| {
                            matches!(s.status, ResourcePackageStatus::Available { .. })
                        });
                        self.record_poll_result(ContextSidebarTool::Packages, &id, success, cx);
                    }
                    continue;
                }
                HostToolsReliableDelivery::ScheduleSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current = self.host_schedules.running.as_ref() == Some(&delivery.request);
                    self.finish_host_schedules_snapshot(delivery, cx);
                    if current {
                        let success = self.host_schedules.snapshot.as_ref().is_some_and(|s| {
                            matches!(s.status, ResourceScheduledTaskStatus::Available { .. })
                        });
                        self.record_poll_result(ContextSidebarTool::Schedules, &id, success, cx);
                    }
                }
                HostToolsReliableDelivery::ScheduleLogs(delivery) => {
                    self.finish_host_schedule_logs(delivery, cx);
                }
                HostToolsReliableDelivery::ScheduleAction(delivery) => {
                    self.finish_host_schedule_action(delivery, cx);
                }
            }
            if let Some(source) = source
                && epoch == self.reliable_delivery_tx.epoch
            {
                if source == FailureSource::Dialog {
                    self.dialog_failure = details.failed().then_some(details);
                    continue;
                }
                if let FailureSource::Container(kind) = &source {
                    if self.visible_container_failure().as_ref() == Some(kind) {
                        details.unrecognized();
                    } else if details.failed() {
                        continue;
                    }
                }
                if details.failed() {
                    if self
                        .page_failure
                        .as_ref()
                        .is_none_or(|(previous, _)| *previous != source)
                    {
                        self.failure_expanded = false;
                    }
                    self.page_failure = Some((source, details));
                } else if self
                    .page_failure
                    .as_ref()
                    .is_some_and(|(previous, _)| *previous == source)
                {
                    self.page_failure = None;
                    self.failure_expanded = false;
                }
            }
        }
        drain.outcome.backlog_remaining
    }
}
