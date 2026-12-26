// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicUsize, Ordering},
    },
    time::Duration,
};

use parking_lot::RwLock;
use std::collections::HashMap;
use tokio::sync::{Notify, OnceCell, Semaphore, watch};

use crate::background_transfer::*;
use oxideterm_local_files::now_ms;

use crate::{
    ProgressStore, ScpCapabilities, SftpError, SftpExecChannelOpener, TarCapabilities,
    TransferProtocol, TransferStrategy, probe_scp_capabilities, probe_tar_capabilities,
};

const FINISHED_BACKGROUND_TRANSFER_RETENTION_MS: u64 = 5 * 60 * 1000;
const TRANSFER_MANAGER_RUNNING: u8 = 0;
const TRANSFER_MANAGER_SHUTTING_DOWN: u8 = 1;
const TRANSFER_MANAGER_STOPPED: u8 = 2;

#[derive(Debug)]
pub struct SftpTransferPermit {
    _permit: tokio::sync::OwnedSemaphorePermit,
    active_count: Arc<AtomicUsize>,
    availability_notify: Arc<Notify>,
}

impl Drop for SftpTransferPermit {
    fn drop(&mut self) {
        let _ = self
            .active_count
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                Some(count.saturating_sub(1))
            });
        self.availability_notify.notify_waiters();
    }
}

#[derive(Debug)]
pub struct SftpTransferControl {
    cancel_tx: watch::Sender<bool>,
    cancel_rx: watch::Receiver<bool>,
    pause_tx: watch::Sender<bool>,
    pause_rx: watch::Receiver<bool>,
    interrupt_tx: watch::Sender<Option<String>>,
    interrupt_rx: watch::Receiver<Option<String>>,
}

impl SftpTransferControl {
    pub fn new() -> Self {
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (pause_tx, pause_rx) = watch::channel(false);
        let (interrupt_tx, interrupt_rx) = watch::channel(None);
        Self {
            cancel_tx,
            cancel_rx,
            pause_tx,
            pause_rx,
            interrupt_tx,
            interrupt_rx,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        *self.cancel_rx.borrow()
    }

    pub fn is_paused(&self) -> bool {
        *self.pause_rx.borrow()
    }

    pub fn interrupt_reason(&self) -> Option<String> {
        self.interrupt_rx.borrow().clone()
    }

    pub fn cancel(&self) {
        let _ = self.cancel_tx.send(true);
    }

    pub fn pause(&self) {
        let _ = self.pause_tx.send(true);
    }

    pub fn resume(&self) {
        let _ = self.pause_tx.send(false);
    }

    pub fn interrupt(&self, reason: impl Into<String>) {
        let _ = self.interrupt_tx.send(Some(reason.into()));
    }

    pub fn subscribe_cancellation(&self) -> watch::Receiver<bool> {
        self.cancel_rx.clone()
    }

    pub fn subscribe_pause(&self) -> watch::Receiver<bool> {
        self.pause_rx.clone()
    }
}

impl Default for SftpTransferControl {
    fn default() -> Self {
        Self::new()
    }
}

/// One subscription per file, shared by all its pipeline and throttle waits.
/// Installation, cleanup and audit remain outside the cancellable region.
pub(crate) struct TransferIo<'a> {
    stop: Option<futures_util::future::BoxFuture<'a, SftpError>>,
    pause: Option<watch::Receiver<bool>>,
}

impl<'a> TransferIo<'a> {
    pub(crate) fn new(manager: Option<&'a SftpTransferManager>, id: &str) -> Self {
        if let Some(manager) = manager
            && let Some(control) = manager.get_control(id)
        {
            Self {
                pause: Some(control.subscribe_pause()),
                stop: Some(Box::pin(
                    async move { manager.wait_for_stop(&control).await },
                )),
            }
        } else {
            Self {
                stop: None,
                pause: None,
            }
        }
    }

    pub(crate) async fn wait<F: Future>(&mut self, operation: F) -> Result<F::Output, SftpError> {
        let Some(stop) = &mut self.stop else {
            return Ok(operation.await);
        };
        tokio::select! {
            biased;
            error = stop => Err(error),
            value = operation => Ok(value),
        }
    }

    pub(crate) async fn checkpoint(&mut self) -> Result<(), SftpError> {
        // Pause only between blocks; never drop a partially scheduled write.
        let (Some(stop), Some(pause)) = (&mut self.stop, &mut self.pause) else {
            return Ok(());
        };
        if *pause.borrow() {
            tokio::select! {
                biased;
                error = stop => return Err(error),
                _ = pause.wait_for(|paused| !*paused) => {}
            }
        }
        Ok(())
    }
}

pub struct SftpTransferGuard {
    manager: Option<Arc<SftpTransferManager>>,
    transfer_id: String,
}

impl SftpTransferGuard {
    pub fn new(manager: Option<&Arc<SftpTransferManager>>, transfer_id: impl Into<String>) -> Self {
        Self {
            manager: manager.cloned(),
            transfer_id: transfer_id.into(),
        }
    }
}

impl Drop for SftpTransferGuard {
    fn drop(&mut self) {
        if let Some(manager) = &self.manager {
            manager.unregister(&self.transfer_id);
        }
    }
}

#[derive(Debug)]
pub struct SftpTransferManager {
    semaphore: Arc<Semaphore>,
    controls: RwLock<HashMap<String, RegisteredTransferControl>>,
    active_count: Arc<AtomicUsize>,
    max_concurrent_transfers: AtomicUsize,
    directory_parallelism: AtomicUsize,
    speed_limit_bps: AtomicUsize,
    availability_notify: Arc<Notify>,
    shutdown_state: AtomicU8,
    shutdown_notify: Arc<Notify>,
    background_transfers: RwLock<HashMap<String, BackgroundTransferSnapshot>>,
    // A physical transport may serve several nodes. Only this process knows which
    // non-elevated browser transfer initiated a particular resumable operation.
    recovery_owners: RwLock<HashMap<String, (String, String, u64)>>,
    audit_transfers: RwLock<HashMap<String, AuditedTransfer>>,
    previous_attempts: RwLock<HashMap<String, String>>,
    background_notify: Arc<Notify>,
    background_state_changes: watch::Sender<()>,
    tar_capability_probes: RwLock<HashMap<String, Arc<OnceCell<TarCapabilities>>>>,
    scp_capability_probes: RwLock<HashMap<String, Arc<OnceCell<ScpCapabilities>>>>,
}

