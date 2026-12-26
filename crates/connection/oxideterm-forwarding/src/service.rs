// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ForwardRule, ForwardStats, ForwardStatus, ForwardUpdate, ForwardingManager, ForwardingRegistry,
    PortDetectionSnapshot,
};
use oxideterm_ssh::{NodeId, NodeRouter, PhaseResult};
use oxideterm_workspace::{TabId, delivery};
use std::{collections::HashMap, sync::Arc};
pub mod reconnect;
use reconnect::*;
mod operations;
#[cfg(test)]
mod tests;
pub use oxideterm_workspace::forwarding::ForwardingQuickAction;
pub type ForwardingRuntimeOperation =
    oxideterm_workspace::forwarding::ForwardingRuntimeOperation<ForwardRule, ForwardUpdate>;
pub type ForwardingRuntimeSnapshot =
    oxideterm_workspace::forwarding::ForwardingRuntimeSnapshot<ForwardRule, ForwardStats>;
#[cfg(test)]
use oxideterm_ssh::ConnectionPoolConfig;
use oxideterm_ssh::{
    ConnectionConsumer, ConnectionConsumerLease, ReconnectForwardRuleSnapshot,
    SshConnectionRegistry,
};
use std::{
    collections::{BTreeSet, HashSet},
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const FORWARDING_SESSION_SHUTTING_DOWN: &str = "workspace forwarding session is shutting down";
// The reserved marker keeps session-owned desktop tunnels out of every user
// forward surface while still allowing reconnect restoration to identify them.
const REMOTE_DESKTOP_TUNNEL_DESCRIPTION_PREFIX: &str =
    "__oxideterm_internal_remote_desktop_tunnel_v1__:";

pub const FORWARDS_NODE_SESSION_PREFIX: &str = "node:";

pub enum ForwardingWorkerResult {
    Operation {
        tab_id: TabId,
        message_key: &'static str,
        sync_saved_forwards_on_success: bool,
        result: Result<(), String>,
    },
    PortScan {
        node_id: NodeId,
        connection_id: Option<String>,
        result: Result<PortDetectionSnapshot, String>,
    },
    ReconnectRestore {
        node_id: NodeId,
        result: PhaseResult,
        restored: u32,
        detail: String,
        job_id: String,
        created_forwards: Vec<(Arc<ForwardingManager>, String)>,
    },
}
/// Holds the last listener's transport through the grant check and any rollback.
pub struct PublicMcpForwardStopHandoff {
    pub revision: u64,
    pub connection: ConnectionConsumerLease,
}
pub struct ReconnectForwardRestoreRequest {
    pub root_node_id: NodeId,
    pub snapshots: Vec<ReconnectForwardRuleSnapshot>,
    pub snapshot_reader: Arc<ForwardRestoreReader>,
    pub old_connection_ids_by_node: HashMap<String, String>,
    pub owner_connection_ids: HashMap<String, Option<String>>,
    pub cancellation: Arc<AtomicBool>,
    pub job_id: String,
}

pub struct PublicMcpForwardMutation {
    pub rule: ForwardRule,
    pub persisted: bool,
}

#[derive(Default)]
struct RemoteDesktopTunnelState {
    leases: HashMap<String, RemoteDesktopTunnelBinding>,
}

struct RemoteDesktopTunnelBinding {
    ready: tokio::sync::watch::Sender<bool>,
    node_id: NodeId,
    forward_id: String,
    audit: Option<oxideterm_audit::AuditContext>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ForwardRestoreBlock {
    Stopped,
    Deleted,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct ForwardIntent {
    block: ForwardRestoreBlock,
    revision: u64,
    deleted_at: Option<u64>,
}

#[derive(Clone, Copy)]
pub struct ForwardStopRequest {
    intent: ForwardIntent,
    first_revision: u64,
}

impl ForwardStopRequest {
    async fn apply(
        &self,
        service: &ForwardingRuntimeService,
        manager: &ForwardingManager,
        id: &str,
    ) -> Result<bool, String> {
        if service.forward_intent(id) != Some(self.intent) {
            return Ok(false);
        }
        let result = self.intent.block.apply(manager, id).await;
        if result.is_err() {
            service.finish_desktop_stop(id, *self, false);
        }
        result.map(|_| true)
    }
}

#[derive(Default)]
struct ForwardRestoreState {
    revision: u64,
    sessions: HashSet<(NodeId, String)>,
    readers: BTreeSet<u64>,
    blocked: HashMap<String, ForwardIntent>,
    // Queued desktop requests suppress restoration immediately, but only an applied stop is durable intent.
    requested: HashMap<String, ForwardStopRequest>,
}

impl ForwardRestoreState {
    fn current(&self, id: &str) -> Option<ForwardIntent> {
        self.requested
            .get(id)
            .map(|stop| stop.intent)
            .or_else(|| self.blocked.get(id).copied())
    }

    fn next_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }
}

/// A snapshot can outlive the disconnect that captured it, including retry and cancellation.
pub struct ForwardRestoreReader {
    state: Arc<Mutex<ForwardRestoreState>>,
    revision: u64,
}

impl Drop for ForwardRestoreReader {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let oldest = state.readers.first().copied();
        state.readers.remove(&self.revision);
        if oldest == Some(self.revision) {
            let next = state.readers.first().copied();
            state.blocked.retain(|_, intent| {
                intent
                    .deleted_at
                    .is_none_or(|deleted| next.is_some_and(|reader| reader <= deleted))
            });
        }
    }
}

impl ForwardRestoreBlock {
    async fn apply(self, manager: &ForwardingManager, id: &str) -> Result<(), String> {
        manager
            .close_forward_if_present(id, self == Self::Deleted)
            .await
            .map_err(|e| e.to_string())
    }
}

/// Owns node forwarding managers independently of UI mounts.
#[derive(Clone)]
pub struct ForwardingRuntimeService {
    registry: ForwardingRegistry,
    node_router: NodeRouter,
    task_runtime: Arc<tokio::runtime::Runtime>,
    single_channel_forwarding_error: Arc<String>,
    remote_desktop_tunnels: Arc<Mutex<RemoteDesktopTunnelState>>,
    suppressed_restores: Arc<Mutex<ForwardRestoreState>>,
}

impl ForwardingRuntimeService {
    pub fn new(
        registry: ForwardingRegistry,
        ssh_registry: SshConnectionRegistry,
        node_router: NodeRouter,
        task_runtime: Arc<tokio::runtime::Runtime>,
        single_channel_forwarding_error: String,
    ) -> Self {
        Self {
            registry: registry.with_ssh_registry(ssh_registry),
            node_router,
            task_runtime,
            single_channel_forwarding_error: Arc::new(single_channel_forwarding_error),
            remote_desktop_tunnels: Arc::new(Mutex::new(RemoteDesktopTunnelState::default())),
            suppressed_restores: Arc::default(),
        }
    }

    #[cfg(test)]
    fn test_fixture() -> Self {
        Self::test_fixture_with_registries(
            ForwardingRegistry::new(),
            SshConnectionRegistry::new(ConnectionPoolConfig::default()),
        )
    }

    #[cfg(test)]
    fn test_fixture_with_registries(
        registry: ForwardingRegistry,
        ssh_registry: SshConnectionRegistry,
    ) -> Self {
        let node_router = NodeRouter::new(ssh_registry.clone());
        let task_runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("forwarding test runtime"),
        );
        Self::new(
            registry,
            ssh_registry,
            node_router,
            task_runtime,
            "single-channel forwarding unavailable".to_string(),
        )
    }

    pub fn registry(&self) -> &ForwardingRegistry {
        &self.registry
    }

    pub fn should_restore_rule(&self, rule: &oxideterm_ssh::ReconnectForwardRule) -> bool {
        rule.status != "stopped"
            && self.restore_block(&rule.id).is_none()
            && rule
                .description
                .strip_prefix(REMOTE_DESKTOP_TUNNEL_DESCRIPTION_PREFIX)
                .is_none_or(|lease| self.remote_desktop_tunnel_lease_is_active(lease))
    }

    pub fn track_forward_restore(&self) -> Arc<ForwardRestoreReader> {
        let mut state = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let revision = state.next_revision();
        state.readers.insert(revision);
        Arc::new(ForwardRestoreReader {
            state: self.suppressed_restores.clone(),
            revision,
        })
    }

    pub fn request_forward_start(&self, id: &str) {
        let mut state = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.requested.remove(id);
        state.blocked.remove(id);
    }

    pub fn request_forward_stop(&self, id: &str, delete: bool) -> ForwardStopRequest {
        let mut state = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !delete
            && let Some(intent) = state
                .current(id)
                .filter(|intent| intent.block == ForwardRestoreBlock::Deleted)
        {
            return state
                .requested
                .get(id)
                .copied()
                .unwrap_or(ForwardStopRequest {
                    intent,
                    first_revision: intent.revision,
                });
        }
        let revision = state.next_revision();
        let request = ForwardStopRequest {
            intent: ForwardIntent {
                block: if delete {
                    ForwardRestoreBlock::Deleted
                } else {
                    ForwardRestoreBlock::Stopped
                },
                revision,
                deleted_at: None,
            },
            first_revision: state
                .requested
                .get(id)
                .map_or(revision, |pending| pending.first_revision),
        };
        state.requested.insert(id.to_owned(), request);
        request
    }

    fn finish_desktop_stop(&self, id: &str, request: ForwardStopRequest, applied: bool) -> bool {
        let mut state = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(pending) = state.requested.get(id).copied() else {
            return false;
        };
        if pending.first_revision != request.first_revision {
            return false;
        }
        if applied
            && state
                .blocked
                .get(id)
                .is_none_or(|old| old.revision <= request.intent.revision)
        {
            state.blocked.insert(id.to_owned(), request.intent);
        }
        let current = pending.intent == request.intent;
        if current {
            state.requested.remove(id);
        }
        current
    }

    fn block_forward(&self, id: &str, delete: bool) -> (Option<ForwardIntent>, ForwardIntent) {
        let mut state = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let previous = state.current(id);
        if !delete
            && let Some(deleted) =
                previous.filter(|intent| intent.block == ForwardRestoreBlock::Deleted)
        {
            return (previous, deleted);
        }
        let block = if delete {
            ForwardRestoreBlock::Deleted
        } else {
            ForwardRestoreBlock::Stopped
        };
        let intent = ForwardIntent {
            block,
            revision: state.next_revision(),
            deleted_at: None,
        };
        state.requested.remove(id);
        let confirmed = state.blocked.insert(id.to_owned(), intent);
        (confirmed, intent)
    }

    fn forward_intent(&self, id: &str) -> Option<ForwardIntent> {
        self.suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current(id)
    }

    fn restore_block(&self, id: &str) -> Option<ForwardRestoreBlock> {
        self.forward_intent(id).map(|intent| intent.block)
    }

    fn replace_intent_if_current(
        &self,
        id: &str,
        expected: Option<ForwardIntent>,
        next: Option<ForwardIntent>,
    ) -> bool {
        let mut state = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.current(id) != expected {
            return false;
        }
        if expected == next {
            return true;
        }
        state.requested.remove(id);
        match next {
            Some(intent) => {
                state.blocked.insert(id.to_owned(), intent);
            }
            None => {
                state.blocked.remove(id);
            }
        }
        true
    }

    fn delete_saved_rule_for_intent(&self, id: &str, intent: ForwardIntent) -> Result<(), String> {
        self.registry
            .delete_persisted_forward(id)
            .map_err(|e| e.to_string())?;
        self.finish_forward_delete(id, Some(intent));
        Ok(())
    }

    fn finish_forward_delete(&self, id: &str, expected: Option<ForwardIntent>) {
        let mut state = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if expected.is_none_or(|intent| intent.block != ForwardRestoreBlock::Deleted)
            || state.blocked.get(id).copied() != expected
        {
            return;
        }
        if state.readers.is_empty() {
            state.blocked.remove(id);
        } else {
            // Readers that captured the rule before the durable removal can still recreate it.
            let deleted_at = state.next_revision();
            if let Some(intent) = state.blocked.get_mut(id) {
                intent.deleted_at = Some(deleted_at);
            }
        }
    }

    async fn discard_blocked_restore(
        &self,
        manager: &ForwardingManager,
        id: &str,
    ) -> Result<bool, String> {
        let Some(block) = self.restore_block(id) else {
            return Ok(false);
        };
        // A user can delete a rule while its listener is still starting or stopping.
        block.apply(manager, id).await?;
        if block == ForwardRestoreBlock::Stopped
            && self.restore_block(id) == Some(ForwardRestoreBlock::Deleted)
        {
            ForwardRestoreBlock::Deleted.apply(manager, id).await?;
        }
        Ok(true)
    }

    fn persist_started_rule(
        &self,
        session: &str,
        owner: Option<String>,
        rule: ForwardRule,
    ) -> Result<bool, String> {
        // Serialize the final durable write with a user's stop/delete intent.
        // A reconnect snapshot captured earlier cannot recreate the saved entry.
        let stopped = self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if stopped.current(&rule.id).is_some() {
            return Ok(false);
        }
        self.persist_rule(session, owner, rule)?;
        Ok(true)
    }

    pub async fn stop_saved_tunnel(
        &self,
        id: &str,
        stop: ForwardStopRequest,
    ) -> Result<(), String> {
        let _reader = self.track_forward_restore();
        let intent = stop.intent;
        // Stopping a saved entry must not connect its host or disturb sibling consumers.
        for session in self.registry.session_ids() {
            if let Some(manager) = self.registry.get(&session)
                && !stop.apply(self, &manager, id).await?
            {
                return Ok(());
            }
        }
        if !self.finish_desktop_stop(id, stop, true) {
            return Ok(());
        }
        if intent.block == ForwardRestoreBlock::Deleted {
            self.delete_saved_rule_for_intent(id, intent)
        } else if self
            .registry
            .list_all_saved_forwards()
            .iter()
            .any(|rule| rule.id == id)
        {
            self.registry
                .update_auto_start(id, false)
                .map_err(|e| e.to_string())
        } else {
            Ok(())
        }
    }

    pub async fn start_saved_tunnel(
        &self,
        node: NodeId,
        owner: String,
        id: String,
    ) -> Result<(), String> {
        let _reader = self.track_forward_restore();
        if self.restore_block(&id).is_some() {
            return Ok(());
        }
        self.execute_operation(
            node,
            Some(owner),
            ForwardingRuntimeOperation::Restart { forward_id: id },
            None,
        )
        .await
    }

    pub fn session_id_for_node(node_id: &NodeId) -> String {
        format!("{FORWARDS_NODE_SESSION_PREFIX}{}", node_id.0)
    }

    pub fn node_id_for_session(session_id: &str) -> Option<NodeId> {
        node_id_from_forwarding_session(session_id)
    }

    pub fn connection_id_for_node(&self, node_id: &NodeId) -> Option<String> {
        self.node_router.connection_id_for_node(node_id)
    }

    pub fn manager_for_node(&self, node_id: &NodeId) -> Option<Arc<ForwardingManager>> {
        self.registry.get(&Self::session_id_for_node(node_id))
    }

    fn allows_user_forwards(&self, node_id: &NodeId) -> bool {
        self.node_router
            .available_node_ssh_tools(node_id)
            .is_some_and(|tools| tools.port_forwarding)
    }

    fn single_channel_node(&self, node_id: &NodeId) -> bool {
        self.node_router.requires_dedicated_consumers(node_id)
    }

    fn forwarding_disabled_error(&self, node_id: &NodeId) -> String {
        if self.single_channel_node(node_id) {
            self.single_channel_forwarding_error.as_ref().clone()
        } else {
            "Port forwarding is disabled for this SSH node".into()
        }
    }

    pub fn stop_node_forwards_for_policy(&self, node_id: NodeId) {
        let service = self.clone();
        self.task_runtime.spawn(async move {
            let Some(manager) = service.manager_for_node(&node_id) else {
                return;
            };
            for rule in manager.list_forwards() {
                if !matches!(
                    rule.status,
                    ForwardStatus::Starting | ForwardStatus::Active | ForwardStatus::Suspended
                ) {
                    continue;
                }
                if let Err(error) = service
                    .enforce_forward_policy(&node_id, &manager, &rule)
                    .await
                {
                    tracing::warn!("{}", oxideterm_audit::redact(&error).as_str());
                }
            }
        });
    }

    async fn enforce_forward_policy(
        &self,
        node_id: &NodeId,
        manager: &ForwardingManager,
        rule: &ForwardRule,
    ) -> Result<bool, String> {
        if self.allows_user_forwards(node_id)
            || Self::remote_desktop_tunnel_lease_id(rule).is_some()
        {
            return Ok(true);
        }
        // Stop the listener only; its saved auto-start and startup settings are unchanged.
        match manager.stop_forward(&rule.id).await {
            Ok(_) | Err(crate::ForwardingError::NotFound(_)) => Ok(false),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn public_mcp_rules_for_node(&self, node_id: &NodeId) -> Vec<ForwardRule> {
        if !self.allows_user_forwards(node_id) {
            return Vec::new();
        }
        let hidden_forward_ids = self.remote_desktop_tunnel_forward_ids();
        self.manager_for_node(node_id)
            .map_or_else(Vec::new, |manager| {
                manager
                    .list_forwards()
                    .into_iter()
                    .filter(|rule| {
                        !hidden_forward_ids.contains(&rule.id)
                            && Self::remote_desktop_tunnel_lease_id(rule).is_none()
                    })
                    .collect()
            })
    }

    pub async fn open_remote_desktop_tunnel(
        &self,
        lease_id: String,
        node_id: &NodeId,
        owner_connection_id: &str,
        ready: tokio::sync::watch::Sender<bool>,
        target_host: String,
        target_port: u16,
    ) -> Result<(String, u16), String> {
        let (manager, _operation) = self
            .acquire_forward_manager(node_id, Some(owner_connection_id))
            .await?;
        let mut rule = ForwardRule::local("127.0.0.1", 0, target_host, target_port);
        rule.description = format!("{REMOTE_DESKTOP_TUNNEL_DESCRIPTION_PREFIX}{lease_id}");
        let rule = manager
            .create_forward_with_health_check(rule, true)
            .await
            .map_err(|error| error.to_string())?;
        ready.send_replace(true);
        self.remote_desktop_tunnel_state().leases.insert(
            lease_id,
            RemoteDesktopTunnelBinding {
                ready,
                node_id: node_id.clone(),
                forward_id: rule.id.clone(),
                audit: oxideterm_audit::AuditContext::current_request(),
            },
        );
        Ok((rule.bind_address, rule.bind_port))
    }

    pub fn close_remote_desktop_tunnel(&self, lease_id: String) {
        let Some(binding) = self.remote_desktop_tunnel_state().leases.remove(&lease_id) else {
            return;
        };
        let service = self.clone();
        self.task_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                binding.audit,
                async move {
                    if let Some(manager) = service.manager_for_node(&binding.node_id) {
                        // The desktop lease owns this listener, not the shared SSH node.
                        let _ = manager.delete_forward(&binding.forward_id).await;
                    }
                },
            ));
    }

    pub fn public_mcp_saved_owners(&self, ids: &HashSet<&str>) -> HashMap<String, String> {
        self.registry
            .saved_store()
            .map(|store| store.saved_owners(ids))
            .unwrap_or_default()
    }

    async fn finish_mcp_forward_mutation(
        &self,
        node_id: &NodeId,
        owner: Option<&str>,
        manager: &ForwardingManager,
        rule: ForwardRule,
        persist: bool,
        original: Option<&ForwardRule>,
    ) -> Result<PublicMcpForwardMutation, String> {
        if !self.enforce_forward_policy(node_id, manager, &rule).await? {
            return Err(self.forwarding_disabled_error(node_id));
        }
        let result = {
            let state = self
                .suppressed_restores
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let block = state.current(&rule.id).map(|intent| intent.block);
            if block == Some(ForwardRestoreBlock::Deleted)
                || (block.is_some() && rule.status == ForwardStatus::Active)
            {
                None
            } else {
                Some(
                    persist
                        && self
                            .registry
                            .sync_persisted_forward_rule(
                                &rule.id,
                                &Self::session_id_for_node(node_id),
                                owner.map(ToOwned::to_owned),
                                rule.clone(),
                            )
                            .is_ok_and(|saved| saved.is_some()),
                )
            }
        };
        if let Some(persisted) = result {
            return Ok(PublicMcpForwardMutation { rule, persisted });
        }
        self.discard_blocked_restore(manager, &rule.id).await?;
        if let Some(original) = original {
            let state = self
                .suppressed_restores
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if state
                .current(&rule.id)
                .is_some_and(|intent| intent.block == ForwardRestoreBlock::Stopped)
            {
                let mut stopped = rule;
                stopped.status = ForwardStatus::Stopped;
                manager.revert_stopped_update(&stopped, original);
            }
        }
        Err("The forward changed during the operation".into())
    }

    pub async fn public_mcp_open_forward(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
        rule: ForwardRule,
        check_health: bool,
        persist: bool,
    ) -> Result<PublicMcpForwardMutation, String> {
        let _reader = self.track_forward_restore();
        let (manager, _operation) = self
            .manager_for_node_async(node_id, owner_connection_id)
            .await?;
        let rule = manager
            .create_forward_with_health_check(rule, check_health)
            .await
            .map_err(|error| error.to_string())?;
        self.finish_mcp_forward_mutation(
            node_id,
            owner_connection_id,
            &manager,
            rule,
            persist,
            None,
        )
        .await
    }

    pub async fn public_mcp_change_forward(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
        forward_id: &str,
        expected_rule: &ForwardRule,
        update: ForwardUpdate,
        persist: bool,
    ) -> Result<PublicMcpForwardMutation, String> {
        let _reader = self.track_forward_restore();
        let (manager, _operation) = self
            .manager_for_node_async(node_id, owner_connection_id)
            .await?;
        let original = manager
            .list_forwards()
            .into_iter()
            .find(|rule| rule.id == forward_id)
            .ok_or_else(|| "The forward no longer exists".to_owned())?;
        if &original != expected_rule {
            return Err("The forward changed after the expected revision".to_owned());
        }
        let restart = match original.status {
            ForwardStatus::Active => true,
            ForwardStatus::Stopped => false,
            _ => return Err("The forward is not ready to be changed".to_owned()),
        };
        if restart {
            manager
                .stop_forward(forward_id)
                .await
                .map_err(|error| error.to_string())?;
            if self.discard_blocked_restore(&manager, forward_id).await? {
                return Err("The forward changed during the operation".into());
            }
        }
        let updated = manager
            .update_forward(forward_id, update)
            .map_err(|error| error.to_string())?;
        let rule = if restart {
            match manager.restart_forward(forward_id).await {
                Ok(rule) => rule,
                Err(error) => {
                    // Only the failed edit's stopped definition can be rolled back.
                    if manager.revert_stopped_update(&updated, &original)
                        && self.restore_block(forward_id).is_none()
                    {
                        let rollback = manager.restart_forward(forward_id).await;
                        if let Err(rollback) = rollback {
                            self.discard_blocked_restore(&manager, forward_id).await?;
                            return Err(format!("{error}; {rollback}"));
                        }
                    }
                    self.discard_blocked_restore(&manager, forward_id).await?;
                    return Err(error.to_string());
                }
            }
        } else {
            updated
        };
        self.finish_mcp_forward_mutation(
            node_id,
            owner_connection_id,
            &manager,
            rule,
            persist,
            Some(&original),
        )
        .await
    }

    pub async fn public_mcp_stop_forward(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
        forward_id: &str,
    ) -> Result<(ForwardRule, PublicMcpForwardStopHandoff), String> {
        let _reader = self.track_forward_restore();
        let (manager, connection) = self
            .manager_for_node_async(node_id, owner_connection_id)
            .await?;
        let (previous, intent) = self.block_forward(forward_id, false);
        match manager.stop_forward(forward_id).await {
            Ok(stopped) => {
                if self.restore_block(forward_id) == Some(ForwardRestoreBlock::Deleted) {
                    ForwardRestoreBlock::Deleted
                        .apply(&manager, forward_id)
                        .await?;
                }
                Ok((
                    stopped,
                    PublicMcpForwardStopHandoff {
                        revision: intent.revision,
                        connection,
                    },
                ))
            }
            Err(error) => {
                self.replace_intent_if_current(forward_id, Some(intent), previous);
                Err(error.to_string())
            }
        }
    }

    pub async fn public_mcp_restart_forward(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
        forward_id: &str,
        persist: bool,
    ) -> Result<PublicMcpForwardMutation, String> {
        let _reader = self.track_forward_restore();
        let (manager, _operation) = self
            .manager_for_node_async(node_id, owner_connection_id)
            .await?;
        // A grant to restart a stopped rule does not override a concurrent deletion.
        let prior = self.forward_intent(forward_id);
        if prior.is_some_and(|intent| intent.block == ForwardRestoreBlock::Deleted) {
            return Err("The forward is being removed".into());
        }
        let rule = manager
            .restart_forward(forward_id)
            .await
            .map_err(|error| error.to_string())?;
        if !self.replace_intent_if_current(forward_id, prior, None)
            && self.discard_blocked_restore(&manager, forward_id).await?
        {
            return Err("The forward was stopped during restart".into());
        }
        self.finish_mcp_forward_mutation(
            node_id,
            owner_connection_id,
            &manager,
            rule,
            persist,
            None,
        )
        .await
    }

    pub async fn public_mcp_remove_forward(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
        forward_id: &str,
        remove_saved: bool,
    ) -> Result<bool, String> {
        let _reader = self.track_forward_restore();
        let (manager, _operation) = self
            .manager_for_node_async(node_id, owner_connection_id)
            .await?;
        let (previous, intent) = self.block_forward(forward_id, true);
        if let Err(error) = manager.delete_forward(forward_id).await {
            self.replace_intent_if_current(forward_id, Some(intent), previous);
            return Err(error.to_string());
        }
        let saved_removed =
            remove_saved && self.registry.delete_persisted_forward(forward_id).is_ok();
        self.finish_forward_delete(forward_id, Some(intent));
        Ok(saved_removed)
    }

    pub fn public_mcp_forward_stats(
        &self,
        node_id: &NodeId,
        forward_id: &str,
    ) -> Result<ForwardStats, String> {
        self.manager_for_node(node_id)
            .ok_or_else(|| "The forward manager is unavailable".to_owned())?
            .read_stats(forward_id)
            .map_err(|error| error.to_string())
    }

    pub async fn public_mcp_discover_ports(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
    ) -> Result<PortDetectionSnapshot, String> {
        let (manager, _operation) = self
            .manager_for_node_async(node_id, owner_connection_id)
            .await?;
        manager
            .scan_remote_ports()
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn public_mcp_revoke_forward(
        &self,
        node_id: &NodeId,
        forward_id: &str,
        persisted: bool,
    ) {
        let _reader = self.track_forward_restore();
        let (_, intent) = self.block_forward(forward_id, !persisted);
        if persisted {
            let _ = self.registry.update_auto_start(forward_id, false);
        }
        if let Some(manager) = self.manager_for_node(node_id) {
            let _ = intent.block.apply(&manager, forward_id).await;
        }
        if !persisted {
            self.finish_forward_delete(forward_id, Some(intent));
        }
    }

    pub async fn public_mcp_restore_forward_after_revocation(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
        original_rule: &ForwardRule,
        revoked_rule: &ForwardRule,
        stop_handoff: Option<&PublicMcpForwardStopHandoff>,
        created_by_client: bool,
        persisted: bool,
    ) -> bool {
        let _reader = self.track_forward_restore();
        let restore_active = !created_by_client && original_rule.status == ForwardStatus::Active;
        // Rollback can stop the last listener before restarting it with its original target.
        let (manager, _operation) = if restore_active {
            let Ok((manager, lease)) = self
                .manager_for_node_async(node_id, owner_connection_id)
                .await
            else {
                return false;
            };
            (manager, Some(lease))
        } else {
            let Some(manager) = self.manager_for_node(node_id) else {
                return false;
            };
            (manager, None)
        };
        let Some(current_rule) = manager
            .list_forwards()
            .into_iter()
            .find(|rule| rule.id == original_rule.id)
        else {
            return false;
        };
        if created_by_client {
            // Client-owned revocation may already have stopped the late rule.
            let mut current_definition = current_rule.clone();
            current_definition.status = revoked_rule.status.clone();
            if current_definition != *revoked_rule {
                return false;
            }
        } else if current_rule != *revoked_rule {
            // Do not overwrite a newer UI or client edit that followed the revoked operation.
            return false;
        }
        if created_by_client && !persisted {
            let (previous, intent) = self.block_forward(&current_rule.id, true);
            if manager.delete_forward(&current_rule.id).await.is_err() {
                self.replace_intent_if_current(&current_rule.id, Some(intent), previous);
                return false;
            }
            self.finish_forward_delete(&current_rule.id, Some(intent));
            return true;
        }

        // Reconcile the original owner only after matching the revoked mutation.
        let prior = self.forward_intent(&current_rule.id);
        let stop_revision = stop_handoff.map(|stop| stop.revision);
        if prior.is_some_and(|intent| intent.block == ForwardRestoreBlock::Deleted)
            || (restore_active && prior.map(|intent| intent.revision) != stop_revision)
        {
            return false;
        }
        if !restore_active {
            self.block_forward(&current_rule.id, false);
        }
        if current_rule.status == ForwardStatus::Active
            && manager.stop_forward(&current_rule.id).await.is_err()
        {
            return false;
        }
        let Ok(restored_stopped) =
            manager.update_forward(&original_rule.id, forward_update_from_rule(original_rule))
        else {
            return false;
        };
        let restored_rule = if restore_active {
            let Ok(restored_active) = manager.restart_forward(&original_rule.id).await else {
                return false;
            };
            if !self.replace_intent_if_current(&original_rule.id, prior, None)
                && self
                    .discard_blocked_restore(&manager, &original_rule.id)
                    .await
                    .unwrap_or(true)
            {
                return false;
            }
            restored_active
        } else {
            restored_stopped
        };

        self.finish_mcp_forward_mutation(
            node_id,
            owner_connection_id,
            &manager,
            restored_rule,
            persisted,
            None,
        )
        .await
        .is_ok_and(|result| !persisted || result.persisted)
    }

    pub fn snapshot_for_node(&self, node_id: &NodeId) -> ForwardingRuntimeSnapshot {
        let manager = self.manager_for_node(node_id);
        let hidden_forward_ids = self.remote_desktop_tunnel_forward_ids();
        let mut names = HashMap::new();
        let mut rules: HashMap<_, _> = self
            .saved_records_for_node(node_id)
            .into_iter()
            .map(|saved| {
                if let Some(profile) = saved.tunnel {
                    names.insert(saved.rule.id.clone(), profile.name);
                }
                (saved.rule.id.clone(), saved.rule)
            })
            .collect();
        // Runtime state wins, but a stopped saved rule does not need a live SSH manager.
        for rule in manager
            .iter()
            .flat_map(|manager| manager.unsorted_forwards())
        {
            rules.insert(rule.id.clone(), rule);
        }
        let mut rules = rules
            .into_values()
            .filter(|rule| {
                !hidden_forward_ids.contains(&rule.id)
                    && Self::remote_desktop_tunnel_lease_id(rule).is_none()
            })
            .collect::<Vec<_>>();
        rules.sort_by(|left, right| left.id.cmp(&right.id));
        let stats_by_forward_id = rules
            .iter()
            .filter(|rule| matches!(rule.status, ForwardStatus::Active))
            .filter_map(|rule| {
                manager
                    .as_ref()?
                    .read_stats(&rule.id)
                    .ok()
                    .map(|stats| (rule.id.clone(), stats))
            })
            .collect();
        ForwardingRuntimeSnapshot {
            names,
            rules,
            stats_by_forward_id,
        }
    }

    fn saved_rules_for_node(&self, node_id: &NodeId) -> Vec<ForwardRule> {
        self.saved_records_for_node(node_id)
            .into_iter()
            .map(|saved| saved.rule)
            .collect()
    }

    fn saved_owner_for_node(&self, node_id: &NodeId) -> Option<String> {
        self.node_router
            .node_metadata(node_id)?
            .origin
            .saved_target_id()
            .map(str::to_owned)
    }

    fn saved_records_for_node(&self, node_id: &NodeId) -> Vec<crate::PersistedForward> {
        // Runtime node IDs can be reused after restart. Only a saved connection owns disk rules.
        self.saved_owner_for_node(node_id)
            .map(|owner| self.registry.load_owned_forwards(&owner))
            .unwrap_or_default()
    }

    fn remote_desktop_tunnel_state(&self) -> MutexGuard<'_, RemoteDesktopTunnelState> {
        self.remote_desktop_tunnels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn remote_desktop_tunnel_forward_ids(&self) -> HashSet<String> {
        self.remote_desktop_tunnel_state()
            .leases
            .values()
            .map(|binding| binding.forward_id.clone())
            .collect()
    }

    fn remote_desktop_tunnel_lease_id(rule: &ForwardRule) -> Option<&str> {
        rule.description
            .strip_prefix(REMOTE_DESKTOP_TUNNEL_DESCRIPTION_PREFIX)
    }

    fn remote_desktop_tunnel_lease_is_active(&self, lease_id: &str) -> bool {
        self.remote_desktop_tunnel_state()
            .leases
            .contains_key(lease_id)
    }

    fn restore_remote_desktop_tunnel_binding(
        &self,
        lease_id: &str,
        node_id: NodeId,
        forward_id: String,
    ) -> bool {
        let mut state = self.remote_desktop_tunnel_state();
        let Some(binding) = state.leases.get_mut(lease_id) else {
            return false;
        };
        binding.node_id = node_id;
        binding.forward_id = forward_id;
        binding.ready.send_replace(true);
        true
    }

    pub fn ignore_detected_port_for_node(&self, node_id: &NodeId, port: u16) {
        if let Some(connection_id) = self.connection_id_for_node(node_id) {
            self.registry.ignore_detected_port(&connection_id, port);
        }
        if let Some(manager) = self.manager_for_node(node_id) {
            manager.ignore_detected_port(port);
        }
    }
}
fn forward_update_from_rule(rule: &ForwardRule) -> ForwardUpdate {
    ForwardUpdate {
        forward_type: Some(rule.forward_type),
        bind_address: Some(rule.bind_address.clone()),
        bind_port: Some(rule.bind_port),
        target_host: Some(rule.target_host.clone()),
        target_port: Some(rule.target_port),
        description: Some(rule.description.clone()),
    }
}

fn node_id_from_forwarding_session(session_id: &str) -> Option<NodeId> {
    session_id
        .strip_prefix(FORWARDS_NODE_SESSION_PREFIX)
        .map(|raw_node_id| NodeId(raw_node_id.to_string()))
}
