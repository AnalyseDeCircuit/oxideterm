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
        self.terminal_ssh_nodes.insert(session_id, node_id);
        true
    }

    pub fn unregister_ssh_terminal_session(
        &mut self,
        session_id: TerminalSessionId,
    ) -> Option<NodeId> {
        // Removing a terminal consumer never changes node or transport ownership.
        self.terminal_endpoint_sessions.remove(&session_id);
        self.pending_ssh_terminal_opens
            .retain(|request| request.reconnect_session_id != Some(session_id));
        let node_id = self.terminal_ssh_nodes.remove(&session_id)?;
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
        self.terminal_ssh_nodes.values().any(|id| id == node_id)
    }

    pub fn ssh_terminal_session_ids_for_node(&self, node_id: &NodeId) -> Vec<TerminalSessionId> {
        let mut session_ids = self
            .terminal_ssh_nodes
            .iter()
            .filter_map(|(session_id, session_node_id)| {
                (session_node_id == node_id).then_some(*session_id)
            })
            .collect::<Vec<_>>();
        // Session ids are monotonic, preserving the previous projection's
        // stable oldest-terminal focus behavior despite HashMap storage.
        session_ids.sort_unstable_by_key(|session_id| session_id.0);
        session_ids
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
        let outcome = if let Some(existing) =
            self.pending_ssh_terminal_opens.iter_mut().find(|pending| {
                pending.node_id == request.node_id
                    && pending.reconnect_session_id == request.reconnect_session_id
            }) {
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
            self.pending_ssh_terminal_opens.push_back(request);
            QueueSshTerminalOpenOutcome::Queued
        };
        let requests = self.take_ready_ssh_terminal_opens();
        if requests.is_empty() {
            outcome
        } else {
            self.publish_ready_terminal_requests(requests, cx);
            QueueSshTerminalOpenOutcome::Ready
        }
    }

    pub fn mark_pending_ssh_terminal_open_cleanup(
        &mut self,
        node_id: &NodeId,
        cleanup_node_id: NodeId,
    ) {
        if let Some(pending) = self
            .pending_ssh_terminal_opens
            .iter_mut()
            .find(|pending| pending.node_id == *node_id && pending.reconnect_session_id.is_none())
        {
            // Only newly materialized direct roots are removed after failure.
            pending.cleanup_node_id = Some(cleanup_node_id);
        }
    }

    pub fn pending_ssh_terminal_open_cleanup_for_node(&self, node_id: &NodeId) -> Option<NodeId> {
        self.pending_ssh_terminal_opens
            .iter()
            .find(|pending| pending.node_id == *node_id && pending.reconnect_session_id.is_none())
            .and_then(|pending| pending.cleanup_node_id.clone())
    }

    pub fn remove_pending_ssh_terminal_opens_for_node(&mut self, node_id: &NodeId) -> bool {
        let before = self.pending_ssh_terminal_opens.len();
        self.pending_ssh_terminal_opens
            .retain(|pending| pending.node_id != *node_id);
        self.pending_ssh_terminal_opens.len() != before
    }

    pub fn remove_pending_ssh_terminal_reconnect(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
    ) -> bool {
        let before = self.pending_ssh_terminal_opens.len();
        self.pending_ssh_terminal_opens.retain(|pending| {
            !(pending.node_id == *node_id && pending.reconnect_session_id == Some(session_id))
        });
        self.pending_ssh_terminal_opens.len() != before
    }

    fn take_ready_ssh_terminal_opens(&mut self) -> Vec<PendingSshTerminalOpen> {
        let mut remaining = VecDeque::new();
        let mut ready = Vec::new();
        while let Some(request) = self.pending_ssh_terminal_opens.pop_front() {
            let node_is_ready = self
                .node_router
                .node_state(&request.node_id)
                .is_ok_and(|snapshot| snapshot.state.readiness == NodeReadiness::Ready);
            if node_is_ready {
                ready.push(request);
            } else {
                remaining.push_back(request);
            }
        }
        self.pending_ssh_terminal_opens = remaining;
        ready
    }

    pub fn publish_ssh_terminal_opens_for_connected_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        let mut remaining = VecDeque::new();
        let mut ready = Vec::new();
        while let Some(request) = self.pending_ssh_terminal_opens.pop_front() {
            if request.node_id == *node_id {
                ready.push(request);
            } else {
                remaining.push_back(request);
            }
        }
        self.pending_ssh_terminal_opens = remaining;
        if !ready.is_empty() {
            self.publish_ready_terminal_requests(ready, cx);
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
            || self
                .pending_ssh_terminal_opens
                .iter()
                .any(|open| open.node_id == *id)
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