#[derive(Debug)]
struct RegisteredTransferControl {
    control: Arc<SftpTransferControl>,
    owner_count: usize,
    node_id: Option<String>,
}

struct AuditedTransfer {
    operation: oxideterm_audit::AuditOperation,
    context: oxideterm_audit::AuditContext,
    attempt_id: String,
    retry_of: Option<String>,
    stream_bytes: Option<u64>,
}

fn transfer_audit_detail(
    snapshot: &BackgroundTransferSnapshot,
    attempt_id: &str,
    retry_of: Option<&str>,
    stream_bytes: Option<u64>,
) -> String {
    let per_file = if snapshot.strategy == TransferStrategy::DirectoryTar {
        "unavailable:archive_stream"
    } else if snapshot.protocol == TransferProtocol::Scp
        && snapshot.kind == BackgroundTransferKind::Directory
    {
        "unavailable:batch_only"
    } else {
        "available"
    };
    let count_basis = if snapshot.protocol == TransferProtocol::Scp
        && snapshot.kind == BackgroundTransferKind::Directory
    {
        "entries_including_directories"
    } else if snapshot.kind == BackgroundTransferKind::Directory {
        "regular_files"
    } else {
        "single_file"
    };
    format!(
        "attempt={attempt_id}; retry_of={}; direction={:?}; kind={:?}; local={}; remote={}; protocol={:?}; strategy={:?}; per_file={per_file}; count_basis={count_basis}; completed_items={}; stream_bytes={}",
        retry_of.unwrap_or("none"),
        snapshot.direction,
        snapshot.kind,
        snapshot.local_path,
        snapshot.remote_path,
        snapshot.protocol,
        snapshot.strategy,
        snapshot
            .item_count
            .map_or_else(|| "unknown".to_owned(), |count| count.to_string()),
        stream_bytes.map_or_else(|| "unknown".to_owned(), |count| count.to_string()),
    )
}

impl std::fmt::Debug for AuditedTransfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AuditedTransfer { .. }")
    }
}

