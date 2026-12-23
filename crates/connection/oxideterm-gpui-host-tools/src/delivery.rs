use super::*;
use oxideterm_workspace::delivery as workspace_delivery;

pub(crate) enum HostToolsSamplerDelivery {
    GpuUpdated(GpuUpdate),
    ProfilerChanged,
}

// Workers keep the epoch they started with while a result waits in the queue.
#[derive(Clone)]
pub(crate) struct HostDeliverySender {
    channel: workspace_delivery::ActiveDeliverySender<(u64, HostToolsReliableDelivery)>,
    epoch: u64,
}
impl HostDeliverySender {
    pub(crate) fn new(
        channel: workspace_delivery::ActiveDeliverySender<(u64, HostToolsReliableDelivery)>,
    ) -> Self {
        Self { channel, epoch: 0 }
    }
    pub(crate) fn invalidate_reads(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub(crate) fn send(
        &self,
        item: HostToolsReliableDelivery,
    ) -> Result<(), std::sync::mpsc::SendError<(u64, HostToolsReliableDelivery)>> {
        self.channel.send((self.epoch, item))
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

impl HostToolsReliableDelivery {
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
            self.host_gpu.snapshot = Some(update.snapshot);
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
        for (epoch, mut delivery) in drain.items {
            // A submitted mutation still owns its completion after its panel closes.
            if epoch != self.reliable_delivery_tx.epoch && delivery.discard_replaced_read() {
                continue;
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
                    self.finish_host_mux_read(delivery, cx);
                }
                HostToolsReliableDelivery::LogSnapshot(delivery) => {
                    let id = delivery.request.connection_id.clone();
                    let current = self.host_logs.running.as_ref() == Some(&delivery.request);
                    self.finish_host_logs_snapshot(delivery, cx);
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
                    self.finish_host_packages_snapshot(delivery, cx);
                    if current {
                        let success = self.host_packages.snapshot.as_ref().is_some_and(|s| {
                            matches!(s.status, ResourcePackageStatus::Available { .. })
                        });
                        self.record_poll_result(ContextSidebarTool::Packages, &id, success, cx);
                    }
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
        }
        drain.outcome.backlog_remaining
    }
}
