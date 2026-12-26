// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub fn reconnect_job_is_current(&self, node_id: &NodeId, job_id: &str) -> bool {
        self.reconnect_orchestrator.is_current(&node_id.0, job_id)
    }

    pub fn active_reconnect_node_ids(&self) -> Vec<NodeId> {
        self.reconnect_orchestrator
            .active_node_ids()
            .into_iter()
            .map(NodeId::new)
            .collect()
    }

    pub fn has_active_connection_chain(&self) -> bool {
        self.active_connection_chain.is_some()
    }

    pub(super) fn defer_reconnect_until_chain_release(&mut self, node_id: &NodeId) -> bool {
        let Some(chain) = self.active_connection_chain.as_mut() else {
            return false;
        };
        let Some(job_id) = self.reconnect_orchestrator.active_job_id(&node_id.0) else {
            return false;
        };
        chain.waiting_reconnect.insert(node_id.clone(), job_id);
        true
    }

    pub fn connection_chain_contains(&self, node_id: &NodeId) -> bool {
        self.active_connection_chain
            .as_ref()
            .is_some_and(|run| run.trace_plan.node_ids.contains(node_id))
    }

    pub fn connection_chain_position(&self, node_id: &NodeId) -> Option<(usize, usize)> {
        let run = self.active_connection_chain.as_ref()?;
        let position = run
            .trace_plan
            .node_ids
            .iter()
            .position(|candidate| candidate == node_id)?;
        Some((position, run.trace_plan.node_ids.len()))
    }

    pub fn connecting_node_locks(&self) -> &HashSet<NodeId> {
        &self.connecting_node_locks
    }

    pub(super) fn any_connecting_node_is_locked(&self, node_ids: &[NodeId]) -> bool {
        node_ids
            .iter()
            .any(|node_id| self.connecting_node_locks.contains(node_id))
    }

    pub fn try_lock_connecting_node(&mut self, node_id: &NodeId) -> bool {
        self.connecting_node_locks.insert(node_id.clone())
    }

    pub fn unlock_connecting_node(&mut self, node_id: &NodeId) {
        self.connecting_node_locks.remove(node_id);
    }

    pub fn try_begin_connection_chain(
        &mut self,
        trace_plan: ConnectionTracePlan,
        progress: Option<tokio::sync::watch::Sender<oxideterm_ssh::ConnectionChainProgress>>,
    ) -> bool {
        if trace_plan.node_ids.is_empty()
            || self.active_connection_chain.is_some()
            || self.any_connecting_node_is_locked(&trace_plan.node_ids)
        {
            return false;
        }
        // The trace plan is shared shallowly across steps instead of cloning its node path.
        self.connecting_node_locks
            .extend(trace_plan.node_ids.iter().cloned());
        self.active_connection_chain = Some(ConnectionChainRun {
            observer_cleanup: None,
            next_index: 0,
            parent_handoff: None,
            trace_plan: Arc::new(trace_plan),
            progress,
            waiting_reconnect: HashMap::new(),
        });
        true
    }

    pub fn connection_chain_next_step(&self) -> Option<ConnectionChainStep> {
        let run = self.active_connection_chain.as_ref()?;
        let node_id = run.trace_plan.node_ids.get(run.next_index)?.clone();
        Some(ConnectionChainStep {
            node_id,
            trace_plan: Arc::clone(&run.trace_plan),
        })
    }

    pub fn advance_connection_chain(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) -> ConnectionChainAdvance {
        let Some(run) = self.active_connection_chain.as_mut() else {
            return ConnectionChainAdvance::Ignored;
        };
        if run.trace_plan.node_ids.get(run.next_index) != Some(node_id) {
            return ConnectionChainAdvance::Ignored;
        }
        run.next_index += 1;
        if run.next_index < run.trace_plan.node_ids.len() {
            // The next hop may be scheduled later and authentication may wait for the user.
            run.parent_handoff = self
                .node_router
                .connection_id_for_node(node_id)
                .and_then(|id| self.node_router.lease_connection_handoff(&id));
            if let Some(tx) = &run.progress {
                tx.send_modify(|p| *p = oxideterm_ssh::ConnectionChainProgress::queued(p.hop + 1));
            }
            return ConnectionChainAdvance::Continue;
        }
        if let Some(tx) = &run.progress {
            tx.send_modify(|p| {
                p.stage = ConnectionTraceStage::Ready;
                p.status = ConnectionTraceStatus::Ready;
            });
        }
        self.release_connection_chain(cx);
        ConnectionChainAdvance::Complete
    }

    pub fn connection_chain_waits_after_node(&self, node_id: &NodeId) -> bool {
        self.active_connection_chain.as_ref().is_some_and(|run| {
            run.next_index > 0
                && run
                    .trace_plan
                    .node_ids
                    .get(run.next_index - 1)
                    .is_some_and(|current_id| current_id == node_id)
        })
    }

    pub fn abort_failed_connection_chain_for_node(
        &mut self,
        failed: &NodeId,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.connection_chain_contains(failed) {
            let roots = self
                .reconnect_cascade_in_flight
                .iter()
                .filter(|(id, _)| self.connection_chain_contains(id))
                .map(|(_, root)| root.clone())
                .collect::<HashSet<_>>();
            self.pending_reconnect_cascade_nodes
                .retain(|step| !roots.contains(&step.root));
            self.reconnect_cascade_in_flight
                .retain(|_, root| !roots.contains(root));
        }
        self.abort_connection_chain_for_node(failed, cx)
    }

    pub(super) fn abort_connection_chain_for_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.connection_chain_contains(node_id) {
            return false;
        }
        self.release_connection_chain(cx);
        true
    }

    fn release_connection_chain(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.active_connection_chain.take() {
            for node_id in &run.trace_plan.node_ids {
                self.connecting_node_locks.remove(node_id);
            }
            for (node_id, job_id) in run.waiting_reconnect {
                self.push_runtime_effect(
                    WorkspaceRuntimeEffect::ResumeReconnectAfterChain { node_id, job_id },
                    cx,
                );
            }
        }
    }

    pub fn new_connection_trace_plan(
        &mut self,
        mode: ConnectionTraceMode,
        node_ids: Vec<NodeId>,
    ) -> ConnectionTracePlan {
        self.connection_trace_plan_for_open(mode, node_ids, None)
    }

    pub fn has_trace_attempt(&self, attempt_id: &str) -> bool {
        self.connection_trace_state.has_attempt(attempt_id)
    }

    pub fn connection_trace_plan_for_open(
        &mut self,
        mode: ConnectionTraceMode,
        node_ids: Vec<NodeId>,
        preflight: Option<&str>,
    ) -> ConnectionTracePlan {
        let reconnect_job_id = if mode == ConnectionTraceMode::Reconnect {
            node_ids.iter().find_map(|node_id| {
                if let Some(job_id) = self.reconnect_orchestrator.active_job_id(&node_id.0) {
                    return Some(job_id);
                }
                let path = self.node_router.path_to_node(node_id).ok()?;
                path.into_iter().find_map(|path_node_id| {
                    self.reconnect_orchestrator.active_job_id(&path_node_id.0)
                })
            })
        } else {
            None
        };
        ConnectionTracePlan {
            // Physical retries share the reconnect job identity so dismissing progress
            // remains a presentation choice for the workflow, not a transport action.
            attempt_id: reconnect_job_id
                .map(|job_id| format!("native-reconnect-{job_id}"))
                .or_else(|| {
                    preflight
                        .filter(|_| mode == ConnectionTraceMode::Connect)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| self.connection_trace_state.next_attempt_id()),
            mode,
            node_ids,
        }
    }

    pub fn begin_connection_trace(
        &mut self,
        node_id: &NodeId,
        label: Option<String>,
        endpoint: Option<String>,
        plan: Option<&ConnectionTracePlan>,
        _parent_id: Option<&NodeId>,
        cx: &mut Context<Self>,
    ) {
        self.connection_trace_state
            .begin(node_id.clone(), label, endpoint, plan);
        // A reconnect plan can start after an already connected prefix.
        if let Ok(path) = self.node_router.path_to_node(node_id)
            && let Some(plan) = plan
            && let Some(index) = plan.node_ids.iter().position(|id| id == node_id)
            && path.len() > index + 1
        {
            let depth = path.len() as u32;
            self.connection_trace_state.set_route_position(
                node_id,
                depth,
                depth + (plan.node_ids.len() - index - 1) as u32,
            );
        }
        self.push_connection_trace_event(
            node_id,
            ConnectionTraceStage::Queued,
            ConnectionTraceStatus::Running,
            5.0,
            None,
            cx,
        );
        self.push_connection_trace_event(
            node_id,
            ConnectionTraceStage::Preparing,
            ConnectionTraceStatus::Running,
            15.0,
            None,
            cx,
        );
    }

    pub fn finish_connection_trace_success(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
        if !self.connection_trace_state.contains(node_id) {
            return;
        }
        self.push_connection_trace_event(
            node_id,
            ConnectionTraceStage::Ready,
            ConnectionTraceStatus::Ready,
            100.0,
            None,
            cx,
        );
        self.connection_trace_state.finish(node_id);
    }

    pub fn finish_connection_trace_failed(
        &mut self,
        node_id: &NodeId,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.connection_trace_state.contains(node_id) {
            return;
        }
        let stage = self
            .connection_trace_state
            .current_stage(node_id)
            .unwrap_or(ConnectionTraceStage::Preparing);
        self.push_connection_trace_event(
            node_id,
            stage,
            ConnectionTraceStatus::Failed,
            100.0,
            detail,
            cx,
        );
        self.connection_trace_state.finish(node_id);
    }

    pub(super) fn cancel_connection_trace(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
        if !self.connection_trace_state.contains(node_id) {
            return;
        }
        self.push_connection_trace_event(
            node_id,
            ConnectionTraceStage::Authentication,
            ConnectionTraceStatus::Cancelled,
            100.0,
            None,
            cx,
        );
        self.connection_trace_state.finish(node_id);
    }

    pub fn take_runtime_effects(&mut self, cx: &mut Context<Self>) -> Vec<WorkspaceRuntimeEffect> {
        let budget = delivery::NOTIFICATION_DELIVERY_BUDGET;
        let started_at = Instant::now();
        let mut effects = Vec::new();
        while budget.allows_next(effects.len(), started_at.elapsed()) {
            let Some(effect) = self.runtime_effects.pop_front() else {
                break;
            };
            effects.push(effect);
        }
        if self.runtime_effects.is_empty() {
            self.runtime_effect_delivery_pending = false;
        } else {
            // Continue a bounded reliable drain without involving a root waiter or heartbeat.
            cx.emit(WorkspaceRuntimeEvent::EffectsReady);
        }
        effects
    }

    pub(super) fn push_connection_trace_event(
        &mut self,
        node_id: &NodeId,
        stage: ConnectionTraceStage,
        status: ConnectionTraceStatus,
        progress: f32,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(mut event) = self
            .connection_trace_state
            .event(node_id, stage, status, progress, detail)
        else {
            return;
        };
        // Trace details cross the runtime-to-UI boundary and must never preserve credentials.
        if let Some(run) = &self.active_connection_chain
            && run.trace_plan.node_ids.get(run.next_index) == Some(node_id)
            && let Some(tx) = &run.progress
            && status != ConnectionTraceStatus::Ready
        {
            tx.send_modify(|p| {
                // A failed trace can infer a stage from free-form error text.
                // Report the last observed transport stage to external waiters instead.
                if status == ConnectionTraceStatus::Running {
                    p.stage = stage;
                }
                p.status = status;
            });
        }
        event.detail = event.detail.as_deref().map(oxideterm_ai::sanitize_for_ai);
        self.push_runtime_effect(WorkspaceRuntimeEffect::ConnectionTrace(event), cx);
    }

    pub(super) fn node_ready(&self, node_id: &NodeId) -> bool {
        self.node_router
            .node_state(node_id)
            .is_ok_and(|snapshot| snapshot.state.readiness == NodeReadiness::Ready)
    }

    pub fn prepare_chain(
        &mut self,
        node_id: &NodeId,
        trace_mode: ConnectionTraceMode,
        progress: Option<tokio::sync::watch::Sender<oxideterm_ssh::ConnectionChainProgress>>,
    ) -> ChainStart {
        let Ok(path_node_ids) = self.node_router.path_to_node(node_id) else {
            return ChainStart::Unavailable;
        };
        if path_node_ids.is_empty() {
            return ChainStart::Unavailable;
        }

        let start_index = path_node_ids
            .iter()
            .position(|candidate| !self.node_ready(candidate));
        let Some(start_index) = start_index else {
            if let Some(tx) = progress {
                tx.send_modify(|p| {
                    p.hop = path_node_ids.len();
                    p.stage = ConnectionTraceStage::Ready;
                    p.status = ConnectionTraceStatus::Ready;
                });
            }
            return ChainStart::Ready;
        };
        let nodes_to_connect = &path_node_ids[start_index..];
        tracing::debug!(
            target_node_id = %node_id.0,
            hops_to_connect = nodes_to_connect.len(),
            total_hops = path_node_ids.len(),
            trace_mode = ?trace_mode,
            "starting SSH node connection"
        );
        // A single node with no disconnected jump ancestors (e.g. independent split-pane
        // servers reconnecting after a network outage) owns its own per-node lock and must
        // not be blocked behind another server's global multi-hop connection chain.
        if progress.is_none()
            && let [single] = nodes_to_connect
        {
            return ChainStart::Single(single.clone());
        }
        if self.has_active_connection_chain() {
            return ChainStart::Unavailable;
        }
        if let Some(tx) = &progress {
            tx.send_replace(oxideterm_ssh::ConnectionChainProgress::queued(
                start_index + 1,
            ));
        }
        let nodes_to_connect = nodes_to_connect.to_vec();
        let plan = self.new_connection_trace_plan(trace_mode, nodes_to_connect.clone());
        if !self.try_begin_connection_chain(plan, progress) {
            return ChainStart::Unavailable;
        }
        for id in &nodes_to_connect {
            self.cancel_reconnect_grace_probe(id);
            self.reset_node_connection(id);
        }
        ChainStart::Queued(nodes_to_connect)
    }
}