impl SftpTransferManager {
    pub fn new() -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(MAX_SFTP_CONCURRENT_TRANSFERS)),
            controls: RwLock::new(HashMap::new()),
            active_count: Arc::new(AtomicUsize::new(0)),
            max_concurrent_transfers: AtomicUsize::new(DEFAULT_SFTP_CONCURRENT_TRANSFERS),
            directory_parallelism: AtomicUsize::new(DEFAULT_SFTP_DIRECTORY_PARALLELISM),
            speed_limit_bps: AtomicUsize::new(0),
            availability_notify: Arc::new(Notify::new()),
            shutdown_state: AtomicU8::new(TRANSFER_MANAGER_RUNNING),
            shutdown_notify: Arc::new(Notify::new()),
            background_transfers: RwLock::new(HashMap::new()),
            recovery_owners: Default::default(),
            audit_transfers: RwLock::new(HashMap::new()),
            previous_attempts: RwLock::new(HashMap::new()),
            background_notify: Arc::new(Notify::new()),
            background_state_changes: watch::channel(()).0,
            tar_capability_probes: RwLock::new(HashMap::new()),
            scp_capability_probes: RwLock::new(HashMap::new()),
        }
    }

    /// Returns tar capabilities cached for one live SSH connection generation.
    pub async fn tar_capabilities<O>(&self, connection_id: &str, opener: &O) -> TarCapabilities
    where
        O: SftpExecChannelOpener,
    {
        self.cached_tar_capabilities(connection_id, || probe_tar_capabilities(opener))
            .await
    }

    async fn cached_tar_capabilities<F, Fut>(
        &self,
        connection_id: &str,
        probe: F,
    ) -> TarCapabilities
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = TarCapabilities>,
    {
        // A connection id identifies one live SSH generation. Reconnects use a
        // new key, so positive and negative capability results cannot leak into
        // the replacement transport for the same long-lived node.
        let probe_cell = if let Some(cell) = self
            .tar_capability_probes
            .read()
            .get(connection_id)
            .cloned()
        {
            cell
        } else {
            self.tar_capability_probes
                .write()
                .entry(connection_id.to_string())
                .or_insert_with(|| Arc::new(OnceCell::new()))
                .clone()
        };

        *probe_cell.get_or_init(probe).await
    }

    /// Returns SCP capabilities cached for one live SSH connection generation.
    pub async fn scp_capabilities<O>(&self, connection_id: &str, opener: &O) -> ScpCapabilities
    where
        O: SftpExecChannelOpener,
    {
        self.cached_scp_capabilities(connection_id, || probe_scp_capabilities(opener))
            .await
    }

    async fn cached_scp_capabilities<F, Fut>(
        &self,
        connection_id: &str,
        probe: F,
    ) -> ScpCapabilities
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = ScpCapabilities>,
    {
        // Connection generations isolate both positive and negative probes.
        let probe_cell = if let Some(cell) = self
            .scp_capability_probes
            .read()
            .get(connection_id)
            .cloned()
        {
            cell
        } else {
            self.scp_capability_probes
                .write()
                .entry(connection_id.to_string())
                .or_insert_with(|| Arc::new(OnceCell::new()))
                .clone()
        };
        *probe_cell.get_or_init(probe).await
    }

    fn cleanup_background_transfers(&self) {
        let now = now_ms();
        let mut transfers = self.background_transfers.write();
        transfers.retain(|_, snapshot| {
            !snapshot.state.is_finished()
                || snapshot
                    .end_time
                    .map(|end| now.saturating_sub(end) <= FINISHED_BACKGROUND_TRANSFER_RETENTION_MS)
                    .unwrap_or(true)
        });
        self.previous_attempts
            .write()
            .retain(|id, _| transfers.contains_key(id));
    }

    pub fn apply_settings(&self, settings: SftpTransferRuntimeSettings) {
        self.set_max_concurrent(settings.max_concurrent_transfers);
        self.set_speed_limit_kbps(settings.speed_limit_kbps);
        self.set_directory_parallelism(settings.directory_parallelism);
    }

    pub fn set_max_concurrent(&self, max: usize) {
        let clamped = max.clamp(1, MAX_SFTP_CONCURRENT_TRANSFERS);
        self.max_concurrent_transfers
            .store(clamped, Ordering::Release);
        self.availability_notify.notify_waiters();
    }

    pub fn max_concurrent(&self) -> usize {
        self.max_concurrent_transfers.load(Ordering::Acquire)
    }

    pub fn set_directory_parallelism(&self, parallelism: usize) {
        let clamped = parallelism.clamp(1, MAX_SFTP_DIRECTORY_PARALLELISM);
        self.directory_parallelism.store(clamped, Ordering::Release);
    }

    pub fn directory_parallelism(&self) -> usize {
        self.directory_parallelism.load(Ordering::Acquire)
    }

    pub fn set_speed_limit_kbps(&self, kbps: usize) {
        self.speed_limit_bps
            .store(kbps.saturating_mul(1024), Ordering::Release);
    }

    pub fn speed_limit_bps(&self) -> usize {
        self.speed_limit_bps.load(Ordering::Acquire)
    }

    pub fn active_count(&self) -> usize {
        self.active_count.load(Ordering::Acquire)
    }

    /// Observes task membership and state, without waking UI consumers for byte progress.
    pub fn subscribe_background_state_changes(&self) -> watch::Receiver<()> {
        self.background_state_changes.subscribe()
    }

    pub fn has_unfinished_transfer_for_node(&self, node_id: &str) -> bool {
        self.controls
            .read()
            .values()
            .any(|item| item.node_id.as_deref() == Some(node_id))
            || self
                .background_transfers
                .read()
                .values()
                .any(|item| item.node_id == node_id && !item.state.is_finished())
    }

    pub fn registered_count(&self) -> usize {
        self.controls.read().len()
    }

    pub fn transfer_stats(&self) -> SftpTransferStats {
        let active = self.active_count();
        let registered = self.registered_count();
        SftpTransferStats {
            active,
            queued: registered.saturating_sub(active),
            // Matches Tauri sftp_transfer_stats: completed is intentionally
            // reserved and currently not tracked by TransferManager.
            completed: 0,
        }
    }

    pub fn register(&self, transfer_id: &str) -> Arc<SftpTransferControl> {
        self.register_owned(transfer_id, None)
    }

    /// Registers the runtime node that owns a transfer before it enters the queue.
    pub fn register_for_node(
        &self,
        transfer_id: &str,
        node_id: impl Into<String>,
    ) -> Arc<SftpTransferControl> {
        self.register_owned(transfer_id, Some(node_id.into()))
    }

    fn register_owned(
        &self,
        transfer_id: &str,
        node_id: Option<String>,
    ) -> Arc<SftpTransferControl> {
        self.register_control(transfer_id, node_id, false)
            .expect("nested registration always shares the control")
    }
    pub fn try_register_browser_transfer(
        &self,
        transfer_id: &str,
        node_id: String,
    ) -> Option<Arc<SftpTransferControl>> {
        self.register_control(transfer_id, Some(node_id), true)
    }
    fn register_control(
        &self,
        transfer_id: &str,
        node_id: Option<String>,
        exclusive: bool,
    ) -> Option<Arc<SftpTransferControl>> {
        let mut controls = self.controls.write();
        if let Some(registered) = controls.get_mut(transfer_id) {
            if exclusive {
                return None;
            }
            // Nested transfer helpers share the task-level control so a queued
            // cancellation cannot be replaced when the data path starts.
            registered.owner_count += 1;
            if registered.node_id.is_none() {
                registered.node_id = node_id;
            }
            return Some(registered.control.clone());
        }

        let control = Arc::new(SftpTransferControl::new());
        if self.shutdown_state.load(Ordering::Acquire) != TRANSFER_MANAGER_RUNNING {
            // A producer racing final session shutdown must not start new work.
            control.cancel();
        }
        if node_id.is_some() {
            self.background_state_changes.send_replace(());
        }
        controls.insert(
            transfer_id.to_string(),
            RegisteredTransferControl {
                control: control.clone(),
                owner_count: 1,
                node_id,
            },
        );
        Some(control)
    }

    pub fn remember_recovery_owner(&self, id: &str, node: &str, connection: &str) {
        let mut owners = self.recovery_owners.write();
        let now = now_ms();
        owners.retain(|_, (_, _, ended)| {
            *ended == 0 || now.saturating_sub(*ended) <= FINISHED_BACKGROUND_TRANSFER_RETENTION_MS
        });
        owners.insert(id.to_owned(), (node.to_owned(), connection.to_owned(), 0));
    }

    pub fn finish_recovery_owner(&self, id: &str, failed: bool) {
        let mut owners = self.recovery_owners.write();
        if failed {
            if let Some((_, _, ended)) = owners.get_mut(id) {
                *ended = now_ms();
            }
        } else {
            owners.remove(id);
        }
    }

    pub fn recovery_candidates(&self) -> Vec<(String, String, String)> {
        let now = now_ms();
        self.recovery_owners
            .read()
            .iter()
            .filter(|(_, (_, _, end))| {
                *end == 0 || now.saturating_sub(*end) <= FINISHED_BACKGROUND_TRANSFER_RETENTION_MS
            })
            .map(|(id, (node, connection, _))| (id.clone(), node.clone(), connection.clone()))
            .collect()
    }

    pub fn owns_recovery(&self, id: &str, node: &str, connection: &str) -> bool {
        self.recovery_owners
            .read()
            .get(id)
            .is_some_and(|(owner, transport, _)| owner == node && transport == connection)
    }

    pub async fn wait_for_interrupted_transfer(&self, id: &str) {
        let mut changed = self.subscribe_background_state_changes();
        while self
            .get_control(id)
            .is_some_and(|control| control.interrupt_reason().is_some())
        {
            if changed.changed().await.is_err() {
                break;
            }
        }
    }

    pub async fn acquire_browser_permit(
        &self,
        control: &SftpTransferControl,
    ) -> Option<SftpTransferPermit> {
        tokio::select! {
            biased;
            _=self.wait_for_stop(control)=>None,
            permit=self.acquire_permit()=>Some(permit)
        }
    }

    pub fn get_control(&self, transfer_id: &str) -> Option<Arc<SftpTransferControl>> {
        self.controls
            .read()
            .get(transfer_id)
            .map(|registered| registered.control.clone())
    }

    pub fn unregister(&self, transfer_id: &str) {
        let mut controls = self.controls.write();
        let should_remove = controls.get_mut(transfer_id).is_some_and(|registered| {
            registered.owner_count = registered.owner_count.saturating_sub(1);
            registered.owner_count == 0
        });
        if should_remove {
            if controls
                .remove(transfer_id)
                .is_some_and(|item| item.node_id.is_some())
            {
                self.background_state_changes.send_replace(());
            }
            self.shutdown_notify.notify_waiters();
        }
    }

    /// Interrupts every queued or active transfer owned by one SSH node.
    pub fn interrupt_node(&self, node_id: &str, reason: impl Into<String>) -> Vec<String> {
        let transfer_ids = self
            .controls
            .read()
            .iter()
            .filter(|(_, registered)| registered.node_id.as_deref() == Some(node_id))
            .map(|(transfer_id, _)| transfer_id.clone())
            .collect::<Vec<_>>();
        let mut transfer_ids = transfer_ids;
        transfer_ids.sort();
        let reason = reason.into();
        for transfer_id in &transfer_ids {
            self.interrupt(transfer_id, reason.clone());
        }
        transfer_ids
    }

    /// The producer supplies the context of the connection that will execute this attempt.
    pub fn register_background_transfer(
        &self,
        mut snapshot: BackgroundTransferSnapshot,
        context: Option<&oxideterm_audit::AuditContext>,
    ) {
        self.cleanup_background_transfers();
        if let Some(context) = context {
            let context = context.for_request();
            let attempt_id = uuid::Uuid::new_v4().to_string();
            let retry_of = self.previous_attempts.read().get(&snapshot.id).cloned();
            let operation = context.operation(
                oxideterm_audit::AuditCategory::File,
                "file_transfer",
                Some(&transfer_audit_detail(
                    &snapshot,
                    &attempt_id,
                    retry_of.as_deref(),
                    None,
                )),
            );
            let mut child_context = context;
            child_context.parent_id = operation.id().map(str::to_owned);
            self.audit_transfers.write().insert(
                snapshot.id.clone(),
                AuditedTransfer {
                    operation,
                    context: child_context,
                    attempt_id,
                    retry_of,
                    stream_bytes: None,
                },
            );
        }
        // Match Tauri: callers may seed a speculative state, but registration
        // always exposes a queued background transfer until the task starts.
        let accepted = self.shutdown_state.load(Ordering::Acquire) == TRANSFER_MANAGER_RUNNING;
        if accepted {
            snapshot.state = BackgroundTransferState::Pending;
        } else {
            // Late delivery after session release is terminal, never resumable.
            snapshot.state = BackgroundTransferState::Cancelled;
            snapshot.backend_speed = Some(0);
            snapshot.end_time = Some(now_ms());
        }
        let transfer_id = snapshot.id.clone();
        self.background_transfers
            .write()
            .insert(transfer_id.clone(), snapshot);
        self.background_notify.notify_waiters();
        self.background_state_changes.send_replace(());
        if !accepted {
            let _ = self.finish_background_transfer(
                &transfer_id,
                BackgroundTransferState::Cancelled,
                None,
                None,
            );
        }
    }

    pub fn update_background_transfer_strategy(
        &self,
        transfer_id: &str,
        strategy: TransferStrategy,
    ) {
        if let Some(snapshot) = self.background_transfers.write().get_mut(transfer_id) {
            snapshot.strategy = strategy;
            self.background_notify.notify_waiters();
        }
    }

    /// Records bytes from a completed archive stream, separate from file payload progress.
    pub fn record_background_transfer_stream_bytes(&self, transfer_id: &str, stream_bytes: u64) {
        if let Some(transfer) = self.audit_transfers.write().get_mut(transfer_id) {
            transfer.stream_bytes = Some(stream_bytes);
        }
    }

    pub fn mark_background_transfer_active(&self, transfer_id: &str) {
        if let Some(snapshot) = self.background_transfers.write().get_mut(transfer_id)
            && !snapshot.state.is_finished()
        {
            let changed = snapshot.state != BackgroundTransferState::Active;
            snapshot.state = BackgroundTransferState::Active;
            if changed {
                self.background_state_changes.send_replace(());
            }
            self.background_notify.notify_waiters();
        }
    }

    pub fn update_background_transfer_progress(
        &self,
        transfer_id: &str,
        transferred: u64,
        total: u64,
        speed: u64,
    ) {
        if let Some(snapshot) = self.background_transfers.write().get_mut(transfer_id)
            && !snapshot.state.is_finished()
        {
            snapshot.transferred = transferred;
            if total > 0 {
                snapshot.size = total;
            }
            snapshot.backend_speed = Some(speed);
            let changed = snapshot.state != BackgroundTransferState::Active;
            snapshot.state = BackgroundTransferState::Active;
            if changed {
                self.background_state_changes.send_replace(());
            }
            self.background_notify.notify_waiters();
        }
    }

    pub fn finish_background_transfer(
        &self,
        transfer_id: &str,
        state: BackgroundTransferState,
        error: Option<String>,
        item_count: Option<u64>,
    ) -> Option<BackgroundTransferSnapshot> {
        let mut transfers = self.background_transfers.write();
        let snapshot = transfers.get_mut(transfer_id)?;
        let shutdown_cancelled = self.shutdown_state.load(Ordering::Acquire)
            != TRANSFER_MANAGER_RUNNING
            && snapshot.state == BackgroundTransferState::Cancelled;
        snapshot.state = if shutdown_cancelled {
            BackgroundTransferState::Cancelled
        } else {
            state
        };
        snapshot.error = if shutdown_cancelled { None } else { error };
        snapshot.item_count = item_count;
        snapshot.end_time = Some(now_ms());
        let snapshot = snapshot.clone();
        drop(transfers);
        if let Some(mut audited) = self.audit_transfers.write().remove(transfer_id) {
            use oxideterm_audit::{AuditEvidence, AuditOutcome};
            audited.operation.summary(&transfer_audit_detail(
                &snapshot,
                &audited.attempt_id,
                audited.retry_of.as_deref(),
                audited.stream_bytes,
            ));
            let outcome = match snapshot.state {
                BackgroundTransferState::Completed => AuditOutcome::Succeeded,
                BackgroundTransferState::Cancelled => AuditOutcome::Cancelled,
                BackgroundTransferState::Error
                    if snapshot.error.is_some() && snapshot.transferred > 0 =>
                {
                    AuditOutcome::Partial
                }
                BackgroundTransferState::Error if snapshot.error.is_some() => AuditOutcome::Failed,
                _ => AuditOutcome::Unknown,
            };
            if let Some(id) = audited.operation.id() {
                self.previous_attempts
                    .write()
                    .insert(transfer_id.to_owned(), id.to_owned());
            }
            audited.operation.finish(
                outcome,
                AuditEvidence::Protocol,
                None,
                Some(snapshot.transferred),
            );
        }
        self.background_notify.notify_waiters();
        self.background_state_changes.send_replace(());
        Some(snapshot)
    }

    pub fn get_background_transfer(&self, transfer_id: &str) -> Option<BackgroundTransferSnapshot> {
        self.cleanup_background_transfers();
        self.background_transfers.read().get(transfer_id).cloned()
    }

    pub fn audit_context_for_transfer(
        &self,
        transfer_id: &str,
    ) -> Option<oxideterm_audit::AuditContext> {
        self.audit_transfers
            .read()
            .get(transfer_id)
            .map(|transfer| transfer.context.clone())
    }

    pub fn list_background_transfers(
        &self,
        node_id: Option<&str>,
    ) -> Vec<BackgroundTransferSnapshot> {
        self.cleanup_background_transfers();
        let mut snapshots: Vec<_> = self
            .background_transfers
            .read()
            .values()
            .filter(|snapshot| node_id.is_none_or(|id| snapshot.node_id == id))
            .cloned()
            .collect();
        snapshots.sort_by_key(|snapshot| snapshot.start_time);
        snapshots
    }

    pub async fn wait_background_transfer_finished(
        &self,
        transfer_id: &str,
    ) -> Option<BackgroundTransferSnapshot> {
        loop {
            let notified = self.background_notify.notified();
            match self.get_background_transfer(transfer_id) {
                Some(snapshot) if snapshot.state.is_finished() => return Some(snapshot),
                Some(_) => notified.await,
                None => return None,
            }
        }
    }

    pub fn cancel(&self, transfer_id: &str) -> bool {
        if let Some(control) = self.get_control(transfer_id) {
            self.audit_control_request(
                transfer_id,
                "file_transfer_cancel",
                oxideterm_audit::AuditOutcome::CancelRequested,
            );
            control.cancel();
            true
        } else {
            false
        }
    }

    pub fn pause(&self, transfer_id: &str) -> bool {
        if let Some(control) = self.get_control(transfer_id) {
            self.audit_control_request(
                transfer_id,
                "file_transfer_pause",
                oxideterm_audit::AuditOutcome::Sent,
            );
            control.pause();
            if let Some(snapshot) = self.background_transfers.write().get_mut(transfer_id)
                && !snapshot.state.is_finished()
            {
                snapshot.state = BackgroundTransferState::Paused;
                snapshot.backend_speed = Some(0);
                self.background_state_changes.send_replace(());
                self.background_notify.notify_waiters();
            }
            true
        } else {
            false
        }
    }

    pub fn resume(&self, transfer_id: &str) -> bool {
        if let Some(control) = self.get_control(transfer_id) {
            self.audit_control_request(
                transfer_id,
                "file_transfer_resume",
                oxideterm_audit::AuditOutcome::Sent,
            );
            control.resume();
            if let Some(snapshot) = self.background_transfers.write().get_mut(transfer_id)
                && snapshot.state == BackgroundTransferState::Paused
            {
                snapshot.state = BackgroundTransferState::Pending;
                self.background_state_changes.send_replace(());
                self.background_notify.notify_waiters();
            }
            true
        } else {
            false
        }
    }

    fn audit_control_request(
        &self,
        transfer_id: &str,
        action: &str,
        outcome: oxideterm_audit::AuditOutcome,
    ) {
        let context = self
            .audit_transfers
            .read()
            .get(transfer_id)
            .map(|transfer| transfer.context.clone());
        if let Some(context) = context {
            context
                .operation(oxideterm_audit::AuditCategory::File, action, None)
                .finish(outcome, oxideterm_audit::AuditEvidence::Request, None, None);
        }
    }

    pub fn interrupt(&self, transfer_id: &str, reason: impl Into<String>) -> bool {
        let reason = reason.into();
        // This is distinct from cancel: reconnect wants the running worker to
        // stop using the broken SSH channel while leaving progress resumable.
        let had_control = if let Some(control) = self.get_control(transfer_id) {
            control.interrupt(reason.clone());
            true
        } else {
            false
        };
        if let Some(snapshot) = self.background_transfers.write().get_mut(transfer_id)
            && !snapshot.state.is_finished()
        {
            snapshot.state = BackgroundTransferState::Error;
            snapshot.error = Some(reason);
            snapshot.backend_speed = Some(0);
            snapshot.end_time = Some(now_ms());
            self.background_state_changes.send_replace(());
            self.background_notify.notify_waiters();
            return true;
        }
        had_control
    }

    pub fn cancel_all(&self) {
        for registered in self.controls.read().values() {
            registered.control.cancel();
        }
    }

    /// Cancels session-owned transfers once and waits only for the supplied grace period.
    pub async fn shutdown_session_transfers(
        &self,
        grace_period: Duration,
    ) -> SftpTransferShutdownReport {
        if self
            .shutdown_state
            .compare_exchange(
                TRANSFER_MANAGER_RUNNING,
                TRANSFER_MANAGER_SHUTTING_DOWN,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            let remaining_transfers = self.registered_count();
            return SftpTransferShutdownReport {
                started: false,
                drained: remaining_transfers == 0,
                cancelled_transfers: 0,
                remaining_transfers,
            };
        }

        let controls = self
            .controls
            .read()
            .values()
            .map(|registered| registered.control.clone())
            .collect::<Vec<_>>();
        for control in &controls {
            control.cancel();
        }

        {
            let shutdown_time = now_ms();
            let mut transfers = self.background_transfers.write();
            for snapshot in transfers.values_mut() {
                if !snapshot.state.is_finished() {
                    // Session exit is an explicit cancellation, not a resumable transport error.
                    snapshot.state = BackgroundTransferState::Cancelled;
                    snapshot.backend_speed = Some(0);
                    snapshot.error = None;
                    snapshot.end_time = Some(shutdown_time);
                }
            }
        }
        self.background_notify.notify_waiters();

        self.background_state_changes.send_replace(());
        let drained = tokio::time::timeout(grace_period, async {
            loop {
                let notified = self.shutdown_notify.notified();
                if self.registered_count() == 0 {
                    break;
                }
                notified.await;
            }
        })
        .await
        .is_ok();
        let remaining_transfers = self.registered_count();
        self.shutdown_state
            .store(TRANSFER_MANAGER_STOPPED, Ordering::Release);
        self.shutdown_notify.notify_waiters();

        SftpTransferShutdownReport {
            started: true,
            drained,
            cancelled_transfers: controls.len(),
            remaining_transfers,
        }
    }

    pub async fn check_browser_transfer_start(
        &self,
        transfer_id: &str,
        store: &dyn ProgressStore,
    ) -> Result<(), SftpError> {
        let status = self.check_control(transfer_id).await;
        if matches!(status, Err(SftpError::TransferCancelled)) {
            // Explicit cancellation removes restart progress; shutdown and disconnect preserve it.
            let _ = store.delete(transfer_id).await;
        }
        status
    }

    fn cancellation_error(&self) -> SftpError {
        // Only explicit cancellation may discard resumable progress.
        if self.shutdown_state.load(Ordering::Acquire) != TRANSFER_MANAGER_RUNNING {
            SftpError::TransferShutdown
        } else {
            SftpError::TransferCancelled
        }
    }

    async fn wait_for_stop(&self, control: &SftpTransferControl) -> SftpError {
        let mut cancel = control.cancel_rx.clone();
        let mut interrupt = control.interrupt_rx.clone();
        tokio::select! {
            biased;
            _ = cancel.wait_for(|cancelled| *cancelled) => self.cancellation_error(),
            reason = interrupt.wait_for(Option::is_some) => {
                // The control owns both senders for the lifetime of this wait.
                let message = reason.expect("live control").clone().expect("interrupt reason");
                SftpError::TransferInterrupted(message)
            }
        }
    }

    pub async fn check_control(&self, transfer_id: &str) -> Result<(), SftpError> {
        let Some(control) = self.get_control(transfer_id) else {
            return Ok(());
        };
        if control.is_cancelled() {
            return Err(self.cancellation_error());
        }
        if let Some(reason) = control.interrupt_reason() {
            return Err(SftpError::TransferInterrupted(reason));
        }
        if control.is_paused() {
            let mut pause = control.subscribe_pause();
            tokio::select! {
                biased;
                error = self.wait_for_stop(&control) => return Err(error),
                _ = pause.wait_for(|paused| !*paused) => {}
            }
        }
        Ok(())
    }

    pub async fn acquire_permit(&self) -> SftpTransferPermit {
        loop {
            let notified = self.availability_notify.notified();
            if self.active_count() < self.max_concurrent() {
                break;
            }
            notified.await;
        }

        let permit = self
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .expect("SFTP transfer semaphore should stay open for app lifetime");
        self.active_count.fetch_add(1, Ordering::AcqRel);
        SftpTransferPermit {
            _permit: permit,
            active_count: self.active_count.clone(),
            availability_notify: self.availability_notify.clone(),
        }
    }
}

