// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub fn register_ssh_terminal_session(
        &mut self,
        session_id: TerminalSessionId,
        node_id: NodeId,
    ) -> bool {
        if self.lifecycle != WorkspaceRuntimeLifecycle::Running {
            return false;
        }
        if let Some(previous) = self.terminal_ssh_nodes.insert(session_id, node_id.clone())
            && previous != node_id
        {
            self.detach_session_index(&previous, session_id);
        }
        self.sessions_by_node
            .entry(node_id)
            .or_default()
            .insert(session_id.0);
        true
    }

    fn detach_session_index(&mut self, node: &NodeId, session: TerminalSessionId) {
        self.remove_pending_ssh_terminal_reconnect(node, session);
        if let Some(ids) = self.sessions_by_node.get_mut(node) {
            ids.remove(&session.0);
            if ids.is_empty() {
                self.sessions_by_node.remove(node);
            }
        }
    }

    pub fn unregister_ssh_terminal_session(
        &mut self,
        session_id: TerminalSessionId,
    ) -> Option<NodeId> {
        // Removing a terminal consumer never changes node or transport ownership.
        self.terminal_endpoint_sessions.remove(&session_id);
        let node_id = self.terminal_ssh_nodes.remove(&session_id)?;
        self.detach_session_index(&node_id, session_id);
        let endpoint_session_id = session_id.0.to_string();
        let _ = self
            .node_router
            .unbind_terminal_session(&node_id, &endpoint_session_id);
        Some(node_id)
    }

    pub fn retain_terminal_endpoint_session(
        &mut self,
        session_id: TerminalSessionId,
        session: SharedTerminalSession,
    ) -> bool {
        if self.lifecycle != WorkspaceRuntimeLifecycle::Running
            || !self.terminal_ssh_nodes.contains_key(&session_id)
        {
            return false;
        }
        // Runtime retains the shared terminal independently of any tab or
        // native window mount until the terminal registration is removed.
        self.terminal_endpoint_sessions.insert(session_id, session);
        true
    }

    pub fn terminal_session_lifecycles(&self) -> Vec<TerminalLifecycle> {
        self.terminal_endpoint_sessions
            .values()
            .map(|session| session.lock().lifecycle())
            .collect()
    }

    pub fn bind_ssh_terminal_endpoint(&self, node_id: &NodeId, endpoint: TerminalEndpoint) {
        // NodeRouter dispatches the availability event as part of the bind.
        let _ = self.node_router.bind_terminal_endpoint(node_id, endpoint);
    }

    pub fn ssh_terminal_node_id(&self, session_id: TerminalSessionId) -> Option<NodeId> {
        self.terminal_ssh_nodes.get(&session_id).cloned()
    }

    pub fn ssh_terminal_nodes(&self) -> Vec<(TerminalSessionId, NodeId)> {
        self.terminal_ssh_nodes
            .iter()
            .map(|(session_id, node_id)| (*session_id, node_id.clone()))
            .collect()
    }

    pub fn has_ssh_terminal_for_node(&self, node_id: &NodeId) -> bool {
        self.sessions_by_node.contains_key(node_id)
    }

    // Explicit disconnect starts before terminal removal; tab close runs after it.
    pub fn has_ssh_terminal_outside_node(&self, node_id: &NodeId) -> bool {
        self.sessions_by_node.len() > usize::from(self.has_ssh_terminal_for_node(node_id))
    }

    pub fn ssh_terminal_session_ids_for_node(&self, node_id: &NodeId) -> Vec<TerminalSessionId> {
        self.session_ids_for_node(node_id).collect()
    }

    pub fn session_ids_for_node(
        &self,
        node: &NodeId,
    ) -> impl Iterator<Item = TerminalSessionId> + '_ {
        self.sessions_by_node
            .get(node)
            .into_iter()
            .flatten()
            .copied()
            .map(TerminalSessionId)
    }

    pub fn ssh_terminal_session_belongs_to_node(
        &self,
        session_id: TerminalSessionId,
        node_id: &NodeId,
    ) -> bool {
        self.terminal_ssh_nodes.get(&session_id) == Some(node_id)
    }

    pub fn queue_ssh_terminal_open(
        &mut self,
        mut request: PendingSshTerminalOpen,
        cx: &mut Context<Self>,
    ) -> QueueSshTerminalOpenOutcome {
        if self.lifecycle != WorkspaceRuntimeLifecycle::Running {
            return QueueSshTerminalOpenOutcome::WorkspaceShuttingDown;
        }
        let node = request.node_id.clone();
        let bucket = self
            .pending_ssh_terminal_opens
            .entry(node.clone())
            .or_default();
        let outcome = if let Some(existing) = bucket.get_mut(&request.reconnect_session_id) {
            // Preserve the first visible terminal request while adopting later
            // one-shot side effects without cloning secret-bearing save state.
            if existing.mark_used_connection_id.is_none() {
                existing.mark_used_connection_id = request.mark_used_connection_id.take();
            }
            if existing.save_after_open.is_none() {
                existing.save_after_open = request.save_after_open.take();
            }
            if existing.post_connect_command.is_none() {
                existing.post_connect_command = request.post_connect_command.take();
            }
            // The flag is a one-shot user intent; a later Ctrl+click must not
            // be lost behind an already queued plain open.
            existing.open_sftp_on_connect |= request.open_sftp_on_connect;
            QueueSshTerminalOpenOutcome::Coalesced
        } else {
            bucket.insert(request.reconnect_session_id, request);
            QueueSshTerminalOpenOutcome::Queued
        };
        // Readiness belongs to this request's node, not to another queued connection.
        if self
            .node_router
            .node_state(&node)
            .is_ok_and(|s| s.state.readiness == NodeReadiness::Ready)
        {
            self.publish_ssh_terminal_opens_for_connected_node(&node, cx);
            QueueSshTerminalOpenOutcome::Ready
        } else {
            outcome
        }
    }

    pub fn mark_pending_ssh_terminal_open_cleanup(
        &mut self,
        node_id: &NodeId,
        cleanup_node_id: NodeId,
    ) {
        if let Some(pending) = self
            .pending_ssh_terminal_opens
            .get_mut(node_id)
            .and_then(|bucket| bucket.get_mut(&None))
        {
            // Only newly materialized direct roots are removed after failure.
            pending.cleanup_node_id = Some(cleanup_node_id);
        }
    }

    pub fn pending_ssh_terminal_open_cleanup_for_node(&self, node_id: &NodeId) -> Option<NodeId> {
        self.pending_ssh_terminal_opens
            .get(node_id)
            .and_then(|bucket| bucket.get(&None))
            .and_then(|pending| pending.cleanup_node_id.clone())
    }

    pub fn remove_pending_ssh_terminal_opens_for_node(&mut self, node_id: &NodeId) -> bool {
        self.pending_ssh_terminal_opens.remove(node_id).is_some()
    }

    pub fn remove_pending_ssh_terminal_reconnect(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
    ) -> bool {
        let Some(bucket) = self.pending_ssh_terminal_opens.get_mut(node_id) else {
            return false;
        };
        let removed = bucket.shift_remove(&Some(session_id)).is_some();
        if bucket.is_empty() {
            self.pending_ssh_terminal_opens.remove(node_id);
        }
        removed
    }

    pub fn publish_ssh_terminal_opens_for_connected_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        if let Some(bucket) = self.pending_ssh_terminal_opens.remove(node_id) {
            self.publish_ready_terminal_requests(bucket.into_values().collect(), cx);
        }
    }

    fn publish_ready_terminal_requests(
        &mut self,
        requests: Vec<PendingSshTerminalOpen>,
        cx: &mut Context<Self>,
    ) {
        let handoffs = requests
            .iter()
            .filter_map(|request| self.node_router.connection_id_for_node(&request.node_id))
            .collect::<HashSet<_>>()
            .into_iter()
            .filter_map(|id| self.node_router.lease_connection_handoff(&id))
            .collect();
        self.push_runtime_effect(
            WorkspaceRuntimeEffect::OpenReadySshTerminals { requests, handoffs },
            cx,
        );
    }

    pub fn has_session_connection_work(&self, id: &NodeId) -> bool {
        self.connecting_node_locks.contains(id)
            || self.node_transport_attempts.contains_key(id)
            || self.pending_ssh_terminal_opens.contains_key(id)
            || self.connection_chain_contains(id)
            || self.has_active_reconnect_job(id)
            || self.pending_reconnect_node_ids.contains(id)
            || self.reconnect_grace_probe_tasks.contains_key(id)
            || self
                .pending_reconnect_cascade_nodes
                .iter()
                .any(|step| step.node_id == *id)
            || self.reconnect_roots.contains(id)
            || self.reconnect_cascade_in_flight.contains_key(id)
            || self.reconnect_waiting_connections.contains_key(id)
    }
}
