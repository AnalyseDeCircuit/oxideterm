// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU8, Ordering},
        mpsc::Sender,
    },
    time::Duration,
};

use dashmap::{DashMap, mapref::entry::Entry, mapref::multiple::RefMulti};
use oxideterm_ssh::{ConnectionConsumer, SshConnectionHandle, SshConnectionRegistry};

use crate::{
    ApplySavedForwardsSyncSnapshotResult, ForwardEvent, ForwardEventDeliverySender, ForwardRule,
    ForwardRuleSnapshot, ForwardingError, ForwardingManager, OwnedForwardImportRecord,
    PersistedForward, PortDetectionProfiler, PortDetectionSnapshot, SavedForwardCheckpoint,
    SavedForwardError, SavedForwardStore, SavedForwardsSyncSnapshot,
};

const REGISTRY_RUNNING: u8 = 0;
const REGISTRY_SHUTTING_DOWN: u8 = 1;
const REGISTRY_STOPPED: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForwardingShutdownReport {
    pub started: bool,
    pub completed: bool,
    pub stopped_managers: usize,
}

type SharedForwardMap<T> = Arc<LazyLock<DashMap<String, Arc<T>>>>;

#[derive(Clone, Debug, Default)]
pub struct ForwardingRegistry {
    ssh_registry: Option<SshConnectionRegistry>,
    managers: SharedForwardMap<ForwardingManager>,
    port_profilers: SharedForwardMap<PortDetectionProfiler>,
    event_tx: Option<ForwardEventDeliverySender>,
    saved_store: Option<Arc<SavedForwardStore>>,
    shutdown_state: Arc<AtomicU8>,
}

