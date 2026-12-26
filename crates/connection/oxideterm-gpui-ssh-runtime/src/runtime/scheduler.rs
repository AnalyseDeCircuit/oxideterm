// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    #[cfg(test)]
    pub(super) fn reconnect_worker_sender(
        &self,
    ) -> delivery::ActiveDeliverySender<ReconnectWorkerResult> {
        // Tests inject results through the same reliable wake path used by workers.
        self.reconnect_worker_tx.clone()
    }

    pub(super) fn queue_reconnect_root(&mut self, node_id: NodeId, cx: &mut Context<Self>) {
        if !self.reconnect_enabled {
            return;
        }
        if !self.pending_reconnect_node_ids.insert(node_id)
            || self.reconnect_debounce_task.is_some()
        {
            return;
        }
        // Bound the batch window even if the network keeps flapping.
        self.reconnect_debounce_generation = self.reconnect_debounce_generation.wrapping_add(1);
        let generation = self.reconnect_debounce_generation;
        self.sync_network_watch();
        let mut availability = self.network_epoch.subscribe();
        self.reconnect_debounce_task = Some(cx.spawn(async move |entity, cx| {
            Timer::after(RECONNECT_DEBOUNCE_DELAY).await;
            if availability.wait_for(|up| *up).await.is_err() {
                return;
            }
            let _ = entity.update(cx, |entity, cx| {
                entity.flush_reconnect_roots(generation, cx);
            });
        }));
    }

    pub fn clear_reconnect_queue(&mut self) {
        self.pending_reconnect_node_ids.clear();
        self.reconnect_waiters.clear();
        self.reconnect_waiting_connections.clear();
        self.reconnect_debounce_generation = self.reconnect_debounce_generation.wrapping_add(1);
        self.reconnect_debounce_task = None;
        if let Some(chain) = &mut self.active_connection_chain {
            chain.waiting_reconnect.clear();
        }
        self.clear_reconnect_cascade();
        self.reconnect_schedule_tasks.retain(|task| !task.retry);
        self.runtime_effects.retain(|e| {
            !matches!(
                e,
                WorkspaceRuntimeEffect::StartReconnectRoot { .. }
                    | WorkspaceRuntimeEffect::ResumeReconnectAfterChain { .. }
                    | WorkspaceRuntimeEffect::StartReconnectPipeline { .. }
                    | WorkspaceRuntimeEffect::RetryNodeConnect { .. }
                    | WorkspaceRuntimeEffect::ReconnectRecoveredBeforeRetry { .. }
                    | WorkspaceRuntimeEffect::ContinueReconnectCascade { .. }
            )
        });
    }

    pub fn enter_recovered_node(&mut self, node: &NodeId, cx: &mut Context<Self>) {
        if let Some(id) = self.node_router.connection_id_for_node(node)
            && let Some(identity) = self
                .ssh_registry
                .get(&id)
                .and_then(|h| h.transport_identity())
        {
            self.restoring_routes.insert(node.clone(), (id, identity));
        }
        self.grace_routes.remove(node);
        // Transport capacity must not depend on the size of a resumed file.
        self.release_reconnect_pipeline(node, cx);
        self.schedule_next_reconnect_cascade(node, cx);
        self.reconnect_orchestrator
            .update_snapshot(&node.0, |snapshot| *snapshot = snapshot.for_node(&node.0));
        if !self
            .reconnect_active_progress(node)
            .is_some_and(|p| p.status == ReconnectPhase::AwaitTerminal)
        {
            self.reconnect_orchestrator
                .advance(&node.0, ReconnectPhase::AwaitTerminal);
        }
    }

    pub(super) fn cancel_queued_reconnects(&mut self, node_ids: &[NodeId], cx: &mut Context<Self>) {
        self.pending_reconnect_node_ids
            .retain(|node_id| !node_ids.contains(node_id));
        self.runtime_effects
            .retain(|effect| !runtime_effect_is_reconnect_schedule_for_nodes(effect, node_ids));
        self.cancel_reconnect_scheduler_nodes(node_ids);
        for node_id in node_ids {
            self.cancel_reconnect_grace_probe(node_id);
            self.cancel_node_transport_attempt(node_id);
            self.clear_reconnect_restore_state(node_id);
            self.release_reconnect_pipeline(node_id, cx);
            self.schedule_next_reconnect_cascade(node_id, cx);
        }
    }

    pub(super) fn claim_reconnect_pipeline(
        &mut self,
        node_id: &NodeId,
        expected_connection_id: Option<String>,
    ) -> ReconnectPipelineClaim {
        if self.reconnect_roots.contains(node_id) {
            return ReconnectPipelineClaim::Requeued;
        }
        if self.reconnect_roots.len() >= RECONNECT_PARALLELISM {
            if self
                .reconnect_waiting_connections
                .insert(node_id.clone(), expected_connection_id)
                .is_none()
            {
                self.reconnect_waiters.push_back(node_id.clone());
            }
            return ReconnectPipelineClaim::Requeued;
        }
        self.reconnect_waiting_connections.remove(node_id);
        self.reconnect_roots.insert(node_id.clone());
        ReconnectPipelineClaim::Acquired
    }

    pub fn release_reconnect_pipeline(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
        if self.reconnect_roots.remove(node_id) {
            self.wake_reconnect_waiter(cx);
        }
    }

    fn wake_reconnect_waiter(&mut self, cx: &mut Context<Self>) {
        while self.reconnect_enabled && self.reconnect_roots.len() < RECONNECT_PARALLELISM {
            let Some(id) = self.reconnect_waiters.pop_front() else {
                break;
            };
            let Some(expected) = self.reconnect_waiting_connections.remove(&id) else {
                continue;
            };
            if expected.is_some() && self.node_router.connection_id_for_node(&id) != expected {
                continue;
            }
            if self.has_active_reconnect_job(&id) || self.has_active_reconnect_job_for_ancestor(&id)
            {
                continue;
            }
            self.push_reconnect_schedule_action(
                ReconnectScheduleAction::StartReconnectPipeline {
                    node_id: id,
                    expected_connection_id: expected,
                },
                cx,
            );
            break;
        }
    }

    pub fn replace_reconnect_cascade(
        &mut self,
        root: &NodeId,
        node_ids: impl IntoIterator<Item = NodeId>,
    ) {
        // A child retry is already covered by its parent's queue.
        if self
            .reconnect_cascade_in_flight
            .get(root)
            .is_some_and(|owner| owner != root)
        {
            return;
        }
        let job = self.recovery_job(root);
        let reader = self.forward_snapshot_reader(root);
        self.pending_reconnect_cascade_nodes
            .retain(|step| &step.root != root);
        self.reconnect_cascade_in_flight
            .retain(|_, owner| owner != root);
        let pending: Vec<_> = node_ids
            .into_iter()
            .map(|node_id| {
                let parent_id = self
                    .node_router
                    .node_metadata(&node_id)
                    .and_then(|node| node.parent_id);
                let parent_handoff = parent_id
                    .as_ref()
                    .and_then(|id| self.node_router.resolve_connection_now(id).ok())
                    .and_then(|parent| {
                        self.node_router
                            .lease_connection_handoff(&parent.connection_id)
                    });
                QueuedCascadeNode {
                    recovery: job
                        .as_ref()
                        .map(|job| (job.snapshot.for_node(&node_id.0), reader.clone())),
                    root: root.clone(),
                    node_id,
                    parent_id,
                    parent_handoff,
                }
            })
            .collect();
        if !pending.is_empty() {
            self.reconnect_cascade_in_flight
                .insert(root.clone(), root.clone());
            self.pending_reconnect_cascade_nodes.extend(pending);
        }
    }

    pub(super) fn clear_reconnect_cascade(&mut self) {
        self.pending_reconnect_cascade_nodes.clear();
        self.reconnect_cascade_in_flight.clear();
        self.reconnect_cascade_generation = self.reconnect_cascade_generation.wrapping_add(1);
    }

    pub fn schedule_next_reconnect_cascade(&mut self, completed: &NodeId, cx: &mut Context<Self>) {
        if self.reconnect_cascade_in_flight.remove(completed).is_some()
            && !self.pending_reconnect_cascade_nodes.is_empty()
        {
            self.push_runtime_effect(
                WorkspaceRuntimeEffect::ContinueReconnectCascade {
                    generation: self.reconnect_cascade_generation,
                },
                cx,
            );
        }
    }

    pub(super) fn take_next_reconnect_cascade_node(
        &mut self,
        generation: u64,
    ) -> Option<(NodeId, Option<ConnectionConsumerLease>)> {
        if generation != self.reconnect_cascade_generation {
            return None;
        }
        // Root attempts have a separate budget. A slow subtree must not strand
        // ready siblings, and a child cannot start before its actual parent.
        if self
            .reconnect_cascade_in_flight
            .iter()
            .filter(|(id, root)| id != root)
            .count()
            >= RECONNECT_PARALLELISM
        {
            return None;
        }
        // Each tree is queued parent-first. Only a skipped predecessor can
        // still own a parent's place, so no nested search of the queue is needed.
        let mut blocked = HashSet::new();
        let mut position = None;
        for (index, step) in self.pending_reconnect_cascade_nodes.iter().enumerate() {
            if self.reconnect_cascade_in_flight.contains_key(&step.root)
                || step.parent_id.as_ref().is_some_and(|parent| {
                    self.reconnect_cascade_in_flight.contains_key(parent)
                        || blocked.contains(parent)
                })
            {
                blocked.insert(&step.node_id);
                continue;
            }
            position = Some(index);
            break;
        }
        let position = position?;
        let step = self.pending_reconnect_cascade_nodes.remove(position)?;
        if let Some((snapshot, reader)) = step.recovery
            && !self.has_active_reconnect_job(&step.node_id)
            && !self.node_has_in_flight_connection(&step.node_id)
            && self
                .node_router
                .runtime_store()
                .discovery_origin(&step.node_id)
                .is_none()
            && step
                .parent_id
                .as_ref()
                .is_some_and(|parent| self.node_ready(parent))
        {
            if let Some(reader) = reader.filter(|_| !snapshot.forward_rules.is_empty()) {
                self.reconnect_forward_snapshot_readers
                    .insert(step.node_id.clone(), reader);
            }
            let title = self
                .node_router
                .node_metadata(&step.node_id)
                .map(|node| node.host)
                .unwrap_or_default();
            self.start_reconnect_job(&step.node_id, title, snapshot);
            self.reconnect_orchestrator
                .advance(&step.node_id.0, ReconnectPhase::SshConnect);
            self.reconnect_orchestrator
                .begin_ssh_attempt(&step.node_id.0);
        }
        self.reconnect_cascade_in_flight
            .insert(step.node_id.clone(), step.root);
        Some((step.node_id, step.parent_handoff))
    }

    pub fn schedule_reconnect_action(
        &mut self,
        action: ReconnectScheduleAction,
        delay: Duration,
        cx: &mut Context<Self>,
    ) {
        self.reconnect_schedule_tasks
            .retain(|scheduled| !scheduled.task.is_ready());
        let node_id = reconnect_schedule_action_node_id(&action);
        let retry = matches!(
            &action,
            ReconnectScheduleAction::StartReconnectPipeline { .. }
                | ReconnectScheduleAction::RetryNodeConnect { .. }
        );
        let mut availability = self.network_epoch.subscribe();
        let task = cx.spawn(async move |entity, cx| {
            if retry {
                if *availability.borrow() {
                    tokio::select! {
                        _ = availability.changed() => {},
                        _ = Timer::after(delay) => {}
                    }
                }
                if availability.wait_for(|up| *up).await.is_err() {
                    return;
                }
            } else {
                Timer::after(delay).await;
            }
            let _ = entity.update(cx, |entity, cx| {
                entity.push_reconnect_schedule_action(action, cx);
            });
        });
        // Delayed actions remain cancellable by node and runtime shutdown.
        self.reconnect_schedule_tasks.push(ScheduledReconnectTask {
            node_id,
            retry,
            task,
        });
    }

    fn cancel_reconnect_scheduler_nodes(&mut self, node_ids: &[NodeId]) {
        if let Some(chain) = &mut self.active_connection_chain {
            chain
                .waiting_reconnect
                .retain(|id, _| !node_ids.contains(id));
        }
        self.reconnect_waiters.retain(|id| !node_ids.contains(id));
        self.reconnect_waiting_connections
            .retain(|id, _| !node_ids.contains(id));
        self.pending_reconnect_cascade_nodes
            .retain(|step| !node_ids.contains(&step.node_id) && !node_ids.contains(&step.root));
        self.reconnect_schedule_tasks
            .retain(|scheduled| !node_ids.contains(&scheduled.node_id));
        self.runtime_effects
            .retain(|effect| !runtime_effect_is_reconnect_schedule_for_nodes(effect, node_ids));
    }

    fn push_reconnect_schedule_action(
        &mut self,
        action: ReconnectScheduleAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(effect) = self.reduce_reconnect_schedule_action(action) {
            self.push_runtime_effect(effect, cx);
        }
    }

    fn reduce_reconnect_schedule_action(
        &mut self,
        action: ReconnectScheduleAction,
    ) -> Option<WorkspaceRuntimeEffect> {
        match action {
            ReconnectScheduleAction::ContinueConnectionChain { node_id } => {
                Some(WorkspaceRuntimeEffect::ContinueConnectionChain { node_id })
            }
            ReconnectScheduleAction::StartReconnectPipeline {
                node_id,
                expected_connection_id,
            } => {
                if expected_connection_id.as_ref().is_some_and(|expected| {
                    self.node_router.connection_id_for_node(&node_id).as_ref() != Some(expected)
                }) {
                    None
                } else {
                    Some(WorkspaceRuntimeEffect::StartReconnectPipeline { node_id })
                }
            }
            ReconnectScheduleAction::RetryNodeConnect { node_id, job_id } => {
                if !self.reconnect_job_is_current(&node_id, &job_id)
                    || !self
                        .reconnect_active_progress(&node_id)
                        .is_some_and(|job| job.status == ReconnectPhase::Queued)
                {
                    return None;
                }
                let (attempt, max_attempts) =
                    self.reconnect_orchestrator.active_attempt(&node_id.0)?;
                let still_needs_reconnect = self
                    .node_router
                    .node_state(&node_id)
                    .is_ok_and(|snapshot| snapshot.state.readiness != NodeReadiness::Ready);
                if !still_needs_reconnect {
                    let _ = self.reconnect_orchestrator.complete_phase(
                        &node_id.0,
                        PhaseResult::Ok,
                        Some("node recovered before retry".to_string()),
                    );
                    self.reconnect_orchestrator
                        .advance(&node_id.0, ReconnectPhase::SshConnect);
                    Some(WorkspaceRuntimeEffect::ReconnectRecoveredBeforeRetry { node_id, job_id })
                } else {
                    let detail = format!("starting retry {attempt}/{max_attempts}");
                    let _ = self.reconnect_orchestrator.complete_phase(
                        &node_id.0,
                        PhaseResult::Ok,
                        Some(detail),
                    );
                    let _ = self
                        .reconnect_orchestrator
                        .advance(&node_id.0, ReconnectPhase::SshConnect);
                    let _ = self.reconnect_orchestrator.begin_ssh_attempt(&node_id.0);
                    Some(WorkspaceRuntimeEffect::RetryNodeConnect {
                        node_id,
                        job_id,
                        attempt,
                        max_attempts,
                    })
                }
            }
            ReconnectScheduleAction::CleanupReconnectJob {
                node_id,
                started_at,
            } => self
                .reconnect_orchestrator
                .cleanup_terminal_job(&node_id.0, started_at)
                .then_some(WorkspaceRuntimeEffect::ReconnectJobCleaned),
        }
    }

    pub(super) fn flush_reconnect_roots(&mut self, generation: u64, cx: &mut Context<Self>) {
        if generation != self.reconnect_debounce_generation {
            return;
        }
        self.reconnect_debounce_task = None;
        if !self.reconnect_enabled {
            self.pending_reconnect_node_ids.clear();
            return;
        }
        let pending = self.pending_reconnect_node_ids.drain().collect::<Vec<_>>();
        let roots = self.node_router.minimal_subtree_roots(pending);
        if roots.is_empty() {
            return;
        }
        for node_id in roots {
            self.push_runtime_effect(WorkspaceRuntimeEffect::StartReconnectRoot { node_id }, cx);
        }
    }

    pub fn restore_transport_current(&self, node: &NodeId) -> bool {
        self.restoring_routes
            .get(node)
            .is_none_or(|(id, identity)| {
                self.node_router.connection_id_for_node(node).as_ref() == Some(id)
                    && self.ssh_registry.get(id).is_some_and(|h| {
                        h.has_open_transport()
                            && h.transport_identity().as_ref() == Some(identity)
                            && matches!(h.state(), ConnectionState::Active | ConnectionState::Idle)
                    })
            })
    }

    pub fn schedule_grace_reconnect(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
        self.cancel_stale_restoration(node_id, cx);
        if self
            .node_router
            .runtime_store()
            .discovery_origin(node_id)
            .is_none()
            && !self.has_active_reconnect_job(node_id)
        {
            self.queue_reconnect_root(node_id.clone(), cx);
        }
    }

    pub fn cancel_stale_restoration(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
        if !self.restore_transport_current(node_id) {
            self.reconnect_orchestrator.cancel(&node_id.0);
            self.clear_reconnect_restore_state(node_id);
            self.release_reconnect_pipeline(node_id, cx);
        }
    }

    /// Recheck ownership after debounce. An ancestor job already covers this subtree.
    pub fn claim_grace_reconnect(
        &mut self,
        node_id: &NodeId,
        _cx: &mut Context<Self>,
    ) -> GraceClaim {
        if self
            .node_router
            .runtime_store()
            .discovery_origin(node_id)
            .is_some()
        {
            return GraceClaim::Skip;
        }
        let Some(connection_id) = self.node_router.connection_id_for_node(node_id) else {
            return GraceClaim::Skip;
        };
        if !self
            .ssh_registry
            .get(&connection_id)
            .is_some_and(|h| matches!(h.state(), ConnectionState::LinkDown))
        {
            return GraceClaim::Skip;
        }
        if self.has_active_reconnect_job(node_id)
            || self.has_active_reconnect_job_for_ancestor(node_id)
        {
            return GraceClaim::Skip;
        }
        match self.claim_reconnect_pipeline(node_id, Some(connection_id.clone())) {
            ReconnectPipelineClaim::Acquired => {
                let mut affected_nodes = self.node_router.subtree_postorder(node_id);
                affected_nodes.reverse();
                GraceClaim::Start {
                    connection_id,
                    affected_nodes,
                }
            }
            ReconnectPipelineClaim::Requeued => GraceClaim::Skip,
        }
    }

    fn has_active_reconnect_job_for_ancestor(&self, node_id: &NodeId) -> bool {
        let mut cursor = self
            .node_router
            .node_metadata(node_id)
            .and_then(|snapshot| snapshot.parent_id);
        while let Some(parent_id) = cursor {
            if !self.restoring_routes.contains_key(&parent_id)
                && self.has_active_reconnect_job(&parent_id)
            {
                return true;
            }
            cursor = self
                .node_router
                .node_metadata(&parent_id)
                .and_then(|snapshot| snapshot.parent_id);
        }
        false
    }

    pub fn plan_reconnect_cascade(&mut self, root_node_id: &NodeId) -> Option<Vec<NodeId>> {
        if !self.node_ready(root_node_id) && self.defer_reconnect_until_chain_release(root_node_id)
        {
            return None;
        }
        let mut affected_nodes = self.node_router.subtree_postorder(root_node_id);
        affected_nodes.reverse();
        if affected_nodes.is_empty() {
            affected_nodes.push(root_node_id.clone());
        }

        let recovery = self.recovery_job(root_node_id);
        let cascade_node_ids = affected_nodes
            .iter()
            .filter(|affected_node_id| *affected_node_id != root_node_id)
            .filter(|affected_node_id| {
                recovery.as_ref().is_some_and(|job| {
                    job.snapshot
                        .old_connections_by_node
                        .iter()
                        .any(|old| old.node_id == affected_node_id.0)
                        && self.node_ready(affected_node_id)
                }) || self
                    .node_router
                    .node_state(affected_node_id)
                    .is_ok_and(|snapshot| {
                        matches!(
                            snapshot.state.readiness,
                            NodeReadiness::Error | NodeReadiness::Connecting
                        )
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        Some(cascade_node_ids)
    }

    /// Keep the parent lease in the caller's scope until the child has started.
    pub fn next_eligible_child(
        &mut self,
        generation: u64,
    ) -> Option<(NodeId, Option<ConnectionConsumerLease>)> {
        while let Some((node_id, handoff)) = self.take_next_reconnect_cascade_node(generation) {
            if self.node_ready(&node_id)
                && self
                    .reconnect_active_progress(&node_id)
                    .is_some_and(|p| p.status == ReconnectPhase::SshConnect)
            {
                return Some((node_id, handoff));
            }
            if self.has_active_reconnect_job(&node_id)
                && !self
                    .reconnect_active_progress(&node_id)
                    .is_some_and(|job| job.status == ReconnectPhase::SshConnect)
            {
                self.reconnect_cascade_in_flight.remove(&node_id);
                continue;
            }
            if self.node_ready(&node_id)
                || self.node_has_in_flight_connection(&node_id)
                || self
                    .node_router
                    .runtime_store()
                    .discovery_origin(&node_id)
                    .is_some()
            {
                self.reconnect_cascade_in_flight.remove(&node_id);
                continue;
            }
            let parent_ready = self
                .node_router
                .node_metadata(&node_id)
                .and_then(|snapshot| snapshot.parent_id)
                .is_some_and(|parent_id| self.node_ready(&parent_id));
            if !parent_ready {
                self.reconnect_cascade_in_flight.remove(&node_id);
                continue;
            }
            return Some((node_id, handoff));
        }
        None
    }
}