impl Default for SftpTransferManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct TestKeys;

    impl oxideterm_audit::AuditKeyProvider for TestKeys {
        fn load(
            &self,
            _: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(zeroize::Zeroizing::new(vec![7; 32]))
        }

        fn create(
            &self,
            id: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    #[tokio::test]
    async fn nested_registration_preserves_queued_cancellation() {
        let manager = SftpTransferManager::new();
        let queued = manager.register_for_node("tx-1", "node-a");
        assert!(
            manager
                .try_register_browser_transfer("tx-1", "node-b".into())
                .is_none()
        );
        manager.remember_recovery_owner("tx-1", "node-a", "shared");
        manager.finish_recovery_owner("tx-1", true);
        assert!(manager.owns_recovery("tx-1", "node-a", "shared"));
        assert!(!manager.owns_recovery("tx-1", "node-b", "shared"));
        assert!(!manager.owns_recovery("tx-1", "node-a", "other"));
        queued.cancel();
        let nested = manager.register("tx-1");

        assert!(Arc::ptr_eq(&queued, &nested));
        assert!(matches!(
            manager.check_control("tx-1").await,
            Err(SftpError::TransferCancelled)
        ));

        let mut io = TransferIo::new(Some(&manager), "tx-1");
        assert!(matches!(
            io.wait(async { 42 }).await,
            Err(SftpError::TransferCancelled)
        ));

        manager.unregister("tx-1");
        assert!(manager.get_control("tx-1").is_some());
        manager.unregister("tx-1");
        assert!(manager.get_control("tx-1").is_none());
    }

    #[tokio::test]
    async fn node_interrupt_reaches_background_only_transfers() {
        let manager = SftpTransferManager::new();
        manager.register_for_node("tx-a-1", "node-a");
        manager.register_for_node("tx-a-2", "node-a");
        manager.register_for_node("tx-b-1", "node-b");

        let mut io = TransferIo::new(Some(&manager), "tx-a-1");
        let mut stalled = std::pin::pin!(io.wait(std::future::pending::<()>()));
        assert!(futures_util::poll!(&mut stalled).is_pending());
        assert_eq!(
            manager.interrupt_node("node-a", "Jump host disconnected"),
            vec!["tx-a-1".to_string(), "tx-a-2".to_string()]
        );
        assert!(matches!(
            tokio::time::timeout(Duration::from_secs(1), stalled).await,
            Ok(Err(SftpError::TransferInterrupted(ref message))) if message == "Jump host disconnected"
        ));
        for transfer_id in ["tx-a-1", "tx-a-2"] {
            assert!(matches!(
                manager.check_control(transfer_id).await,
                Err(SftpError::TransferInterrupted(ref message))
                    if message == "Jump host disconnected"
            ));
        }
        assert!(manager.check_control("tx-b-1").await.is_ok());
    }

    #[tokio::test]
    async fn tar_capabilities_cache_negative_results_per_connection_generation() {
        let manager = SftpTransferManager::new();
        let probe_count = Arc::new(AtomicUsize::new(0));

        for _ in 0..2 {
            let probe_count = probe_count.clone();
            let capabilities = manager
                .cached_tar_capabilities("connection-generation-a", move || async move {
                    probe_count.fetch_add(1, Ordering::SeqCst);
                    TarCapabilities::unsupported()
                })
                .await;
            assert_eq!(capabilities, TarCapabilities::unsupported());
        }

        let probe_count_for_reconnect = probe_count.clone();
        let reconnected = manager
            .cached_tar_capabilities("connection-generation-b", move || async move {
                probe_count_for_reconnect.fetch_add(1, Ordering::SeqCst);
                TarCapabilities {
                    supports_tar: true,
                    compression: crate::TarCompression::Zstd,
                }
            })
            .await;

        assert!(reconnected.supports_tar);
        assert_eq!(reconnected.compression, crate::TarCompression::Zstd);
        assert_eq!(probe_count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn scp_capabilities_cache_negative_results_per_connection_generation() {
        let manager = SftpTransferManager::new();
        let probe_count = Arc::new(AtomicUsize::new(0));

        for _ in 0..2 {
            let probe_count = probe_count.clone();
            let capabilities = manager
                .cached_scp_capabilities("connection-generation-a", move || async move {
                    probe_count.fetch_add(1, Ordering::SeqCst);
                    ScpCapabilities::unsupported()
                })
                .await;
            assert_eq!(capabilities, ScpCapabilities::unsupported());
        }

        let probe_count_for_reconnect = probe_count.clone();
        let reconnected = manager
            .cached_scp_capabilities("connection-generation-b", move || async move {
                probe_count_for_reconnect.fetch_add(1, Ordering::SeqCst);
                ScpCapabilities {
                    supports_scp: true,
                    supports_recursive: true,
                }
            })
            .await;

        assert!(reconnected.supports_scp);
        assert!(reconnected.supports_recursive);
        assert_eq!(probe_count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn acquire_permit_unblocks_when_limit_increases() {
        let manager = Arc::new(SftpTransferManager::new());
        manager.set_max_concurrent(1);

        let first = manager.acquire_permit().await;
        let blocked_manager = manager.clone();
        let blocked = tokio::spawn(async move { blocked_manager.acquire_permit().await });
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert!(!blocked.is_finished());

        manager.set_max_concurrent(2);
        let second = tokio::time::timeout(Duration::from_millis(300), blocked)
            .await
            .expect("permit waiter should wake after limit increase")
            .expect("permit task should complete");
        drop(first);
        drop(second);
    }

    fn make_background_snapshot(id: &str, node_id: &str) -> BackgroundTransferSnapshot {
        BackgroundTransferSnapshot::new(
            id.to_string(),
            node_id.to_string(),
            "project/".to_string(),
            "/local/project".to_string(),
            "/remote/project".to_string(),
            BackgroundTransferDirection::Upload,
            BackgroundTransferKind::Directory,
            TransferStrategy::DirectoryTar,
            0,
            0,
        )
    }

    #[tokio::test]
    async fn background_state_observer_tracks_lifecycle_without_byte_progress_wakeups() {
        async fn expect_state(
            manager: &SftpTransferManager,
            changes: &mut watch::Receiver<()>,
            expected: BackgroundTransferState,
        ) {
            tokio::time::timeout(Duration::from_millis(300), changes.changed())
                .await
                .expect("state change should wake the observer")
                .expect("manager remains live");
            assert_eq!(
                manager.get_background_transfer("tx-1").unwrap().state,
                expected
            );
        }

        let manager = SftpTransferManager::new();
        let mut changes = manager.subscribe_background_state_changes();
        manager.register("tx-1");
        manager.register_background_transfer(make_background_snapshot("tx-1", "node-a"), None);
        expect_state(&manager, &mut changes, BackgroundTransferState::Pending).await;
        manager.mark_background_transfer_active("tx-1");
        expect_state(&manager, &mut changes, BackgroundTransferState::Active).await;

        manager.update_background_transfer_progress("tx-1", 10, 100, 5);
        manager.update_background_transfer_progress("tx-1", 20, 100, 8);
        manager.mark_background_transfer_active("tx-1");
        assert!(
            !changes.has_changed().unwrap(),
            "byte updates must not repaint the titlebar"
        );
        assert_eq!(
            manager.get_background_transfer("tx-1").unwrap().transferred,
            20
        );

        manager.pause("tx-1");
        expect_state(&manager, &mut changes, BackgroundTransferState::Paused).await;
        manager.resume("tx-1");
        expect_state(&manager, &mut changes, BackgroundTransferState::Pending).await;
        manager.finish_background_transfer("tx-1", BackgroundTransferState::Completed, None, None);
        expect_state(&manager, &mut changes, BackgroundTransferState::Completed).await;
    }

    #[tokio::test]
    async fn interrupted_transfer_exits_and_records_background_error() {
        let manager = SftpTransferManager::new();
        manager.register("tx-1");
        manager.register_background_transfer(make_background_snapshot("tx-1", "node-a"), None);
        manager.mark_background_transfer_active("tx-1");

        let changes = manager.subscribe_background_state_changes();
        assert!(manager.interrupt("tx-1", "Connection lost"));
        assert!(changes.has_changed().unwrap());

        let error = manager
            .check_control("tx-1")
            .await
            .expect_err("interrupted transfer should exit the worker loop");
        assert!(matches!(
            error,
            SftpError::TransferInterrupted(message) if message == "Connection lost"
        ));
        let snapshot = manager.get_background_transfer("tx-1").unwrap();
        assert_eq!(snapshot.state, BackgroundTransferState::Error);
        assert_eq!(snapshot.error.as_deref(), Some("Connection lost"));
        assert_eq!(snapshot.backend_speed, Some(0));
    }

    #[test]
    fn transfer_control_and_retry_keep_attempt_history() {
        use oxideterm_audit::{
            AuditCategory, AuditContext, AuditOutcome, AuditQuery, AuditService, AuditSource,
            AuditStore,
        };

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("audit.db");
        oxideterm_audit::AuditStore::open(&path, &TestKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service = AuditService::with_key_provider(path.clone(), TestKeys).unwrap();
        let mut context = AuditContext::new(service.client(), AuditSource::User);
        context.session_id = Some("logical-session".into());
        context.connection_id = Some(zeroize::Zeroizing::new("connection-one".into()));
        let manager = SftpTransferManager::new();
        manager.register_for_node("tx-1", "node-a");
        let mut snapshot = make_background_snapshot("tx-1", "node-a");
        snapshot.kind = BackgroundTransferKind::Directory;
        manager.register_background_transfer(snapshot, Some(&context));
        manager.mark_background_transfer_active("tx-1");
        manager.update_background_transfer_strategy("tx-1", TransferStrategy::DirectoryTar);
        manager.record_background_transfer_stream_bytes("tx-1", 9);
        assert!(manager.pause("tx-1"));
        let paused = manager.get_background_transfer("tx-1").unwrap();
        assert_eq!(paused.state, BackgroundTransferState::Paused);
        assert_eq!(paused.backend_speed, Some(0));
        assert!(manager.resume("tx-1"));
        assert_eq!(
            manager.get_background_transfer("tx-1").unwrap().state,
            BackgroundTransferState::Pending
        );
        assert!(manager.cancel("tx-1"));
        manager.update_background_transfer_progress("tx-1", 12, 20, 0);
        let finished = manager
            .finish_background_transfer("tx-1", BackgroundTransferState::Completed, None, Some(1))
            .unwrap();
        assert_eq!(finished.transferred, 12);
        assert_eq!(finished.item_count, Some(1));
        manager.unregister("tx-1");
        manager.register_for_node("tx-1", "node-a");
        let mut retry = make_background_snapshot("tx-1", "node-a");
        retry.kind = BackgroundTransferKind::Directory;
        manager.register_background_transfer(retry, Some(&context));
        manager.finish_background_transfer(
            "tx-1",
            BackgroundTransferState::Error,
            Some("protocol error".into()),
            None,
        );
        drop(manager);
        drop(service);

        let store = AuditStore::open(&path, &TestKeys).unwrap();
        let records = store
            .query(&AuditQuery {
                category: Some(AuditCategory::File),
                limit: 32,
                ..Default::default()
            })
            .unwrap()
            .records;
        let operations = records
            .iter()
            .filter_map(|record| record.details.operation.as_ref())
            .collect::<Vec<_>>();
        let first = operations
            .iter()
            .find(|operation| {
                operation.action == "file_transfer" && operation.outcome == AuditOutcome::Succeeded
            })
            .unwrap();
        let second = operations
            .iter()
            .find(|operation| {
                operation.action == "file_transfer" && operation.outcome == AuditOutcome::Failed
            })
            .unwrap();
        assert_eq!(first.session_id.as_deref(), Some("logical-session"));
        assert_eq!(first.bytes, Some(12));
        assert!(records.iter().any(|record| {
            record
                .details
                .detail
                .as_deref()
                .is_some_and(|detail| detail.contains(&format!("retry_of={}", first.id)))
        }));
        assert!(records.iter().any(|record| {
            record
                .details
                .operation
                .as_ref()
                .is_some_and(|operation| operation.id == first.id)
                && record.details.detail.as_deref().is_some_and(|detail| {
                    detail.contains("stream_bytes=9")
                        && detail.contains("per_file=unavailable:archive_stream")
                })
        }));
        for action in [
            "file_transfer_pause",
            "file_transfer_resume",
            "file_transfer_cancel",
        ] {
            let operation = operations
                .iter()
                .find(|operation| operation.action == action)
                .unwrap();
            assert_eq!(operation.parent_id.as_deref(), Some(first.id.as_str()));
        }
        assert_ne!(first.id, second.id);
    }

    #[tokio::test]
    async fn session_shutdown_cancels_once_and_terminalizes_background_progress() {
        let manager = Arc::new(SftpTransferManager::new());
        let control = manager.register_for_node("tx-1", "node-a");
        manager.register_background_transfer(make_background_snapshot("tx-1", "node-a"), None);
        manager.mark_background_transfer_active("tx-1");
        let changes = manager.subscribe_background_state_changes();

        let unregistering_manager = manager.clone();
        let mut cancellation = control.subscribe_cancellation();
        let worker = tokio::spawn(async move {
            cancellation
                .changed()
                .await
                .expect("shutdown should deliver cancellation");
            unregistering_manager.unregister("tx-1");
        });

        let first = manager
            .shutdown_session_transfers(Duration::from_millis(300))
            .await;
        worker.await.expect("worker should unregister cleanly");
        assert!(changes.has_changed().unwrap());
        let second = manager
            .shutdown_session_transfers(Duration::from_millis(300))
            .await;

        assert_eq!(
            first,
            SftpTransferShutdownReport {
                started: true,
                drained: true,
                cancelled_transfers: 1,
                remaining_transfers: 0,
            }
        );
        assert_eq!(
            second,
            SftpTransferShutdownReport {
                started: false,
                drained: true,
                cancelled_transfers: 0,
                remaining_transfers: 0,
            }
        );
        let snapshot = manager.get_background_transfer("tx-1").unwrap();
        assert_eq!(snapshot.state, BackgroundTransferState::Cancelled);
        assert_eq!(snapshot.backend_speed, Some(0));
        assert!(snapshot.end_time.is_some());

        let late_control = manager.register("tx-late");
        manager.register_background_transfer(make_background_snapshot("tx-late", "node-a"), None);
        assert!(late_control.is_cancelled());
        assert_eq!(
            manager
                .get_background_transfer("tx-late")
                .expect("late progress should remain inspectable")
                .state,
            BackgroundTransferState::Cancelled
        );
        manager.unregister("tx-late");
    }

    #[tokio::test]
    async fn session_shutdown_interrupts_resumable_workers_instead_of_user_cancelling_them() {
        let manager = Arc::new(SftpTransferManager::new());
        let control = manager.register("tx-resumable");
        let shutdown_manager = manager.clone();
        let shutdown = tokio::spawn(async move {
            shutdown_manager
                .shutdown_session_transfers(Duration::from_millis(300))
                .await
        });
        let mut cancellation = control.subscribe_cancellation();
        cancellation
            .changed()
            .await
            .expect("shutdown should signal the worker");

        let error = manager
            .check_control("tx-resumable")
            .await
            .expect_err("shutdown should preserve resumable state");
        assert!(matches!(error, SftpError::TransferShutdown));
        manager.unregister("tx-resumable");
        let report = shutdown.await.expect("join shutdown");
        assert!(report.drained);
    }

    #[tokio::test]
    async fn session_shutdown_is_bounded_when_a_worker_does_not_unregister() {
        let manager = SftpTransferManager::new();
        let control = manager.register("tx-1");

        let report = manager
            .shutdown_session_transfers(Duration::from_millis(10))
            .await;

        assert!(control.is_cancelled());
        assert!(report.started);
        assert!(!report.drained);
        assert_eq!(report.remaining_transfers, 1);
        manager.unregister("tx-1");
    }
}