impl ForwardingRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn new_with_store(saved_store: SavedForwardStore) -> Self {
        Self {
            saved_store: Some(Arc::new(saved_store)),
            ..Self::default()
        }
    }

    pub fn new_with_event_sender(event_tx: Sender<ForwardEvent>) -> Self {
        Self::new_with_event_delivery(ForwardEventDeliverySender::new(event_tx))
    }

    pub fn new_with_event_delivery(event_tx: ForwardEventDeliverySender) -> Self {
        Self {
            event_tx: Some(event_tx),
            ..Self::default()
        }
    }

    pub fn new_with_event_sender_and_store(
        event_tx: Sender<ForwardEvent>,
        saved_store: SavedForwardStore,
    ) -> Self {
        Self::new_with_event_delivery_and_store(
            ForwardEventDeliverySender::new(event_tx),
            saved_store,
        )
    }

    pub fn new_with_event_delivery_and_store(
        event_tx: ForwardEventDeliverySender,
        saved_store: SavedForwardStore,
    ) -> Self {
        Self {
            event_tx: Some(event_tx),
            saved_store: Some(Arc::new(saved_store)),
            ..Self::default()
        }
    }

    /// Couples listener and profiler lifetimes to the pool that owns their transport.
    pub fn with_ssh_registry(mut self, registry: SshConnectionRegistry) -> Self {
        self.ssh_registry = Some(registry);
        self
    }

    pub fn register(
        &self,
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
    ) -> Arc<ForwardingManager> {
        let session_id = session_id.into();
        self.managers
            .entry(session_id.clone())
            .and_modify(|manager| manager.replace_ssh_connection(ssh_connection.clone()))
            .or_insert_with(|| {
                Arc::new(ForwardingManager::with_ssh_registry(
                    session_id,
                    ssh_connection,
                    self.event_tx.clone(),
                    self.ssh_registry.clone(),
                ))
            })
            .clone()
    }

    fn manager_entries(
        &self,
    ) -> impl Iterator<Item = RefMulti<'_, String, Arc<ForwardingManager>>> {
        LazyLock::get(&self.managers).into_iter().flatten()
    }

    pub fn get(&self, session_id: &str) -> Option<Arc<ForwardingManager>> {
        LazyLock::get(&self.managers)?
            .get(session_id)
            .map(|manager| manager.value().clone())
    }

    pub fn accepts_new_work(&self) -> bool {
        self.shutdown_state.load(Ordering::Acquire) == REGISTRY_RUNNING
    }

    pub async fn register_or_rebind(
        &self,
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
    ) -> (
        Arc<ForwardingManager>,
        Vec<Result<ForwardRule, ForwardingError>>,
    ) {
        self.register_or_rebind_with_policy(session_id, ssh_connection, |_| true)
            .await
    }

    pub async fn register_or_rebind_with_policy(
        &self,
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
        allows: impl Fn(&ForwardRule) -> bool,
    ) -> (
        Arc<ForwardingManager>,
        Vec<Result<ForwardRule, ForwardingError>>,
    ) {
        let session_id = session_id.into();
        let existing_manager = self.get(&session_id);
        let previous_connection_id = existing_manager.as_ref().and_then(|manager| {
            let connection_id = manager.ssh_connection_handle().connection_id().to_string();
            (connection_id != ssh_connection.connection_id()).then_some(connection_id)
        });

        if let Some(manager) = existing_manager
            .as_ref()
            .filter(|_| previous_connection_id.is_some())
        {
            // Tauri replaces the forwarding manager with a fresh HandleController
            // after reconnect. Native keeps the manager object so GPUI state stays
            // stable, but active forward runners still captured the old SSH
            // handle. Suspend first, then recreate against the newly acquired
            // NodeRouter handle, so local/remote/dynamic forwards never keep
            // terminal-era or stale reconnect liveness.
            let _ = manager
                .suspend_connection_forwards(previous_connection_id.as_deref())
                .await;
        }

        // Suspension may have yielded across an explicit disconnect. Never
        // register the old transport over a new owner after that await.
        let manager = if let Some(existing) = existing_manager {
            if let Some(current) = self.managers.get(&session_id)
                && Arc::ptr_eq(&current, &existing)
            {
                existing.replace_ssh_connection(ssh_connection.clone());
            } else {
                return (existing, Vec::new());
            }
            existing
        } else {
            self.register(session_id.clone(), ssh_connection.clone())
        };
        let restored = if let Some(connection) = previous_connection_id {
            self.stop_session_port_profiler(&session_id, &connection);
            manager
                .restore_allowed_forwards(ssh_connection, allows)
                .await
        } else {
            Vec::new()
        };

        (manager, restored)
    }

    pub async fn register_for_reconnect_restore(
        &self,
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
        expected_previous_connection_id: Option<&str>,
    ) -> Arc<ForwardingManager> {
        let session_id = session_id.into();
        let (manager, old) = match self.managers.entry(session_id.clone()) {
            Entry::Occupied(mut entry) => {
                let manager = entry.get();
                let current_connection_id =
                    manager.ssh_connection_handle().connection_id().to_string();
                let should_replace = current_connection_id != ssh_connection.connection_id()
                    && expected_previous_connection_id
                        .is_none_or(|expected| expected == current_connection_id);

                if should_replace {
                    // Reconnect restore is driven by the Tauri-style snapshot phase:
                    // old active forwards are destroyed with the old node state and
                    // recreated through nodeCreateForward semantics below. The
                    // generic rebind path intentionally preserves suspended rules
                    // for UI acquisition, but using it here would resurrect stale
                    // listener ids before the reconnect job generation can decide
                    // whether this worker is still current.
                    let next = Arc::new(ForwardingManager::with_ssh_registry(
                        session_id.clone(),
                        ssh_connection,
                        self.event_tx.clone(),
                        self.ssh_registry.clone(),
                    ));
                    let old = entry.insert(next.clone());
                    old.retire();
                    (next, Some(old))
                } else {
                    (manager.clone(), None)
                }
            }
            Entry::Vacant(entry) => {
                let next = Arc::new(ForwardingManager::with_ssh_registry(
                    session_id.clone(),
                    ssh_connection,
                    self.event_tx.clone(),
                    self.ssh_registry.clone(),
                ));
                entry.insert(next.clone());
                (next, None)
            }
        };
        if let Some(old) = old {
            self.stop_session_port_profiler(
                &session_id,
                old.ssh_connection_handle().connection_id(),
            );
            old.stop_all().await;
        }
        manager
    }

    /// Forget stopped and suspended runtime rules once their logical node leaves the session tree.
    pub fn forget_inactive_session(&self, session_id: &str) {
        // A sibling node can still own the profiler on this physical connection.
        if let Some(managers) = LazyLock::get(&self.managers) {
            managers.remove_if(session_id, |_, manager| manager.active_forward_count() == 0);
        }
    }

    pub fn take_session(&self, session_id: &str) -> Option<Arc<ForwardingManager>> {
        let (_, manager) = LazyLock::get(&self.managers)?.remove(session_id)?;
        manager.retire();
        self.stop_session_port_profiler(
            session_id,
            manager.ssh_connection_handle().connection_id(),
        );
        Some(manager)
    }

    pub async fn remove(&self, session_id: &str) -> Option<Arc<ForwardingManager>> {
        let manager = self.take_session(session_id)?;
        manager.stop_all().await;
        Some(manager)
    }

    pub fn start_port_profiler(
        &self,
        connection_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
    ) -> Option<Arc<PortDetectionProfiler>> {
        self.start_port_profiler_inner(connection_id, ssh_connection, false)
    }

    pub fn restart_degraded_port_profiler(
        &self,
        connection_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
    ) -> Option<Arc<PortDetectionProfiler>> {
        self.start_port_profiler_inner(connection_id, ssh_connection, true)
    }

    fn start_port_profiler_inner(
        &self,
        connection_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
        restart_degraded: bool,
    ) -> Option<Arc<PortDetectionProfiler>> {
        let event_tx = self.event_tx.clone()?;
        let connection_id = connection_id.into();
        if !self.accepts_new_work() || ssh_connection.command_channel_state().blocked() {
            return None;
        }
        if let Some((_, old)) = self
            .port_profilers
            .remove_if(&connection_id, |_, profiler| {
                profiler.is_stopped() || (restart_degraded && profiler.is_degraded())
            })
        {
            old.stop();
        }
        let profiler = match self.port_profilers.entry(connection_id.clone()) {
            Entry::Occupied(entry) => entry.get().clone(),
            Entry::Vacant(entry) => {
                let lease = match &self.ssh_registry {
                    Some(registry) => Some(registry.lease_consumer(
                        &connection_id,
                        ConnectionConsumer::Monitor(format!(
                            "port-profiler:{}",
                            uuid::Uuid::new_v4()
                        )),
                    )?),
                    None => None,
                };
                let profiler = Arc::new(PortDetectionProfiler::spawn_with_lease(
                    connection_id.clone(),
                    ssh_connection,
                    event_tx,
                    lease,
                ));
                entry.insert(profiler.clone());
                profiler
            }
        };
        if !self.accepts_new_work() {
            self.stop_port_profiler(&connection_id);
            return None;
        }
        Some(profiler)
    }

    /// A node teardown can stop a physical profiler only when no sibling manager shares its route.
    pub fn stop_session_port_profiler(&self, session_id: &str, connection_id: &str) {
        let shared = self.manager_entries().any(|manager| {
            manager.key() != session_id
                && manager.ssh_connection_handle().connection_id() == connection_id
        });
        if !shared {
            self.stop_port_profiler(connection_id);
        }
    }

    pub fn stop_port_profiler(&self, connection_id: &str) {
        if let Some(profilers) = LazyLock::get(&self.port_profilers)
            && let Some((_, profiler)) = profilers.remove(connection_id)
        {
            profiler.stop();
        }
    }

    pub fn detected_ports(&self, connection_id: &str) -> Option<PortDetectionSnapshot> {
        LazyLock::get(&self.port_profilers)?
            .get(connection_id)
            .map(|profiler| profiler.snapshot())
    }

    pub fn ignore_detected_port(&self, connection_id: &str, port: u16) {
        if let Some(profilers) = LazyLock::get(&self.port_profilers)
            && let Some(profiler) = profilers.get(connection_id)
        {
            profiler.ignore_port(port);
        }
    }

    pub async fn suspend_session(&self, session_id: &str) -> Vec<ForwardRule> {
        let Some(manager) = self.get(session_id) else {
            return Vec::new();
        };
        manager.suspend_all_and_save_rules().await
    }

    pub async fn pause_port_forwards(&self, session_id: &str) -> Vec<ForwardRule> {
        // Tauri names this command pause_port_forwards even though the rules are
        // stored as Suspended for reconnect restoration. Preserve that command
        // vocabulary at the native API boundary.
        self.suspend_session(session_id).await
    }

    pub async fn restore_session(
        &self,
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
    ) -> Vec<Result<ForwardRule, crate::ForwardingError>> {
        let (manager, mut restored) = self.register_or_rebind(session_id, ssh_connection).await;
        if restored.is_empty() {
            restored = manager
                .restore_saved_forwards(manager.ssh_connection_handle())
                .await;
        }
        restored
    }

    pub async fn restore_port_forwards(
        &self,
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
    ) -> Vec<Result<ForwardRule, crate::ForwardingError>> {
        self.restore_session(session_id, ssh_connection).await
    }

    pub async fn stop_all_forwards_for_session(&self, session_id: &str) {
        if let Some(manager) = self.get(session_id) {
            manager.stop_all().await;
        }
    }

    pub async fn stop_all(&self) {
        if let Some(profilers) = LazyLock::get(&self.port_profilers) {
            let active: Vec<_> = profilers
                .iter()
                .map(|entry| entry.value().clone())
                .collect();
            for profiler in active {
                profiler.stop();
            }
            profilers.clear();
        }

        let Some(registered) = LazyLock::get(&self.managers) else {
            return;
        };
        let managers: Vec<_> = registered
            .iter()
            .map(|entry| entry.value().clone())
            .collect();
        for manager in managers {
            manager.stop_all().await;
        }
        // Tauri's global shutdown path drains every manager and then clears the
        // registry map. Keep native from retaining stale manager -> SSH handle
        // ownership after all listeners/profilers have been stopped.
        registered.clear();
    }

    /// Stops all session-owned forwarding work once within a caller-defined bound.
    pub async fn shutdown(&self, grace_period: Duration) -> ForwardingShutdownReport {
        if self
            .shutdown_state
            .compare_exchange(
                REGISTRY_RUNNING,
                REGISTRY_SHUTTING_DOWN,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return ForwardingShutdownReport {
                started: false,
                completed: self.shutdown_state.load(Ordering::Acquire) == REGISTRY_STOPPED,
                stopped_managers: 0,
            };
        }

        if let Some(profilers) = LazyLock::get(&self.port_profilers) {
            let active: Vec<_> = profilers
                .iter()
                .map(|entry| entry.value().clone())
                .collect();
            profilers.clear();
            for profiler in active {
                profiler.stop();
            }
        }

        let session_ids = self
            .manager_entries()
            .map(|entry| entry.key().clone())
            .collect::<Vec<_>>();
        let managers = session_ids
            .iter()
            .filter_map(|session_id| self.managers.remove(session_id).map(|(_, manager)| manager))
            .collect::<Vec<_>>();
        let stopped_managers = managers.len();
        // Drain every manager synchronously before the deadline starts. If the
        // async grace period expires, dropping the batches still closes local
        // listeners and unregisters remote router targets.
        let stop_batches = managers
            .iter()
            .map(|manager| {
                manager.retire();
                manager.begin_stop_all()
            })
            .collect::<Vec<_>>();
        let completed = tokio::time::timeout(grace_period, async move {
            for batch in stop_batches {
                // Managers enforce local -> dynamic -> remote teardown ordering.
                batch.stop().await;
            }
        })
        .await
        .is_ok();

        self.shutdown_state
            .store(REGISTRY_STOPPED, Ordering::Release);
        ForwardingShutdownReport {
            started: true,
            completed,
            stopped_managers,
        }
    }

    fn manager_handles(&self) -> Vec<Arc<ForwardingManager>> {
        self.manager_entries()
            .map(|entry| entry.value().clone())
            .collect()
    }

    pub fn active_forward_counts_by_connection(&self) -> HashMap<String, usize> {
        let mut counts = HashMap::new();
        for manager in self.manager_handles() {
            let active = manager.active_forward_count();
            if active > 0 {
                let handle = manager.ssh_connection_handle();
                *counts.entry(handle.connection_id().to_owned()).or_default() += active;
            }
        }
        counts
    }

    pub fn list_forward_snapshots_by_connection(
        &self,
    ) -> HashMap<String, Vec<ForwardRuleSnapshot>> {
        let mut by_connection: HashMap<String, Vec<ForwardRuleSnapshot>> = HashMap::new();
        for manager in self.manager_handles() {
            let snapshots = manager.unsorted_snapshots();
            let Some(first) = snapshots.first() else {
                continue;
            };
            let connection_id = first.connection_id.clone();
            by_connection
                .entry(connection_id)
                .or_default()
                .extend(snapshots);
        }
        for rules in by_connection.values_mut() {
            rules.sort_by(|left, right| {
                left.rule
                    .bind_port
                    .cmp(&right.rule.bind_port)
                    .then_with(|| left.rule.id.cmp(&right.rule.id))
            });
        }
        by_connection
    }

    pub fn session_ids(&self) -> Vec<String> {
        let mut session_ids: Vec<String> = self
            .manager_entries()
            .map(|entry| entry.key().clone())
            .collect();
        session_ids.sort();
        session_ids
    }

    pub fn saved_store(&self) -> Option<Arc<SavedForwardStore>> {
        self.saved_store.clone()
    }

    /// Captures every persisted forward record for owner-level compensation.
    pub fn checkpoint_saved_forwards(
        &self,
    ) -> Result<Option<SavedForwardCheckpoint>, SavedForwardError> {
        self.saved_store
            .as_ref()
            .map(|store| store.checkpoint())
            .transpose()
    }

    /// Replaces the complete saved-forward state through the owner store.
    pub fn replace_saved_forwards(
        &self,
        checkpoint: &SavedForwardCheckpoint,
    ) -> Result<(), SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(());
        };
        store.replace_from_checkpoint(checkpoint)
    }

    /// Restores the complete saved-forward state after a coordinated failure.
    pub fn restore_saved_forwards(
        &self,
        checkpoint: &SavedForwardCheckpoint,
    ) -> Result<(), SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(());
        };
        store.restore_checkpoint(checkpoint)
    }

    pub fn sync_persisted_forward_rule(
        &self,
        forward_id: &str,
        session_id: &str,
        owner_connection_id: Option<String>,
        rule: ForwardRule,
    ) -> Result<Option<PersistedForward>, SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(None);
        };
        store.sync_persisted_forward_rule(forward_id, session_id, owner_connection_id, rule)
    }

    pub fn delete_persisted_forward(&self, forward_id: &str) -> Result<(), SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(());
        };
        store.delete_persisted_forward(forward_id)
    }

    pub fn delete_saved_forward(&self, forward_id: &str) -> Result<(), SavedForwardError> {
        self.delete_persisted_forward(forward_id)
    }

    pub fn update_auto_start(
        &self,
        forward_id: &str,
        auto_start: bool,
    ) -> Result<(), SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(());
        };
        store.update_auto_start(forward_id, auto_start)
    }

    pub fn set_forward_auto_start(
        &self,
        forward_id: &str,
        auto_start: bool,
    ) -> Result<(), SavedForwardError> {
        self.update_auto_start(forward_id, auto_start)
    }

    pub fn load_owned_forwards(&self, owner_connection_id: &str) -> Vec<PersistedForward> {
        self.saved_store
            .as_ref()
            .map(|store| store.load_owned_forwards(owner_connection_id))
            .unwrap_or_default()
    }

    pub fn delete_owned_forwards(
        &self,
        owner_connection_id: &str,
    ) -> Result<usize, SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(0);
        };
        store.delete_owned_forwards(owner_connection_id)
    }

    pub fn apply_owned_forward_import_records(
        &self,
        records: &[OwnedForwardImportRecord],
        replace_owner_connection_ids: &HashSet<String>,
        merge_owner_connection_ids: &HashSet<String>,
    ) -> Result<usize, SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(0);
        };
        store.apply_owned_forward_import_records(
            records,
            replace_owner_connection_ids,
            merge_owner_connection_ids,
        )
    }

    pub fn load_persisted_forwards(&self, session_id: &str) -> Vec<PersistedForward> {
        self.saved_store
            .as_ref()
            .map(|store| store.load_persisted_forwards(session_id))
            .unwrap_or_default()
    }

    pub fn list_saved_forwards(&self, session_id: &str) -> Vec<PersistedForward> {
        self.load_persisted_forwards(session_id)
    }

    pub fn saved_forwards_for_local_export(&self) -> Vec<PersistedForward> {
        self.saved_store
            .as_ref()
            .map(|store| store.load_for_local_export())
            .unwrap_or_default()
    }

    pub fn list_all_saved_forwards(&self) -> Vec<PersistedForward> {
        self.saved_store
            .as_ref()
            .map(|store| store.load_syncable_forwards())
            .unwrap_or_default()
    }

    pub fn export_saved_forwards_snapshot(
        &self,
    ) -> Result<SavedForwardsSyncSnapshot, SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(SavedForwardsSyncSnapshot {
                revision: String::new(),
                exported_at: chrono::Utc::now().to_rfc3339(),
                records: Vec::new(),
            });
        };
        store.export_snapshot()
    }

    pub fn replace_resolved_forwards(
        &self,
        records: Vec<crate::PersistedForwardDto>,
        owners: &HashSet<String>,
    ) -> Result<(), SavedForwardError> {
        let Some(store) = &self.saved_store else {
            if records.is_empty() {
                return Ok(());
            }
            return Err(SavedForwardError::InvalidSnapshot {
                message: "Saved-forward store is unavailable".into(),
            });
        };
        store.replace_resolved(records, owners)
    }

    pub fn apply_saved_forwards_snapshot(
        &self,
        snapshot: SavedForwardsSyncSnapshot,
        valid_owner_connection_ids: &HashSet<String>,
    ) -> Result<ApplySavedForwardsSyncSnapshotResult, SavedForwardError> {
        let Some(store) = &self.saved_store else {
            return Ok(ApplySavedForwardsSyncSnapshotResult::default());
        };
        store.apply_snapshot(snapshot, valid_owner_connection_ids)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxideterm_ssh::{ConnectionConsumer, SshConfig, SshConnectionRegistry};

    use super::*;

    fn test_handle(host: &str, consumer: ConnectionConsumer) -> SshConnectionHandle {
        SshConnectionRegistry::default()
            .acquire(SshConfig::password(host, 22, "tester", "pw"), consumer)
    }

    #[tokio::test]
    async fn register_or_rebind_keeps_manager_but_swaps_connection_handle() {
        let registry = ForwardingRegistry::new();
        let observer = registry.clone();
        assert!(observer.active_forward_counts_by_connection().is_empty());
        assert!(observer.detected_ports("unused").is_none());
        assert!(LazyLock::get(&registry.managers).is_none());
        assert!(LazyLock::get(&registry.port_profilers).is_none());

        let first = test_handle(
            "first.example",
            ConnectionConsumer::PortForward("node:a".into()),
        );
        let second = test_handle(
            "second.example",
            ConnectionConsumer::PortForward("node:a".into()),
        );
        let first_connection_id = first.connection_id().to_string();
        let second_connection_id = second.connection_id().to_string();

        let (manager, restored) = registry.register_or_rebind("node:a", first).await;
        assert!(restored.is_empty());
        assert_eq!(
            manager.ssh_connection_handle().connection_id(),
            first_connection_id
        );

        let (rebound, restored) = observer.register_or_rebind("node:a", second).await;
        assert!(restored.is_empty());
        assert!(Arc::ptr_eq(&manager, &rebound));
        assert_eq!(
            rebound.ssh_connection_handle().connection_id(),
            second_connection_id
        );
    }

    #[tokio::test]
    async fn reconnect_restore_replaces_old_manager_instead_of_auto_restoring() {
        let registry = ForwardingRegistry::new();
        let first = test_handle(
            "first.example",
            ConnectionConsumer::PortForward("node:a".into()),
        );
        let second = test_handle(
            "second.example",
            ConnectionConsumer::PortForward("node:a".into()),
        );
        let first_connection_id = first.connection_id().to_string();
        let second_connection_id = second.connection_id().to_string();

        let manager = registry.register("node:a", first);
        let restored = registry
            .register_for_reconnect_restore("node:a", second, Some(&first_connection_id))
            .await;

        assert!(!Arc::ptr_eq(&manager, &restored));
        assert!(matches!(
            manager
                .create_forward(ForwardRule::dynamic("127.0.0.1", 0))
                .await,
            Err(ForwardingError::ConnectionFailed(_))
        ));
        manager.stop_all().await;
        assert!(Arc::ptr_eq(&registry.get("node:a").unwrap(), &restored));
        assert_eq!(
            restored.ssh_connection_handle().connection_id(),
            second_connection_id
        );
    }

    #[tokio::test]
    async fn session_shutdown_stops_registered_managers_exactly_once() {
        let registry = ForwardingRegistry::new();
        registry.register(
            "node:a",
            test_handle(
                "first.example",
                ConnectionConsumer::PortForward("node:a".into()),
            ),
        );
        registry.register(
            "node:b",
            test_handle(
                "second.example",
                ConnectionConsumer::PortForward("node:b".into()),
            ),
        );

        let first = registry.shutdown(Duration::from_millis(300)).await;
        let second = registry.shutdown(Duration::from_millis(300)).await;

        assert_eq!(
            first,
            ForwardingShutdownReport {
                started: true,
                completed: true,
                stopped_managers: 2,
            }
        );
        assert_eq!(
            second,
            ForwardingShutdownReport {
                started: false,
                completed: true,
                stopped_managers: 0,
            }
        );
        assert!(registry.session_ids().is_empty());
    }
}
