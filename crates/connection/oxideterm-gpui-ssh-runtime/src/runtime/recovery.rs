// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub fn has_active_reconnect_job(&self, node_id: &NodeId) -> bool {
        self.reconnect_orchestrator.is_active(&node_id.0)
    }

    pub fn complete_reconnect_terminal_remount(
        &self,
        node_id: &NodeId,
        detail: String,
    ) -> Option<ReconnectPostTerminalAction> {
        if !self.reconnect_orchestrator.is_active(&node_id.0) {
            return None;
        }
        let _ =
            self.reconnect_orchestrator
                .complete_phase(&node_id.0, PhaseResult::Ok, Some(detail));
        let _ = self
            .reconnect_orchestrator
            .advance(&node_id.0, ReconnectPhase::RestoreForwards);
        if self.reconnect_orchestrator.has_forward_snapshot(&node_id.0) {
            Some(ReconnectPostTerminalAction::RestoreForwards)
        } else {
            let detail = "no forward rules in snapshot".to_string();
            let _ = self.reconnect_orchestrator.complete_phase(
                &node_id.0,
                PhaseResult::Skipped,
                Some(detail),
            );
            let _ = self
                .reconnect_orchestrator
                .advance(&node_id.0, ReconnectPhase::ResumeTransfers);
            Some(ReconnectPostTerminalAction::ResumeTransfers)
        }
    }

    pub fn reconnect_terminal_session_ids(&self, node_id: &NodeId) -> Vec<String> {
        self.reconnect_orchestrator
            .terminal_session_ids_for_node(&node_id.0)
    }

    pub fn reconnect_incomplete_sftp_transfers(
        &self,
        node_id: &NodeId,
    ) -> Vec<ReconnectNodeTransferSnapshot> {
        self.reconnect_orchestrator
            .incomplete_sftp_transfers(&node_id.0)
    }

    pub fn start_reconnect_job(
        &self,
        node_id: &NodeId,
        node_name: String,
        snapshot: ReconnectSnapshot,
    ) -> ReconnectJob {
        let audit_context = self.node_router.audit_context(node_id).map(|mut context| {
            // A reconnect job spans transport replacements; phases retain only the logical node.
            context.transport_id = None;
            context.connection_id = None;
            context
        });
        let job = self.reconnect_orchestrator.schedule_audited(
            node_id.0.clone(),
            node_name,
            snapshot,
            audit_context,
        );
        let _ = self
            .reconnect_orchestrator
            .advance(&node_id.0, ReconnectPhase::Snapshot);
        job
    }

    pub fn finish_reconnect_job_state(
        &mut self,
        node_id: &NodeId,
        result: Result<u32, String>,
        verification_detail: Option<String>,
    ) -> Option<ReconnectJob> {
        let partial = self.recovery_count(node_id).1;
        self.clear_reconnect_restore_state(node_id);
        if result.is_ok()
            && let Some(detail) = verification_detail
        {
            let _ = self.reconnect_orchestrator.complete_phase(
                &node_id.0,
                PhaseResult::Ok,
                Some(detail),
            );
        }
        let job = self
            .reconnect_orchestrator
            .finish_recovery(&node_id.0, result, partial);
        self.reconnect_orchestrator
            .enforce_terminal_job_cap(MAX_RETAINED_RECONNECT_JOBS);
        job
    }

    pub fn reconnect_forward_restore_plan(
        &self,
        node_id: &NodeId,
    ) -> Option<ReconnectForwardRestorePlan> {
        self.reconnect_orchestrator.forward_restore_plan(&node_id.0)
    }

    pub fn reconnect_forward_rule_snapshots(
        &self,
        node_id: &NodeId,
    ) -> Vec<ReconnectForwardRuleSnapshot> {
        self.reconnect_orchestrator
            .forward_rule_snapshots(&node_id.0)
    }

    pub fn reconnect_active_progress(&self, node_id: &NodeId) -> Option<ReconnectProgress> {
        self.reconnect_orchestrator.active_progress(&node_id.0)
    }

    pub fn reconnect_ide_snapshot(
        &self,
        node_id: &NodeId,
    ) -> Option<(ReconnectIdeSnapshot, Option<SystemTime>)> {
        self.reconnect_orchestrator.ide_snapshot(&node_id.0)
    }

    pub fn complete_reconnect_transfer_resume(
        &self,
        node_id: &NodeId,
        result: PhaseResult,
        detail: String,
    ) -> bool {
        if !self.reconnect_orchestrator.is_active(&node_id.0) {
            return false;
        }
        let _ = self
            .reconnect_orchestrator
            .complete_phase(&node_id.0, result, Some(detail));
        let _ = self
            .reconnect_orchestrator
            .advance(&node_id.0, ReconnectPhase::RestoreIde);
        true
    }

    pub fn complete_reconnect_ide_restore(
        &self,
        node_id: &NodeId,
        result: PhaseResult,
        detail: String,
    ) -> Option<ReconnectPhaseOutcome> {
        if !self.reconnect_orchestrator.is_active(&node_id.0) {
            return None;
        }
        let _ = self
            .reconnect_orchestrator
            .complete_phase(&node_id.0, result, Some(detail));
        if result == PhaseResult::Failed {
            Some(ReconnectPhaseOutcome::Failed)
        } else {
            let _ = self
                .reconnect_orchestrator
                .advance(&node_id.0, ReconnectPhase::Verify);
            Some(ReconnectPhaseOutcome::Continue)
        }
    }

    pub fn complete_reconnect_forward_restore(
        &self,
        node_id: &NodeId,
        result: PhaseResult,
        detail: String,
    ) -> Option<ReconnectPhaseOutcome> {
        if !self.reconnect_orchestrator.is_active(&node_id.0) {
            return None;
        }
        let _ = self
            .reconnect_orchestrator
            .complete_phase(&node_id.0, result, Some(detail));
        // Forward failures are reported in the job, but must not block SFTP or IDE.
        self.reconnect_orchestrator
            .advance(&node_id.0, ReconnectPhase::ResumeTransfers);
        Some(ReconnectPhaseOutcome::Continue)
    }

    pub fn begin_reconnect_transfer_resumes(
        &mut self,
        reconnect_node_id: &NodeId,
        candidates: impl IntoIterator<Item = (NodeId, String)>,
    ) -> Vec<(NodeId, String)> {
        let mut candidates = candidates.into_iter().peekable();
        if candidates.peek().is_none() {
            return Vec::new();
        }
        // Register each transfer before dispatch so synchronous completions cannot outrun state.
        let pending_transfer_ids = self
            .pending_reconnect_transfer_resumes
            .entry(reconnect_node_id.clone())
            .or_default();
        let requests = candidates
            .filter(|(owner, id)| {
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    pending_transfer_ids.entry((owner.clone(), id.clone()))
                {
                    slot.insert(None);
                    true
                } else {
                    false
                }
            })
            .collect::<Vec<_>>();
        if requests.is_empty() {
            return requests;
        }
        self.reconnect_transfer_resume_successes
            .insert(reconnect_node_id.clone(), 0);
        requests
    }

    pub fn track_recovery_task(&mut self, node: &NodeId, task: Task<()>) {
        let tasks = self.recovery_tasks.entry(node.clone()).or_default();
        tasks.retain(|t| !t.is_ready());
        tasks.push(task);
    }

    pub fn await_project(&mut self, node: &NodeId, tab: u64, token: String) {
        self.ide_pending
            .entry(node.clone())
            .or_default()
            .insert(token, tab);
    }

    pub fn finish_project(
        &mut self,
        token: &str,
        success: Option<bool>,
    ) -> Option<(NodeId, u64, bool)> {
        let (node, tokens) = self
            .ide_pending
            .iter_mut()
            .find(|(_, tokens)| tokens.contains_key(token))?;
        let node = node.clone();
        let tab = tokens.remove(token)?;
        let last = tokens.is_empty();
        if let Some(ok) = success {
            self.record_recovery(&node, u32::from(ok), !ok);
        }
        if last {
            self.ide_pending.remove(&node);
        }
        Some((node, tab, last))
    }

    pub fn closed_project_token(&self, tab: u64) -> Option<String> {
        self.ide_pending
            .values()
            .flatten()
            .find_map(|(token, id)| (*id == tab).then(|| token.clone()))
    }

    pub fn record_recovery(&mut self, node: &NodeId, count: u32, failed: bool) {
        let state = self.recovery_counts.entry(node.clone()).or_default();
        state.0 += count;
        state.1 |= failed;
    }

    pub fn recovery_count(&self, node: &NodeId) -> (u32, bool) {
        self.recovery_counts.get(node).copied().unwrap_or_default()
    }

    pub fn recovery_job(&self, node: &NodeId) -> Option<ReconnectJob> {
        self.reconnect_orchestrator
            .job(&node.0)
            .filter(|job| self.reconnect_job_is_current(node, &job.job_id))
    }

    pub fn bind_resumed_transfer(
        &mut self,
        node: &NodeId,
        transfer: &str,
        id: u64,
        control: Option<Arc<oxideterm_sftp::SftpTransferControl>>,
    ) {
        if let Some(slot) = self
            .pending_reconnect_transfer_resumes
            .get_mut(node)
            .and_then(|items| items.get_mut(&(node.clone(), transfer.to_owned())))
        {
            *slot = Some(id);
            if let Some(control) = control {
                self.resumed_controls
                    .entry(node.clone())
                    .or_default()
                    .push(Arc::downgrade(&control));
            }
        }
    }

    pub fn finish_reconnect_transfer_resume(
        &mut self,
        root: &NodeId,
        owner: &NodeId,
        transfer_id: &str,
        id: Option<u64>,
        success: bool,
    ) -> Vec<ReconnectTransferResumeCompletion> {
        let mut completions = Vec::new();
        let reconnect_node_id = root.clone();
        let Some(pending_transfer_ids) = self.pending_reconnect_transfer_resumes.get_mut(root)
        else {
            return completions;
        };
        let key = (owner.clone(), transfer_id.to_owned());
        if pending_transfer_ids.get(&key) != Some(&id) {
            return completions;
        }
        pending_transfer_ids.remove(&key);
        if success {
            *self
                .reconnect_transfer_resume_successes
                .entry(reconnect_node_id.clone())
                .or_default() += 1;
        }
        let done = pending_transfer_ids.is_empty();
        if !success {
            self.record_recovery(root, 0, true);
        }
        if !done {
            return completions;
        }
        self.pending_reconnect_transfer_resumes
            .remove(&reconnect_node_id);
        let resumed = self
            .reconnect_transfer_resume_successes
            .remove(&reconnect_node_id)
            .unwrap_or_default() as u32;
        completions.push(ReconnectTransferResumeCompletion {
            node_id: reconnect_node_id,
            resumed,
        });
        completions
    }

    pub fn remember_ide_restore_transfer_count(
        &mut self,
        node_id: NodeId,
        restored_transfers: u32,
    ) {
        self.pending_ide_restore_transfer_counts
            .insert(node_id, restored_transfers);
    }

    pub fn clear_ide_restore_transfer_count(&mut self, node_id: &NodeId) {
        self.pending_ide_restore_transfer_counts.remove(node_id);
    }

    pub fn complete_reconnect_restore_counts(&mut self, node_id: &NodeId) -> (u32, u32) {
        let restored_forwards = self
            .reconnect_forward_restore_totals
            .remove(node_id)
            .unwrap_or_default();
        let restored_transfers = self
            .pending_ide_restore_transfer_counts
            .remove(node_id)
            .unwrap_or_default();
        (restored_forwards, restored_transfers)
    }

    pub fn begin_forward_restore(&mut self, node_id: &NodeId) -> Arc<AtomicBool> {
        self.cancel_forward_restore(node_id);
        // The worker receives the only shallow clone; replacement or node cancellation flips it.
        let cancellation = Arc::new(AtomicBool::new(true));
        self.reconnect_forward_restore_tokens
            .insert(node_id.clone(), cancellation.clone());
        cancellation
    }

    pub fn complete_forward_restore(&mut self, node_id: &NodeId, restored_forwards: u32) {
        self.reconnect_forward_restore_tokens.remove(node_id);
        self.reconnect_forward_restore_totals
            .insert(node_id.clone(), restored_forwards);
    }

    pub fn cancel_forward_restore(&mut self, node_id: &NodeId) {
        if let Some(cancellation) = self.reconnect_forward_restore_tokens.remove(node_id) {
            cancellation.store(false, Ordering::Release);
        }
    }

    pub(super) fn clear_reconnect_restore_state(&mut self, node_id: &NodeId) {
        self.grace_routes.remove(node_id);
        self.restoring_routes.remove(node_id);
        self.recovery_tasks.remove(node_id);
        self.recovery_counts.remove(node_id);
        self.ide_pending.remove(node_id);
        if let Some(controls) = self.resumed_controls.remove(node_id) {
            for control in controls.into_iter().filter_map(|weak| weak.upgrade()) {
                control.interrupt("Reconnect cancelled");
            }
        }
        self.reconnect_forward_snapshot_readers.remove(node_id);
        self.pending_reconnect_transfer_resumes.remove(node_id);
        self.reconnect_transfer_resume_successes.remove(node_id);
        self.pending_ide_restore_transfer_counts.remove(node_id);
        self.reconnect_forward_restore_totals.remove(node_id);
        self.cancel_forward_restore(node_id);
    }

    pub fn snapshot_sessions(
        &self,
        node_id: &NodeId,
        affected_nodes: &[NodeId],
    ) -> ReconnectSnapshot {
        let mut grouped: HashMap<_, Vec<_>> =
            affected_nodes.iter().map(|id| (id, Vec::new())).collect();
        for (session, node) in &self.terminal_ssh_nodes {
            if let Some(ids) = grouped.get_mut(node) {
                ids.push(session.0);
            }
        }
        let terminal_sessions_by_node = affected_nodes
            .iter()
            .filter_map(|id| {
                let mut ids = grouped.remove(id)?;
                if ids.is_empty() {
                    return None;
                }
                ids.sort_unstable();
                Some(ReconnectNodeTerminalSnapshot {
                    node_id: id.0.clone(),
                    old_terminal_session_ids: ids.into_iter().map(|id| id.to_string()).collect(),
                })
            })
            .collect::<Vec<_>>();
        let old_terminal_session_ids = terminal_sessions_by_node
            .iter()
            .flat_map(|entry| entry.old_terminal_session_ids.iter().cloned())
            .collect::<Vec<_>>();
        let old_connections_by_node = affected_nodes
            .iter()
            .filter_map(|affected_node_id| {
                self.node_router
                    .connection_id_for_node(affected_node_id)
                    .map(|old_connection_id| ReconnectNodeConnectionSnapshot {
                        node_id: affected_node_id.0.clone(),
                        old_connection_id,
                    })
            })
            .collect::<Vec<_>>();
        let old_connection_ids = old_connections_by_node
            .iter()
            .map(|entry| entry.old_connection_id.clone())
            .collect::<Vec<_>>();
        ReconnectSnapshot {
            node_id: node_id.0.clone(),
            old_terminal_session_ids,
            terminal_sessions_by_node,
            old_connections_by_node,
            old_connection_ids,
            ..ReconnectSnapshot::default()
        }
    }

    pub fn record_forward_snapshot(
        &mut self,
        node_id: &NodeId,
        snapshot: &mut ReconnectSnapshot,
        forward_rules: Vec<ReconnectForwardRuleSnapshot>,
        snapshot_reader: Arc<ForwardRestoreReader>,
    ) {
        if forward_rules.is_empty() {
            self.reconnect_forward_snapshot_readers.remove(node_id);
        } else {
            self.reconnect_forward_snapshot_readers
                .insert(node_id.clone(), snapshot_reader);
        }
        snapshot.active_port_forward_ids = forward_rules
            .iter()
            .flat_map(|entry| entry.rules.iter().map(|rule| rule.id.clone()))
            .collect();
        snapshot.forward_rules = forward_rules;
    }

    pub fn forward_snapshot_reader(&self, node_id: &NodeId) -> Option<Arc<ForwardRestoreReader>> {
        self.reconnect_forward_snapshot_readers
            .get(node_id)
            .cloned()
    }
}
