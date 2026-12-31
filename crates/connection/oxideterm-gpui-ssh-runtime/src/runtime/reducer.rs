// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub(super) fn drain_worker_results(&mut self, cx: &mut Context<Self>) -> bool {
        let reconnect_batch = delivery::drain_channel(
            &self.reconnect_worker_rx,
            delivery::LIFECYCLE_DELIVERY_BUDGET,
        );
        let active_probe_batch =
            delivery::drain_channel(&self.active_probe_rx, delivery::LIFECYCLE_DELIVERY_BUDGET);
        let (node_event_items, node_event_backlog_remaining) =
            drain_node_event_mailbox(&self.node_event_rx);
        for result in reconnect_batch.items {
            if let Some(effect) = self.reduce_reconnect_worker_result(result, cx) {
                let connected_node_id = match &effect {
                    ReconnectRuntimeEffect::NodeConnected { node_id, .. } => Some(node_id.clone()),
                    _ => None,
                };
                self.push_runtime_effect(WorkspaceRuntimeEffect::Reconnect(effect), cx);
                if let Some(node_id) = connected_node_id {
                    self.publish_ssh_terminal_opens_for_connected_node(&node_id, cx);
                }
                self.sync_background_timers(cx);
            }
        }
        for event in node_event_items {
            if let Some(effect) = self.reduce_node_event(event) {
                self.push_runtime_effect(WorkspaceRuntimeEffect::Node(effect), cx);
            }
            self.sync_background_timers(cx);
        }
        let active_probe_completed = !active_probe_batch.items.is_empty();
        let active_connections_changed = active_probe_batch
            .items
            .into_iter()
            .any(|changed| changed > 0);
        if active_probe_completed {
            self.ssh_active_probe_in_flight = false;
            self.active_probe_task = None;
            if self.latency_timer.is_some()
                && self
                    .latency_monitor
                    .refresh(&self.ssh_registry, self.task_runtime.handle())
            {
                cx.emit(WorkspaceRuntimeEvent::LatencyUpdated);
            }
            let follow_up_needed = std::mem::take(&mut self.pending_immediate_active_probe);
            if self.sync_network_watch() {
                if follow_up_needed {
                    let delay = self.immediate_active_probe_delay(std::time::Instant::now());
                    self.schedule_active_probe_after(delay, cx);
                    self.active_probe_immediate_scheduled = true;
                } else {
                    self.schedule_active_probe_after(
                        self.reconnect_timing.ssh_keepalive_interval,
                        cx,
                    );
                }
            }
        }
        if self
            .network_watch
            .as_ref()
            .is_some_and(|watch| watch.pending.swap(false, Ordering::AcqRel))
        {
            self.network_change(cx);
        }
        if active_connections_changed {
            self.push_runtime_effect(WorkspaceRuntimeEffect::ActiveConnectionsChanged, cx);
        }
        reconnect_batch.outcome.backlog_remaining
            || active_probe_batch.outcome.backlog_remaining
            || node_event_backlog_remaining
    }

    pub(super) fn reduce_reconnect_worker_result(
        &mut self,
        result: ReconnectWorkerResult,
        cx: &mut Context<Self>,
    ) -> Option<ReconnectRuntimeEffect> {
        // A worker result can already be queued when the plugin revokes the instance.
        if let ReconnectWorkerResult::NodeConnected { node_id, .. }
        | ReconnectWorkerResult::NodeConnectFailed { node_id, .. }
        | ReconnectWorkerResult::GraceRecovered { node_id, .. }
        | ReconnectWorkerResult::GraceExpired { node_id, .. } = &result
            && self.has_active_reconnect_job(node_id)
            && self
                .node_router
                .runtime_store()
                .discovery_origin(node_id)
                .is_some_and(|origin| origin.invalidation().is_cancelled())
        {
            self.stop_revoked_discovery_reconnect(node_id, cx);
            return None;
        }
        match result {
            ReconnectWorkerResult::NodeConnectionProgress {
                node_id,
                stage,
                attempt_id,
            } => {
                if self.node_transport_result_is_current(&node_id, attempt_id) {
                    if let Some(progress) = self.node_transport_attempts[&node_id].progress.as_ref()
                    {
                        progress.send_modify(|step| step.stage = stage);
                    }
                    self.push_connection_trace_event(
                        &node_id,
                        stage,
                        ConnectionTraceStatus::Running,
                        connection_trace_progress(stage),
                        None,
                        cx,
                    );
                }
                None
            }
            ReconnectWorkerResult::NodeConnected {
                node_id,
                connection_id,
                attempt_id,
                job_id,
            } => {
                if !self.accept_node_transport_result(
                    &node_id,
                    &connection_id,
                    attempt_id,
                    job_id.as_deref(),
                ) {
                    return None;
                }
                let attempt = self.node_transport_attempts.get_mut(&node_id)?;
                let interactive_proxy_step = attempt.interactive_proxy_step;
                // Deliver confirmation only with the accepted binding, never from a parallel mailbox.
                let auth_receipt = attempt.auth_receipt.take();
                let restore = attempt.discovery_restore.take();
                let binding = self
                    .node_router
                    .bind_established_connection(&node_id, &connection_id);
                let connection = match binding {
                    Ok(connection) => connection,
                    Err(error) => {
                        if restore.is_some() {
                            // A completed but rejected handshake must not enter the idle pool.
                            self.cancel_node_transport_attempt(&node_id);
                            self.record_node_transport_start_failure(
                                &node_id,
                                error.to_string(),
                                cx,
                            );
                            return Some(ReconnectRuntimeEffect::NodeConnectFailed {
                                node_id,
                                error: error.to_string(),
                                action: ReconnectFailureAction::InitialConnect,
                            });
                        }
                        return self.reduce_reconnect_worker_result(
                            ReconnectWorkerResult::NodeConnectFailed {
                                diagnostic: None,
                                node_id,
                                connection_id,
                                attempt_id,
                                job_id,
                                error: error.to_string(),
                            },
                            cx,
                        );
                    }
                };
                for step in &mut self.pending_reconnect_cascade_nodes {
                    if step.parent_id.as_ref() == Some(&node_id) {
                        step.parent_handoff =
                            self.node_router.lease_connection_handoff(&connection_id);
                    }
                }
                // A queued terminal has not acquired its registry consumer yet. Preserve its
                // first login output; transport-only ancestors need no command session.
                let mut terminal_pending = self.pending_ssh_terminal_opens.contains_key(&node_id);
                if let Some(snapshot) = restore {
                    if let Some(origin) =
                        self.node_router.runtime_store().discovery_origin(&node_id)
                    {
                        origin.finish_open_request();
                    }
                    let title = self
                        .node_router
                        .node_metadata(&node_id)
                        .map(|node| node.host)
                        .unwrap_or_default();
                    if snapshot.old_terminal_session_ids.is_empty()
                        && snapshot.terminal_sessions_by_node.is_empty()
                    {
                        terminal_pending = true;
                        self.queue_ssh_terminal_open(
                            PendingSshTerminalOpen {
                                origin: TerminalLaunchOrigin::Other,
                                node_id: node_id.clone(),
                                title: title.clone(),
                                reconnect_session_id: None,
                                post_connect_command: None,
                                mark_used_connection_id: None,
                                save_after_open: None,
                                cleanup_node_id: None,
                                open_sftp_on_connect: false,
                            },
                            cx,
                        );
                    }
                    self.start_reconnect_job(&node_id, title, snapshot);
                }
                self.complete_node_transport_attempt(
                    &node_id,
                    attempt_id,
                    ConnectionTraceStatus::Ready,
                );
                self.finish_connection_trace_success(&node_id, cx);
                let reconnecting = self.reconnect_orchestrator.is_active(&node_id.0);
                if reconnecting {
                    let _ = self.reconnect_orchestrator.complete_phase(
                        &node_id.0,
                        PhaseResult::Ok,
                        Some(format!("reconnected as {connection_id}")),
                    );
                    let _ = self
                        .reconnect_orchestrator
                        .advance(&node_id.0, ReconnectPhase::AwaitTerminal);
                }
                let intermediate = self
                    .connection_chain_position(&node_id)
                    .is_some_and(|(index, len)| index + 1 < len);
                if !intermediate
                    && !interactive_proxy_step
                    && !terminal_pending
                    && (!reconnecting || self.reconnect_terminal_session_ids(&node_id).is_empty())
                {
                    self.ssh_registry
                        .ensure_remote_env_detection(&connection_id);
                }
                Some(ReconnectRuntimeEffect::NodeConnected {
                    node_id,
                    connection,
                    auth_receipt,
                    reconnecting,
                })
            }
            ReconnectWorkerResult::NodeConnectFailed {
                node_id,
                connection_id,
                diagnostic,
                error,
                attempt_id,
                job_id,
            } => {
                if !self.accept_node_transport_result(
                    &node_id,
                    &connection_id,
                    attempt_id,
                    job_id.as_deref(),
                ) {
                    return None;
                }
                self.complete_node_transport_attempt(
                    &node_id,
                    attempt_id,
                    ConnectionTraceStatus::Failed,
                );
                // Worker errors cross a UI and notification boundary, so redact before queuing.
                let error = oxideterm_ai::sanitize_for_ai(&error);
                self.node_router
                    .emitter()
                    .unbind_node(&connection_id, &node_id);
                self.node_router
                    .runtime_store()
                    .clear_retired_connection(&node_id, &connection_id);
                self.ssh_registry.release_failed_attempt(
                    &connection_id,
                    &ConnectionConsumer::NodeRouter(node_id.0.clone()),
                    &error,
                );
                if let Some(diagnostic) = diagnostic {
                    self.connection_trace_state
                        .attach_failure(&node_id, diagnostic);
                }
                self.record_node_transport_start_failure(&node_id, error.clone(), cx);
                let action = if self.reconnect_orchestrator.is_active(&node_id.0) {
                    let _ = self.reconnect_orchestrator.complete_phase(
                        &node_id.0,
                        PhaseResult::Failed,
                        Some(error.clone()),
                    );
                    if !reconnect_error_is_non_retryable(&error) {
                        self.reconnect_orchestrator
                            .schedule_retry(&node_id.0)
                            .and_then(|retry| {
                                job_id
                                    .or_else(|| {
                                        self.reconnect_orchestrator.active_job_id(&node_id.0)
                                    })
                                    .map(|job_id| ReconnectFailureAction::Retry {
                                        attempt: retry.attempt,
                                        max_attempts: retry.max_attempts,
                                        delay: retry.delay,
                                        job_id,
                                    })
                            })
                            .unwrap_or(ReconnectFailureAction::FinishReconnect)
                    } else {
                        ReconnectFailureAction::FinishReconnect
                    }
                } else {
                    ReconnectFailureAction::InitialConnect
                };
                Some(ReconnectRuntimeEffect::NodeConnectFailed {
                    node_id,
                    error,
                    action,
                })
            }
            ReconnectWorkerResult::GraceRecovered {
                node_id,
                connection_id,
                recovered_connections,
                job_id,
            } => {
                self.complete_reconnect_grace_probe(&node_id, &job_id);
                if !self.reconnect_job_is_current(&node_id, &job_id) {
                    return None;
                }
                if !self.ssh_registry.get(&connection_id).is_some_and(|h| {
                    h.has_open_transport()
                        && self
                            .grace_routes
                            .get(&node_id)
                            .and_then(|m| m.get(&connection_id))
                            == h.transport_identity().as_ref()
                }) || self.node_router.connection_id_for_node(&node_id).as_ref()
                    != Some(&connection_id)
                {
                    return self.reduce_reconnect_worker_result(
                        ReconnectWorkerResult::GraceExpired {
                            node_id,
                            connection_id,
                            job_id,
                            detail: "transport changed during grace probe".to_string(),
                        },
                        cx,
                    );
                }
                Some({
                    let _ = self.reconnect_orchestrator.complete_phase(
                        &node_id.0,
                        PhaseResult::Ok,
                        Some(format!(
                            "connection {connection_id} recovered during grace period"
                        )),
                    );
                    ReconnectRuntimeEffect::GraceRecovered {
                        node_id,
                        connection_id,
                        recovered_connections,
                    }
                })
            }
            ReconnectWorkerResult::GraceExpired {
                node_id,
                connection_id,
                detail,
                job_id,
            } => {
                self.complete_reconnect_grace_probe(&node_id, &job_id);
                self.reconnect_job_is_current(&node_id, &job_id).then(|| {
                    let detail = oxideterm_ai::sanitize_for_ai(&detail);
                    let _ = self.reconnect_orchestrator.complete_phase(
                        &node_id.0,
                        PhaseResult::Failed,
                        Some(detail.clone()),
                    );
                    let same_route = self.node_router.connection_id_for_node(&node_id).as_ref()
                        == Some(&connection_id)
                        && self.ssh_registry.get(&connection_id).is_some_and(|h| {
                            matches!(h.state(), ConnectionState::LinkDown)
                                && self
                                    .grace_routes
                                    .get(&node_id)
                                    .and_then(|m| m.get(&connection_id))
                                    == h.transport_identity().as_ref()
                        });
                    self.grace_routes.remove(&node_id);
                    if same_route {
                        self.apply_grace_expiration(&connection_id);
                    }
                    let _ = self
                        .reconnect_orchestrator
                        .advance(&node_id.0, ReconnectPhase::SshConnect);
                    let _ = self.reconnect_orchestrator.begin_ssh_attempt(&node_id.0);
                    ReconnectRuntimeEffect::GraceExpired { node_id, detail }
                })
            }
            ReconnectWorkerResult::SftpTransfersSnapshotted {
                node_id,
                transfers_by_node,
                detail,
                job_id,
            } => self.reconnect_job_is_current(&node_id, &job_id).then(|| {
                let entered_grace_period = self.reconnect_orchestrator.is_active(&node_id.0);
                let _ = self
                    .reconnect_orchestrator
                    .update_snapshot(&node_id.0, |snapshot| {
                        snapshot.inflight_sftp_transfer_ids = transfers_by_node
                            .iter()
                            .flat_map(|entry| entry.transfer_ids.iter().cloned())
                            .collect();
                        snapshot.incomplete_sftp_transfers_by_node = transfers_by_node;
                    });
                if entered_grace_period {
                    let _ = self.reconnect_orchestrator.complete_phase(
                        &node_id.0,
                        PhaseResult::Ok,
                        Some(oxideterm_ai::sanitize_for_ai(&detail)),
                    );
                    let _ = self
                        .reconnect_orchestrator
                        .advance(&node_id.0, ReconnectPhase::GracePeriod);
                }
                ReconnectRuntimeEffect::SftpTransfersSnapshotted {
                    node_id,
                    entered_grace_period,
                }
            }),
            ReconnectWorkerResult::RemoteShellIntegrationGateFinished {
                node_id,
                generation,
                result,
            } => {
                if self
                    .remote_shell_gate_tasks
                    .get(&node_id)
                    .is_some_and(|(current, _)| *current == generation)
                {
                    self.remote_shell_gate_tasks.remove(&node_id);
                }
                let outcome = self
                    .remote_shell_integration
                    .finish_terminal_gate(node_id, generation, result);
                match outcome {
                    settings::RemoteShellIntegrationGateOutcome::Configured(node_id, previous) => {
                        Some(ReconnectRuntimeEffect::RemoteShellIntegrationGateFinished {
                            notice: Some(settings::RemoteShellIntegrationNotice::Configured(
                                node_id, previous,
                            )),
                        })
                    }
                    settings::RemoteShellIntegrationGateOutcome::Applied => {
                        Some(ReconnectRuntimeEffect::RemoteShellIntegrationGateFinished {
                            notice: None,
                        })
                    }
                    settings::RemoteShellIntegrationGateOutcome::RetryInstall(node_id) => {
                        self.start_remote_shell_integration_gate(node_id, true);
                        Some(ReconnectRuntimeEffect::RemoteShellIntegrationGateFinished {
                            notice: None,
                        })
                    }
                    settings::RemoteShellIntegrationGateOutcome::Failed(failure) => {
                        Some(ReconnectRuntimeEffect::RemoteShellIntegrationGateFinished {
                            notice: Some(settings::RemoteShellIntegrationNotice::CheckFailed(
                                failure,
                            )),
                        })
                    }
                    settings::RemoteShellIntegrationGateOutcome::Stale => None,
                }
            }
            ReconnectWorkerResult::RemoteShellIntegrationMaintenanceFinished {
                action,
                node_id,
                generation,
                result,
            } => {
                if self
                    .remote_shell_maintenance_task
                    .as_ref()
                    .is_some_and(|(_, current, _)| *current == generation)
                {
                    self.remote_shell_maintenance_task = None;
                }
                self.remote_shell_integration
                    .finish_maintenance(action, node_id, generation, result)
                    .map(|notice| {
                        ReconnectRuntimeEffect::RemoteShellIntegrationMaintenanceFinished { notice }
                    })
            }
        }
    }

    fn accept_node_transport_result(
        &mut self,
        node_id: &NodeId,
        connection_id: &str,
        attempt_id: NodeTransportAttemptId,
        job_id: Option<&str>,
    ) -> bool {
        let attempt_is_current = self.node_transport_result_is_current(node_id, attempt_id);
        let job_is_current =
            job_id.is_none_or(|job_id| self.reconnect_job_is_current(node_id, job_id));
        let binding_is_current = self
            .node_router
            .connection_id_for_node(node_id)
            .is_none_or(|current| current == connection_id);
        if attempt_is_current && job_is_current && binding_is_current {
            return true;
        }

        if attempt_is_current {
            // A cancelled reconnect job invalidates the attempt even if its result won the race.
            self.cancel_node_transport_attempt(node_id);
        }
        false
    }

    pub(super) fn reduce_node_event(&mut self, event: NodeStateEvent) -> Option<NodeRuntimeEffect> {
        if let Some((node_id, generation)) = node_event_generation(&event) {
            if self
                .node_event_generations
                .get(&node_id)
                .is_some_and(|seen| generation <= *seen)
            {
                return None;
            }
            self.node_event_generations.insert(node_id, generation);
        }
        match event {
            NodeStateEvent::CommandChannelChanged { connection_id } => {
                Some(NodeRuntimeEffect::CommandChannelChanged { connection_id })
            }
            NodeStateEvent::RemoteEnvironmentReady { connection_id } => {
                Some(NodeRuntimeEffect::RemoteEnvironmentReady { connection_id })
            }
            NodeStateEvent::ConnectionStatusChanged {
                connection_id,
                status,
                affected_children,
                ..
            } => {
                if status == "link_down"
                    && !self
                        .ssh_registry
                        .get(&connection_id)
                        .is_some_and(|h| matches!(h.state(), ConnectionState::LinkDown))
                {
                    return None;
                }
                let node_id = self.node_router.node_id_for_connection(&connection_id)?;
                let event_state = readiness_for_runtime_connection_status(&status)?;
                let state = self
                    .node_router
                    .node_state(&node_id)
                    .map(|snapshot| snapshot.state.readiness)
                    .unwrap_or(event_state);
                let reason = reason_for_runtime_connection_status(&status);
                let _ = self.node_router.sync_node_readiness_event(
                    &node_id,
                    state.clone(),
                    reason.clone(),
                );
                Some(NodeRuntimeEffect::ConnectionStatusChanged {
                    node_id,
                    connection_id,
                    status,
                    state,
                    reason,
                    affected_children,
                })
            }
            NodeStateEvent::ConnectionStateChanged {
                retired_connection_id,
                node_id,
                state,
                reason,
                ..
            } => {
                let node_id = NodeId::new(node_id);
                if let Some(connection_id) = retired_connection_id {
                    return self
                        .node_router
                        .runtime_store()
                        .clear_retired_connection(&node_id, &connection_id)
                        .then_some(NodeRuntimeEffect::IdleRetired {
                            node_id,
                            connection_id,
                            reason,
                        });
                }
                let reason = oxideterm_ai::sanitize_for_ai(&reason);
                let _ = self.node_router.sync_node_readiness_event(
                    &node_id,
                    state.clone(),
                    reason.clone(),
                );
                Some(NodeRuntimeEffect::ConnectionStateChanged {
                    node_id: node_id.0,
                    state,
                    reason,
                })
            }
            NodeStateEvent::SftpReady {
                node_id,
                ready,
                cwd,
                ..
            } => Some(NodeRuntimeEffect::SftpReady {
                node_id,
                ready,
                cwd,
            }),
            NodeStateEvent::SharedSftpSessionChanged {
                node_id,
                connection_id,
                session_generation,
                ready,
                ..
            } => Some(NodeRuntimeEffect::SharedSftpSessionChanged {
                node_id,
                connection_id,
                session_generation,
                ready,
            }),
            NodeStateEvent::TerminalEndpointChanged { .. } => {
                Some(NodeRuntimeEffect::TerminalEndpointChanged)
            }
        }
    }
}
