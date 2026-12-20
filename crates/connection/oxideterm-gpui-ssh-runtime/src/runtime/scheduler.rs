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
        self.pending_reconnect_node_ids.insert(node_id);
        self.reconnect_debounce_generation = self.reconnect_debounce_generation.wrapping_add(1);
        let generation = self.reconnect_debounce_generation;
        // Retaining the latest debounce task cancels superseded timers and
        // prevents their async wake from escaping the runtime entity lifetime.
        self.reconnect_debounce_task = Some(cx.spawn(async move |entity, cx| {
            Timer::after(RECONNECT_DEBOUNCE_DELAY).await;
            let _ = entity.update(cx, |entity, cx| {
                entity.flush_reconnect_roots(generation, cx);
            });
        }));
    }

    pub(super) fn cancel_queued_reconnects(&mut self, node_ids: &[NodeId]) {
        self.pending_reconnect_node_ids
            .retain(|node_id| !node_ids.contains(node_id));
        self.runtime_effects
            .retain(|effect| !runtime_effect_is_reconnect_schedule_for_nodes(effect, node_ids));
        self.cancel_reconnect_scheduler_nodes(node_ids);
        for node_id in node_ids {
            self.cancel_reconnect_grace_probe(node_id);
            self.cancel_node_transport_attempt(node_id);
            self.clear_reconnect_restore_state(node_id);
        }
    }

    pub(super) fn claim_reconnect_pipeline(
        &mut self,
        node_id: &NodeId,
        expected_connection_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> ReconnectPipelineClaim {
        if self
            .reconnect_pipeline_active_node
            .as_ref()
            .is_some_and(|active_node_id| active_node_id != node_id)
        {
            let requeue_state = self
                .reconnect_requeue_states
                .entry(node_id.clone())
                .and_modify(|state| {
                    state.attempt = state.attempt.saturating_add(1);
                    state.generation = state.generation.wrapping_add(1);
                })
                .or_insert(ReconnectRequeueState {
                    attempt: 1,
                    generation: 1,
                });
            if requeue_state.attempt > RECONNECT_MAX_REQUEUE {
                self.reconnect_requeue_states.remove(node_id);
                self.reconnect_requeue_tasks.remove(node_id);
                return ReconnectPipelineClaim::Exhausted;
            }
            let generation = requeue_state.generation;
            let retry_node_id = node_id.clone();
            let retry_delay = self.reconnect_orchestrator.retry_delay_for_attempt(1);
            let task = cx.spawn(async move |entity, cx| {
                Timer::after(retry_delay).await;
                let _ = entity.update(cx, |entity, cx| {
                    let retry_is_current = entity
                        .reconnect_requeue_states
                        .get(&retry_node_id)
                        .is_some_and(|state| state.generation == generation);
                    if retry_is_current {
                        entity.push_reconnect_schedule_action(
                            ReconnectScheduleAction::StartReconnectPipeline {
                                node_id: retry_node_id,
                                expected_connection_id,
                            },
                            cx,
                        );
                    }
                });
            });
            // Each node owns at most one delayed requeue; replacement cancels
            // the previous timer instead of leaving a stale async wake behind.
            self.reconnect_requeue_tasks.insert(node_id.clone(), task);
            return ReconnectPipelineClaim::Requeued;
        }

        self.reconnect_pipeline_active_node = Some(node_id.clone());
        self.reconnect_requeue_states.remove(node_id);
        self.reconnect_requeue_tasks.remove(node_id);
        ReconnectPipelineClaim::Acquired
    }

    pub fn release_reconnect_pipeline(&mut self, node_id: &NodeId) {
        if self
            .reconnect_pipeline_active_node
            .as_ref()
            .is_some_and(|active_node_id| active_node_id == node_id)
        {
            self.reconnect_pipeline_active_node = None;
        }
        self.reconnect_requeue_states.remove(node_id);
        self.reconnect_requeue_tasks.remove(node_id);
    }

    fn cancel_reconnect_retry(&mut self, node_id: &NodeId) {
        self.reconnect_requeue_states.remove(node_id);
        self.reconnect_requeue_tasks.remove(node_id);
        self.cancel_node_transport_attempt(node_id);
    }

    pub fn replace_reconnect_cascade(
        &mut self,
        root: &NodeId,
        node_ids: impl IntoIterator<Item = NodeId>,
    ) {
        let pending = node_ids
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
                    node_id,
                    parent_id,
                    parent_handoff,
                }
            })
            .collect();
        self.clear_reconnect_cascade();
        self.pending_reconnect_cascade_nodes = pending;
        if !self.pending_reconnect_cascade_nodes.is_empty() {
            self.reconnect_cascade_in_flight = Some(root.clone());
        }
    }

    pub(super) fn clear_reconnect_cascade(&mut self) {
        self.pending_reconnect_cascade_nodes.clear();
        self.reconnect_cascade_in_flight = None;
        // Invalidate a delayed continuation when its owning cascade is cleared.
        self.reconnect_cascade_generation = self.reconnect_cascade_generation.wrapping_add(1);
        self.reconnect_cascade_task = None;
    }

    pub fn schedule_next_reconnect_cascade(
        &mut self,
        completed: &NodeId,
        delay: Duration,
        cx: &mut Context<Self>,
    ) {
        if self.reconnect_cascade_in_flight.as_ref() != Some(completed) {
            return;
        }
        self.reconnect_cascade_in_flight = None;
        if self.pending_reconnect_cascade_nodes.is_empty() {
            return;
        }
        self.reconnect_cascade_generation = self.reconnect_cascade_generation.wrapping_add(1);
        let generation = self.reconnect_cascade_generation;
        let timer = cx.background_executor().timer(delay);
        self.reconnect_cascade_task = Some(cx.spawn(async move |entity, cx| {
            timer.await;
            let _ = entity.update(cx, |entity, cx| {
                if entity.reconnect_cascade_generation == generation
                    && !entity.pending_reconnect_cascade_nodes.is_empty()
                {
                    entity.push_runtime_effect(
                        WorkspaceRuntimeEffect::ContinueReconnectCascade { generation },
                        cx,
                    );
                }
            });
        }));
    }

    pub(super) fn take_next_reconnect_cascade_node(
        &mut self,
        generation: u64,
    ) -> Option<(NodeId, Option<ConnectionConsumerLease>)> {
        if generation != self.reconnect_cascade_generation {
            return None;
        }
        let step = self.pending_reconnect_cascade_nodes.pop_front();
        self.reconnect_cascade_in_flight = step.as_ref().map(|step| step.node_id.clone());
        step.map(|step| (step.node_id, step.parent_handoff))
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
        let task = cx.spawn(async move |entity, cx| {
            Timer::after(delay).await;
            let _ = entity.update(cx, |entity, cx| {
                entity.push_reconnect_schedule_action(action, cx);
            });
        });
        // Delayed actions remain cancellable by node and runtime shutdown.
        self.reconnect_schedule_tasks
            .push(ScheduledReconnectTask { node_id, task });
    }

    fn cancel_reconnect_scheduler_nodes(&mut self, node_ids: &[NodeId]) {
        if let Some(chain) = &mut self.active_connection_chain
            && chain
                .waiting_reconnect
                .as_ref()
                .is_some_and(|(id, _)| node_ids.contains(id))
        {
            chain.waiting_reconnect = None;
        }
        self.reconnect_requeue_states
            .retain(|node_id, _| !node_ids.contains(node_id));
        self.reconnect_requeue_tasks
            .retain(|node_id, _| !node_ids.contains(node_id));
        self.pending_reconnect_cascade_nodes
            .retain(|step| !node_ids.contains(&step.node_id));
        self.reconnect_schedule_tasks
            .retain(|scheduled| !node_ids.contains(&scheduled.node_id));
        self.runtime_effects
            .retain(|effect| !runtime_effect_is_reconnect_schedule_for_nodes(effect, node_ids));
        if self
            .reconnect_pipeline_active_node
            .as_ref()
            .is_some_and(|active_node_id| node_ids.contains(active_node_id))
        {
            self.reconnect_pipeline_active_node = None;
        }
        if self.pending_reconnect_cascade_nodes.is_empty() {
            self.clear_reconnect_cascade();
        }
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
                    self.cancel_reconnect_retry(&node_id);
                    None
                } else {
                    Some(WorkspaceRuntimeEffect::StartReconnectPipeline { node_id })
                }
            }
            ReconnectScheduleAction::RetryNodeConnect { node_id, job_id } => {
                if !self.reconnect_job_is_current(&node_id, &job_id) {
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
                    Some(WorkspaceRuntimeEffect::ReconnectRecoveredBeforeRetry { node_id })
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

    pub fn schedule_grace_reconnect(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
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

    /// Recheck ownership after debounce. An ancestor job already covers this subtree.
    pub fn claim_grace_reconnect(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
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
        if self.has_active_reconnect_job(node_id)
            || self.has_active_reconnect_job_for_ancestor(node_id)
        {
            return GraceClaim::Skip;
        }
        let expected_connection_id = self.node_router.connection_id_for_node(node_id);
        match self.claim_reconnect_pipeline(node_id, expected_connection_id, cx) {
            ReconnectPipelineClaim::Acquired => {
                let mut affected_nodes = self.node_router.subtree_postorder(node_id);
                affected_nodes.reverse();
                GraceClaim::Start {
                    connection_id,
                    affected_nodes,
                }
            }
            ReconnectPipelineClaim::Requeued => GraceClaim::Skip,
            ReconnectPipelineClaim::Exhausted => GraceClaim::Exhausted,
        }
    }

    fn has_active_reconnect_job_for_ancestor(&self, node_id: &NodeId) -> bool {
        let mut cursor = self
            .node_router
            .node_metadata(node_id)
            .and_then(|snapshot| snapshot.parent_id);
        while let Some(parent_id) = cursor {
            if self.has_active_reconnect_job(&parent_id) {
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
        if self.defer_reconnect_until_chain_release(root_node_id) {
            return None;
        }
        let mut affected_nodes = self.node_router.subtree_postorder(root_node_id);
        affected_nodes.reverse();
        if affected_nodes.is_empty() {
            affected_nodes.push(root_node_id.clone());
        }

        let cascade_node_ids = affected_nodes
            .iter()
            .filter(|affected_node_id| *affected_node_id != root_node_id)
            .filter(|affected_node_id| {
                self.node_router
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
            // An independently recovered child will not deliver a second connection completion.
            if self.node_ready(&node_id)
                || self
                    .node_router
                    .runtime_store()
                    .discovery_origin(&node_id)
                    .is_some()
            {
                continue;
            }
            let parent_ready = self
                .node_router
                .node_metadata(&node_id)
                .and_then(|snapshot| snapshot.parent_id)
                .is_some_and(|parent_id| self.node_ready(&parent_id));
            if !parent_ready {
                continue;
            }
            return Some((node_id, handoff));
        }
        None
    }
}
