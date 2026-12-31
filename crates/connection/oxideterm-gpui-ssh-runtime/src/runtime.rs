// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! One entity owns the worker mailboxes, timer generations and cancellation
//! handles. Each submodule implements one phase on that same entity.

use gpui::{Context, Task, Timer};
use oxideterm_connections::SaveConnectionWithSftpPolicy;
use oxideterm_forwarding::service::ForwardRestoreReader;
use oxideterm_gpui_connections::{
    form_state::TerminalLaunchOrigin,
    launch::{AuthReceipt, NativeSshPromptHandler, SshConnectionWorkerResult},
};
use oxideterm_gpui_settings_view::remote_shell as settings;
use oxideterm_gpui_terminal::SharedTerminalSession;
use oxideterm_settings::RemoteShellIntegrationMode;
use oxideterm_sftp::ProgressStore;
use oxideterm_ssh::{
    ConnectionConsumer, ConnectionConsumerLease, ConnectionProgressReporter, ConnectionState,
    ConnectionTraceEvent, ConnectionTraceMode, ConnectionTracePlan, ConnectionTraceStage,
    ConnectionTraceState, ConnectionTraceStatus, MAX_RETAINED_RECONNECT_JOBS, ManagedKeyResolver,
    NodeEventReceiver, NodeEventSubscription, NodeId, NodeReadiness, NodeRouter, NodeStateEvent,
    PhaseResult, ProbeConnectionStatus, ReconnectForwardRestorePlan, ReconnectForwardRuleSnapshot,
    ReconnectIdeSnapshot, ReconnectJob, ReconnectNodeConnectionSnapshot,
    ReconnectNodeTerminalSnapshot, ReconnectNodeTransferSnapshot, ReconnectOrchestratorStore,
    ReconnectPhase, ReconnectProgress, ReconnectSnapshot, ReconnectTiming, SshConfig,
    SshConnectionRegistry, SshTransportClient, TerminalEndpoint,
};
use oxideterm_terminal::{RemoteShellIntegrationStatus, TerminalLifecycle};
use oxideterm_workspace::{TerminalSessionId, delivery};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

mod chains;
mod consumers;
mod grace;
mod probes;
mod recovery;
mod reducer;
mod scheduler;
mod shell;
pub mod terminal_open;
#[cfg(test)]
mod tests;
mod transport;

const ACTIVE_PROBE_START_DELAY: Duration = Duration::from_millis(530);
const IMMEDIATE_ACTIVE_PROBE_COOLDOWN: Duration = Duration::from_secs(2);
const RECONNECT_DEBOUNCE_DELAY: Duration = Duration::from_millis(500);
const RECONNECT_PARALLELISM: usize = 4;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum WorkspaceRuntimeEvent {
    EffectsReady,
    LatencyUpdated,
}

