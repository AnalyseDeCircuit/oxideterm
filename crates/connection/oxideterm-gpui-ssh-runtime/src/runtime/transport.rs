// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub fn start_node_transport(
        &mut self,
        node_id: &NodeId,
        managed_key_resolver: ManagedKeyResolver,
        i18n: oxideterm_i18n::I18n,
    ) -> Result<(), NodeTransportStartError> {
        self.start_node_transport_attempt(node_id, managed_key_resolver, i18n, None, None, None)
    }

    pub fn start_node_transport_attempt(
        &mut self,
        node_id: &NodeId,
        managed_key_resolver: ManagedKeyResolver,
        i18n: oxideterm_i18n::I18n,
        replacement: Option<(SshConfig, ReconnectSnapshot)>,
        store: Option<&oxideterm_connections::ConnectionStore>,
        auth_receipt: Option<AuthReceipt>,
    ) -> Result<(), NodeTransportStartError> {
        // Release the old attempt before reacquiring the same logical consumer.
        self.cancel_node_transport_attempt(node_id);
        let mut runtime_snapshot = self
            .node_router
            .node_runtime_snapshot(node_id)
            .ok_or(NodeTransportStartError::MissingRuntime)?;
        let mut discovery_restore = None;
        if let Some((config, snapshot)) = replacement {
            let current = runtime_snapshot.config.discovery_origin.as_ref();
            let next = config.discovery_origin.as_ref();
            if !current
                .zip(next)
                .is_some_and(|(previous, next)| match &next.reconnect_from {
                    Some((id, instance)) => {
                        id == &node_id.0
                            && instance == &previous.instance_id
                            && previous.same_access_identity(next) == Some(true)
                    }
                    None => false,
                })
            {
                return Err(NodeTransportStartError::Route(
                    i18n.t("settings_view.discovery.stale_target"),
                ));
            }
            runtime_snapshot.config = config;
            discovery_restore = Some(snapshot);
        }
        if runtime_snapshot
            .config
            .discovery_origin
            .as_ref()
            .is_some_and(|origin| !origin.can_handshake())
        {
            return Err(NodeTransportStartError::Route(
                i18n.t("settings_view.discovery.stale_target"),
            ));
        }
        let parent = if let Some(id) = runtime_snapshot.parent_id {
            let connection = self
                .node_router
                .connection_id_for_node(&id)
                .ok_or_else(|| {
                    NodeTransportStartError::Route("Jump host is disconnected".into())
                })?;
            let handoff = self
                .node_router
                .lease_connection_handoff(&connection)
                .ok_or_else(|| {
                    NodeTransportStartError::Route("Jump host is disconnected".into())
                })?;
            Some((id, connection, handoff))
        } else {
            None
        };
        // Host-key preflight may already have run the gate for this attempt.
        // Consume that one-shot marker so the next reconnect runs it again.
        let pre_connect_command = runtime_snapshot.config.pre_connect_command.clone();
        let pre_connect_completed = runtime_snapshot.config.pre_connect_completed;
        if pre_connect_completed && discovery_restore.is_none() {
            self.node_router.clear_pre_connect_completed(node_id);
        }
        let mut config = runtime_snapshot.config;
        if let Some(store) = store {
            config.refresh_shared_login_from(store)
        } else {
            config.refresh_shared_login_revisions()
        }
        .map_err(|error| NodeTransportStartError::Route(error.to_string()))?;
        self.node_router
            .runtime_store()
            .update_shared_login_revision(node_id, &config.auth);
        let consumer = ConnectionConsumer::NodeRouter(node_id.0.clone());
        // The registry and the in-flight authentication attempt are distinct
        // secret owners, so both receive zeroizing SshConfig instances.
        let node_handle = if let Some((_, parent_connection_id, _)) = &parent {
            self.ssh_registry.acquire_via_parent(
                config.clone(),
                consumer.clone(),
                parent_connection_id,
            )
        } else {
            self.ssh_registry.acquire(config.clone(), consumer.clone())
        };
        let connection_id = node_handle.connection_id().to_owned();
        if let Some(previous) = runtime_snapshot
            .connection_id
            .filter(|id| id != &connection_id)
        {
            // Admission can discover a closed socket before a heartbeat marks the old binding.
            // Release only this node; observers of the old socket keep their own references.
            self.node_router.emitter().unbind_node(&previous, node_id);
            self.ssh_registry.release(&previous, &consumer);
            self.node_router
                .runtime_store()
                .clear_retired_connection(node_id, &previous);
        }
        // Publish the logical binding only after this node passes its own connection gate.
        // An already connected peer may use the same pool entry throughout this attempt.
        let _ = self.node_router.sync_node_readiness_event(
            node_id,
            NodeReadiness::Connecting,
            "connection attempt started",
        );

        let registry = self.ssh_registry.clone();
        let router = self.node_router.clone();
        let reconnect_tx = self.reconnect_worker_tx.clone();
        let worker_job_id = self.reconnect_orchestrator.active_job_id(&node_id.0);
        let attempt_id = self.next_node_transport_attempt_id();
        let worker_node_id = node_id.clone();
        let worker_connection_id = connection_id.clone();
        let prompt_handler = Arc::new(
            NativeSshPromptHandler::new(self.ssh_worker_tx.clone())
                .for_discovery_open(config.discovery_origin.as_ref())
                .for_node(node_id.clone())
                .with_auth_receipt(auth_receipt.clone()),
        );
        let progress_tx = reconnect_tx.clone();
        let progress_node_id = worker_node_id.clone();
        // The node attempt owns progress delivery; terminal panes only observe the resulting trace.
        let connection_progress = ConnectionProgressReporter::new(move |stage| {
            let _ = progress_tx.send(ReconnectWorkerResult::NodeConnectionProgress {
                node_id: progress_node_id.clone(),
                stage,
                attempt_id,
            });
        });
        let audit_context = router.audit_context(node_id).map(|mut context| {
            context.connection_id = Some(zeroize::Zeroizing::new(connection_id.clone()));
            context
        });
        let task = self.task_runtime.spawn(async move {
            let connect = async move {
                if let Err(error) = config.validate_shared_admission().await {
                    let _ = reconnect_tx.send(ReconnectWorkerResult::NodeConnectFailed {
                        diagnostic: None,
                        node_id: worker_node_id,
                        connection_id: worker_connection_id,
                        error: error.to_string(),
                        attempt_id,
                        job_id: worker_job_id,
                    });
                    return;
                }
                // This task owns the node transport independently from terminal panes and pages.
                if !pre_connect_completed
                    && let Some(command) = pre_connect_command
                    && let Err(failure) = oxideterm_terminal::run_pre_connect_command_async(
                        command,
                        oxideterm_terminal::PRE_CONNECT_COMMAND_TIMEOUT,
                    )
                    .await
                {
                    let message =
                        oxideterm_terminal::pre_connect_failure_message(Some(&i18n), failure);
                    let _ = reconnect_tx.send(ReconnectWorkerResult::NodeConnectFailed {
                        diagnostic: None,
                        node_id: worker_node_id,
                        connection_id: worker_connection_id,
                        error: message,
                        attempt_id,
                        job_id: worker_job_id,
                    });
                    return;
                }
                let client = SshTransportClient::new(config)
                    .with_prompt_handler(prompt_handler)
                    .with_managed_key_resolver(managed_key_resolver)
                    .with_connection_progress(connection_progress.clone());
                let parent = if let Some((parent_id, expected_parent, _handoff)) = parent {
                    // Concurrent attempts must never release an ancestor lease owned by a sibling.
                    let parent_consumer = ConnectionConsumer::NodeRouter(format!(
                        "{}:ancestor",
                        uuid::Uuid::new_v4()
                    ));
                    match router
                        .acquire_connection_wait(
                            &parent_id,
                            parent_consumer.clone(),
                            Duration::from_secs(30),
                        )
                        .await
                        .and_then(|resolved| {
                            if resolved.connection_id == expected_parent {
                                Ok(resolved)
                            } else {
                                registry.release(&resolved.connection_id, &parent_consumer);
                                Err(oxideterm_ssh::RouteError::NotConnected(parent_id.0))
                            }
                        }) {
                        Ok(parent) => Some((parent.handle, parent_consumer)),
                        Err(error) => {
                            let _ = reconnect_tx.send(ReconnectWorkerResult::NodeConnectFailed {
                                diagnostic: None,
                                node_id: worker_node_id,
                                connection_id: worker_connection_id,
                                error: error.to_string(),
                                attempt_id,
                                job_id: worker_job_id,
                            });
                            return;
                        }
                    }
                } else {
                    None
                };
                let result = client
                    .establish_node_transport(&registry, &consumer, &node_handle, parent)
                    .await
                    .map(|()| node_handle.connection_id().to_owned());
                let _ = match result {
                    Ok(connection_id) => reconnect_tx.send(ReconnectWorkerResult::NodeConnected {
                        node_id: worker_node_id,
                        connection_id,
                        attempt_id,
                        job_id: worker_job_id,
                    }),
                    Err(error) => reconnect_tx.send(ReconnectWorkerResult::NodeConnectFailed {
                        node_id: worker_node_id,
                        connection_id: worker_connection_id,
                        diagnostic: Some(Arc::new(connection_progress.diagnose(&error))),
                        error: error.to_string(),
                        attempt_id,
                        job_id: worker_job_id,
                    }),
                };
            };
            match audit_context {
                Some(context) => context.scope(connect).await,
                None => connect.await,
            }
        });
        self.node_transport_attempts.insert(
            node_id.clone(),
            NodeTransportAttempt {
                auth_receipt,
                progress: None,
                observer_cleanup: None,
                discovery_restore,
                interactive_proxy_step: false,
                id: attempt_id,
                connection_id,
                abort_handle: task.abort_handle(),
            },
        );
        Ok(())
    }

    /// The interactive chain queues its terminal only after the final hop is bound.
    pub fn mark_interactive_proxy_step(&mut self, node_id: &NodeId) {
        if let Some(attempt) = self.node_transport_attempts.get_mut(node_id) {
            attempt.interactive_proxy_step = true;
        }
    }

    /// Once a workspace action joins a pending MCP login, the runtime owns it
    /// through completion. That action may not acquire its channel until Ready.
    pub fn retain_node_attempt_for_workspace(&mut self, node_id: &NodeId) {
        if let Some(attempt) = self.node_transport_attempts.get_mut(node_id) {
            attempt.observer_cleanup = None;
        }
        if let Some(chain) = &mut self.active_connection_chain
            && chain.trace_plan.node_ids.contains(node_id)
        {
            chain.observer_cleanup = None;
        }
    }

    /// Observe direct attempts without putting independent nodes behind the multi-hop lock.
    pub fn observe_node_attempt(
        &mut self,
        node_id: &NodeId,
        started_here: bool,
        cx: &mut Context<Self>,
    ) -> Option<tokio::sync::watch::Receiver<oxideterm_ssh::ConnectionChainProgress>> {
        let attempt = self.node_transport_attempts.get_mut(node_id)?;
        let tx = attempt.progress.get_or_insert_with(|| {
            tokio::sync::watch::channel(oxideterm_ssh::ConnectionChainProgress::queued(1)).0
        });
        let rx = tx.subscribe();
        // Re-arm a closing observer if another MCP waiter joined before cleanup ran.
        if started_here || attempt.observer_cleanup.is_some() {
            let node_id = node_id.clone();
            let tx = tx.clone();
            attempt.observer_cleanup = Some(cx.spawn(async move |runtime, cx| {
                tx.closed().await;
                let _ = runtime.update(cx, |runtime, cx| {
                    if tx.is_closed()
                        && runtime
                            .node_transport_attempts
                            .get(&node_id)
                            .filter(|attempt| attempt.observer_cleanup.is_some())
                            .and_then(|attempt| attempt.progress.as_ref())
                            .is_some_and(|current| current.same_channel(&tx))
                        && !runtime.has_other_connection_work(&node_id)
                        && !runtime.connection_chain_contains(&node_id)
                    {
                        runtime.cancel_unobserved_attempt(&node_id, cx);
                    }
                });
            }));
        }
        Some(rx)
    }

    pub fn cancel_chain_when_unobserved(&mut self, cx: &mut Context<Self>) {
        let Some(chain) = self.active_connection_chain.as_mut() else {
            return;
        };
        let Some(tx) = chain.progress.clone() else {
            return;
        };
        chain.observer_cleanup = Some(cx.spawn(async move |runtime, cx| {
            tx.closed().await;
            let _ = runtime.update(cx, |runtime, cx| {
                let Some(chain) = runtime.active_connection_chain.as_ref() else {
                    return;
                };
                if chain.observer_cleanup.is_none()
                    || !tx.is_closed()
                    || !chain
                        .progress
                        .as_ref()
                        .is_some_and(|current| current.same_channel(&tx))
                    || chain
                        .trace_plan
                        .node_ids
                        .iter()
                        .any(|node| runtime.has_other_connection_work(node))
                {
                    return;
                }
                if let Some(step) = runtime.connection_chain_next_step() {
                    runtime.abort_connection_chain_for_node(&step.node_id, cx);
                    runtime.cancel_unobserved_attempt(&step.node_id, cx);
                }
            });
        }));
    }

    fn has_other_connection_work(&self, id: &NodeId) -> bool {
        self.pending_ssh_terminal_opens.contains_key(id)
            || self.has_active_reconnect_job(id)
            || self
                .node_transport_attempts
                .get(id)
                .and_then(|a| a.progress.as_ref())
                .is_some_and(|tx| !tx.is_closed())
    }

    fn cancel_unobserved_attempt(&mut self, id: &NodeId, cx: &mut Context<Self>) {
        // Only the pending attempt belongs to the waiters. Never disconnect a bound node.
        if self.node_transport_attempts.contains_key(id) {
            self.cancel_node_transport_attempt(id);
            self.cancel_connection_trace(id, cx);
            self.unlock_connecting_node(id);
            if let Ok(event) = self.node_router.sync_node_readiness_event(
                id,
                NodeReadiness::Disconnected,
                "connection cancelled",
            ) {
                self.node_router.emitter().emit(event);
            }
        }
    }

    pub fn record_node_transport_start_failure(
        &mut self,
        node_id: &NodeId,
        detail: String,
        cx: &mut Context<Self>,
    ) {
        let detail = oxideterm_ai::sanitize_for_ai(&detail);
        if let Ok(event) = self.node_router.sync_node_readiness_event(
            node_id,
            NodeReadiness::Error,
            detail.clone(),
        ) {
            self.node_router.emitter().emit(event);
        }
        self.finish_connection_trace_failed(node_id, Some(detail), cx);
    }

    pub(super) fn next_node_transport_attempt_id(&mut self) -> NodeTransportAttemptId {
        self.next_node_transport_attempt_id = self.next_node_transport_attempt_id.wrapping_add(1);
        NodeTransportAttemptId(self.next_node_transport_attempt_id)
    }

    fn abort_node_transport_attempt(&self, node_id: &NodeId, attempt: NodeTransportAttempt) {
        // Authentication and jump-host setup must not outlive their owning Entity attempt.
        attempt.abort_handle.abort();
        if self
            .node_router
            .connection_id_for_node(node_id)
            .is_none_or(|id| id == attempt.connection_id)
        {
            let _ = self.node_router.prepare_node_connection_attempt(node_id);
        }
        if let Some(handle) = self.ssh_registry.release_cancelled_attempt(
            &attempt.connection_id,
            &ConnectionConsumer::NodeRouter(node_id.0.clone()),
        ) {
            self.task_runtime.spawn(async move {
                handle.clear_physical().await;
            });
        }
    }

    pub(super) fn cancel_node_transport_attempt(&mut self, node_id: &NodeId) {
        if let Some(attempt) = self.node_transport_attempts.remove(node_id) {
            self.abort_node_transport_attempt(node_id, attempt);
        }
        // A completed worker may still have a result queued for the window.
        self.runtime_effects
            .retain(|effect| !runtime_effect_targets_node_transport(effect, node_id));
    }

    pub(super) fn node_transport_result_is_current(
        &self,
        node_id: &NodeId,
        attempt_id: NodeTransportAttemptId,
    ) -> bool {
        self.node_transport_attempts
            .get(node_id)
            .is_some_and(|attempt| attempt.id == attempt_id)
    }

    pub(super) fn complete_node_transport_attempt(
        &mut self,
        node_id: &NodeId,
        attempt_id: NodeTransportAttemptId,
        status: ConnectionTraceStatus,
    ) {
        if self.node_transport_result_is_current(node_id, attempt_id)
            && let Some(attempt) = self.node_transport_attempts.remove(node_id)
            && let Some(tx) = attempt.progress
        {
            tx.send_modify(|step| {
                step.status = status;
                if status == ConnectionTraceStatus::Ready {
                    step.stage = ConnectionTraceStage::Ready;
                }
            });
        }
    }

    pub(super) fn shutdown_node_transport_attempts(&mut self) {
        for (node_id, attempt) in std::mem::take(&mut self.node_transport_attempts) {
            self.abort_node_transport_attempt(&node_id, attempt);
        }
        self.runtime_effects.retain(|effect| {
            !matches!(
                effect,
                WorkspaceRuntimeEffect::Reconnect(
                    ReconnectRuntimeEffect::NodeConnected { .. }
                        | ReconnectRuntimeEffect::NodeConnectFailed { .. }
                )
            )
        });
    }

    pub fn reset_node_connection(&mut self, node_id: &NodeId) {
        self.cancel_node_transport_attempt(node_id);
        if let Some(connection_id) = self.node_router.connection_id_for_node(node_id) {
            self.retire_node_connection(node_id, &connection_id);
        }
        let _ = self.node_router.prepare_node_connection_attempt(node_id);
    }

    pub fn remove_node_runtime_subtree(
        &mut self,
        cleanup_root: &NodeId,
        cx: &mut Context<Self>,
    ) -> Vec<NodeId> {
        let nodes_to_remove = self.runtime_subtree_postorder(cleanup_root);
        self.cancel_node_runtime_work(&nodes_to_remove, cx);
        for node_id in &nodes_to_remove {
            if let Some(connection_id) = self.node_router.connection_id_for_node(node_id) {
                self.retire_node_connection(node_id, &connection_id);
            }
        }
        self.node_router.remove_runtime_subtree(cleanup_root)
    }

    pub fn disconnect_node_runtime_subtree(
        &mut self,
        root_node_id: &NodeId,
        cx: &mut Context<Self>,
    ) -> Vec<NodeId> {
        let nodes_to_disconnect = self.runtime_subtree_postorder(root_node_id);
        self.cancel_node_runtime_work(&nodes_to_disconnect, cx);
        for node_id in &nodes_to_disconnect {
            self.disconnect_node_runtime(node_id, "explicit disconnect");
        }
        nodes_to_disconnect
    }

    pub(super) fn disconnect_node_runtime(&self, node_id: &NodeId, reason: &str) {
        if let Some(connection_id) = self.node_router.connection_id_for_node(node_id) {
            self.retire_node_connection(node_id, &connection_id);
        }
        let _ = self.node_router.disconnect_node_runtime(node_id, reason);
    }

    pub fn begin_discovery_reconnect(
        &mut self,
        node: &NodeId,
        owner: &Arc<()>,
    ) -> Option<tokio_util::sync::CancellationToken> {
        self.discovery_preparations
            .retain(|_, (request, _)| request.strong_count() != 0);
        if self.discovery_preparations.contains_key(node)
            || self.node_transport_attempts.contains_key(node)
        {
            return None;
        }
        let token = tokio_util::sync::CancellationToken::new();
        self.discovery_preparations
            .insert(node.clone(), (Arc::downgrade(owner), token.clone()));
        Some(token)
    }

    pub fn cancel_discovery_reconnect(&mut self, instance_id: &str, cx: &mut Context<Self>) {
        for node in self.active_reconnect_node_ids() {
            if self
                .node_router
                .runtime_store()
                .discovery_origin(&node)
                .is_some_and(|origin| origin.instance_id == instance_id)
            {
                self.stop_revoked_discovery_reconnect(&node, cx);
            }
        }
    }

    pub(super) fn stop_revoked_discovery_reconnect(
        &mut self,
        node: &NodeId,
        cx: &mut Context<Self>,
    ) {
        self.cancel_node_runtime_work(std::slice::from_ref(node), cx);
        self.runtime_effects.retain(|effect| {
            !matches!(effect, WorkspaceRuntimeEffect::Reconnect(effect) if effect.reconnect_node() == Some(node))
        });
        self.disconnect_node_runtime(node, "discovery instance invalidated");
    }

    fn runtime_subtree_postorder(&self, root_node_id: &NodeId) -> Vec<NodeId> {
        let mut node_ids = self.node_router.subtree_postorder(root_node_id);
        if node_ids.is_empty() {
            node_ids.push(root_node_id.clone());
        }
        node_ids
    }

    fn cancel_node_runtime_work(&mut self, node_ids: &[NodeId], cx: &mut Context<Self>) {
        self.cancel_queued_reconnects(node_ids, cx);
        // A ready open can already be queued for window delivery when the user disconnects.
        self.runtime_effects.retain_mut(|effect| {
            if let WorkspaceRuntimeEffect::OpenReadySshTerminals { requests, .. } = effect {
                requests.retain(|request| !node_ids.contains(&request.node_id));
                return !requests.is_empty();
            }
            true
        });
        for node_id in node_ids {
            self.remove_pending_ssh_terminal_opens_for_node(node_id);
            if let Some((request, token)) = self.discovery_preparations.remove(node_id)
                && request.strong_count() > 0
            {
                token.cancel();
            }
            if let Some((_, abort_handle)) = self.remote_shell_gate_tasks.remove(node_id) {
                abort_handle.abort();
            }
            if self
                .remote_shell_maintenance_task
                .as_ref()
                .is_some_and(|(current, _, _)| current == node_id)
                && let Some((_, _, abort_handle)) = self.remote_shell_maintenance_task.take()
            {
                abort_handle.abort();
            }
            self.remote_shell_integration.cancel_node(node_id);
            self.cancel_connection_trace(node_id, cx);
            self.abort_connection_chain_for_node(node_id, cx);
            self.unlock_connecting_node(node_id);
            self.reconnect_orchestrator.cancel(&node_id.0);
        }
    }

    pub(super) fn retire_node_connection(&self, node_id: &NodeId, connection_id: &str) {
        if let Some(handle) = self.detach_node_connection(node_id, connection_id) {
            self.task_runtime.spawn(async move {
                handle.clear_physical().await;
            });
        }
    }

    pub(super) fn detach_node_connection(
        &self,
        node_id: &NodeId,
        connection_id: &str,
    ) -> Option<oxideterm_ssh::SshConnectionHandle> {
        let consumer = ConnectionConsumer::NodeRouter(node_id.0.clone());
        let shared = self
            .node_router
            .emitter()
            .unbind_node(connection_id, node_id);
        self.ssh_registry.release(connection_id, &consumer);
        if shared
            || self
                .node_transport_attempts
                .iter()
                .any(|(id, attempt)| id != node_id && attempt.connection_id == connection_id)
        {
            return None;
        }
        let handle = self.ssh_registry.get(connection_id);
        let _ = self
            .ssh_registry
            .mark_state_without_event(connection_id, ConnectionState::Disconnected);
        let _ = self.ssh_registry.retire_connection(connection_id);
        handle
    }
}
