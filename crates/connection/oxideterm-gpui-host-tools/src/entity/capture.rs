use super::mux_user::{mux_sudo_output_failure, mux_sudo_output_failure_for_result};
use super::*;

#[cfg(not(target_family = "wasm"))]
pub(super) struct SnapshotTask {
    id: String,
    tool: ContextSidebarTool,
    handle: tokio::task::AbortHandle,
}

impl HostToolsEntity {
    // Only read-only page work belongs here. Mutations keep their reliable delivery path.
    pub(super) fn track_snapshot_task(
        &self,
        id: String,
        tool: ContextSidebarTool,
        task: &HostCaptureTask,
    ) {
        #[cfg(not(target_family = "wasm"))]
        {
            let mut tasks = self.snapshot_tasks.borrow_mut();
            tasks.retain(|task| !task.handle.is_finished());
            tasks.push(SnapshotTask {
                id,
                tool,
                handle: task.abort_handle(),
            });
        }
        #[cfg(target_family = "wasm")]
        let _ = (id, tool, task);
    }

    pub(crate) fn abort_snapshot_tasks(
        &mut self,
        id: Option<&str>,
        tool: Option<ContextSidebarTool>,
    ) -> Vec<ContextSidebarTool> {
        if tool.is_none_or(|tool| self.active_tool() == tool) {
            self.cancel_bridge_captures(id);
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let mut cancelled = Vec::new();
            self.snapshot_tasks.get_mut().retain(|task| {
                if id.is_none_or(|id| id == task.id) && tool.is_none_or(|tool| tool == task.tool) {
                    task.handle.abort();
                    if !cancelled.contains(&task.tool) {
                        cancelled.push(task.tool);
                    }
                    false
                } else {
                    !task.handle.is_finished()
                }
            });
            cancelled
        }
        #[cfg(target_family = "wasm")]
        Vec::new()
    }

    pub(crate) fn cancel_page_reads(&mut self, cx: &mut Context<Self>) {
        self.page_failure = None;
        self.pause_page_reads(cx);
    }

    // Hiding the sidebar keeps the selected page's last snapshot and explanation.
    pub(crate) fn pause_page_reads(&mut self, cx: &mut Context<Self>) {
        self.abort_snapshot_tasks(None, None);
        self.clear_read_slots(None, cx);
    }

    // Aborted workers cannot deliver the completion that normally frees each slot.
    pub(crate) fn clear_read_slots(
        &mut self,
        tool: Option<ContextSidebarTool>,
        cx: &mut Context<Self>,
    ) {
        use ContextSidebarTool::*;
        if tool.is_none_or(|t| t == self.active_tool()) {
            self.reliable_delivery_tx.invalidate_reads();
            // Container inventory has its own sampler, separate from snapshot polling.
            let keep_failure = match &self.page_failure {
                Some((crate::delivery::FailureSource::Container(kind), _)) => {
                    self.visible_container_failure().as_ref() == Some(kind)
                }
                _ => self.snapshot_exists(),
            };
            if tool.is_some() || !keep_failure {
                self.page_failure = None;
            }
            self.dialog_failure = None;
            self.failure_expanded = false;
            #[cfg(not(target_family = "wasm"))]
            {
                self.expanded_probe_connection = None;
            }
        }
        let clear = |candidate| tool.is_none_or(|tool| tool == candidate);
        if clear(Logs) {
            self.host_logs.running = None;
            self.host_logs.snapshot_in_flight = false;
        }
        if clear(Ports) {
            self.host_ports.running = None;
            self.host_ports.snapshot_in_flight = false;
        }
        if clear(Filesystems) {
            self.host_filesystems.cancel_refresh();
        }
        if clear(Packages) {
            self.host_packages.running = None;
            self.host_packages.snapshot_in_flight = false;
        }
        if clear(Schedules) {
            self.host_schedules.running = None;
            self.host_schedules.snapshot_in_flight = false;
            self.dismiss_schedule_logs_dialog(cx);
        }
        if clear(Services) {
            self.host_services.snapshot_running = None;
            self.host_services.snapshot_pending = None;
            self.host_services.snapshot_in_flight = false;
            self.dismiss_service_logs_dialog(cx);
        }
        if clear(Tmux) {
            self.cancel_mux_user_list();
            self.host_tmux.snapshot_running = None;
            self.host_tmux.snapshot_in_flight = false;
            crate::multiplexer::MuxPanel::cancel(&mut self.host_tmux.mux.snapshot_task);
            crate::multiplexer::MuxPanel::cancel(&mut self.host_tmux.mux.detail_task);
            self.host_tmux.mux.snapshot_running = None;
            self.host_tmux.mux.snapshot_pending = None;
            self.host_tmux.mux.detail_running = None;
            self.dismiss_mux_read_dialog(cx);
        }
        if clear(Redis) {
            self.host_redis.snapshot_running = None;
            self.host_redis.snapshot_pending = None;
            self.host_redis.snapshot_in_flight = false;
            self.host_redis.keys_running = None;
            self.host_redis.keys_pending = None;
            self.host_redis.keys_in_flight = false;
            self.host_redis.value_running = None;
            self.host_redis.value_pending = None;
            self.host_redis.value_in_flight = false;
        }
        if clear(Container) {
            self.cancel_container_discovery();
            self.host_container.capture_epoch = self.host_container.capture_epoch.wrapping_add(1);
            self.host_container.snapshot_running = false;
            if self.host_container.stats_running {
                self.host_container.stats_at = None;
            }
            self.host_container.stats_running = false;
            self.host_container.registries_running = false;
            self.invalidate_container_text_dialog(cx);
        }
    }