#[derive(Debug)]
pub enum WorkspaceRuntimeEffect {
    NetworkSettled,
    Reconnect(ReconnectRuntimeEffect),
    Node(NodeRuntimeEffect),
    OpenReadySshTerminals {
        requests: Vec<PendingSshTerminalOpen>,
        handoffs: Vec<ConnectionConsumerLease>,
    },
    StartReconnectRoot {
        node_id: NodeId,
    },
    ContinueConnectionChain {
        node_id: NodeId,
    },
    ContinueReconnectCascade {
        generation: u64,
    },
    ResumeReconnectAfterChain {
        node_id: NodeId,
        job_id: String,
    },
    StartReconnectPipeline {
        node_id: NodeId,
    },
    RetryNodeConnect {
        node_id: NodeId,
        job_id: String,
        attempt: u32,
        max_attempts: u32,
    },
    ReconnectRecoveredBeforeRetry {
        node_id: NodeId,
        job_id: String,
    },
    ReconnectJobCleaned,
    ConnectionTrace(ConnectionTraceEvent),
    ActiveConnectionsChanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorkspaceRuntimeLifecycle {
    Running,
    ShuttingDown,
    Stopped,
}

#[derive(Debug)]
pub struct PendingSshTerminalOpen {
    pub origin: TerminalLaunchOrigin,
    pub node_id: NodeId,
    pub reconnect_session_id: Option<TerminalSessionId>,
    pub post_connect_command: Option<String>,
    pub mark_used_connection_id: Option<String>,
    pub save_after_open: Option<SaveConnectionWithSftpPolicy>,
    pub cleanup_node_id: Option<NodeId>,
    pub title: String,
    pub open_sftp_on_connect: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueueSshTerminalOpenOutcome {
    Queued,
    Coalesced,
    Ready,
    WorkspaceShuttingDown,
}

#[derive(Debug)]
pub enum ReconnectRuntimeEffect {
    NodeConnected {
        node_id: NodeId,
        connection: ConnectionConsumerLease,
        auth_receipt: Option<AuthReceipt>,
        reconnecting: bool,
    },
    NodeConnectFailed {
        node_id: NodeId,
        error: String,
        action: ReconnectFailureAction,
    },
    GraceRecovered {
        node_id: NodeId,
        connection_id: String,
        recovered_connections: Vec<(NodeId, String)>,
    },
    GraceExpired {
        node_id: NodeId,
        detail: String,
    },
    SftpTransfersSnapshotted {
        node_id: NodeId,
        entered_grace_period: bool,
    },
    RemoteShellIntegrationGateFinished {
        notice: Option<settings::RemoteShellIntegrationNotice>,
    },
    RemoteShellIntegrationMaintenanceFinished {
        notice: settings::RemoteShellIntegrationNotice,
    },
}

impl ReconnectRuntimeEffect {
    pub fn reconnect_node(&self) -> Option<&NodeId> {
        match self {
            Self::NodeConnected {
                node_id,
                reconnecting: true,
                ..
            }
            | Self::NodeConnectFailed {
                node_id,
                action:
                    ReconnectFailureAction::Retry { .. } | ReconnectFailureAction::FinishReconnect,
                ..
            }
            | Self::GraceRecovered { node_id, .. }
            | Self::GraceExpired { node_id, .. }
            | Self::SftpTransfersSnapshotted { node_id, .. } => Some(node_id),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum ReconnectFailureAction {
    InitialConnect,
    Retry {
        attempt: u32,
        max_attempts: u32,
        delay: Duration,
        job_id: String,
    },
    FinishReconnect,
}

#[derive(Debug)]
pub enum NodeRuntimeEffect {
    CommandChannelChanged {
        connection_id: String,
    },
    RemoteEnvironmentReady {
        connection_id: String,
    },
    ConnectionStatusChanged {
        node_id: NodeId,
        connection_id: String,
        status: String,
        state: NodeReadiness,
        reason: String,
        affected_children: Vec<String>,
    },
    IdleRetired {
        node_id: NodeId,
        connection_id: String,
        reason: String,
    },
    ConnectionStateChanged {
        node_id: String,
        state: NodeReadiness,
        reason: String,
    },
    SftpReady {
        node_id: String,
        ready: bool,
        cwd: Option<String>,
    },
    SharedSftpSessionChanged {
        node_id: String,
        connection_id: String,
        session_generation: Option<u64>,
        ready: bool,
    },
    TerminalEndpointChanged,
}

#[derive(Debug)]
pub enum ReconnectScheduleAction {
    ContinueConnectionChain {
        node_id: NodeId,
    },
    StartReconnectPipeline {
        node_id: NodeId,
        expected_connection_id: Option<String>,
    },
    RetryNodeConnect {
        node_id: NodeId,
        job_id: String,
    },
    CleanupReconnectJob {
        node_id: NodeId,
        started_at: SystemTime,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconnectPipelineClaim {
    Acquired,
    Requeued,
}

#[derive(Debug)]
pub enum NodeTransportStartError {
    MissingRuntime,
    Route(String),
}

pub enum ReconnectPostTerminalAction {
    RestoreForwards,
    ResumeTransfers,
}

pub enum ReconnectPhaseOutcome {
    Failed,
    Continue,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct NodeTransportAttemptId(u64);

#[derive(Debug)]
struct NodeTransportAttempt {
    auth_receipt: Option<AuthReceipt>,
    progress: Option<tokio::sync::watch::Sender<oxideterm_ssh::ConnectionChainProgress>>,
    observer_cleanup: Option<Task<()>>,
    discovery_restore: Option<ReconnectSnapshot>,
    interactive_proxy_step: bool,
    id: NodeTransportAttemptId,
    connection_id: String,
    abort_handle: tokio::task::AbortHandle,
}

pub struct ReconnectGraceProbeRequest {
    pub node_id: NodeId,
    pub connection_id: String,
    pub old_connections_by_node: Vec<ReconnectNodeConnectionSnapshot>,
    pub old_connection_count: usize,
    pub progress_store: Arc<dyn ProgressStore>,
    pub transfers: Arc<oxideterm_sftp::SftpTransferManager>,
    pub job_id: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconnectTransferResumeCompletion {
    pub node_id: NodeId,
    pub resumed: u32,
}

struct ScheduledReconnectTask {
    node_id: NodeId,
    retry: bool,
    task: Task<()>,
}

#[derive(Debug)]
pub struct ConnectionChainStep {
    pub node_id: NodeId,
    pub trace_plan: Arc<ConnectionTracePlan>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionChainAdvance {
    Ignored,
    Continue,
    Complete,
}

#[derive(Debug)]
struct ConnectionChainRun {
    observer_cleanup: Option<Task<()>>,
    next_index: usize,
    parent_handoff: Option<ConnectionConsumerLease>,
    trace_plan: Arc<ConnectionTracePlan>,
    progress: Option<tokio::sync::watch::Sender<oxideterm_ssh::ConnectionChainProgress>>,
    waiting_reconnect: HashMap<NodeId, String>,
}

struct QueuedCascadeNode {
    recovery: Option<(ReconnectSnapshot, Option<Arc<ForwardRestoreReader>>)>,
    root: NodeId,
    node_id: NodeId,
    parent_id: Option<NodeId>,
    // The child may wait behind its siblings after the reconnected jump host loses its UI owner.
    parent_handoff: Option<ConnectionConsumerLease>,
}

struct NetworkWatch {
    pending: Arc<AtomicBool>,
    _subscription: oxideterm_gpui_platform::network_monitor::NetworkChangeSubscription,
}

/// Owns runtime worker endpoints and reliable delivery independently from tabs.
pub struct WorkspaceRuntimeEntity {
    ssh_worker_tx: delivery::ActiveDeliverySender<SshConnectionWorkerResult>,
    reconnect_worker_tx: delivery::ActiveDeliverySender<ReconnectWorkerResult>,
    reconnect_worker_rx: std::sync::mpsc::Receiver<ReconnectWorkerResult>,
    active_probe_tx: delivery::ActiveDeliverySender<usize>,
    active_probe_rx: std::sync::mpsc::Receiver<usize>,
    _node_event_subscription: NodeEventSubscription,
    node_event_rx: NodeEventReceiver,
    runtime_effects: VecDeque<WorkspaceRuntimeEffect>,
    runtime_effect_delivery_pending: bool,
    lifecycle: WorkspaceRuntimeLifecycle,
    terminal_ssh_nodes: HashMap<TerminalSessionId, NodeId>,
    terminal_endpoint_sessions: HashMap<TerminalSessionId, SharedTerminalSession>,
    pending_ssh_terminal_opens:
        HashMap<NodeId, indexmap::IndexMap<Option<TerminalSessionId>, PendingSshTerminalOpen>>,
    sessions_by_node: HashMap<NodeId, std::collections::BTreeSet<u64>>,
    node_transport_attempts: HashMap<NodeId, NodeTransportAttempt>,
    discovery_preparations:
        HashMap<NodeId, (std::sync::Weak<()>, tokio_util::sync::CancellationToken)>,
    next_node_transport_attempt_id: u64,
    node_event_generations: HashMap<NodeId, u64>,
    node_router: NodeRouter,
    reconnect_enabled: bool,
    pending_reconnect_node_ids: HashSet<NodeId>,
    reconnect_debounce_generation: u64,
    reconnect_debounce_task: Option<Task<()>>,
    reconnect_roots: HashSet<NodeId>,
    reconnect_waiters: VecDeque<NodeId>,
    reconnect_waiting_connections: HashMap<NodeId, Option<String>>,
    pending_reconnect_cascade_nodes: VecDeque<QueuedCascadeNode>,
    reconnect_cascade_in_flight: HashMap<NodeId, NodeId>,
    reconnect_cascade_generation: u64,
    reconnect_schedule_tasks: Vec<ScheduledReconnectTask>,
    // Restore bookkeeping survives page changes and is cancelled only by node lifecycle actions.
    pending_reconnect_transfer_resumes: HashMap<NodeId, HashMap<(NodeId, String), Option<u64>>>,
    recovery_tasks: HashMap<NodeId, Vec<Task<()>>>,
    resumed_controls: HashMap<NodeId, Vec<std::sync::Weak<oxideterm_sftp::SftpTransferControl>>>,
    recovery_counts: HashMap<NodeId, (u32, bool)>,
    ide_pending: HashMap<NodeId, HashMap<String, u64>>,
    reconnect_transfer_resume_successes: HashMap<NodeId, usize>,
    pending_ide_restore_transfer_counts: HashMap<NodeId, u32>,
    reconnect_forward_restore_totals: HashMap<NodeId, u32>,
    reconnect_forward_restore_tokens: HashMap<NodeId, Arc<AtomicBool>>,
    reconnect_forward_snapshot_readers: HashMap<NodeId, Arc<ForwardRestoreReader>>,
    reconnect_orchestrator: ReconnectOrchestratorStore,
    active_connection_chain: Option<ConnectionChainRun>,
    connecting_node_locks: HashSet<NodeId>,
    connection_trace_state: ConnectionTraceState,
    ssh_registry: SshConnectionRegistry,
    task_runtime: Arc<tokio::runtime::Runtime>,
    reconnect_timing: ReconnectTiming,
    ssh_active_probe_in_flight: bool,
    pending_immediate_active_probe: bool,
    active_probe_immediate_scheduled: bool,
    last_immediate_active_probe_at: Option<std::time::Instant>,
    active_probe_task: Option<tokio::task::AbortHandle>,
    active_probe_timer_generation: u64,
    active_probe_timer_task: Option<Task<()>>,
    network_epoch: tokio::sync::watch::Sender<bool>,
    network_settle: Option<Task<()>>,
    sleeping: bool,
    network_clients: bool,
    probe_cancel: tokio_util::sync::CancellationToken,
    grace_routes: HashMap<NodeId, HashMap<String, oxideterm_ssh::SshTransportIdentity>>,
    restoring_routes: HashMap<NodeId, (String, oxideterm_ssh::SshTransportIdentity)>,
    _sleep_subscription: Option<gpui::Subscription>,
    network_watch: Option<NetworkWatch>,
    _system_wake_subscription: Option<gpui::Subscription>,
    latency_monitor: oxideterm_ssh::SshLatencyMonitor,
    latency_timer: Option<Task<()>>,
    reconnect_grace_probe_tasks: HashMap<NodeId, (String, tokio::task::AbortHandle)>,
    remote_shell_integration: settings::RemoteShellIntegrationRuntimeState,
    remote_shell_gate_tasks: HashMap<NodeId, (u64, tokio::task::AbortHandle)>,
    remote_shell_maintenance_task: Option<(NodeId, u64, tokio::task::AbortHandle)>,
}

#[derive(Debug)]
enum ReconnectWorkerResult {
    NodeConnectionProgress {
        node_id: NodeId,
        stage: ConnectionTraceStage,
        attempt_id: NodeTransportAttemptId,
    },
    NodeConnected {
        node_id: NodeId,
        connection_id: String,
        attempt_id: NodeTransportAttemptId,
        job_id: Option<String>,
    },
    NodeConnectFailed {
        node_id: NodeId,
        connection_id: String,
        diagnostic: Option<std::sync::Arc<oxideterm_ssh::SshFailureDiagnostic>>,
        error: String,
        attempt_id: NodeTransportAttemptId,
        job_id: Option<String>,
    },
    GraceRecovered {
        node_id: NodeId,
        connection_id: String,
        recovered_connections: Vec<(NodeId, String)>,
        job_id: String,
    },
    GraceExpired {
        node_id: NodeId,
        connection_id: String,
        detail: String,
        job_id: String,
    },
    SftpTransfersSnapshotted {
        node_id: NodeId,
        transfers_by_node: Vec<ReconnectNodeTransferSnapshot>,
        detail: String,
        job_id: String,
    },
    RemoteShellIntegrationGateFinished {
        node_id: NodeId,
        generation: u64,
        result: std::result::Result<
            (
                RemoteShellIntegrationStatus,
                Option<oxideterm_terminal::RemoteShellIntegrationState>,
            ),
            settings::RemoteShellIntegrationFailure,
        >,
    },
    RemoteShellIntegrationMaintenanceFinished {
        action: settings::RemoteShellIntegrationAction,
        node_id: NodeId,
        generation: u64,
        result: std::result::Result<
            RemoteShellIntegrationStatus,
            settings::RemoteShellIntegrationFailure,
        >,
    },
}

impl WorkspaceRuntimeEntity {
    pub fn task_runtime(&self) -> Arc<tokio::runtime::Runtime> {
        self.task_runtime.clone()
    }

    pub fn native_ssh_prompt_handler(&self) -> Arc<NativeSshPromptHandler> {
        // Additional terminal logins use the same UI-owned prompt delivery
        // channel as the source node's initial authentication.
        Arc::new(NativeSshPromptHandler::new(self.ssh_worker_tx.clone()))
    }

    #[cfg(test)]
    fn new(
        ssh_registry: SshConnectionRegistry,
        node_router: NodeRouter,
        task_runtime: Arc<tokio::runtime::Runtime>,
        reconnect_enabled: bool,
        reconnect_timing: ReconnectTiming,
        reconnect_max_attempts: u32,
        cx: &mut Context<Self>,
    ) -> Self {
        let (ssh_worker_tx, _ssh_worker_rx) = delivery::ActiveDeliverySender::channel_with_wake(
            delivery::ActiveDeliveryWake::default(),
        );
        Self::new_with_ssh_worker_sender(
            ssh_worker_tx,
            ssh_registry,
            node_router,
            task_runtime,
            reconnect_enabled,
            reconnect_timing,
            reconnect_max_attempts,
            cx,
        )
    }

    pub fn new_with_ssh_worker_sender(
        ssh_worker_tx: delivery::ActiveDeliverySender<SshConnectionWorkerResult>,
        ssh_registry: SshConnectionRegistry,
        node_router: NodeRouter,
        task_runtime: Arc<tokio::runtime::Runtime>,
        reconnect_enabled: bool,
        reconnect_timing: ReconnectTiming,
        reconnect_max_attempts: u32,
        cx: &mut Context<Self>,
    ) -> Self {
        let runtime_wake = delivery::ActiveDeliveryWake::default();
        let (reconnect_worker_tx, reconnect_worker_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(runtime_wake.clone());
        let (active_probe_tx, active_probe_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(runtime_wake.clone());
        // Node state is a latest-value stream. Its bounded mailbox may retain
        // reliable lifecycle events beyond capacity, while the shared wake
        // lets this Entity drain every runtime source without a root waiter.
        let emitter_wake = runtime_wake;
        let (node_event_subscription, node_event_rx) = node_router
            .emitter()
            .subscribe_bounded_with_wake(256, Some(Arc::new(move || emitter_wake.mark())));
        let weak = cx.weak_entity();
        let sleep_subscription = cx.on_system_sleep(move |cx| {
            let _ = weak.update(cx, |entity, _| {
                entity.sleeping = true;
                entity.pause_network();
            });
        });
        let weak_entity = cx.weak_entity();
        let system_wake_subscription = cx.on_system_wake(move |cx| {
            let _ = weak_entity.update(cx, |entity, cx| {
                entity.sleeping = false;
                oxideterm_gpui_platform::network_monitor::rearm_network_monitor();
                entity.network_change(cx);
            });
        });
        let mut entity = Self {
            ssh_worker_tx,
            reconnect_worker_tx,
            reconnect_worker_rx,
            active_probe_tx,
            active_probe_rx,
            _node_event_subscription: node_event_subscription,
            node_event_rx,
            runtime_effects: VecDeque::new(),
            runtime_effect_delivery_pending: false,
            lifecycle: WorkspaceRuntimeLifecycle::Running,
            terminal_ssh_nodes: HashMap::new(),
            terminal_endpoint_sessions: HashMap::new(),
            pending_ssh_terminal_opens: HashMap::new(),
            sessions_by_node: HashMap::new(),
            node_transport_attempts: HashMap::new(),
            discovery_preparations: HashMap::new(),
            next_node_transport_attempt_id: 0,
            node_event_generations: HashMap::new(),
            node_router,
            reconnect_enabled,
            pending_reconnect_node_ids: HashSet::new(),
            reconnect_debounce_generation: 0,
            reconnect_debounce_task: None,
            reconnect_roots: HashSet::new(),
            reconnect_waiters: VecDeque::new(),
            reconnect_waiting_connections: HashMap::new(),
            pending_reconnect_cascade_nodes: VecDeque::new(),
            reconnect_cascade_in_flight: HashMap::new(),
            reconnect_cascade_generation: 0,
            reconnect_schedule_tasks: Vec::new(),
            pending_reconnect_transfer_resumes: HashMap::new(),
            recovery_tasks: HashMap::new(),
            resumed_controls: HashMap::new(),
            recovery_counts: HashMap::new(),
            ide_pending: HashMap::new(),
            reconnect_transfer_resume_successes: HashMap::new(),
            pending_ide_restore_transfer_counts: HashMap::new(),
            reconnect_forward_restore_totals: HashMap::new(),
            reconnect_forward_restore_tokens: HashMap::new(),
            reconnect_forward_snapshot_readers: HashMap::new(),
            reconnect_orchestrator: ReconnectOrchestratorStore::new(
                reconnect_timing,
                reconnect_max_attempts,
            ),
            active_connection_chain: None,
            connecting_node_locks: HashSet::new(),
            connection_trace_state: ConnectionTraceState::default(),
            ssh_registry,
            task_runtime,
            reconnect_timing,
            ssh_active_probe_in_flight: false,
            pending_immediate_active_probe: false,
            active_probe_immediate_scheduled: false,
            last_immediate_active_probe_at: None,
            active_probe_task: None,
            active_probe_timer_generation: 0,
            active_probe_timer_task: None,
            network_epoch: tokio::sync::watch::channel(true).0,
            sleeping: false,
            network_clients: false,
            network_settle: None,
            probe_cancel: Default::default(),
            grace_routes: HashMap::new(),
            restoring_routes: HashMap::new(),
            _sleep_subscription: Some(sleep_subscription),
            network_watch: None,
            _system_wake_subscription: Some(system_wake_subscription),
            latency_monitor: oxideterm_ssh::SshLatencyMonitor::default(),
            latency_timer: None,
            reconnect_grace_probe_tasks: HashMap::new(),
            remote_shell_integration: settings::RemoteShellIntegrationRuntimeState::default(),
            remote_shell_gate_tasks: HashMap::new(),
            remote_shell_maintenance_task: None,
        };
        entity.schedule_worker_delivery(cx);
        entity.sync_background_timers(cx);
        entity
    }

    pub fn configure_reconnect(
        &mut self,
        reconnect_enabled: bool,
        reconnect_timing: ReconnectTiming,
        reconnect_max_attempts: u32,
        cx: &mut Context<Self>,
    ) {
        self.reconnect_enabled = reconnect_enabled;
        if !reconnect_enabled {
            let waiting = self.active_reconnect_node_ids();
            self.clear_reconnect_queue();
            for node in waiting {
                if !self.node_has_in_flight_connection(&node)
                    && self.recovery_job(&node).is_some_and(|job| {
                        matches!(
                            job.status,
                            ReconnectPhase::Queued
                                | ReconnectPhase::Snapshot
                                | ReconnectPhase::GracePeriod
                                | ReconnectPhase::SshConnect
                        )
                    })
                {
                    self.cancel_reconnect_grace_probe(&node);
                    self.clear_reconnect_restore_state(&node);
                    self.reconnect_orchestrator.cancel(&node.0);
                    self.release_reconnect_pipeline(&node, cx);
                }
            }
        }
        self.reconnect_orchestrator
            .configure(reconnect_timing, reconnect_max_attempts);
        self.reconnect_timing = reconnect_timing;
        if self.sync_network_watch() {
            self.schedule_active_probe_after(ACTIVE_PROBE_START_DELAY, cx);
        }
    }
    pub fn accepts_launches(&self) -> bool {
        self.lifecycle == WorkspaceRuntimeLifecycle::Running
    }

    pub fn begin_shutdown(&mut self) {
        if self.lifecycle != WorkspaceRuntimeLifecycle::Running {
            return;
        }
        self.lifecycle = WorkspaceRuntimeLifecycle::ShuttingDown;
        self.latency_timer = None;
        self.latency_monitor.clear();

        // Stop producers and invalidate deferred transitions before touching
        // any node or registry owner they could otherwise reacquire.
        for (_, (_, token)) in self.discovery_preparations.drain() {
            token.cancel();
        }
        self.shutdown_node_transport_attempts();
        for (_, (_, abort_handle)) in self.remote_shell_gate_tasks.drain() {
            abort_handle.abort();
        }
        if let Some((_, _, abort_handle)) = self.remote_shell_maintenance_task.take() {
            abort_handle.abort();
        }
        self.remote_shell_integration.cancel_terminal_gates();
        self.reconnect_debounce_generation = self.reconnect_debounce_generation.wrapping_add(1);
        // Runtime shutdown owns cancellation of the pending foreground debounce timer.
        self.reconnect_debounce_task = None;
        self.clear_reconnect_cascade();
        self.active_probe_timer_generation = self.active_probe_timer_generation.wrapping_add(1);
        self.active_probe_timer_task = None;
        self._sleep_subscription = None;
        self.network_settle = None;
        self.probe_cancel.cancel();
        self.grace_routes.clear();
        self.restoring_routes.clear();
        self._system_wake_subscription = None;
        self.network_watch = None;
        self.pending_immediate_active_probe = false;
        self.active_probe_immediate_scheduled = false;
        self.last_immediate_active_probe_at = None;
        self.pending_reconnect_node_ids.clear();
        self.reconnect_waiters.clear();
        self.reconnect_waiting_connections.clear();
        self.reconnect_schedule_tasks.clear();
        self.reconnect_roots.clear();
        self.active_connection_chain = None;
        self.connecting_node_locks.clear();
        self.connection_trace_state = ConnectionTraceState::default();
        self.reconnect_forward_snapshot_readers.clear();
        self.recovery_tasks.clear();
        self.ide_pending.clear();
        self.recovery_counts.clear();
        self.pending_reconnect_transfer_resumes.clear();
        self.reconnect_transfer_resume_successes.clear();
        for (_, controls) in self.resumed_controls.drain() {
            for control in controls.into_iter().filter_map(|weak| weak.upgrade()) {
                control.interrupt("Reconnect cancelled");
            }
        }
        for cancellation in self
            .reconnect_forward_restore_tokens
            .drain()
            .map(|(_, value)| value)
        {
            cancellation.store(false, Ordering::Release);
        }
        for node_id in self.reconnect_orchestrator.active_node_ids() {
            let _ = self.reconnect_orchestrator.cancel(&node_id);
        }
        for (_, (_, abort_handle)) in self.reconnect_grace_probe_tasks.drain() {
            abort_handle.abort();
        }
        if let Some(abort_handle) = self.active_probe_task.take() {
            abort_handle.abort();
        }
        self.ssh_active_probe_in_flight = false;
        self.runtime_effects.clear();
        self.runtime_effect_delivery_pending = false;
        self.pending_ssh_terminal_opens.clear();
        self.terminal_endpoint_sessions.clear();
        self.terminal_ssh_nodes.clear();
        self.sessions_by_node.clear();
    }

    /// Called after the last workspace's consumer drain, never for a single tab.
    pub fn retire_transports(&mut self) -> tokio::task::JoinHandle<usize> {
        self.begin_shutdown();
        let mut handles = Vec::new();
        if self.lifecycle == WorkspaceRuntimeLifecycle::Stopped {
            return self.task_runtime.spawn(async { 0 });
        }
        // Nodes are disconnected child-first so jump-host ancestors outlive
        // every dependent route. Registry entries are retired only afterward.
        let mut disconnected_node_ids = HashSet::new();
        for root_node_id in self.node_router.root_node_ids() {
            for node_id in self.node_router.subtree_postorder(&root_node_id) {
                if !disconnected_node_ids.insert(node_id.clone()) {
                    continue;
                }
                if let Some(connection_id) = self.node_router.connection_id_for_node(&node_id) {
                    if let Some(handle) = self.detach_node_connection(&node_id, &connection_id) {
                        handles.push(handle);
                    }
                }
                let _ = self
                    .node_router
                    .disconnect_node_runtime(&node_id, "workspace shutdown");
            }
        }
        for connection in self.ssh_registry.list() {
            let connection_id = connection.connection_id;
            if let Some(handle) = self.ssh_registry.get(&connection_id) {
                handles.push(handle);
            }
            self.node_router.emitter().unregister(&connection_id);
            let _ = self
                .ssh_registry
                .mark_state_without_event(&connection_id, ConnectionState::Disconnected);
            let _ = self.ssh_registry.retire_connection(&connection_id);
        }

        self.lifecycle = WorkspaceRuntimeLifecycle::Stopped;
        self.task_runtime.spawn(async move {
            let mut remaining = handles.len();
            // Keep all upstream handles alive until the dependent transport has closed.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                for handle in handles {
                    handle.clear_physical().await;
                    remaining -= 1;
                }
            })
            .await;
            remaining
        })
    }

    fn shutdown_workspace_runtime(&mut self) {
        if self.lifecycle != WorkspaceRuntimeLifecycle::Stopped {
            drop(self.retire_transports());
        }
    }

    fn push_runtime_effect(&mut self, effect: WorkspaceRuntimeEffect, cx: &mut Context<Self>) {
        self.runtime_effects.push_back(effect);
        if !self.runtime_effect_delivery_pending {
            self.runtime_effect_delivery_pending = true;
            cx.emit(WorkspaceRuntimeEvent::EffectsReady);
        }
    }

    fn schedule_worker_delivery(&self, cx: &mut Context<Self>) {
        let runtime_wake = self.reconnect_worker_tx.wake();
        let release_wake = runtime_wake.clone();
        cx.on_release(move |entity, _| {
            // Entity release is the explicit Workspace owner boundary. Tabs,
            // pages, and detached windows never execute this shutdown path.
            entity.shutdown_workspace_runtime();
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            loop {
                runtime_wake.wait().await;
                let should_drain = runtime_wake.take();
                let stopped = runtime_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = entity
                        .update(cx, |entity, cx| entity.drain_worker_results(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        runtime_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }
}

fn readiness_for_runtime_connection_status(status: &str) -> Option<NodeReadiness> {
    match status {
        "connected" => Some(NodeReadiness::Ready),
        "link_down" => Some(NodeReadiness::Error),
        "reconnecting" => Some(NodeReadiness::Connecting),
        "disconnected" => Some(NodeReadiness::Disconnected),
        _ => None,
    }
}

fn reason_for_runtime_connection_status(status: &str) -> String {
    match status {
        "connected" => "connection restored",
        "link_down" => "link down",
        "reconnecting" => "reconnecting",
        "disconnected" => "connection disconnected",
        _ => "connection status changed",
    }
    .to_string()
}

fn should_install_remote_shell_integration(
    force_install: bool,
    mode: RemoteShellIntegrationMode,
    state: oxideterm_terminal::RemoteShellIntegrationState,
) -> bool {
    state != oxideterm_terminal::RemoteShellIntegrationState::NewerVersion
        && (force_install
            || (mode == RemoteShellIntegrationMode::Enabled
                && state != oxideterm_terminal::RemoteShellIntegrationState::Installed))
}

fn reconnect_error_is_non_retryable(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    [
        "authentication failed",
        "hostkeymismatch",
        "host key",
        "permission denied",
        "user_cancelled",
        "cancelled",
    ]
    .iter()
    .any(|needle| error.contains(needle))
}

fn connection_trace_progress(stage: ConnectionTraceStage) -> f32 {
    match stage {
        ConnectionTraceStage::Queued => 5.0,
        ConnectionTraceStage::Preparing => 15.0,
        ConnectionTraceStage::OpeningTransport => 30.0,
        ConnectionTraceStage::SshHandshake => 50.0,
        ConnectionTraceStage::HostKey => 65.0,
        ConnectionTraceStage::Authentication => 72.0,
        ConnectionTraceStage::KerberosCredentials => 76.0,
        ConnectionTraceStage::GssapiExchange => 80.0,
        ConnectionTraceStage::FallbackAuthentication => 84.0,
        ConnectionTraceStage::Pty => 90.0,
        ConnectionTraceStage::ShellReady => 96.0,
        ConnectionTraceStage::Ready => 100.0,
        // BLE resolution reports its own milestones; SSH progress never reads
        // these, but the shared enum keeps the match exhaustive.
        ConnectionTraceStage::BleOpeningAdapter => 10.0,
        ConnectionTraceStage::BleDirectConnect => 45.0,
        ConnectionTraceStage::BleScanning => 35.0,
        ConnectionTraceStage::BleMatching => 55.0,
        ConnectionTraceStage::BleVerifyingService => 80.0,
        ConnectionTraceStage::BleReady => 100.0,
    }
}

fn runtime_effect_targets_node_transport(
    effect: &WorkspaceRuntimeEffect,
    target_node_id: &NodeId,
) -> bool {
    matches!(
        effect,
        WorkspaceRuntimeEffect::Reconnect(
            ReconnectRuntimeEffect::NodeConnected { node_id, .. }
                | ReconnectRuntimeEffect::NodeConnectFailed { node_id, .. }
        ) if node_id == target_node_id
    )
}

fn runtime_effect_is_reconnect_schedule_for_nodes(
    effect: &WorkspaceRuntimeEffect,
    node_ids: &[NodeId],
) -> bool {
    match effect {
        WorkspaceRuntimeEffect::StartReconnectRoot { node_id }
        | WorkspaceRuntimeEffect::ResumeReconnectAfterChain { node_id, .. }
        | WorkspaceRuntimeEffect::ContinueConnectionChain { node_id }
        | WorkspaceRuntimeEffect::StartReconnectPipeline { node_id }
        | WorkspaceRuntimeEffect::RetryNodeConnect { node_id, .. }
        | WorkspaceRuntimeEffect::ReconnectRecoveredBeforeRetry { node_id, .. } => {
            node_ids.contains(node_id)
        }
        _ => false,
    }
}

fn reconnect_schedule_action_node_id(action: &ReconnectScheduleAction) -> NodeId {
    match action {
        ReconnectScheduleAction::ContinueConnectionChain { node_id }
        | ReconnectScheduleAction::StartReconnectPipeline { node_id, .. }
        | ReconnectScheduleAction::RetryNodeConnect { node_id, .. }
        | ReconnectScheduleAction::CleanupReconnectJob { node_id, .. } => node_id.clone(),
    }
}

fn drain_node_event_mailbox(receiver: &NodeEventReceiver) -> (Vec<NodeStateEvent>, bool) {
    let started_at = Instant::now();
    let mut events = Vec::new();
    while delivery::LIFECYCLE_DELIVERY_BUDGET.allows_next(events.len(), started_at.elapsed()) {
        match receiver.try_recv() {
            Ok(event) => events.push(event),
            Err(
                std::sync::mpsc::TryRecvError::Empty | std::sync::mpsc::TryRecvError::Disconnected,
            ) => return (events, false),
        }
    }
    // Re-marking once when the budget ends on an empty mailbox is harmless and
    // avoids consuming an extra lifecycle event merely to detect backlog.
    (events, true)
}

fn node_event_generation(event: &NodeStateEvent) -> Option<(NodeId, u64)> {
    match event {
        // The registry and terminal endpoints use separate counters. Retirement is
        // ordered and deduplicated by the exact transport binding in the runtime store.
        NodeStateEvent::ConnectionStateChanged {
            retired_connection_id: Some(_),
            ..
        }
        | NodeStateEvent::RemoteEnvironmentReady { .. }
        | NodeStateEvent::CommandChannelChanged { .. }
        | NodeStateEvent::ConnectionStatusChanged { .. } => None,
        NodeStateEvent::ConnectionStateChanged {
            node_id,
            generation,
            ..
        }
        | NodeStateEvent::SftpReady {
            node_id,
            generation,
            ..
        }
        | NodeStateEvent::SharedSftpSessionChanged {
            node_id,
            generation,
            ..
        }
        | NodeStateEvent::TerminalEndpointChanged {
            node_id,
            generation,
            ..
        } => Some((NodeId::new(node_id.clone()), *generation)),
    }
}

impl gpui::EventEmitter<WorkspaceRuntimeEvent> for WorkspaceRuntimeEntity {}

pub enum GraceClaim {
    Skip,
    Start {
        connection_id: String,
        affected_nodes: Vec<NodeId>,
    },
}
pub enum ChainStart {
    Unavailable,
    Ready,
    Single(NodeId),
    Queued(Vec<NodeId>),
}