    pub(crate) fn spawn_log_snapshot_capture(
        &self,
        command: String,
        request: HostLogSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Logs),
            #[cfg(not(target_family = "wasm"))]
            request.feedback.should_toast().then(|| {
                self.host_tool_audit(
                    AuditCaptureKind::Query,
                    &request.connection_id,
                    "query_host_logs",
                    Some(&format!(
                        "preset={:?} limit={}",
                        request.preset, request.limit
                    )),
                )
            }),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Only the generated log command crosses the task boundary. The
        // resolved target keeps credentials and node lifetime private.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::LogSnapshot(HostLogSnapshotDelivery {
                    request,
                    result,
                }),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Logs, &task);
        true
    }

    pub(crate) fn spawn_port_snapshot_capture(
        &self,
        command: String,
        request: HostPortSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Ports),
            #[cfg(not(target_family = "wasm"))]
            request.feedback.should_toast().then(|| {
                self.host_tool_audit(
                    AuditCaptureKind::Query,
                    &request.connection_id,
                    "query_host_ports",
                    None,
                )
            }),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // The resolved target keeps authentication and node ownership inside
        // its runtime while the generated diagnostic command runs.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send(super::delivery::HostToolsReliableDelivery::PortSnapshot(
                HostPortSnapshotDelivery {
                    request,
                    result,
                    details,
                },
            ));
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Ports, &task);
        true
    }

    pub(crate) fn spawn_filesystem_snapshot_capture(
        &self,
        command: String,
        request: FilesystemSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Filesystems),
            #[cfg(not(target_family = "wasm"))]
            request.notify.then(|| {
                self.host_tool_audit(
                    AuditCaptureKind::Query,
                    &request.connection_id,
                    "query_host_filesystems",
                    None,
                )
            }),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Filesystem capture uses the registry-owned transport without moving
        // credentials or node lifecycle control into the page task.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::FilesystemSnapshot(
                    HostFilesystemSnapshotDelivery { request, result },
                ),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Filesystems, &task);
        true
    }

    pub(crate) fn spawn_package_snapshot_capture(
        &self,
        command: String,
        request: HostPackageSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Packages),
            #[cfg(not(target_family = "wasm"))]
            request.feedback.should_toast().then(|| {
                self.host_tool_audit(
                    AuditCaptureKind::Query,
                    &request.connection_id,
                    "query_host_packages",
                    None,
                )
            }),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Package inventory uses the registry-owned transport and cannot
        // release the shared node or inspect its authentication material.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, mut details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let packages = HostPackageSnapshotDelivery { request, result }.prepare(&mut details);
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::PackageSnapshot(packages),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Packages, &task);
        true
    }

    pub(crate) fn spawn_schedule_snapshot_capture(
        &self,
        command: String,
        request: HostScheduleSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Schedules),
            #[cfg(not(target_family = "wasm"))]
            request.feedback.should_toast().then(|| {
                self.host_tool_audit(
                    AuditCaptureKind::Query,
                    &request.connection_id,
                    "query_host_schedules",
                    None,
                )
            }),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Scheduled-task inventory runs on the registry-owned transport and
        // cannot acquire node release or authentication capabilities.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send(
                super::delivery::HostToolsReliableDelivery::ScheduleSnapshot(
                    HostScheduleSnapshotDelivery {
                        request,
                        result,
                        details,
                    },
                ),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Schedules, &task);
        true
    }

    pub(crate) fn spawn_schedule_logs_capture(
        &self,
        command: String,
        request: HostScheduleLogsRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Schedules),
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Query,
                &request.connection_id,
                "query_scheduled_task_logs",
                Some(&format!("task_id={}", request.task_id)),
            )),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Raw log output stays inside the Entity delivery and dialog state.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::ScheduleLogs(
                    HostScheduleLogsDelivery { request, result },
                ),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Schedules, &task);
        true
    }

    pub(crate) fn spawn_schedule_action(
        &self,
        command: String,
        request: HostScheduleActionRequest,
        timeout: Duration,
        max_output_size: usize,
        route: Option<&HostCaptureTarget>,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.action_capture_target(
            route,
            &request.connection_id,
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Action,
                &request.connection_id,
                "scheduled_task_action",
                Some(&format!(
                    "task={} action={:?}",
                    request.task_id, request.action
                )),
            )),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            let (result, details) = target
                .capture_action(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::ScheduleAction(
                    HostScheduleActionDelivery { request, result },
                ),
            );
        });
        true
    }

    pub(crate) fn spawn_process_action(
        &self,
        command: String,
        request: HostProcessActionRun,
        timeout: Duration,
        max_output_size: usize,
        route: Option<&HostCaptureTarget>,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.action_capture_target(
            route,
            &request.connection_id,
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Action,
                &request.connection_id,
                "process_action",
                Some(&format!("pid={} action={:?}", request.pid, request.action)),
            )),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            let (result, details) = target
                .capture_action(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::ProcessAction(
                    HostProcessActionDelivery { request, result },
                ),
            );
        });
        true
    }

    pub(crate) fn spawn_docker_action(
        &self,
        command: String,
        request: Arc<HostDockerActionRequest>,
        timeout: Duration,
        max_output_size: usize,
        route: Option<&HostCaptureTarget>,
        runtime: HostToolsRuntime,
    ) -> Option<HostCaptureTask> {
        let target = self.action_capture_target(
            route,
            &request.connection_id,
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Action,
                &request.connection_id,
                "container_action",
                Some(&format!(
                    "container={} action={:?}",
                    request.container_id, request.action
                )),
            )),
        )?;
        let delivery_tx = self.reliable_delivery_tx.clone();
        Some(runtime.spawn(async move {
            let (result, details) = target
                .capture_action(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::DockerAction(
                    HostDockerActionDelivery { request, result },
                ),
            );
        }))
    }

    pub(crate) fn spawn_service_snapshot_capture(
        &self,
        command: String,
        request: HostServiceSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Services),
            #[cfg(not(target_family = "wasm"))]
            None,
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Inventory output stays inside the Entity and is parsed before render.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, mut details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let delivery = HostServiceSnapshotDelivery { request, result }.prepare(&mut details);
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::ServiceSnapshot(delivery),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Services, &task);
        true
    }

    pub(crate) fn spawn_service_action(
        &self,
        command: String,
        request: HostServiceActionRequest,
        timeout: Duration,
        max_output_size: usize,
        route: Option<&HostCaptureTarget>,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.action_capture_target(
            route,
            &request.connection_id,
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Action,
                &request.connection_id,
                "service_action",
                Some(&format!(
                    "service={} action={:?}",
                    request.service_id, request.action
                )),
            )),
        ) else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            let (result, details) = target
                .capture_action(&command, timeout, max_output_size)
                .await;
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::ServiceAction(
                    HostServiceActionDelivery { request, result },
                ),
            );
        });
        true
    }

    pub(crate) fn spawn_service_logs_capture(
        &self,
        command: String,
        request: HostServiceLogsRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> Option<HostCaptureTask> {
        let target = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Services),
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Query,
                &request.connection_id,
                "query_service_logs",
                Some(&format!("service_id={}", request.service_id)),
            )),
        )?;
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Raw service logs never cross the typed workspace event boundary.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let delivery = HostServiceLogsDelivery { request, result }.prepare();
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::ServiceLogs(delivery),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Services, &task);
        Some(task)
    }

    /// Starts one bounded session-list capture and returns its handle, which
    /// the panel aborts when the request is superseded or its host changes.
    /// Output stays inside this delivery boundary and is matched against the
    /// request identity before anything is rendered.
    pub(crate) fn spawn_mux_snapshot_capture(
        &self,
        command: String,
        request: MuxSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> Option<HostCaptureTask> {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Tmux),
            #[cfg(not(target_family = "wasm"))]
            request.feedback.should_toast().then(|| {
                self.host_tool_audit(
                    AuditCaptureKind::Query,
                    &request.connection_id,
                    "query_multiplexer",
                    Some(request.provider.name()),
                )
            }),
        ) else {
            return None;
        };
        let Some((target, sudo_info)) =
            self.wrap_mux_pending_capture(&request.connection_id, target)
        else {
            return None;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let sudo_failure = mux_sudo_output_failure_for_result(&result, &sudo_info);
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::MuxSnapshot(MuxSnapshotDelivery {
                    request,
                    result,
                    sudo_failure,
                }),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Tmux, &task);
        Some(task)
    }

    pub(crate) fn spawn_mux_detail_capture(
        &self,
        command: String,
        request: MuxDetailRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> Option<HostCaptureTask> {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Tmux),
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Query,
                &request.connection_id,
                "query_multiplexer",
                Some(&format!(
                    "provider={} session={}",
                    request.provider.name(),
                    request.session
                )),
            )),
        ) else {
            return None;
        };
        let Some((target, sudo_info)) =
            self.wrap_mux_pending_capture(&request.connection_id, target)
        else {
            return None;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // One session's subtree travels the same bounded channel as its list.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let sudo_failure = mux_sudo_output_failure_for_result(&result, &sudo_info);
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::MuxDetail(MuxDetailDelivery {
                    request,
                    result,
                    sudo_failure,
                }),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Tmux, &task);
        Some(task)
    }

    /// Audits the provider and the target label only; user-authored labels and
    /// run commands never enter the audit record.
    pub(crate) fn spawn_mux_action(
        &self,
        provider: Multiplexer,
        command: zeroize::Zeroizing<String>,
        request: MuxActionRun,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> Option<HostCaptureTask> {
        #[cfg(not(target_family = "wasm"))]
        let audit = self.host_tool_audit(
            AuditCaptureKind::Action,
            &request.connection_id,
            "manage_multiplexer",
            Some(provider.name()),
        );
        let Some(target) = self.action_capture_target(
            None,
            &request.connection_id,
            #[cfg(not(target_family = "wasm"))]
            None,
        ) else {
            #[cfg(not(target_family = "wasm"))]
            audit.unavailable();
            return None;
        };
        let Some((target, sudo_info)) =
            self.wrap_mux_pending_capture(&request.connection_id, target)
        else {
            return None;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        Some(runtime.spawn(async move {
            #[cfg(not(target_family = "wasm"))]
            let mut audit_exit_code = None;
            let (result, details) = target.capture(&command, timeout, max_output_size).await;
            let mut sudo_failure = None;
            let result = result.map(|mut output| {
                #[cfg(not(target_family = "wasm"))]
                {
                    audit_exit_code = output.exit_code;
                }
                sudo_failure = mux_sudo_output_failure(&output, &sudo_info);
                // A provider can report failure inside a successful command.
                let succeeded = sudo_failure.is_none()
                    && provider.action_succeeded(
                        &output.stdout,
                        output.exit_code,
                        output.truncated,
                    );
                zeroize_host_snapshot_output(&mut output);
                succeeded
            });
            #[cfg(not(target_family = "wasm"))]
            match result {
                Ok(succeeded) => audit.finish(Some(succeeded), audit_exit_code, None),
                Err(HostCaptureFailure::NotSubmitted) => audit.unavailable(),
                Err(HostCaptureFailure::OutcomeUnknown) => audit.finish(None, None, None),
            }
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::MuxAction(MuxActionDelivery {
                    request,
                    result,
                    sudo_failure,
                }),
            );
        }))
    }

    pub(crate) fn spawn_mux_read(
        &self,
        command: String,
        request: MuxReadRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> Option<HostCaptureTask> {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Tmux),
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Query,
                &request.connection_id,
                "query_multiplexer",
                Some(&format!(
                    "provider={} target={}",
                    request.provider.name(),
                    request.target_id
                )),
            )),
        ) else {
            return None;
        };
        let Some((target, sudo_info)) =
            self.wrap_mux_pending_capture(&request.connection_id, target)
        else {
            return None;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Raw pane output remains inside the Entity delivery and dialog state.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let sudo_failure = mux_sudo_output_failure_for_result(&result, &sudo_info);
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::MuxRead(MuxReadDelivery {
                    request,
                    result,
                    sudo_failure,
                }),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Tmux, &task);
        Some(task)
    }

    pub(crate) fn spawn_tmux_snapshot_capture(
        &self,
        command: String,
        request: HostTmuxSnapshotRequest,
        timeout: Duration,
        max_output_size: usize,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.capture_target_for(
            &request.connection_id,
            Some(ContextSidebarTool::Tmux),
            #[cfg(not(target_family = "wasm"))]
            request.feedback.should_toast().then(|| {
                self.host_tool_audit(
                    AuditCaptureKind::Query,
                    &request.connection_id,
                    "query_host_tmux",
                    None,
                )
            }),
        ) else {
            return false;
        };
        let Some((target, sudo_info)) =
            self.wrap_mux_pending_capture(&request.connection_id, target)
        else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        // Raw tmux inventory stays inside the Entity delivery boundary.
        let owner = request.connection_id.clone();
        let task = runtime.spawn(async move {
            let (result, details) = target
                .capture_observed(&command, timeout, max_output_size)
                .await;
            let sudo_failure = mux_sudo_output_failure_for_result(&result, &sudo_info);
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::TmuxSnapshot(
                    HostTmuxSnapshotDelivery {
                        request,
                        result,
                        sudo_failure,
                    },
                ),
            );
        });
        self.track_snapshot_task(owner, ContextSidebarTool::Tmux, &task);
        true
    }

    pub(crate) fn spawn_tmux_action(
        &self,
        command: zeroize::Zeroizing<String>,
        request: HostTmuxActionRun,
        timeout: Duration,
        max_output_size: usize,
        route: Option<&HostCaptureTarget>,
        runtime: HostToolsRuntime,
    ) -> bool {
        let Some(target) = self.action_capture_target(
            route,
            &request.connection_id,
            #[cfg(not(target_family = "wasm"))]
            Some(self.host_tool_audit(
                AuditCaptureKind::Action,
                &request.connection_id,
                "tmux_action",
                Some(&format!("session={}", request.session_id)),
            )),
        ) else {
            return false;
        };
        let Some((target, sudo_info)) =
            self.wrap_mux_pending_capture(&request.connection_id, target)
        else {
            return false;
        };
        let delivery_tx = self.reliable_delivery_tx.clone();
        runtime.spawn(async move {
            // Capture full output until sudo stderr is classified, then wipe both
            // streams before reducing to the delivery's boolean outcome.
            let (result, details) = target.capture(&command, timeout, max_output_size).await;
            let mut sudo_failure = None;
            let result = result.and_then(|mut output| {
                sudo_failure = mux_sudo_output_failure(&output, &sudo_info);
                let exit_code = output.exit_code;
                zeroize_host_snapshot_output(&mut output);
                if sudo_failure.is_some() {
                    return Ok(false);
                }
                exit_code
                    .map(|code| code == 0)
                    .ok_or(HostCaptureFailure::OutcomeUnknown)
            });
            let _ = delivery_tx.send_observed(
                details,
                super::delivery::HostToolsReliableDelivery::TmuxAction(HostTmuxActionDelivery {
                    request,
                    result,
                    sudo_failure,
                }),
            );
        });
        true
    }
}
