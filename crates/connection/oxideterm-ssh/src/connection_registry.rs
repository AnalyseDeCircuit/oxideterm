// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    any::Any,
    collections::{HashMap, HashSet},
    fmt,
    sync::{
        Arc, LazyLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use dashmap::{DashMap, mapref::multiple::RefMulti};
use oxideterm_connection_monitor::{
    ConnectionPoolEntryState, ConnectionPoolEntrySummary, ConnectionPoolMonitorStats,
    PoolConnectionMonitorSnapshot, PoolConnectionSummarySnapshot, ProfilerRegistry,
    SamplingSessions,
};
use oxideterm_sftp::{SftpError, SftpSession};
use oxideterm_topology::{
    ConnectionTopologyConsumerSummary, ConnectionTopologyEdge, ConnectionTopologyNode,
    ConnectionTopologySnapshot, ConnectionTopologyStatus,
};
use parking_lot::{Mutex as ParkingMutex, RwLock};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::{Mutex, Semaphore, oneshot};
use tokio::time::sleep;
use uuid::Uuid;

use crate::SshConfig;
use crate::router::NodeEventEmitter;

mod probe;
pub use probe::{
    ProbeCapture, RemoteEnvDiagnostics, RemoteEnvFailure, RemoteEnvProbe, RemoteEnvStage,
};

pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
pub const HEARTBEAT_FAIL_THRESHOLD: u8 = 3;
pub const WS_BRIDGE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
pub const WS_BRIDGE_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(300);
const ACTIVE_PROBE_RTT_MAX_AGE: Duration = Duration::from_secs(60);
const ACTIVE_PROBE_MAX_TIMEOUT: Duration = Duration::from_secs(12);
const REMOTE_ENV_PHASE_A_TIMEOUT: Duration = Duration::from_secs(6);
const REMOTE_ENV_PHASE_B_TIMEOUT: Duration = Duration::from_secs(9);
const REMOTE_ENV_CLOSE_TIMEOUT: Duration = Duration::from_secs(3);
const REMOTE_ENV_RTT_MAX_AGE: Duration = Duration::from_secs(60);
const REMOTE_ENV_MAX_RTT_SLACK: Duration = Duration::from_secs(3);
const REMOTE_ENV_MAX_OUTPUT_SIZE: usize = 8192;
// SSH exec uses the login shell, which may not understand POSIX conditionals.
const REMOTE_ENV_PHASE_A_CMD: &str = r#"sh -c 'echo "===DETECT==="; if [ -n "$PSModulePath" ]; then echo "PLATFORM=windows"; else echo "PLATFORM=$(uname -s 2>/dev/null || echo unknown)"; fi; echo "===END==="'"#;
const REMOTE_ENV_PHASE_B_UNIX_CMD: &str = "echo '===ENV==='; uname -s 2>/dev/null; echo '===ARCH==='; uname -m 2>/dev/null; echo '===KERNEL==='; uname -r 2>/dev/null; echo '===SHELL==='; echo $SHELL 2>/dev/null; echo '===HOME==='; echo $HOME 2>/dev/null; echo '===ZDOTDIR==='; echo $ZDOTDIR 2>/dev/null; echo '===XDG_CONFIG_HOME==='; echo $XDG_CONFIG_HOME 2>/dev/null; echo '===DISTRO==='; cat /etc/os-release 2>/dev/null | grep -E '^(PRETTY_NAME|ID)=' | head -2; echo '===END==='";
const REMOTE_ENV_PHASE_B_WINDOWS_CMD: &str = "echo '===PLATFORM==='; [System.Environment]::OSVersion.Platform; echo '===ENV==='; [System.Environment]::OSVersion.VersionString; echo '===ARCH==='; $env:PROCESSOR_ARCHITECTURE; echo '===SHELL==='; \"PowerShell $($PSVersionTable.PSVersion)\"; echo '===HOME==='; $HOME; echo '===ZDOTDIR==='; echo '===XDG_CONFIG_HOME==='; echo '===END==='";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Connecting,
    Active,
    Idle,
    LinkDown,
    Reconnecting,
    Disconnecting,
    Disconnected,
    Error(String),
}

impl ConnectionState {
    pub(crate) fn accepts_connection_attempt(&self) -> bool {
        matches!(self, Self::Active | Self::Idle | Self::Connecting)
    }
}

fn connection_state_label(state: &ConnectionState) -> &'static str {
    match state {
        ConnectionState::Connecting => "connecting",
        ConnectionState::Active => "active",
        ConnectionState::Idle => "idle",
        ConnectionState::LinkDown => "link_down",
        ConnectionState::Reconnecting => "reconnecting",
        ConnectionState::Disconnecting => "disconnecting",
        ConnectionState::Disconnected => "disconnected",
        ConnectionState::Error(_) => "error",
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionConsumer {
    Terminal(String),
    Sftp(String),
    PortForward(String),
    Monitor(String),
    X11Forward(String),
    Ide(String),
    NodeRouter(String),
    PublicMcp(String),
    MoshBootstrap(String),
    EtBootstrap(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfo {
    pub connection_id: String,
    pub key: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub parent_connection_id: Option<String>,
    pub state: ConnectionState,
    pub ref_count: u64,
    pub keep_alive: bool,
    pub consumers: Vec<ConnectionConsumer>,
    pub created_at: SystemTime,
    pub last_active_at: SystemTime,
    pub idle_timeout_secs: Option<u64>,
    pub remote_env: Option<RemoteEnvInfo>,
}

/// Remote environment detected after SSH connection establishment.
///
/// This mirrors Tauri's `RemoteEnvInfo` payload so profiler and host tools can
/// choose platform-specific commands from registry state instead of probing in
/// every caller.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEnvInfo {
    pub os_type: String,
    pub os_version: Option<String>,
    pub kernel: Option<String>,
    pub arch: Option<String>,
    pub shell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zdotdir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xdg_config_home: Option<String>,
    pub detected_at: i64,
}

impl RemoteEnvInfo {
    pub fn unknown() -> Self {
        Self {
            os_type: "Unknown".to_string(),
            os_version: None,
            kernel: None,
            arch: None,
            shell: None,
            home: None,
            zdotdir: None,
            xdg_config_home: None,
            detected_at: remote_env_detected_at(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeConnectionStatus {
    Alive,
    Dead,
    NotFound,
    NotApplicable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeepaliveProbeResult {
    Ok,
    Timeout,
    IoError,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionTransportStatus {
    Open,
    Closed,
    Missing,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpSessionState {
    pub ready: bool,
    pub cwd: Option<String>,
}

#[derive(Clone)]
pub struct AcquiredSftpMeta {
    pub session: Arc<Mutex<SftpSession>>,
    pub was_new: bool,
    pub cwd: Option<String>,
    pub generation: u64,
}

enum SharedSftpState {
    Empty,
    Initializing {
        gate: Arc<Semaphore>,
        generation: u64,
    },
    Ready(Arc<Mutex<SftpSession>>),
}

impl SharedSftpState {
    fn clear(&mut self) -> bool {
        match std::mem::replace(self, Self::Empty) {
            Self::Empty => false,
            Self::Initializing { gate, .. } => {
                gate.close();
                true
            }
            Self::Ready(_) => true,
        }
    }
}

impl fmt::Debug for SharedSftpState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("Empty"),
            Self::Initializing { generation, .. } => formatter
                .debug_struct("Initializing")
                .field("generation", generation)
                .finish(),
            Self::Ready(_) => formatter.write_str("Ready(<sftp-session>)"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConnectionPoolConfig {
    pub idle_timeout: Option<Duration>,
    pub protect_on_exit: bool,
}

impl Default for ConnectionPoolConfig {
    fn default() -> Self {
        Self {
            idle_timeout: Some(DEFAULT_IDLE_TIMEOUT),
            protect_on_exit: true,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ConnectionPoolStats {
    pub total: usize,
    pub active: usize,
    pub idle: usize,
    pub link_down: usize,
    pub reconnecting: usize,
    pub disconnected: usize,
    pub errored: usize,
}

#[derive(Debug, Default)]
struct PhysicalConnection {
    transport: Option<Arc<dyn Any + Send + Sync>>,
    audit: Option<oxideterm_audit::AuditContext>,
    remote_env: Option<RemoteEnvInfo>,
    first_visible_terminal_started: bool,
    detection_started: bool,
    lifetime: tokio_util::sync::CancellationToken,
    identification: Arc<Mutex<()>>,
    probe_failure: Option<Arc<RemoteEnvDiagnostics>>,
}

impl PhysicalConnection {
    fn clear_transport(&mut self) {
        self.lifetime.cancel();
        *self = Self {
            audit: self.audit.take(),
            ..Default::default()
        };
    }
}

enum RetirementCondition {
    Unconditional,
    ChildOf(String),
    Idle(u64),
    Unowned(u64),
    DiscoveryUnused,
}

enum ConsumerRelease<'a> {
    Normal,
    FailedAttempt(&'a str),
    CancelledAttempt,
}

#[derive(Debug)]
struct ConnectionEntry {
    registry: Weak<ConnectionRegistryState>,
    audit: Option<oxideterm_audit::AuditContext>,
    connection_id: String,
    key: String,
    config: SshConfig,
    ownership_transition: ParkingMutex<()>,
    transport_setup: Mutex<()>,
    parent_connection_id: RwLock<Option<String>>,
    parent_connection_consumer: RwLock<Option<ConnectionConsumer>>,
    state: RwLock<ConnectionState>,
    ref_count: AtomicU64,
    keep_alive: AtomicBool,
    consumers: RwLock<Vec<ConnectionConsumer>>,
    physical: RwLock<PhysicalConnection>,
    sftp: Mutex<SharedSftpState>,
    active_sftp: ParkingMutex<Vec<(u64, Weak<SftpSession>)>>,
    sftp_generation: AtomicU64,
    sftp_state: RwLock<SftpSessionState>,
    terminal_ready: tokio::sync::Notify,
    environment_finished: tokio::sync::Notify,
    initial_terminal_admitted: AtomicBool,
    heartbeat_failures: AtomicU64,
    last_active_probe_at: ParkingMutex<Option<std::time::Instant>>,
    idle_generation: AtomicU64,
    idle_timer_cancel: ParkingMutex<Option<oneshot::Sender<()>>>,
    discovery_watch: ParkingMutex<Option<oneshot::Sender<()>>>,
    discovery_ownership: ParkingMutex<Option<Arc<dyn Any + Send + Sync>>>,
    last_emitted_status: RwLock<Option<String>>,
    created_at: SystemTime,
    last_active_at: RwLock<SystemTime>,
    pool_config: Arc<RwLock<ConnectionPoolConfig>>,
    retire_when_unused: bool,
}

impl ConnectionEntry {
    fn accepts_active_probe(&self) -> bool {
        !self
            .config
            .ssh_channel_strategy
            .requires_dedicated_consumers()
            && matches!(
                *self.state.read(),
                ConnectionState::Active | ConnectionState::Idle
            )
    }

    fn new_with_key(
        registry: &Arc<ConnectionRegistryState>,
        config: SshConfig,
        key: String,
        pool_config: Arc<RwLock<ConnectionPoolConfig>>,
        retire_when_unused: bool,
        audit: Option<&oxideterm_audit::AuditContext>,
    ) -> Self {
        let connection_id = Uuid::new_v4().to_string();
        let discovery_ownership = config
            .discovery_origin
            .as_ref()
            .and_then(|origin| origin.claim_transport_ownership());
        let audit = audit.map(|context| {
            let mut context = context.session(
                "ssh",
                &format!("{}@{}:{}", config.username, config.host, config.port),
            );
            context.remote_account = Some(oxideterm_audit::redact(&config.username));
            context.connection_id = Some(zeroize::Zeroizing::new(connection_id.clone()));
            context
        });
        Self {
            registry: Arc::downgrade(registry),
            audit,
            connection_id,
            key,
            config,
            ownership_transition: ParkingMutex::new(()),
            transport_setup: Mutex::new(()),
            parent_connection_id: RwLock::new(None),
            parent_connection_consumer: RwLock::new(None),
            state: RwLock::new(ConnectionState::Connecting),
            ref_count: AtomicU64::new(0),
            keep_alive: AtomicBool::new(false),
            consumers: RwLock::new(Vec::new()),
            physical: RwLock::new(PhysicalConnection::default()),
            sftp: Mutex::new(SharedSftpState::Empty),
            active_sftp: ParkingMutex::new(Vec::new()),
            sftp_generation: AtomicU64::new(0),
            sftp_state: RwLock::new(SftpSessionState::default()),
            terminal_ready: tokio::sync::Notify::new(),
            environment_finished: tokio::sync::Notify::new(),
            initial_terminal_admitted: AtomicBool::new(false),
            heartbeat_failures: AtomicU64::new(0),
            last_active_probe_at: ParkingMutex::new(None),
            idle_generation: AtomicU64::new(0),
            idle_timer_cancel: ParkingMutex::new(None),
            discovery_watch: ParkingMutex::new(None),
            discovery_ownership: ParkingMutex::new(discovery_ownership),
            last_emitted_status: RwLock::new(None),
            created_at: SystemTime::now(),
            last_active_at: RwLock::new(SystemTime::now()),
            pool_config,
            retire_when_unused,
        }
    }

    fn set_state(&self, state: ConnectionState) {
        let transition = {
            let mut current = self.state.write();
            let transition = (*current != state).then(|| {
                (
                    connection_state_label(&current),
                    connection_state_label(&state),
                )
            });
            *current = state;
            transition
        };
        if let Some((from, to)) = transition {
            self.audit_observation(
                "ssh_connection_state",
                &serde_json::json!({"from": from, "to": to}).to_string(),
            );
        }
    }

    fn audit_observation(&self, action: &str, detail: &str) {
        if let Some(mut context) = self
            .physical
            .read()
            .audit
            .clone()
            .or_else(|| self.audit.clone())
        {
            context.source = oxideterm_audit::AuditSource::System;
            context.observe(
                oxideterm_audit::AuditCategory::Connection,
                action,
                Some(detail),
                oxideterm_audit::AuditOutcome::Succeeded,
                oxideterm_audit::AuditEvidence::Lifecycle,
                oxideterm_audit::AuditAuthorization::NotRequired,
            );
        }
    }

    fn audit_consumer(&self, action: &str, consumer: &ConnectionConsumer) {
        if let Ok(detail) = serde_json::to_string(consumer) {
            self.audit_observation(action, &detail);
        }
    }

    fn info(&self) -> ConnectionInfo {
        ConnectionInfo {
            connection_id: self.connection_id.clone(),
            key: self.key.clone(),
            host: self.config.host.clone(),
            port: self.config.port,
            username: self.config.username.clone(),
            parent_connection_id: self.parent_connection_id.read().clone(),
            state: self.state.read().clone(),
            ref_count: self.ref_count.load(Ordering::SeqCst),
            keep_alive: self.is_keep_alive(),
            consumers: self.consumers.read().clone(),
            created_at: self.created_at,
            last_active_at: *self.last_active_at.read(),
            idle_timeout_secs: self
                .pool_config
                .read()
                .idle_timeout
                .map(|duration| duration.as_secs()),
            remote_env: self.remote_env(),
        }
    }

    fn monitor_snapshot(&self) -> PoolConnectionMonitorSnapshot {
        let state = self.state.read().clone();
        let counts = topology_consumer_summary(&self.consumers.read());

        PoolConnectionMonitorSnapshot {
            is_active: matches!(state, ConnectionState::Active),
            is_idle: matches!(state, ConnectionState::Idle),
            is_reconnecting: matches!(state, ConnectionState::Reconnecting),
            is_link_down: matches!(state, ConnectionState::LinkDown),
            ref_count: self.ref_count.load(Ordering::SeqCst),
            has_sftp_session: counts.sftp > 0,
            terminal_count: counts.terminals,
        }
    }

    fn summary_snapshot(
        &self,
    ) -> (
        PoolConnectionSummarySnapshot,
        ConnectionTopologyConsumerSummary,
        ConnectionTopologyStatus,
    ) {
        let state = self.state.read().clone();
        let counts = topology_consumer_summary(&self.consumers.read());
        let summary = PoolConnectionSummarySnapshot {
            id: self.connection_id.clone(),
            host: self.config.host.clone(),
            port: self.config.port,
            username: self.config.username.clone(),
            state: ConnectionPoolEntryState::from(&state),
            ref_count: self.ref_count.load(Ordering::SeqCst),
            keep_alive: self.is_keep_alive(),
            created_at: self.created_at,
            last_active_at: *self.last_active_at.read(),
            terminal_count: counts.terminals,
            has_sftp_session: counts.sftp > 0,
            forward_count: counts.port_forwards,
            parent_connection_id: self.parent_connection_id.read().clone(),
        };
        (summary, counts, ConnectionTopologyStatus::from(&state))
    }

    fn is_keep_alive(&self) -> bool {
        self.keep_alive.load(Ordering::Acquire)
    }

    fn set_keep_alive(&self, keep_alive: bool) {
        self.keep_alive.store(keep_alive, Ordering::Release);
    }

    fn touch(&self) {
        *self.last_active_at.write() = SystemTime::now();
    }

    fn remote_env(&self) -> Option<RemoteEnvInfo> {
        self.physical.read().remote_env.clone()
    }

    fn set_remote_env(&self, env: RemoteEnvInfo) -> bool {
        let mut physical = self.physical.write();
        if env.os_type.eq_ignore_ascii_case("unknown") {
            physical.detection_started = false;
            return false;
        }
        if physical.remote_env.is_some() {
            return false;
        }
        physical.remote_env = Some(env);
        physical.probe_failure = None;
        physical.detection_started = false;
        drop(physical);
        self.emit_environment_ready();
        true
    }

    fn emit_environment_ready(&self) {
        self.environment_finished.notify_waiters();
        // Publish only the transport identity. Consumers recheck the current binding
        // and read the cached probe result, including when a command won the race.
        if let Some(registry) = self.registry.upgrade()
            && let Some(emitter) = registry.node_event_emitter.read().clone()
        {
            emitter.emit(crate::router::NodeStateEvent::RemoteEnvironmentReady {
                connection_id: self.connection_id.clone(),
            });
        }
    }

    fn try_begin_remote_env_detection(
        &self,
        retry: bool,
    ) -> Option<tokio_util::sync::CancellationToken> {
        let mut physical = self.physical.write();
        if physical.remote_env.is_some()
            || physical.detection_started
            || (!retry && physical.probe_failure.is_some())
        {
            return None;
        }
        physical.detection_started = true;
        physical.probe_failure = None;
        Some(physical.lifetime.clone())
    }

    fn mark_first_visible_terminal_started(&self) -> bool {
        !std::mem::replace(
            &mut self.physical.write().first_visible_terminal_started,
            true,
        )
    }

    fn first_visible_terminal_started(&self) -> bool {
        self.physical.read().first_visible_terminal_started
    }

    fn reset_heartbeat_failures(&self) {
        self.heartbeat_failures.store(0, Ordering::Relaxed);
    }

    fn increment_heartbeat_failures(&self) -> u64 {
        self.heartbeat_failures.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn attach_consumer(&self, consumer: &ConnectionConsumer) -> bool {
        let mut consumers = self.consumers.write();
        if consumers.contains(consumer) {
            return false;
        }
        consumers.push(consumer.clone());
        self.ref_count.fetch_add(1, Ordering::SeqCst);
        drop(consumers);
        self.cancel_idle_timer();
        if matches!(*self.state.read(), ConnectionState::Idle)
            && self.physical.read().transport.is_some()
        {
            self.set_state(ConnectionState::Active);
        }
        true
    }

    fn cancel_idle_timer(&self) {
        self.idle_generation.fetch_add(1, Ordering::AcqRel);
        self.idle_timer_cancel.lock().take();
    }

    fn idle_generation(&self) -> u64 {
        self.idle_generation.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug)]
pub struct SshConnectionHandle {
    entry: Arc<ConnectionEntry>,
}

/// Identifies a physical transport without keeping it alive across reconnects.
#[derive(Clone)]
pub struct SshTransportIdentity(Weak<dyn Any + Send + Sync>);

impl SshTransportIdentity {
    pub(crate) fn matches<T: Any + Send + Sync>(&self, transport: &Arc<T>) -> bool {
        std::ptr::addr_eq(self.0.as_ptr(), Arc::as_ptr(transport))
    }
}

impl PartialEq for SshTransportIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

/// Releases the exact registry consumer when its last owner finishes.
pub struct ConnectionConsumerLease {
    registry: SshConnectionRegistry,
    handle: SshConnectionHandle,
    consumer: ConnectionConsumer,
}

pub use ConnectionConsumerLease as DedicatedConnectionLease;

/// A one-shot terminal admission bound to the verified physical transport.
pub struct TerminalRouteAdmission {
    pub(crate) lease: Arc<ConnectionConsumerLease>,
    physical: Option<Weak<dyn Any + Send + Sync>>,
}

impl TerminalRouteAdmission {
    pub(crate) fn current(&self) -> bool {
        let handle = self.lease.handle();
        handle
            .config()
            .discovery_origin
            .as_ref()
            .is_none_or(|origin| {
                origin.consumer_authority_current()
                    && matches!(
                        handle.state(),
                        ConnectionState::Active | ConnectionState::Idle
                    )
                    && handle.has_open_transport()
                    && self
                        .physical
                        .as_ref()
                        .zip(handle.entry.physical.read().transport.as_ref())
                        .is_some_and(|(expected, current)| {
                            expected.ptr_eq(&Arc::downgrade(current))
                        })
            })
    }
}

impl std::fmt::Debug for ConnectionConsumerLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionConsumerLease")
            .field("connection_id", &self.connection_id())
            .finish_non_exhaustive()
    }
}

impl ConnectionConsumerLease {
    pub(crate) fn new(
        registry: SshConnectionRegistry,
        handle: SshConnectionHandle,
        consumer: ConnectionConsumer,
    ) -> Self {
        Self {
            registry,
            handle,
            consumer,
        }
    }

    pub fn handle(&self) -> &SshConnectionHandle {
        &self.handle
    }

    pub fn connection_id(&self) -> &str {
        self.handle.connection_id()
    }
}

impl Drop for ConnectionConsumerLease {
    fn drop(&mut self) {
        self.registry
            .release(self.handle.connection_id(), &self.consumer);
    }
}

impl SshConnectionHandle {
    // A pending terminal has first use of a new login. A command-only node
    // has no such wait, and cancelling terminal startup releases the gate.
    pub(crate) async fn wait_for_first_terminal(&self) {
        loop {
            let ready = self.entry.terminal_ready.notified();
            if self.entry.first_visible_terminal_started() || !self.has_terminal_consumer() {
                return;
            }
            ready.await;
        }
    }

    pub(crate) fn has_terminal_consumer(&self) -> bool {
        self.entry
            .consumers
            .read()
            .iter()
            .any(|c| matches!(c, ConnectionConsumer::Terminal(_)))
    }

    pub(crate) async fn lock_transport_setup(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.entry.transport_setup.lock().await
    }

    pub fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.entry
            .physical
            .read()
            .audit
            .clone()
            .or_else(|| self.entry.audit.clone())
    }

    pub(crate) fn base_audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.entry.audit.clone()
    }

    pub fn connection_id(&self) -> &str {
        &self.entry.connection_id
    }

    pub fn requires_dedicated_consumers(&self) -> bool {
        self.config()
            .ssh_channel_strategy
            .requires_dedicated_consumers()
    }

    pub fn is_dedicated(&self) -> bool {
        self.entry.retire_when_unused
    }

    pub fn key(&self) -> &str {
        &self.entry.key
    }

    pub fn allows_target_operations(&self) -> bool {
        self.entry
            .config
            .discovery_origin
            .as_ref()
            .is_none_or(|origin| origin.allows_target_operations())
    }

    /// Additional consumers share only the transport authorized for this asset instance.
    pub fn allows_additional_channels(&self) -> bool {
        self.config()
            .discovery_origin
            .as_ref()
            .is_none_or(|origin| origin.allows_asset_channels())
    }

    pub(crate) fn config(&self) -> &SshConfig {
        // The registry remains the sole owner of authentication material while
        // consumers borrow non-reconnect shell settings from the live entry.
        &self.entry.config
    }

    pub fn info(&self) -> ConnectionInfo {
        self.entry.info()
    }

    pub fn remote_env(&self) -> Option<RemoteEnvInfo> {
        self.entry.remote_env()
    }

    /// Wait for the registry's verdict without starting a shell ahead of the
    /// interactive login. A replacement transport must satisfy its own callers.
    pub async fn wait_for_remote_env(&self, budget: Duration) -> Option<RemoteEnvInfo> {
        if !self.remote_env_detection_enabled()
            || self.requires_dedicated_consumers()
            || !self.allows_additional_channels()
        {
            return None;
        }
        let finished = self.entry.environment_finished.notified();
        let lifetime = {
            let physical = self.entry.physical.read();
            if physical.remote_env.is_some() {
                return physical.remote_env.clone();
            }
            if physical.transport.is_none() || physical.probe_failure.is_some() {
                return None;
            }
            physical.lifetime.clone()
        };
        tokio::select! {
            biased;
            _ = lifetime.cancelled() => None,
            _ = tokio::time::sleep(budget) => None,
            _ = finished => {
                let physical = self.entry.physical.read();
                if lifetime.is_cancelled() { None } else { physical.remote_env.clone() }
            }
        }
    }

    pub fn remote_env_detection_enabled(&self) -> bool {
        !self.entry.config.disable_remote_env_detection
    }

    pub fn remote_env_diagnostics(&self) -> Option<Arc<RemoteEnvDiagnostics>> {
        let physical = self.entry.physical.read();
        if physical.remote_env.is_some() || physical.detection_started {
            return None;
        }
        physical.transport.as_ref()?;
        physical.probe_failure.clone()
    }

    pub fn remote_login_shell_is_fish(&self) -> bool {
        self.remote_env()
            .and_then(|env| env.shell)
            .is_some_and(|shell| is_fish_login_shell(&shell))
    }

    pub fn remote_env_detection_running(&self) -> bool {
        let physical = self.entry.physical.read();
        physical.remote_env.is_none()
            && (physical.detection_started || physical.identification.try_lock().is_err())
    }

    pub(crate) fn transport_lifetime(&self) -> tokio_util::sync::CancellationToken {
        self.entry.physical.read().lifetime.clone()
    }

    /// Check identity and take the cancellation token under the same read lock.
    pub(crate) fn lifetime_for_transport<T: Any + Send + Sync>(
        &self,
        expected: &Arc<T>,
    ) -> Option<tokio_util::sync::CancellationToken> {
        let physical = self.entry.physical.read();
        let current = physical.transport.as_ref()?.downcast_ref::<T>()?;
        std::ptr::eq(current, expected.as_ref()).then(|| physical.lifetime.clone())
    }

    pub(crate) fn notify_command_change(&self) {
        if let Some(registry) = self.entry.registry.upgrade()
            && let Some(emitter) = registry.node_event_emitter.read().clone()
        {
            emitter.emit(crate::router::NodeStateEvent::CommandChannelChanged {
                connection_id: self.connection_id().to_owned(),
            });
        }
    }

    pub async fn ensure_remote_env(&self) -> Option<RemoteEnvInfo> {
        let env = identify_environment(self).await;
        (!env.os_type.eq_ignore_ascii_case("unknown")).then_some(env)
    }

    /// A shell command needs the platform dialect. Only the connection may initiate detection.
    pub(crate) async fn identified_environment(&self) -> Option<RemoteEnvInfo> {
        let gate = {
            let physical = self.entry.physical.read();
            if physical.remote_env.is_some() {
                return physical.remote_env.clone();
            }
            physical.identification.clone()
        };
        let _guard = gate.lock().await;
        self.remote_env()
    }

    pub fn set_remote_env(&self, env: RemoteEnvInfo) -> bool {
        self.entry.set_remote_env(env)
    }

    pub fn state(&self) -> ConnectionState {
        self.entry.state.read().clone()
    }

    /// Reports whether the registry entry contains any physical transport slot.
    ///
    /// This intentionally does not imply the transport is alive. Tauri keeps
    /// node liveness in the connection registry, so SFTP/forwarding callers
    /// must combine this with `transport_status()` before borrowing a handle.
    pub fn has_physical(&self) -> bool {
        self.entry.physical.read().transport.is_some()
    }

    pub fn transport_identity(&self) -> Option<SshTransportIdentity> {
        self.entry
            .physical
            .read()
            .transport
            .as_ref()
            .map(|transport| SshTransportIdentity(Arc::downgrade(transport)))
    }

    pub fn physical<T>(&self) -> Option<Arc<T>>
    where
        T: Any + Send + Sync + 'static,
    {
        self.entry
            .physical
            .read()
            .transport
            .as_ref()
            .cloned()
            .and_then(|physical| Arc::downcast::<T>(physical).ok())
    }

    pub fn set_physical<T>(&self, physical: Arc<T>)
    where
        T: Any + Send + Sync + 'static,
    {
        self.set_physical_with_audit(physical, None);
    }

    pub(crate) fn set_physical_with_audit<T>(
        &self,
        physical: Arc<T>,
        audit: Option<oxideterm_audit::AuditContext>,
    ) where
        T: Any + Send + Sync + 'static,
    {
        let mut slot = self.entry.physical.write();
        if slot.transport.is_some() {
            slot.clear_transport();
        }
        slot.transport = Some(physical);
        slot.audit = audit;
        drop(slot);
        self.entry.touch();
    }

    pub async fn clear_physical(&self) {
        self.clear_physical_if_current(None).await;
    }

    async fn clear_physical_if_current(&self, expected: Option<Option<SshTransportIdentity>>) {
        // Keep the retired transport identity for its final lifecycle observations.
        let mut guard = self.entry.sftp.lock().await;
        if expected.is_some() && self.state() != ConnectionState::LinkDown {
            return;
        }
        let mut slot = self.entry.physical.write();
        if let Some(expected) = expected
            && slot
                .transport
                .as_ref()
                .map(|transport| SshTransportIdentity(Arc::downgrade(transport)))
                != expected
        {
            return;
        }
        self.entry.discovery_watch.lock().take();
        slot.clear_transport();
        drop(slot);
        self.entry.sftp_generation.fetch_add(1, Ordering::AcqRel);
        guard.clear();
        *self.entry.sftp_state.write() = SftpSessionState::default();
        self.entry.touch();
    }

    pub async fn acquire_sftp(&self) -> Result<Arc<Mutex<SftpSession>>, SftpError> {
        Ok(self.acquire_sftp_with_meta().await?.session)
    }

    pub(crate) fn replace_discovery_watch(&self) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        *self.entry.discovery_watch.lock() = Some(tx);
        rx
    }

    /// Returns only the already-open shared channel for the exact owner
    /// generation. It never creates or substitutes a replacement session.
    pub async fn acquire_existing_sftp_generation(
        &self,
        expected_generation: u64,
    ) -> Option<Arc<Mutex<SftpSession>>> {
        let guard = self.entry.sftp.lock().await;
        if !self.allows_additional_channels()
            || self.entry.sftp_generation.load(Ordering::Acquire) != expected_generation
        {
            return None;
        }
        match &*guard {
            SharedSftpState::Ready(session) => Some(Arc::clone(session)),
            SharedSftpState::Empty | SharedSftpState::Initializing { .. } => None,
        }
    }

    pub async fn acquire_sftp_with_meta(&self) -> Result<AcquiredSftpMeta, SftpError> {
        if !self.allows_additional_channels() {
            return Err(SftpError::PermissionDenied(
                "discovery terminal does not authorize file channels".into(),
            ));
        }
        loop {
            let (gate, generation) = {
                let mut guard = self.entry.sftp.lock().await;
                match &*guard {
                    SharedSftpState::Ready(session) => {
                        let generation = self.entry.sftp_generation.load(Ordering::Acquire);
                        let session = Arc::clone(session);
                        drop(guard);
                        let cwd = {
                            let sftp = session.lock().await;
                            Some(sftp.cwd().to_string())
                        };
                        return Ok(AcquiredSftpMeta {
                            session,
                            was_new: false,
                            cwd,
                            generation,
                        });
                    }
                    SharedSftpState::Initializing { gate, generation } => {
                        (gate.clone(), *generation)
                    }
                    SharedSftpState::Empty => {
                        let generation = self.entry.sftp_generation.load(Ordering::Acquire);
                        let gate = Arc::new(Semaphore::new(1));
                        *guard = SharedSftpState::Initializing {
                            gate: gate.clone(),
                            generation,
                        };
                        (gate, generation)
                    }
                }
            };

            // Cancellation releases the permit, so another caller can finish this generation.
            let Ok(_initializer) = gate.acquire().await else {
                continue;
            };
            let created = tokio::select! {
                result = self.acquire_transfer_sftp() => result,
                // The only permit is ours. Closing the gate revokes even an in-flight open.
                _ = gate.acquire() => continue,
            };

            let mut guard = self.entry.sftp.lock().await;
            // Invalidation closes the old generation under this same lock before replacing it.
            if gate.is_closed() {
                continue;
            }
            gate.close();
            match created {
                Ok(sftp) => {
                    let cwd = Some(sftp.cwd().to_string());
                    let session = Arc::new(Mutex::new(sftp));
                    *guard = SharedSftpState::Ready(session.clone());
                    self.entry.touch();
                    return Ok(AcquiredSftpMeta {
                        session,
                        was_new: true,
                        cwd,
                        generation,
                    });
                }
                Err(error) => {
                    *guard = SharedSftpState::Empty;
                    return Err(error);
                }
            }
        }
    }

    pub async fn acquire_transfer_sftp(&self) -> Result<SftpSession, SftpError> {
        if !self.allows_additional_channels() {
            return Err(SftpError::PermissionDenied(
                "discovery terminal does not authorize file channels".into(),
            ));
        }
        let generation = self.entry.sftp_generation.load(Ordering::Acquire);
        for attempt in 0..6 {
            match self.create_sftp_session().await {
                Ok(session) => {
                    let session = Arc::new(session);
                    let mut active = self.entry.active_sftp.lock();
                    let current_generation = self.entry.sftp_generation.load(Ordering::Acquire);
                    active.retain(|(g, session)| {
                        *g == current_generation && session.strong_count() > 0
                    });
                    if generation == current_generation {
                        active.push((generation, Arc::downgrade(&session)));
                    }
                    // Only callers retain the channel; the registry must not keep idle
                    // transfer channels (or their physical connection owner) alive.
                    return Ok(session.share().with_connection_owner(session));
                }
                Err(error @ SftpError::ChannelOpenRejected(_)) => {
                    if generation != self.entry.sftp_generation.load(Ordering::Acquire) {
                        return Err(error);
                    }
                    let existing = {
                        let active = self.entry.active_sftp.lock();
                        active
                            .iter()
                            .filter(|(g, _)| *g == generation)
                            .filter_map(|(_, session)| session.upgrade())
                            .find(|session| !session.is_closed())
                    };
                    if let Some(session) = existing {
                        return Ok(session
                            .share()
                            .with_single_channel_transport()
                            .with_connection_owner(session));
                    }
                    if attempt == 5 {
                        return Err(error);
                    }
                    // The last consumer may have just dropped a channel. Its close
                    // reaches sshd asynchronously; retry only rejected opens, never writes.
                    sleep(Duration::from_millis(20 << attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
        unreachable!("last rejected open returns its error")
    }

    pub async fn clear_sftp(&self) {
        let mut guard = self.entry.sftp.lock().await;
        self.entry.sftp_generation.fetch_add(1, Ordering::AcqRel);
        guard.clear();
        *self.entry.sftp_state.write() = SftpSessionState::default();
        self.entry.touch();
    }

    pub async fn invalidate_sftp(&self) -> bool {
        self.invalidate_sftp_if_generation(None).await
    }

    /// A late failure from an old browser must not retire its replacement.
    pub async fn invalidate_sftp_if_generation(&self, expected: Option<u64>) -> bool {
        let mut guard = self.entry.sftp.lock().await;
        if expected.is_some_and(|generation| {
            generation != self.entry.sftp_generation.load(Ordering::Acquire)
        }) {
            return false;
        }
        self.entry.sftp_generation.fetch_add(1, Ordering::AcqRel);
        let had_sftp = guard.clear();
        if had_sftp {
            *self.entry.sftp_state.write() = SftpSessionState::default();
            self.entry.touch();
        }
        had_sftp
    }
}

#[derive(Clone, Debug)]
pub struct SshConnectionRegistry {
    inner: Arc<ConnectionRegistryState>,
}

#[derive(Debug)]
struct ConnectionRegistryState {
    #[cfg(windows)]
    x11_runtime: crate::WindowsX11Runtime,
    audit: Option<oxideterm_audit::AuditContext>,
    config: Arc<RwLock<ConnectionPoolConfig>>,
    // A route chooses the current shared transport. Older generations remain
    // addressable by ID until their own consumers have finished.
    by_key: LazyLock<DashMap<String, String>>,
    by_id: LazyLock<DashMap<String, Arc<ConnectionEntry>>>,
    idle_task_runtime: RwLock<Option<TokioHandle>>,
    node_event_emitter: RwLock<Option<NodeEventEmitter>>,
    // Retry records live until the pool removes their connection, even when no
    // sidebar has ever requested a pool snapshot.
    sampling_sessions: SamplingSessions,
}

impl ConnectionRegistryState {
    // Startup timers query the pool before any transport exists.
    fn entries(&self) -> impl Iterator<Item = RefMulti<'_, String, Arc<ConnectionEntry>>> {
        LazyLock::get(&self.by_id).into_iter().flatten()
    }
}

impl Drop for ConnectionRegistryState {
    fn drop(&mut self) {
        // An outstanding connection handle can outlive the pool that owns its timer.
        for entry in self.entries() {
            entry.cancel_idle_timer();
        }
    }
}

impl SshConnectionRegistry {
    pub(crate) fn weak_handle(&self) -> impl Fn() -> Option<Self> + Send + 'static {
        let pool = Arc::downgrade(&self.inner);
        move || pool.upgrade().map(|inner| Self { inner })
    }

    pub fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.inner.audit.clone()
    }

    pub fn new(config: ConnectionPoolConfig) -> Self {
        Self::with_audit(config, oxideterm_audit::AuditContext::current())
    }

    pub fn with_audit(
        config: ConnectionPoolConfig,
        audit: Option<oxideterm_audit::AuditContext>,
    ) -> Self {
        Self {
            inner: Arc::new(ConnectionRegistryState {
                #[cfg(windows)]
                x11_runtime: Default::default(),
                audit,
                config: Arc::new(RwLock::new(config)),
                by_key: LazyLock::default(),
                by_id: LazyLock::default(),
                idle_task_runtime: RwLock::new(None),
                node_event_emitter: RwLock::new(None),
                sampling_sessions: SamplingSessions::default(),
            }),
        }
    }

    pub fn new_profiler_registry(&self) -> ProfilerRegistry {
        self.inner.sampling_sessions.profiler_registry()
    }

    #[cfg(windows)]
    pub fn x11_runtime(&self) -> &crate::WindowsX11Runtime {
        &self.inner.x11_runtime
    }

    pub fn set_task_runtime(&self, runtime: TokioHandle) {
        *self.inner.idle_task_runtime.write() = Some(runtime);
    }

    pub fn set_idle_timeout(&self, idle_timeout: Option<Duration>) {
        self.inner.config.write().idle_timeout = idle_timeout;
        let Some(connections) = LazyLock::get(&self.inner.by_id) else {
            return;
        };
        for entry in connections.iter_mut() {
            entry.cancel_idle_timer();
            if matches!(*entry.state.read(), ConnectionState::Idle)
                && self.has_only_idle_owners(&entry)
                && !entry.is_keep_alive()
            {
                self.start_idle_timer_for_entry(entry.clone());
            }
        }
    }

    pub fn set_node_event_emitter(&self, emitter: NodeEventEmitter) {
        *self.inner.node_event_emitter.write() = Some(emitter);
    }

    pub fn acquire(&self, config: SshConfig, consumer: ConnectionConsumer) -> SshConnectionHandle {
        let key = config.connection_key();
        self.acquire_with_key(config, consumer, key)
    }

    pub fn acquire_via_parent(
        &self,
        config: SshConfig,
        consumer: ConnectionConsumer,
        parent_connection_id: &str,
    ) -> SshConnectionHandle {
        // Identical target addresses reached through different parents can name different hosts.
        let key = format!("{}|parent={parent_connection_id}", config.connection_key());
        self.acquire_with_key(config, consumer, key)
    }

    fn acquire_with_key(
        &self,
        config: SshConfig,
        consumer: ConnectionConsumer,
        key: String,
    ) -> SshConnectionHandle {
        let mut route = self.inner.by_key.entry(key.clone()).or_default();
        let mut lost = None;
        if let Some(entry) = self.inner.by_id.get_mut(route.value()) {
            let handle = SshConnectionHandle {
                entry: entry.clone(),
            };
            let state = handle.state();
            if state.accepts_connection_attempt() {
                // A peer can close its socket before heartbeat publishes LinkDown. Only an
                // unestablished attempt may still install a physical transport under this ID.
                let physical = handle.transport_status_now();
                if physical == ConnectionTransportStatus::Open
                    || (state == ConnectionState::Connecting
                        && physical == ConnectionTransportStatus::Missing)
                {
                    entry.touch();
                    if entry.attach_consumer(&consumer) {
                        entry.audit_consumer("ssh_consumer_attached", &consumer);
                    }
                    return handle;
                }
                lost = Some(handle);
            }
        }
        let entry = Arc::new(ConnectionEntry::new_with_key(
            &self.inner,
            config,
            key,
            self.inner.config.clone(),
            false,
            self.inner.audit.as_ref(),
        ));
        entry.attach_consumer(&consumer);
        entry.audit_consumer("ssh_consumer_attached", &consumer);
        *route = entry.connection_id.clone();
        self.inner
            .by_id
            .insert(entry.connection_id.clone(), entry.clone());
        drop(route);
        if let Some(old) = lost {
            self.mark_link_down_cascade(old.connection_id());
            // An unowned idle slot has no later release to retire its parent lease.
            if self.detach_connection(
                &old,
                RetirementCondition::Unowned(old.entry.idle_generation()),
            ) && let Some(emitter) = self.inner.node_event_emitter.read().as_ref()
            {
                emitter.unregister(old.connection_id());
            }
        }
        SshConnectionHandle { entry }
    }

    pub fn acquire_dedicated(
        &self,
        config: SshConfig,
        consumer: ConnectionConsumer,
    ) -> SshConnectionHandle {
        let pool_key = format!("{}|dedicated={}", config.connection_key(), Uuid::new_v4());
        // Dedicated consumers remain registry-owned without joining the shared
        // node pool. Their transport retires when the explicit owner releases it.
        let entry = Arc::new(ConnectionEntry::new_with_key(
            &self.inner,
            config,
            pool_key,
            self.inner.config.clone(),
            true,
            self.inner.audit.as_ref(),
        ));
        entry.consumers.write().push(consumer.clone());
        entry.ref_count.store(1, Ordering::SeqCst);
        self.inner
            .by_id
            .insert(entry.connection_id.clone(), entry.clone());
        entry.audit_consumer("ssh_consumer_attached", &consumer);
        SshConnectionHandle { entry }
    }

    pub fn release(&self, connection_id: &str, consumer: &ConnectionConsumer) {
        let _ = self.release_consumer(connection_id, consumer, ConsumerRelease::Normal);
    }

    pub fn release_failed_attempt(
        &self,
        connection_id: &str,
        consumer: &ConnectionConsumer,
        reason: &str,
    ) {
        let _ = self.release_consumer(
            connection_id,
            consumer,
            ConsumerRelease::FailedAttempt(reason),
        );
    }

    /// Returns the retired handle for teardown only if the attempt was its last owner.
    pub fn release_cancelled_attempt(
        &self,
        connection_id: &str,
        consumer: &ConnectionConsumer,
    ) -> Option<SshConnectionHandle> {
        self.release_consumer(connection_id, consumer, ConsumerRelease::CancelledAttempt)
    }

    fn release_consumer(
        &self,
        connection_id: &str,
        consumer: &ConnectionConsumer,
        release: ConsumerRelease<'_>,
    ) -> Option<SshConnectionHandle> {
        // Serialize the last release with admission and deadline validation on this slot.
        let entry = self.inner.by_id.get_mut(connection_id)?;
        {
            let mut consumers = entry.consumers.write();
            let index = consumers.iter().position(|existing| existing == consumer)?;
            consumers.remove(index);
            entry.ref_count.fetch_sub(1, Ordering::SeqCst);
        }
        if matches!(consumer, ConnectionConsumer::Terminal(_)) {
            // A cancelled first terminal may leave a connected node with other owners.
            if !entry.first_visible_terminal_started()
                && entry.ref_count.load(Ordering::SeqCst) > 0
                && matches!(*entry.state.read(), ConnectionState::Active)
            {
                self.maybe_spawn_remote_env_detection(entry.clone(), false);
            }
            entry.terminal_ready.notify_waiters();
        }
        entry.audit_consumer("ssh_consumer_detached", consumer);
        entry.touch();
        // An attempt can fail locally while another node is using or establishing this transport.
        let unowned = entry.ref_count.load(Ordering::SeqCst) == 0;
        if let ConsumerRelease::FailedAttempt(reason) = release
            && unowned
            && entry.physical.read().transport.is_none()
        {
            entry.set_state(ConnectionState::Error(reason.to_owned()));
            if let Some(emitter) = self.inner.node_event_emitter.read().as_ref() {
                emitter.emit_state_from_connection(connection_id, &entry.state.read(), "");
            }
        }
        let state = entry.state.read().clone();
        if unowned
            && (!state.accepts_connection_attempt()
                || matches!(release, ConsumerRelease::CancelledAttempt))
        {
            let handle = SshConnectionHandle {
                entry: entry.clone(),
            };
            let generation = entry.idle_generation();
            drop(entry);
            // A broken transport with no owners must never re-enter the shared pool as Idle.
            if self.detach_connection(&handle, RetirementCondition::Unowned(generation)) {
                if let Some(emitter) = self.inner.node_event_emitter.read().as_ref() {
                    emitter.unregister(connection_id);
                }
                return Some(handle);
            }
            return None;
        }
        if entry
            .config
            .discovery_origin
            .as_ref()
            .is_some_and(|origin| !origin.allows_asset_channels())
            && self.has_only_idle_owners(&entry)
        {
            let handle = SshConnectionHandle {
                entry: entry.clone(),
            };
            drop(entry);
            self.retire_unused_discovery(&handle, "last discovery consumer released");
            return None;
        }
        if matches!(state, ConnectionState::Error(_))
            || !self.has_only_idle_owners(&entry)
            || (entry.ref_count.load(Ordering::SeqCst) > 0
                && !matches!(
                    *entry.state.read(),
                    ConnectionState::Active | ConnectionState::Idle
                ))
        {
            return None;
        }
        if entry.retire_when_unused {
            let handle = SshConnectionHandle {
                entry: entry.clone(),
            };
            entry.set_state(ConnectionState::Idle);
            let generation = entry.idle_generation();
            drop(entry);
            self.detach_connection(&handle, RetirementCondition::Idle(generation));
        } else if entry.is_keep_alive() {
            entry.cancel_idle_timer();
            entry.set_state(ConnectionState::Idle);
        } else {
            self.start_idle_timer_for_entry(entry.clone());
        }
        None
    }

    fn has_only_idle_owners(&self, entry: &ConnectionEntry) -> bool {
        let emitter = self.inner.node_event_emitter.read().clone();
        let consumers = entry.consumers.read();
        // Route bindings keep a shared connection addressable while idle. A
        // jump child holds a separate consumer for its use of the parent.
        consumers.is_empty()
            || (!entry.retire_when_unused
                && emitter.as_ref().is_some_and(|emitter| {
                    emitter.only_bound_node_consumers(&entry.connection_id, &consumers)
                }))
    }

    pub fn mark_state(
        &self,
        connection_id: &str,
        state: ConnectionState,
    ) -> Option<ConnectionInfo> {
        self.mark_state_inner(connection_id, state, true, "connection state changed", None)
    }

    pub fn mark_state_without_event(
        &self,
        connection_id: &str,
        state: ConnectionState,
    ) -> Option<ConnectionInfo> {
        self.mark_state_inner(connection_id, state, false, "", None)
    }

    fn mark_state_inner(
        &self,
        connection_id: &str,
        state: ConnectionState,
        emit_node_event: bool,
        reason: &str,
        expected_parent: Option<&str>,
    ) -> Option<ConnectionInfo> {
        let slot = self.inner.by_id.get_mut(connection_id)?;
        let parent = expected_parent.map(|_| slot.parent_connection_id.read());
        if let Some(current) = &parent
            && current.as_deref() != expected_parent
        {
            return None;
        }
        let became_active = matches!(state, ConnectionState::Active);
        let lost = matches!(state, ConnectionState::LinkDown);
        let entry = Arc::clone(&slot);
        slot.set_state(state);
        drop(parent);
        slot.touch();
        let retire_lost =
            lost && entry.config.discovery_origin.is_some() && self.has_only_idle_owners(&entry);
        let info = entry.info();
        drop(slot);
        if retire_lost
            && self.retire_unused_discovery(
                &SshConnectionHandle {
                    entry: entry.clone(),
                },
                "idle discovery transport lost",
            )
        {
            return None;
        }
        if emit_node_event && let Some(emitter) = self.inner.node_event_emitter.read().clone() {
            // Match Tauri's registry-to-node event flow: low-level connection
            // state changes are translated through the shared NodeEventEmitter
            // whenever the connection has been registered to a node.
            let _ = emitter.emit_state_from_connection(&info.connection_id, &info.state, reason);
        }
        if became_active && entry.first_visible_terminal_started() {
            // Match Tauri's environment detector gate: hidden exec/shell probes
            // must not be the first session on a fresh SSH login because PAM
            // MOTD/lastlog output belongs to the user's first visible terminal.
            self.maybe_spawn_remote_env_detection(entry, false);
        }
        Some(info)
    }

    pub fn mark_visible_terminal_ready(&self, connection_id: &str) -> Option<bool> {
        let entry = self.inner.by_id.get(connection_id)?.clone();
        let first = entry.mark_first_visible_terminal_started();
        if first {
            self.maybe_spawn_remote_env_detection(entry.clone(), false);
            entry.terminal_ready.notify_waiters();
        }
        Some(first)
    }

    /// A command-only node may have no terminal ready event.
    pub fn ensure_remote_env_detection(&self, connection_id: &str) {
        if let Some(handle) = self.get(connection_id) {
            self.maybe_spawn_remote_env_detection(handle.entry, false);
        }
    }

    pub fn retry_remote_env_detection(&self, connection_id: &str) {
        if let Some(handle) = self.get(connection_id)
            && handle.command_channel_state() == crate::CommandChannelState::Available
        {
            self.maybe_spawn_remote_env_detection(handle.entry, true);
        }
    }

    fn maybe_spawn_remote_env_detection(&self, entry: Arc<ConnectionEntry>, retry: bool) {
        let handle = SshConnectionHandle { entry };
        if !handle.remote_env_detection_enabled()
            || handle.entry.retire_when_unused
            || handle.requires_dedicated_consumers()
            || !handle.allows_additional_channels()
            || !handle.has_open_transport()
            || (handle.has_terminal_consumer() && !handle.entry.first_visible_terminal_started())
        {
            return;
        }
        let runtime = self
            .inner
            .idle_task_runtime
            .read()
            .clone()
            .or_else(|| TokioHandle::try_current().ok());
        let Some(runtime) = runtime else {
            return;
        };
        let Some(lifetime) = handle.entry.try_begin_remote_env_detection(retry) else {
            return;
        };
        runtime.spawn(async move {
            tokio::select! {
                biased;
                _ = lifetime.cancelled() => {}
                _ = handle.ensure_remote_env() => {}
            }
        });
    }

    fn emit_connection_status_changed(
        &self,
        connection_id: &str,
        status: &str,
        affected_children: Vec<String>,
    ) -> bool {
        let Some(handle) = self.get(connection_id) else {
            return false;
        };
        {
            let mut last_status = handle.entry.last_emitted_status.write();
            if last_status.as_deref() == Some(status) {
                return false;
            }
            *last_status = Some(status.to_string());
        }
        if let Some(emitter) = self.inner.node_event_emitter.read().clone() {
            emitter.emit_connection_status_changed(
                connection_id.to_string(),
                status.to_string(),
                affected_children,
            );
        }
        true
    }

    pub fn set_parent_connection_id(
        &self,
        connection_id: &str,
        parent_connection_id: Option<String>,
    ) -> Option<ConnectionInfo> {
        let entry = self.inner.by_id.get(connection_id)?.clone();
        let _ownership_transition = entry.ownership_transition.lock();
        if !self.inner.by_id.contains_key(connection_id) {
            return None;
        }
        let released_parent_ownership = if parent_connection_id.is_none() {
            let parent_consumer = entry.parent_connection_consumer.write().take();
            entry
                .parent_connection_id
                .read()
                .clone()
                .zip(parent_consumer)
        } else {
            None
        };
        *entry.parent_connection_id.write() = parent_connection_id;
        entry.touch();
        if let Some((parent_id, parent_consumer)) = released_parent_ownership {
            self.release(&parent_id, &parent_consumer);
        }
        Some(entry.info())
    }

    pub fn set_parent_connection_ownership(
        &self,
        connection_id: &str,
        parent_connection_id: String,
        parent_consumer: ConnectionConsumer,
    ) -> Option<ConnectionInfo> {
        let entry = self.inner.by_id.get(connection_id)?.clone();
        let _ownership_transition = entry.ownership_transition.lock();
        if !self.inner.by_id.contains_key(connection_id) {
            return None;
        }
        // Parent ownership is linked under the same lifecycle lock used by retirement.
        let old_parent = entry
            .parent_connection_id
            .write()
            .replace(parent_connection_id.clone());
        let old_consumer = entry
            .parent_connection_consumer
            .write()
            .replace(parent_consumer.clone());
        if let Some((old_parent, old_consumer)) = old_parent.zip(old_consumer)
            && (old_parent != parent_connection_id || old_consumer != parent_consumer)
        {
            self.release(&old_parent, &old_consumer);
        }
        entry.touch();
        Some(entry.info())
    }

    // Snapshot only physical parent IDs, not consumer lists or transport handles.
    // Drop all map guards before looking up a child or changing its state.
    fn descendant_edges(&self, root: &str) -> Vec<(String, String)> {
        if self.get(root).is_none() {
            return Vec::new();
        }
        let mut children = HashMap::<String, Vec<String>>::new();
        for entry in self.inner.entries() {
            if let Some(parent) = entry.parent_connection_id.read().as_ref() {
                children
                    .entry(parent.clone())
                    .or_default()
                    .push(entry.connection_id.clone());
            }
        }

        let mut edges = Vec::new();
        let mut stack = vec![root.to_owned()];
        while let Some(parent) = stack.pop() {
            // Each connection has one parent. Consuming each adjacency list once
            // and excluding the root also bounds traversal through a stale cycle.
            for child in children.remove(&parent).into_iter().flatten() {
                if child == root
                    || !self.get(&child).is_some_and(|handle| {
                        handle.entry.parent_connection_id.read().as_ref() == Some(&parent)
                    })
                {
                    continue;
                }
                stack.push(child.clone());
                edges.push((parent.clone(), child));
            }
        }
        edges
    }

    pub fn descendant_connection_ids(&self, root: &str) -> Vec<String> {
        self.descendant_edges(root)
            .into_iter()
            .map(|(_, id)| id)
            .collect()
    }

    pub fn descendant_connection_infos(&self, root_connection_id: &str) -> Vec<ConnectionInfo> {
        self.descendant_connection_ids(root_connection_id)
            .into_iter()
            .filter_map(|id| self.get(&id).map(|handle| handle.info()))
            .collect()
    }

    pub fn retire_connection(&self, connection_id: &str) -> Option<ConnectionInfo> {
        let handle = self.get(connection_id)?;
        self.detach_connection(&handle, RetirementCondition::Unconditional)
            .then(|| handle.info())
    }

    fn detach_connection(
        &self,
        handle: &SshConnectionHandle,
        condition: RetirementCondition,
    ) -> bool {
        let entry = &handle.entry;
        let _ownership_transition = entry.ownership_transition.lock();
        // Check eligibility while removing the slot so a new consumer either wins the
        // old transport or obtains a new one before asynchronous teardown starts.
        let removed = self.inner.by_id.remove_if(&entry.connection_id, |_, slot| {
            Arc::ptr_eq(slot, entry)
                && match condition {
                    RetirementCondition::Unconditional => true,
                    RetirementCondition::ChildOf(ref parent) => {
                        entry.parent_connection_id.read().as_ref() == Some(parent)
                    }
                    RetirementCondition::Unowned(generation) => {
                        entry.idle_generation() == generation
                            && entry.ref_count.load(Ordering::SeqCst) == 0
                    }
                    RetirementCondition::Idle(generation) => {
                        entry.idle_generation() == generation
                            && self.has_only_idle_owners(entry)
                            && (entry.retire_when_unused || !entry.is_keep_alive())
                            && matches!(*entry.state.read(), ConnectionState::Idle)
                    }
                    RetirementCondition::DiscoveryUnused => {
                        entry.config.discovery_origin.is_some() && self.has_only_idle_owners(entry)
                    }
                }
        });
        if removed.is_none() {
            return false;
        }
        self.inner.sampling_sessions.forget(&entry.connection_id);
        if !entry.retire_when_unused {
            self.inner
                .by_key
                .remove_if(&entry.key, |_, current| current == &entry.connection_id);
        }
        entry.cancel_idle_timer();
        let parent_consumer = entry.parent_connection_consumer.write().take();
        entry.discovery_watch.lock().take();
        if entry.config.discovery_origin.is_some() {
            // Retired handles are still inspectable; they cannot pin the source or lend this socket.
            entry.physical.write().clear_transport();
            entry.discovery_ownership.lock().take();
        }
        let parent_ownership = entry
            .parent_connection_id
            .read()
            .clone()
            .zip(parent_consumer);
        if let Some((parent_id, parent_consumer)) = parent_ownership {
            self.release(&parent_id, &parent_consumer);
        }
        true
    }

    fn retire_unused_discovery(&self, handle: &SshConnectionHandle, reason: &'static str) -> bool {
        if !self.detach_connection(handle, RetirementCondition::DiscoveryUnused) {
            return false;
        }
        if let Some(runtime) = self.idle_runtime() {
            let registry = self.clone();
            let handle = handle.clone();
            runtime.spawn(async move { registry.finish_idle_retirement(handle, reason).await });
        }
        true
    }

    pub(crate) fn retire_discovery_after_authority_change(&self, connection_id: &str) {
        if let Some(handle) = self.get(connection_id) {
            self.retire_unused_discovery(&handle, "discovery authority changed");
        }
    }

    pub fn mark_link_down_cascade(&self, root_connection_id: &str) -> Vec<ConnectionInfo> {
        self.link_down(root_connection_id, "link down", None)
    }

    fn link_down(
        &self,
        root_connection_id: &str,
        reason: &str,
        mut retired: Option<&mut Vec<(SshConnectionHandle, Option<SshTransportIdentity>)>>,
    ) -> Vec<ConnectionInfo> {
        let Some(root) = self.get(root_connection_id) else {
            return Vec::new();
        };
        let was_down = root.state() == ConnectionState::LinkDown;
        let descendants = self.descendant_edges(root_connection_id);
        let mut affected_children = Vec::with_capacity(descendants.len());
        let mut changed = Vec::new();
        for (parent, connection_id) in std::iter::once((None, root_connection_id.to_owned())).chain(
            descendants
                .into_iter()
                .map(|(parent, id)| (Some(parent), id)),
        ) {
            let Some(handle) = self.get(&connection_id) else {
                continue;
            };
            if !matches!(
                handle.state(),
                ConnectionState::Active
                    | ConnectionState::Idle
                    | ConnectionState::Connecting
                    | ConnectionState::Reconnecting
                    | ConnectionState::LinkDown
            ) {
                continue;
            }
            let identity = handle.transport_identity();
            if let Some(info) = self.mark_state_inner(
                &connection_id,
                ConnectionState::LinkDown,
                false,
                "",
                parent.as_deref(),
            ) {
                if parent.is_some() {
                    affected_children.push(connection_id);
                }
                if let Some(retired) = retired.as_mut() {
                    retired.push((handle, identity));
                }
                changed.push(info);
            }
        }
        if !changed.is_empty() {
            // Tauri emits one `connection_status_changed` event for the root
            // connection and carries descendant connection ids in
            // `affected_children`; child UI state is derived from that payload.
            let emitted_status = self.emit_connection_status_changed(
                root_connection_id,
                "link_down",
                affected_children,
            );
            let emitter = self.inner.node_event_emitter.read().clone();
            if (emitted_status || !was_down)
                && let Some(emitter) = emitter
            {
                let _ = emitter.emit_state_from_connection(
                    root_connection_id,
                    &ConnectionState::LinkDown,
                    reason,
                );
            }
        }
        changed
    }

    pub async fn mark_transport_lost_cascade(
        &self,
        root_connection_id: &str,
        reason: impl AsRef<str>,
    ) -> Vec<ConnectionInfo> {
        let mut retired = Vec::new();
        let changed = self.link_down(root_connection_id, reason.as_ref(), Some(&mut retired));
        for (handle, identity) in retired {
            handle.clear_physical_if_current(Some(identity)).await;
        }
        changed
    }

    pub async fn probe_active_connections(&self, timeout: Duration) -> Vec<ConnectionInfo> {
        self.probe_active_connections_with_force(timeout, true)
            .await
    }

    pub async fn probe_active_connections_with_force(
        &self,
        timeout: Duration,
        force: bool,
    ) -> Vec<ConnectionInfo> {
        self.probe_network_round(
            timeout,
            force,
            &HashSet::new(),
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
    }

    pub async fn probe_network_round(
        &self,
        timeout: Duration,
        force: bool,
        visible: &HashSet<String>,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Vec<ConnectionInfo> {
        use futures_util::{StreamExt, stream};
        const PROBE_CONCURRENCY: usize = 8;
        // Futures belong to this round and are cancelled together on shutdown.
        let mut candidates = self
            .inner
            .entries()
            .filter(|entry| {
                entry.accepts_active_probe()
                    || (force
                        && entry
                            .config
                            .ssh_channel_strategy
                            .requires_dedicated_consumers()
                        && matches!(
                            *entry.state.read(),
                            ConnectionState::Idle | ConnectionState::Active
                        ))
            })
            .map(|entry| SshConnectionHandle {
                entry: entry.value().clone(),
            })
            .collect::<Vec<_>>();
        if force && !visible.is_empty() {
            candidates.sort_by_key(|h| !visible.contains(h.connection_id()));
        }
        let probes = stream::iter(candidates)
            .map(|handle| async move {
                let identity = handle.transport_identity();
                // Cancel outstanding I/O, never the retirement of a confirmed dead transport.
                if cancel.is_cancelled() {
                    return Vec::new();
                }
                // Single-channel appliances cannot receive SSH global requests.
                let result = if handle.requires_dedicated_consumers() {
                    (!handle.has_open_transport() && identity.is_some())
                        .then_some(ProbeConnectionStatus::Dead)
                } else {
                    cancel
                        .run_until_cancelled(
                            self.probe_active_connection(&handle, timeout, force, &identity),
                        )
                        .await
                };
                if result == Some(ProbeConnectionStatus::Dead)
                    && !cancel.is_cancelled()
                    && matches!(
                        handle.state(),
                        ConnectionState::Active | ConnectionState::Idle
                    )
                    && handle.transport_identity() == identity
                    && self
                        .get(handle.connection_id())
                        .is_some_and(|live| Arc::ptr_eq(&live.entry, &handle.entry))
                {
                    self.mark_transport_lost_cascade(
                        handle.connection_id(),
                        "keepalive probe failed",
                    )
                    .await
                } else {
                    Vec::new()
                }
            })
            .buffer_unordered(PROBE_CONCURRENCY);
        futures_util::pin_mut!(probes);
        let mut changed = Vec::new();
        let mut seen = HashSet::new();
        while let Some(result) = probes.next().await {
            changed.extend(
                result
                    .into_iter()
                    .filter(|info| seen.insert(info.connection_id.clone())),
            );
        }
        changed
    }

    async fn probe_active_connection(
        &self,
        handle: &SshConnectionHandle,
        timeout: Duration,
        force: bool,
        identity: &Option<SshTransportIdentity>,
    ) -> ProbeConnectionStatus {
        if !matches!(
            handle.state(),
            ConnectionState::Active | ConnectionState::Idle
        ) {
            return ProbeConnectionStatus::NotApplicable;
        }
        let custom_interval_secs = handle.config().keep_alive_interval_secs;
        if !force
            && custom_interval_secs
                != oxideterm_connections::DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS
        {
            let interval = Duration::from_secs(u64::from(custom_interval_secs.max(1)));
            if handle
                .entry
                .last_active_probe_at
                .lock()
                .is_some_and(|last| last.elapsed() < interval)
            {
                return ProbeConnectionStatus::Alive;
            }
        }
        *handle.entry.last_active_probe_at.lock() = Some(std::time::Instant::now());

        let effective_timeout =
            effective_active_probe_timeout(timeout, handle.recent_rtt(ACTIVE_PROBE_RTT_MAX_AGE));
        let fail_threshold = u64::from(handle.config().keep_alive_count_max.max(1));

        let result = handle
            .probe_active_round_trip(effective_timeout, force)
            .await;
        if &handle.transport_identity() != identity {
            return ProbeConnectionStatus::NotApplicable;
        }
        match result {
            KeepaliveProbeResult::Ok => {
                handle.entry.reset_heartbeat_failures();
                handle.entry.touch();
                ProbeConnectionStatus::Alive
            }
            KeepaliveProbeResult::Timeout => {
                let failures = handle.entry.increment_heartbeat_failures();
                if failures < fail_threshold {
                    return ProbeConnectionStatus::Alive;
                }
                ProbeConnectionStatus::Dead
            }
            KeepaliveProbeResult::IoError => {
                // Tauri's app-level heartbeat confirms an IO error with a
                // 1.5s quick probe before emitting link_down.
                if matches!(
                    handle.state(),
                    ConnectionState::Disconnecting | ConnectionState::Disconnected
                ) {
                    return ProbeConnectionStatus::NotApplicable;
                }
                sleep(Duration::from_millis(1500)).await;
                if &handle.transport_identity() != identity
                    || matches!(
                        handle.state(),
                        ConnectionState::Disconnecting | ConnectionState::Disconnected
                    )
                {
                    return ProbeConnectionStatus::NotApplicable;
                }
                let confirmation = handle.probe_alive(effective_timeout).await;
                if &handle.transport_identity() != identity {
                    return ProbeConnectionStatus::NotApplicable;
                }
                match confirmation {
                    KeepaliveProbeResult::Ok => {
                        handle.entry.reset_heartbeat_failures();
                        handle.entry.touch();
                        ProbeConnectionStatus::Alive
                    }
                    KeepaliveProbeResult::Timeout | KeepaliveProbeResult::IoError => {
                        ProbeConnectionStatus::Dead
                    }
                }
            }
        }
    }

    pub async fn probe_single_connection(
        &self,
        connection_id: &str,
        timeout: Duration,
    ) -> ProbeConnectionStatus {
        let Some(handle) = self.get(connection_id) else {
            return ProbeConnectionStatus::NotFound;
        };
        let state = handle.state();
        match state {
            ConnectionState::Active | ConnectionState::Idle | ConnectionState::LinkDown => {}
            ConnectionState::Connecting
            | ConnectionState::Reconnecting
            | ConnectionState::Disconnecting
            | ConnectionState::Disconnected
            | ConnectionState::Error(_) => return ProbeConnectionStatus::NotApplicable,
        }
        if handle
            .config()
            .ssh_channel_strategy
            .requires_dedicated_consumers()
        {
            return ProbeConnectionStatus::NotApplicable;
        }

        if !handle.has_open_transport() {
            return ProbeConnectionStatus::Dead;
        }
        let identity = handle.transport_identity();
        let mut result = handle.probe_alive(timeout).await;
        if matches!(result, KeepaliveProbeResult::Timeout)
            && matches!(state, ConnectionState::LinkDown)
        {
            sleep(Duration::from_millis(1500)).await;
            if handle.transport_identity() != identity || !handle.has_open_transport() {
                return ProbeConnectionStatus::Dead;
            }
            result = handle.probe_alive(timeout).await;
        }
        // Only the current reconnect job may commit the result.
        if matches!(result, KeepaliveProbeResult::Ok)
            && handle.transport_identity() == identity
            && handle.has_open_transport()
        {
            ProbeConnectionStatus::Alive
        } else {
            ProbeConnectionStatus::Dead
        }
    }

    pub fn recover_probed_transport(
        &self,
        id: &str,
        expected: &SshTransportIdentity,
    ) -> Option<ConnectionInfo> {
        let slot = self.inner.by_id.get_mut(id)?;
        let handle = SshConnectionHandle {
            entry: slot.value().clone(),
        };
        if !handle.has_open_transport() {
            return None;
        }
        let physical = slot.physical.read();
        if physical
            .transport
            .as_ref()
            .map(|t| SshTransportIdentity(Arc::downgrade(t)))
            .as_ref()
            != Some(expected)
        {
            return None;
        }
        let mut state = slot.state.write();
        if !matches!(
            *state,
            ConnectionState::Active | ConnectionState::Idle | ConnectionState::LinkDown
        ) {
            return None;
        }
        let from = connection_state_label(&state);
        *state = ConnectionState::Active;
        slot.reset_heartbeat_failures();
        slot.touch();
        drop(state);
        drop(physical);
        if from != connection_state_label(&ConnectionState::Active) {
            slot.audit_observation(
                "ssh_connection_state",
                &serde_json::json!({"from": from, "to": connection_state_label(&ConnectionState::Active)}).to_string(),
            );
        }
        let info = slot.info();
        let entry = Arc::clone(&slot);
        drop(slot);
        if entry.first_visible_terminal_started() {
            self.maybe_spawn_remote_env_detection(entry, false);
        }
        Some(info)
    }

    pub fn acquire_sftp_session(
        &self,
        connection_id: &str,
        consumer_id: impl Into<String>,
    ) -> Option<SshConnectionHandle> {
        self.acquire_consumer_for_connection(
            connection_id,
            ConnectionConsumer::Sftp(consumer_id.into()),
        )
    }

    pub fn lease_consumer(
        &self,
        connection_id: &str,
        consumer: ConnectionConsumer,
    ) -> Option<ConnectionConsumerLease> {
        let (handle, _) = self.attach_consumer(connection_id, &consumer, true, false)?;
        Some(ConnectionConsumerLease::new(self.clone(), handle, consumer))
    }

    pub(crate) fn lease_connection_handoff(
        &self,
        connection_id: &str,
    ) -> Option<ConnectionConsumerLease> {
        let consumer = ConnectionConsumer::NodeRouter(format!("handoff:{}", Uuid::new_v4()));
        // Ownership crosses a queue here; the eventual channel is admitted by its own operation.
        let (handle, _) = self.attach_consumer(connection_id, &consumer, true, true)?;
        Some(ConnectionConsumerLease::new(self.clone(), handle, consumer))
    }

    pub fn admit_initial_terminal(&self, connection_id: &str) -> Option<TerminalRouteAdmission> {
        let route = self.pin_terminal(connection_id, true)?;
        if route.lease.handle().config().discovery_origin.is_some()
            && route
                .lease
                .handle()
                .entry
                .initial_terminal_admitted
                .swap(true, Ordering::AcqRel)
        {
            return None;
        }
        Some(route)
    }

    pub fn admit_terminal(&self, connection_id: &str) -> Option<TerminalRouteAdmission> {
        self.pin_terminal(connection_id, false)
    }

    fn pin_terminal(
        &self,
        connection_id: &str,
        initial_terminal: bool,
    ) -> Option<TerminalRouteAdmission> {
        let consumer = ConnectionConsumer::NodeRouter(format!("pane:{}", Uuid::new_v4()));
        let (handle, physical) =
            self.attach_consumer(connection_id, &consumer, true, initial_terminal)?;
        Some(TerminalRouteAdmission {
            lease: Arc::new(ConnectionConsumerLease::new(self.clone(), handle, consumer)),
            physical,
        })
    }

    pub(crate) fn attach_admitted_terminal(
        &self,
        connection_id: &str,
        consumer: &ConnectionConsumer,
        admission: &TerminalRouteAdmission,
    ) -> Option<SshConnectionHandle> {
        let slot = self.inner.by_id.get(connection_id)?;
        let handle = admission.lease.handle();
        if !matches!(consumer, ConnectionConsumer::Terminal(_))
            || !Arc::ptr_eq(&slot, &handle.entry)
            || !admission.current()
            || !slot.attach_consumer(consumer)
        {
            return None;
        }
        slot.touch();
        Some(handle.clone())
    }

    pub fn acquire_consumer_for_connection(
        &self,
        connection_id: &str,
        consumer: ConnectionConsumer,
    ) -> Option<SshConnectionHandle> {
        self.attach_consumer(connection_id, &consumer, false, false)
            .map(|(handle, _)| handle)
    }

    fn attach_consumer(
        &self,
        connection_id: &str,
        consumer: &ConnectionConsumer,
        require_new: bool,
        allow_discovery_handoff: bool,
    ) -> Option<(SshConnectionHandle, Option<Weak<dyn Any + Send + Sync>>)> {
        let slot = self.inner.by_id.get(connection_id)?;
        let handle = SshConnectionHandle {
            entry: slot.clone(),
        };
        if let Some(origin) = &handle.config().discovery_origin
            && ((!allow_discovery_handoff && !origin.allows_asset_channels())
                || !origin.consumer_authority_current()
                || !matches!(
                    handle.state(),
                    ConnectionState::Active | ConnectionState::Idle
                )
                || !handle.has_open_transport())
        {
            return None;
        }
        if !slot.attach_consumer(consumer) && require_new {
            return None;
        }
        slot.touch();
        let physical = slot.physical.read().transport.as_ref().map(Arc::downgrade);
        Some((handle, physical))
    }

    pub fn mark_sftp_session(
        &self,
        connection_id: &str,
        ready: bool,
        cwd: Option<String>,
    ) -> Option<SftpSessionState> {
        let handle = self.get(connection_id)?;
        let state = SftpSessionState { ready, cwd };
        *handle.entry.sftp_state.write() = state.clone();
        handle.entry.touch();
        Some(state)
    }

    pub fn sftp_session_state(&self, connection_id: &str) -> Option<SftpSessionState> {
        let handle = self.get(connection_id)?;
        Some(handle.entry.sftp_state.read().clone())
    }

    pub fn get(&self, connection_id: &str) -> Option<SshConnectionHandle> {
        Some(SshConnectionHandle {
            entry: LazyLock::get(&self.inner.by_id)?
                .get(connection_id)?
                .clone(),
        })
    }

    pub(crate) fn connection_handles(&self) -> Vec<SshConnectionHandle> {
        self.inner
            .entries()
            .map(|entry| SshConnectionHandle {
                entry: entry.value().clone(),
            })
            .collect()
    }

    pub fn has_dedicated_transports(&self) -> bool {
        self.inner.entries().any(|entry| {
            entry
                .config
                .ssh_channel_strategy
                .requires_dedicated_consumers()
                && matches!(
                    *entry.state.read(),
                    ConnectionState::Idle | ConnectionState::Active
                )
        })
    }

    pub fn has_probe_candidates(&self) -> bool {
        self.inner
            .entries()
            .any(|entry| entry.accepts_active_probe())
    }

    pub fn list(&self) -> Vec<ConnectionInfo> {
        self.inner.entries().map(|entry| entry.info()).collect()
    }

    pub fn list_connection_summaries(&self) -> Vec<ConnectionPoolEntrySummary> {
        let mut summaries = self
            .inner
            .entries()
            .map(|entry| ConnectionPoolEntrySummary::from_snapshot(entry.summary_snapshot().0))
            .collect::<Vec<_>>();
        Self::sort_summaries(&mut summaries);
        summaries
    }

    fn sort_summaries(summaries: &mut [ConnectionPoolEntrySummary]) {
        summaries.sort_by(|left, right| {
            left.username
                .cmp(&right.username)
                .then_with(|| left.host.cmp(&right.host))
                .then_with(|| left.port.cmp(&right.port))
                .then_with(|| left.id.cmp(&right.id))
        });
    }

    pub fn set_keep_alive(&self, connection_id: &str, keep_alive: bool) -> Option<ConnectionInfo> {
        let entry = self.inner.by_id.get_mut(connection_id)?;
        entry.set_keep_alive(keep_alive);
        if keep_alive {
            entry.cancel_idle_timer();
        } else if matches!(*entry.state.read(), ConnectionState::Idle)
            && self.has_only_idle_owners(&entry)
        {
            self.start_idle_timer_for_entry(entry.clone());
        }
        entry.touch();
        Some(entry.info())
    }

    fn idle_runtime(&self) -> Option<TokioHandle> {
        self.inner
            .idle_task_runtime
            .read()
            .clone()
            .or_else(|| TokioHandle::try_current().ok())
    }

    fn start_idle_timer_for_entry(&self, entry: Arc<ConnectionEntry>) {
        let connection_id = entry.connection_id.clone();
        entry.cancel_idle_timer();
        let generation = entry.idle_generation();
        entry.set_state(ConnectionState::Idle);
        entry.touch();
        if let Some(emitter) = self.inner.node_event_emitter.read().clone() {
            // Tauri immediately exposes Active -> Idle before the timeout
            // starts; the eventual timeout is a separate disconnected event.
            let _ = emitter.emit_state_from_connection(
                &connection_id,
                &ConnectionState::Idle,
                "idle (timer started)",
            );
        }

        let Some(timeout) = entry.pool_config.read().idle_timeout else {
            return;
        };
        let Some(runtime) = self.idle_runtime() else {
            return;
        };

        let registry = Arc::downgrade(&self.inner);
        let (cancel, cancelled) = oneshot::channel();
        *entry.idle_timer_cancel.lock() = Some(cancel);
        runtime.spawn(async move {
            if !timeout.is_zero() {
                tokio::select! {
                    _ = cancelled => return,
                    _ = sleep(timeout) => {}
                }
            }
            if let Some(inner) = registry.upgrade() {
                SshConnectionRegistry { inner }
                    .disconnect_if_idle_timeout(&connection_id, generation)
                    .await;
            }
        });
    }

    async fn disconnect_if_idle_timeout(&self, root_connection_id: &str, generation: u64) {
        let Some(root) = self.get(root_connection_id) else {
            return;
        };
        if root.entry.idle_generation() != generation
            || !self.has_only_idle_owners(&root.entry)
            || root.entry.is_keep_alive()
            || !matches!(root.state(), ConnectionState::Idle)
        {
            return;
        }

        let descendants = self.descendant_edges(root_connection_id);
        if !self.detach_connection(&root, RetirementCondition::Idle(generation)) {
            return;
        }
        let mut affected_children = Vec::with_capacity(descendants.len());
        for (parent_id, connection_id) in descendants.into_iter().rev() {
            if let Some(child) = self.get(&connection_id)
                && self.detach_connection(&child, RetirementCondition::ChildOf(parent_id))
            {
                affected_children.push(connection_id);
                self.finish_idle_retirement(child, "ancestor idle timeout cascade")
                    .await;
            }
        }
        affected_children.reverse();
        self.finish_idle_retirement(root, "idle timeout").await;
        if let Some(emitter) = self.inner.node_event_emitter.read().clone() {
            emitter.emit_connection_status_changed(
                root_connection_id.to_string(),
                "disconnected".to_string(),
                affected_children,
            );
        }
    }

    async fn finish_idle_retirement(&self, handle: SshConnectionHandle, reason: &str) {
        let connection_id = handle.connection_id();
        let emitter = self.inner.node_event_emitter.read().clone();
        handle.clear_physical().await;
        handle.entry.set_state(ConnectionState::Disconnected);
        if let Some(emitter) = emitter {
            emitter.emit_idle_retirement(connection_id, reason);
            emitter.unregister(connection_id);
        }
    }

    pub fn stats(&self) -> ConnectionPoolStats {
        let mut stats = ConnectionPoolStats::default();
        for entry in self.inner.entries() {
            stats.total += 1;
            match &*entry.state.read() {
                ConnectionState::Active => stats.active += 1,
                ConnectionState::Idle => stats.idle += 1,
                ConnectionState::LinkDown => stats.link_down += 1,
                ConnectionState::Reconnecting => stats.reconnecting += 1,
                ConnectionState::Disconnected | ConnectionState::Disconnecting => {
                    stats.disconnected += 1;
                }
                ConnectionState::Error(_) => stats.errored += 1,
                ConnectionState::Connecting => {}
            }
        }
        stats
    }

    pub fn monitor_stats(&self) -> ConnectionPoolMonitorStats {
        let idle_timeout_secs = self
            .inner
            .config
            .read()
            .idle_timeout
            .map(|duration| duration.as_secs());
        let snapshots = self
            .inner
            .entries()
            .map(|entry| entry.monitor_snapshot())
            .collect::<Vec<_>>();

        ConnectionPoolMonitorStats::from_snapshots(snapshots, idle_timeout_secs)
    }

    pub fn monitor_pool_snapshot(
        &self,
        include_topology: bool,
    ) -> (
        ConnectionPoolMonitorStats,
        Vec<ConnectionPoolEntrySummary>,
        Option<ConnectionTopologySnapshot>,
    ) {
        let idle_timeout = self.inner.config.read().idle_timeout.map(|d| d.as_secs());
        let mut summaries = Vec::new();
        let mut nodes = include_topology.then(Vec::new);
        let rows = self.inner.entries().map(|entry| {
            let (summary, consumers, status) = entry.summary_snapshot();
            let row = PoolConnectionMonitorSnapshot {
                is_active: matches!(summary.state, ConnectionPoolEntryState::Active),
                is_idle: matches!(summary.state, ConnectionPoolEntryState::Idle),
                is_reconnecting: matches!(summary.state, ConnectionPoolEntryState::Reconnecting),
                is_link_down: matches!(summary.state, ConnectionPoolEntryState::LinkDown),
                ref_count: summary.ref_count,
                has_sftp_session: summary.has_sftp_session,
                terminal_count: summary.terminal_count,
            };
            if let Some(nodes) = &mut nodes {
                nodes.push(ConnectionTopologyNode {
                    connection_id: summary.id.clone(),
                    parent_connection_id: summary.parent_connection_id.clone(),
                    host: summary.host.clone(),
                    port: summary.port,
                    username: summary.username.clone(),
                    status,
                    depth: 0,
                    ref_count: summary.ref_count,
                    consumers,
                });
            }
            summaries.push(ConnectionPoolEntrySummary::from_snapshot(summary));
            row
        });
        let stats = ConnectionPoolMonitorStats::from_snapshots(rows, idle_timeout);
        Self::sort_summaries(&mut summaries);
        (stats, summaries, nodes.map(Self::build_topology))
    }

    pub fn connection_topology_snapshot(&self) -> ConnectionTopologySnapshot {
        let nodes = self
            .inner
            .entries()
            .map(|entry| {
                let (row, consumers, status) = entry.summary_snapshot();
                ConnectionTopologyNode {
                    connection_id: row.id,
                    parent_connection_id: row.parent_connection_id,
                    host: row.host,
                    port: row.port,
                    username: row.username,
                    status,
                    depth: 0,
                    ref_count: row.ref_count,
                    consumers,
                }
            })
            .collect();
        Self::build_topology(nodes)
    }

    fn build_topology(mut nodes: Vec<ConnectionTopologyNode>) -> ConnectionTopologySnapshot {
        let depths = topology_depths(&nodes);
        for (node, depth) in nodes.iter_mut().zip(depths) {
            node.depth = depth;
        }
        nodes.sort_by(|left, right| {
            left.depth
                .cmp(&right.depth)
                .then_with(|| left.parent_connection_id.cmp(&right.parent_connection_id))
                .then_with(|| left.host.cmp(&right.host))
                .then_with(|| left.connection_id.cmp(&right.connection_id))
        });

        let known_ids = nodes
            .iter()
            .map(|node| node.connection_id.as_str())
            .collect::<HashSet<_>>();
        let mut edges = nodes
            .iter()
            .filter_map(|info| {
                let parent_id = info.parent_connection_id.as_ref()?;
                known_ids
                    .contains(parent_id.as_str())
                    .then(|| ConnectionTopologyEdge {
                        parent_connection_id: parent_id.clone(),
                        child_connection_id: info.connection_id.clone(),
                    })
            })
            .collect::<Vec<_>>();
        edges.sort_by(|left, right| {
            left.parent_connection_id
                .cmp(&right.parent_connection_id)
                .then_with(|| left.child_connection_id.cmp(&right.child_connection_id))
        });

        ConnectionTopologySnapshot::new(nodes, edges)
    }
}

fn topology_depths(infos: &[ConnectionTopologyNode]) -> Vec<usize> {
    let parents = infos
        .iter()
        .map(|info| {
            (
                info.connection_id.as_str(),
                info.parent_connection_id.as_deref(),
            )
        })
        .collect::<HashMap<_, _>>();
    let mut depths = Vec::with_capacity(infos.len());
    for info in infos {
        let depth = topology_depth_for(info.connection_id.as_str(), &parents, &mut HashSet::new());
        depths.push(depth);
    }
    depths
}

fn topology_depth_for<'a>(
    connection_id: &'a str,
    parents: &HashMap<&'a str, Option<&'a str>>,
    seen: &mut HashSet<&'a str>,
) -> usize {
    if !seen.insert(connection_id) {
        return 0;
    }
    let Some(Some(parent_id)) = parents.get(connection_id) else {
        return 0;
    };
    if !parents.contains_key(parent_id) {
        return 0;
    }
    topology_depth_for(parent_id, parents, seen).saturating_add(1)
}

fn topology_consumer_summary(
    consumers: &[ConnectionConsumer],
) -> ConnectionTopologyConsumerSummary {
    let mut summary = ConnectionTopologyConsumerSummary::default();
    for consumer in consumers {
        match consumer {
            ConnectionConsumer::Terminal(_) => summary.terminals += 1,
            ConnectionConsumer::Sftp(_) => summary.sftp += 1,
            ConnectionConsumer::PortForward(_) | ConnectionConsumer::X11Forward(_) => {
                summary.port_forwards += 1
            }
            // Monitor leases are visible as isolated transports but do not
            // masquerade as terminal, SFTP, IDE, or forwarding ownership.
            ConnectionConsumer::Monitor(_) => {}
            ConnectionConsumer::Ide(_) => summary.ide += 1,
            ConnectionConsumer::NodeRouter(_) => summary.node_router += 1,
            ConnectionConsumer::PublicMcp(_) => summary.public_mcp += 1,
            // Terminal bootstrap transports are short-lived, not topology capabilities.
            ConnectionConsumer::MoshBootstrap(_) | ConnectionConsumer::EtBootstrap(_) => {}
        }
    }
    summary
}

fn effective_active_probe_timeout(base: Duration, recent_rtt: Option<Duration>) -> Duration {
    // Allow at least 3x recent RTT (capped below the keepalive interval) so
    // transient retransmission spikes on high-latency links do not flap into
    // false reconnects while never shrinking below the configured base timeout.
    let rtt_budget = recent_rtt
        .map(|rtt| rtt.saturating_mul(3).min(ACTIVE_PROBE_MAX_TIMEOUT))
        .unwrap_or(Duration::ZERO);
    base.max(rtt_budget)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RemoteEnvTimeouts {
    phase_a: Duration,
    phase_b: Duration,
    total: Duration,
}

fn remote_env_timeouts_for_rtt(rtt: Option<Duration>) -> RemoteEnvTimeouts {
    // Only stretch detection budgets when this transport already has a fresh
    // RTT sample; never spawn an extra probe channel just to size timeouts.
    let extra = rtt
        .map(|sample| sample.min(REMOTE_ENV_MAX_RTT_SLACK))
        .unwrap_or(Duration::ZERO);
    let phase_a = REMOTE_ENV_PHASE_A_TIMEOUT + extra;
    let phase_b = REMOTE_ENV_PHASE_B_TIMEOUT + extra;
    RemoteEnvTimeouts {
        phase_a,
        phase_b,
        total: phase_a + phase_b,
    }
}

pub(crate) fn is_fish_login_shell(shell: &str) -> bool {
    let trimmed = shell.trim();
    let binary = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    binary.eq_ignore_ascii_case("fish") || binary.eq_ignore_ascii_case("fish.exe")
}

// Explicit retries reuse the selected channel type and only repeat identification.
async fn identify_environment(handle: &SshConnectionHandle) -> RemoteEnvInfo {
    if !handle.remote_env_detection_enabled() {
        return RemoteEnvInfo::unknown();
    }
    let (gate, lifetime) = {
        let physical = handle.entry.physical.read();
        (physical.identification.clone(), physical.lifetime.clone())
    };
    let _exclusive = gate.lock().await;
    {
        let physical = handle.entry.physical.read();
        if !Arc::ptr_eq(&physical.identification, &gate) {
            return RemoteEnvInfo::unknown();
        }
        if let Some(env) = physical.remote_env.clone() {
            return env;
        }
        if physical.probe_failure.is_some() {
            return RemoteEnvInfo::unknown();
        }
    }
    let timeouts = remote_env_timeouts_for_rtt(handle.recent_rtt(REMOTE_ENV_RTT_MAX_AGE));
    let mut attempts = Vec::new();
    let mut opened = None;
    let env = if let Ok((kind, shell)) = handle.prepare_command(&mut attempts).await {
        opened = shell;
        let mut probe = ProbeCapture::for_connection(handle);
        let result = tokio::select! {
            biased;
            _ = lifetime.cancelled() => return RemoteEnvInfo::unknown(),
            env = detect_remote_env_attempt(handle, opened.as_mut(), timeouts, &mut probe) => env,
        };
        if result.os_type.eq_ignore_ascii_case("unknown") {
            attempts.clear();
            attempts.push((kind, probe.finish()));
        }
        result
    } else {
        RemoteEnvInfo::unknown()
    };

    if let Some(mut shell) = opened {
        let _ = tokio::time::timeout(REMOTE_ENV_CLOSE_TIMEOUT, shell.close()).await;
    }
    let mut physical = handle.entry.physical.write();
    if !Arc::ptr_eq(&physical.identification, &gate) {
        return RemoteEnvInfo::unknown();
    }
    physical.detection_started = false;
    if let Some(current) = physical.remote_env.clone() {
        return current;
    }
    let detected = !env.os_type.eq_ignore_ascii_case("unknown");
    if detected {
        physical.remote_env = Some(env.clone());
        physical.probe_failure = None;
    } else {
        physical.probe_failure = Some(Arc::new(RemoteEnvDiagnostics { attempts }));
    }
    drop(physical);
    drop(_exclusive);
    if detected {
        handle.entry.emit_environment_ready();
    } else {
        handle.entry.environment_finished.notify_waiters();
        handle.notify_command_change();
    }
    env
}

async fn detect_remote_env_attempt(
    handle: &SshConnectionHandle,
    shell: Option<&mut crate::SshShellChannel>,
    timeouts: RemoteEnvTimeouts,
    probe: &mut ProbeCapture,
) -> RemoteEnvInfo {
    tokio::time::timeout(
        timeouts.total,
        detect_remote_env_inner(handle, shell, timeouts, probe),
    )
    .await
    .unwrap_or_else(|_| {
        probe.record_error(&crate::SshTransportError::Timeout);
        RemoteEnvInfo::unknown()
    })
}

async fn run_remote_env_probe(
    handle: &SshConnectionHandle,
    shell: &mut Option<&mut crate::SshShellChannel>,
    probe: &mut ProbeCapture,
    command: &str,
    timeout: Duration,
) -> Result<zeroize::Zeroizing<String>, crate::SshTransportError> {
    match shell.as_deref_mut() {
        Some(shell) => {
            if let Some(active) = probe.active() {
                active.begin_command(command);
            }
            shell
                .sample_until_observed(
                    &format!("{command}\n"),
                    "===END===",
                    timeout,
                    REMOTE_ENV_MAX_OUTPUT_SIZE,
                    probe.active(),
                )
                .await
        }
        None => {
            handle
                .run_command_observed(command, timeout, REMOTE_ENV_MAX_OUTPUT_SIZE, probe.active())
                .await
        }
    }
    .map(zeroize::Zeroizing::new)
    .inspect_err(|error| probe.record_error(error))
}

async fn detect_remote_env_inner(
    handle: &SshConnectionHandle,
    mut shell: Option<&mut crate::SshShellChannel>,
    timeouts: RemoteEnvTimeouts,
    probe: &mut ProbeCapture,
) -> RemoteEnvInfo {
    let phase_a_output = match run_remote_env_probe(
        handle,
        &mut shell,
        probe,
        REMOTE_ENV_PHASE_A_CMD,
        timeouts.phase_a,
    )
    .await
    {
        Ok(output) => output,
        // An overrun without a closing marker consumed the shell. Neither
        // Windows detection nor a business command may write to it again.
        Err(crate::SshTransportError::SampleOutputLimit {
            channel_reusable: false,
        }) => return RemoteEnvInfo::unknown(),
        Err(_) => {
            return run_remote_env_probe(
                handle,
                &mut shell,
                probe,
                REMOTE_ENV_PHASE_B_WINDOWS_CMD,
                timeouts.phase_b,
            )
            .await
            .map(|output| parse_remote_windows_env(&output))
            .unwrap_or_else(|_| RemoteEnvInfo::unknown());
        }
    };

    let raw_platform = parse_remote_platform(&phase_a_output).unwrap_or_default();
    if raw_platform.is_empty() || raw_platform.eq_ignore_ascii_case("unknown") {
        probe.fail(probe.output_failure());
    }
    let is_windows = raw_platform.eq_ignore_ascii_case("windows");
    let phase_b_command = if is_windows {
        REMOTE_ENV_PHASE_B_WINDOWS_CMD
    } else {
        REMOTE_ENV_PHASE_B_UNIX_CMD
    };

    match run_remote_env_probe(handle, &mut shell, probe, phase_b_command, timeouts.phase_b).await {
        Ok(output) if is_windows => parse_remote_windows_env(&output),
        Ok(output) => parse_remote_unix_env(&output, raw_platform),
        Err(crate::SshTransportError::SampleOutputLimit {
            channel_reusable: false,
        }) => RemoteEnvInfo::unknown(),
        Err(_) => RemoteEnvInfo {
            os_type: if is_windows {
                "Windows".to_string()
            } else {
                classify_remote_unix_os(raw_platform)
            },
            os_version: None,
            kernel: None,
            arch: None,
            shell: None,
            home: None,
            zdotdir: None,
            xdg_config_home: None,
            detected_at: remote_env_detected_at(),
        },
    }
}

fn parse_remote_unix_env(output: &str, raw_platform: &str) -> RemoteEnvInfo {
    let os_type = classify_remote_unix_os(raw_platform);
    let env_value = extract_section_between(output, "===ENV===", "===ARCH===")
        .map(clean_remote_env_value)
        .filter(|value| !value.is_empty());
    let arch = extract_section_between(output, "===ARCH===", "===KERNEL===")
        .map(clean_remote_env_value)
        .filter(|value| !value.is_empty());
    let kernel = extract_section_between(output, "===KERNEL===", "===SHELL===")
        .map(clean_remote_env_value)
        .filter(|value| !value.is_empty());
    let shell = extract_section_between(output, "===SHELL===", "===HOME===")
        .map(clean_remote_env_value)
        .filter(|value| !value.is_empty());
    let home = extract_section_between(output, "===HOME===", "===ZDOTDIR===")
        .map(clean_remote_env_value)
        .filter(|value| !value.is_empty());
    let zdotdir = extract_section_between(output, "===ZDOTDIR===", "===XDG_CONFIG_HOME===")
        .map(clean_remote_env_value)
        .filter(|value| !value.is_empty());
    let xdg_config_home = extract_section_between(output, "===XDG_CONFIG_HOME===", "===DISTRO===")
        .map(clean_remote_env_value)
        .filter(|value| !value.is_empty());
    let distro_block =
        extract_section_between(output, "===DISTRO===", "===END===").unwrap_or_default();
    let os_version = extract_os_release_field(distro_block, "PRETTY_NAME")
        .or_else(|| extract_os_release_field(distro_block, "ID"))
        .or(env_value);

    RemoteEnvInfo {
        os_type,
        os_version,
        kernel,
        arch,
        shell,
        home,
        zdotdir,
        xdg_config_home,
        detected_at: remote_env_detected_at(),
    }
}

fn parse_remote_windows_env(output: &str) -> RemoteEnvInfo {
    // POSIX shells can echo the remaining PowerShell probe after its first
    // command fails. Delimiters alone do not establish a Windows platform.
    if extract_section_between(output, "===PLATFORM===", "===ENV===") != Some("Win32NT") {
        return RemoteEnvInfo::unknown();
    }
    RemoteEnvInfo {
        os_type: "Windows".to_string(),
        os_version: extract_section_between(output, "===ENV===", "===ARCH===")
            .map(clean_remote_env_value)
            .filter(|value| !value.is_empty()),
        kernel: None,
        arch: extract_section_between(output, "===ARCH===", "===SHELL===")
            .map(clean_remote_env_value)
            .filter(|value| !value.is_empty()),
        shell: extract_section_between(output, "===SHELL===", "===HOME===")
            .map(clean_remote_env_value)
            .filter(|value| !value.is_empty()),
        home: extract_section_between(output, "===HOME===", "===ZDOTDIR===")
            .map(clean_remote_env_value)
            .filter(|value| !value.is_empty()),
        zdotdir: None,
        xdg_config_home: None,
        detected_at: remote_env_detected_at(),
    }
}

fn classify_remote_unix_os(uname_s: &str) -> String {
    let trimmed = uname_s.trim();
    let upper = trimmed.to_uppercase();
    if upper.starts_with("MINGW32") || upper.starts_with("MINGW64") {
        return "Windows_MinGW".to_string();
    }
    if upper.starts_with("MSYS") {
        return "Windows_MSYS".to_string();
    }
    if upper.starts_with("CYGWIN") {
        return "Windows_Cygwin".to_string();
    }

    match trimmed {
        "Linux" => "Linux".to_string(),
        "Darwin" => "macOS".to_string(),
        "FreeBSD" => "FreeBSD".to_string(),
        "OpenBSD" => "OpenBSD".to_string(),
        "NetBSD" => "NetBSD".to_string(),
        "SunOS" => "SunOS".to_string(),
        "" | "unknown" => "Unknown".to_string(),
        other => other.to_string(),
    }
}

fn parse_remote_platform(output: &str) -> Option<&str> {
    extract_section_between(output, "===DETECT===", "===END===")?
        .split(['\r', '\n'])
        .find_map(|line| line.trim().strip_prefix("PLATFORM="))
        .map(str::trim)
}

fn extract_section_between<'a>(value: &'a str, start: &str, end: &str) -> Option<&'a str> {
    // Gateways can echo probe commands containing every delimiter. Only output
    // lines containing a standalone delimiter establish a result boundary.
    let mut section_start = None;
    let mut offset = 0;
    for line in value.split_inclusive(['\r', '\n']) {
        if let Some(start_index) = section_start {
            if line.trim() == end {
                return Some(value[start_index..offset].trim());
            }
        } else if line.trim() == start {
            section_start = Some(offset + line.len());
        }
        offset += line.len();
    }
    None
}

fn extract_os_release_field(block: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    block.lines().find_map(|line| {
        let value = line.trim().strip_prefix(&prefix)?;
        Some(value.trim_matches('"').to_string())
    })
}

fn clean_remote_env_value(value: impl AsRef<str>) -> String {
    value.as_ref().trim().trim_matches('\r').trim().to_string()
}

fn remote_env_detected_at() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

impl From<&ConnectionState> for ConnectionTopologyStatus {
    fn from(state: &ConnectionState) -> Self {
        match state {
            ConnectionState::Connecting => Self::Connecting,
            ConnectionState::Active => Self::Active,
            ConnectionState::Idle => Self::Idle,
            ConnectionState::LinkDown => Self::LinkDown,
            ConnectionState::Reconnecting => Self::Reconnecting,
            ConnectionState::Disconnecting => Self::Disconnecting,
            ConnectionState::Disconnected => Self::Disconnected,
            ConnectionState::Error(_) => Self::Error,
        }
    }
}

impl From<&ConnectionState> for ConnectionPoolEntryState {
    fn from(state: &ConnectionState) -> Self {
        match state {
            ConnectionState::Connecting => Self::Connecting,
            ConnectionState::Active => Self::Active,
            ConnectionState::Idle => Self::Idle,
            ConnectionState::LinkDown => Self::LinkDown,
            ConnectionState::Reconnecting => Self::Reconnecting,
            ConnectionState::Disconnecting => Self::Disconnecting,
            ConnectionState::Disconnected => Self::Disconnected,
            ConnectionState::Error(error) => Self::Error(error.clone()),
        }
    }
}

impl Default for SshConnectionRegistry {
    fn default() -> Self {
        Self::new(ConnectionPoolConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shell_only_otp_server_keeps_sampling_on_shared_connection_despite_command_echo() {
        assert_shell_only_sampling(false, false).await;
    }

    #[tokio::test]
    async fn shell_only_otp_server_caches_failed_stages_and_last_output() {
        assert_shell_only_sampling(true, false).await;
    }

    #[tokio::test]
    async fn shell_only_otp_server_runs_login_actions_once_per_new_probe_and_sampling_shell() {
        assert_shell_only_sampling(true, true).await;
    }

    async fn assert_shell_only_sampling(require_sampling_pty: bool, login: bool) {
        use oxideterm_connection_monitor::ResourceSampler;
        use russh::{Channel, ChannelId, server};
        use std::sync::atomic::AtomicUsize;
        struct ShellOnlyPeer {
            channels: HashMap<ChannelId, Channel<server::Msg>>,
            pty_channels: HashSet<ChannelId>,
            initialized_channels: HashSet<ChannelId>,
            readiness_attempts: HashMap<ChannelId, usize>,
            require_sampling_pty: bool,
            waiting_for_input: Arc<AtomicBool>,
            login: bool,
            replies: HashMap<ChannelId, usize>,
            logins: Arc<[AtomicUsize; 2]>,
        }
        struct OtpPrompt(Arc<std::sync::atomic::AtomicUsize>);
        impl crate::SshPromptHandler for OtpPrompt {
            fn keyboard_interactive(
                &self,
                _: crate::KeyboardInteractivePromptRequest,
            ) -> std::pin::Pin<
                Box<
                    dyn std::future::Future<
                            Output = Result<
                                crate::KeyboardInteractiveResponses,
                                crate::SshPromptError,
                            >,
                        > + Send
                        + '_,
                >,
            > {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Box::pin(async { Ok(zeroize::Zeroizing::new(vec!["synthetic-otp".into()])) })
            }
        }
        impl server::Handler for ShellOnlyPeer {
            type Error = russh::Error;
            async fn auth_keyboard_interactive<'a>(
                &'a mut self,
                _: &str,
                _: &str,
                response: Option<server::Response<'a>>,
            ) -> Result<server::Auth, Self::Error> {
                Ok(match response {
                    None => server::Auth::Partial {
                        name: "MFA".into(),
                        instructions: "".into(),
                        prompts: vec![("OTP Code:".into(), false)].into(),
                    },
                    Some(mut responses) => {
                        if responses.next().as_deref() == Some(b"synthetic-otp".as_slice()) {
                            server::Auth::Accept
                        } else {
                            server::Auth::reject()
                        }
                    }
                })
            }
            async fn channel_open_session(
                &mut self,
                channel: Channel<server::Msg>,
                reply: server::ChannelOpenHandle,
                _: &mut server::Session,
            ) -> Result<(), Self::Error> {
                self.channels.insert(channel.id(), channel);
                reply.accept().await;
                Ok(())
            }
            async fn pty_request(
                &mut self,
                channel: ChannelId,
                _: &str,
                _: u32,
                _: u32,
                _: u32,
                _: u32,
                _: &[(russh::Pty, u32)],
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                self.pty_channels.insert(channel);
                session.channel_success(channel)
            }
            async fn exec_request(
                &mut self,
                channel: ChannelId,
                _: &[u8],
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                session.channel_failure(channel)?;
                session.close(channel)
            }
            async fn shell_request(
                &mut self,
                channel: ChannelId,
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                session.channel_success(channel)?;
                if self.login {
                    let prompt = "\x1b[32m选择目标 12>\x1b[0m".as_bytes();
                    session.data(channel, prompt[..6].to_vec())?;
                    session.data(channel, prompt[6..].to_vec())?;
                }
                Ok(())
            }
            async fn data(
                &mut self,
                channel: ChannelId,
                data: &[u8],
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                let command = std::str::from_utf8(data).unwrap();
                if self.login {
                    let replies = self.replies.entry(channel).or_default();
                    match (*replies, data) {
                        (0, b"target") => {
                            *replies += 1;
                            return session.extended_data(channel, 1, b"Confirm?".to_vec());
                        }
                        (1, b"\r") => {
                            *replies += 1;
                            self.logins[usize::from(self.pty_channels.contains(&channel))]
                                .fetch_add(1, Ordering::SeqCst);
                            return Ok(());
                        }
                        (2, b"target" | b"\r") => return session.close(channel),
                        (2, _) => {}
                        _ => return session.close(channel),
                    }
                }
                if self.require_sampling_pty
                    && self.pty_channels.contains(&channel)
                    && !data.ends_with(b"\r")
                    && !data.ends_with(b"\r\n")
                {
                    // Terminal gateways can require the same Enter byte as interactive input.
                    return Ok(());
                }
                if self.require_sampling_pty
                    && (!self.pty_channels.contains(&channel)
                        || !self.initialized_channels.contains(&channel))
                    && (command.contains("sample-ok")
                        || (command.contains("__OXIDE_PROBE_")
                            && !self.pty_channels.contains(&channel))
                        || command.contains("===STAT===")
                        || command.contains("===DETECT===")
                        || command.contains("===ENV==="))
                {
                    if self.waiting_for_input.load(Ordering::Acquire) {
                        session.data(
                            channel,
                            b"Access denied: token=synthetic-secret\r\n".to_vec(),
                        )?;
                        session.data(channel, data.to_vec())?;
                    }
                    return session.close(channel);
                }
                let marker_output;
                let output = if command.contains("__OXIDE_PROBE_") {
                    assert!(
                        command.contains("stty -echo -icanon")
                            || command.starts_with("echo __OXIDE_PROBE_")
                    );
                    let attempts = self.readiness_attempts.entry(channel).or_default();
                    *attempts += 1;
                    if self.waiting_for_input.load(Ordering::Acquire) {
                        // The prompt crosses a UTF-8 boundary and only arrives before the first timeout.
                        if *attempts == 1 {
                            session.data(channel, b"private-menu-entry\r\n\x1b[3".to_vec())?;
                            let prompt = "2m选择租户 [1-3] >\x1b[0m ".as_bytes();
                            session.data(channel, prompt[..3].to_vec())?;
                            session.data(channel, prompt[3..].to_vec())?;
                        }
                        return Ok(());
                    }
                    if *attempts == 1 && !self.login {
                        // Gateways can discard early input while target login is still running.
                        "Connecting to target...\r\n"
                    } else {
                        self.initialized_channels.insert(channel);
                        let nonce = command
                            .split("__OXIDE_PROBE_")
                            .nth(1)
                            .unwrap()
                            .split("__")
                            .next()
                            .unwrap();
                        marker_output = format!("\r\n__OXIDE_PROBE_{nonce}__\r\n");
                        marker_output.as_str()
                    }
                } else if command.contains("===DETECT===") {
                    session.data(channel, data.to_vec())?;
                    "===DETECT===\nPLATFORM=Linux\n===END===\n"
                } else if command.contains("===ENV===") {
                    session.data(channel, data.to_vec())?;
                    "===ENV===\nLinux\n===ARCH===\nx86_64\n===KERNEL===\n6.8\n===SHELL===\n/bin/bash\n===HOME===\n/home/fixture\n===ZDOTDIR===\n===XDG_CONFIG_HOME===\n===DISTRO===\nPRETTY_NAME=Ubuntu\n===END===\n"
                } else if command.contains("sample-ok") {
                    // A gateway can echo the command in its own SSH data message before executing it.
                    session.data(channel, data.to_vec())?;
                    "sample-ok\n===END===\n"
                } else if command.contains("===STAT===") {
                    session.data(channel, data.to_vec())?;
                    "===MEMINFO===\nMemTotal: 1024 kB\nMemAvailable: 512 kB\n===END===\n"
                } else {
                    ""
                };
                // End markers can span SSH messages independently of command echo.
                let split = output.len().saturating_sub(3);
                session.data(channel, output.as_bytes()[..split].to_vec())?;
                session.data(channel, output.as_bytes()[split..].to_vec())
            }
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let key =
            russh::keys::PrivateKey::random(&mut rand10::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap();
        let fingerprint = key
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();
        let waiting_for_input = Arc::new(AtomicBool::new(require_sampling_pty && !login));
        let logins = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
        let completed = logins.clone();
        let menu = waiting_for_input.clone();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut config = server::Config::default();
            config.keys = vec![key];
            let session = server::run_stream(
                Arc::new(config),
                stream,
                ShellOnlyPeer {
                    channels: HashMap::new(),
                    pty_channels: HashSet::new(),
                    initialized_channels: HashSet::new(),
                    readiness_attempts: HashMap::new(),
                    require_sampling_pty,
                    waiting_for_input: menu,
                    login,
                    replies: HashMap::new(),
                    logins: completed,
                },
            )
            .await
            .unwrap();
            let _ = session.await;
        });
        let mut config = SshConfig::password("127.0.0.1", port, "fixture", "fixture-password");
        if login {
            use crate::login::{Reply, ShellLogin, Step};
            let text = |value: &str| Reply::Text(zeroize::Zeroizing::new(value.to_owned()));
            config.shell_login = Some(Arc::new(ShellLogin::new(
                "profile",
                ("127.0.0.1", port, "fixture"),
                Default::default(),
                Duration::from_secs(1),
                Some(
                    [
                        Step::new(r"选择目标 \d+>$", true, text("target"), false).unwrap(),
                        Step::new("Confirm?", false, text(""), true).unwrap(),
                    ]
                    .into(),
                ),
            )));
        }
        config.auth = crate::AuthMethod::KeyboardInteractive;
        config.trust_host_key = Some(false);
        config.expected_host_key_fingerprint = Some(fingerprint);
        let registry = SshConnectionRegistry::default();
        let prompts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handle = crate::SshTransportClient::new(config)
            .with_prompt_handler(Arc::new(OtpPrompt(prompts.clone())))
            .connect_node_with_registry(
                registry.clone(),
                ConnectionConsumer::NodeRouter("fixture".into()),
            )
            .await
            .unwrap();
        if require_sampling_pty && !login {
            assert_eq!(handle.ensure_remote_env().await, None);
            let diagnostics = handle.remote_env_diagnostics().unwrap();
            let summary = |probe: &RemoteEnvProbe| (probe.stage, probe.failure);
            use crate::SshCommandChannel::{Exec, PtyShell, Shell};
            let [(Exec, exec), (Shell, shell), (PtyShell, pty)] = diagnostics.attempts.as_slice()
            else {
                panic!("all three methods should have failed in order");
            };
            assert_eq!(
                summary(exec),
                (RemoteEnvStage::CheckCommand, RemoteEnvFailure::Rejected)
            );
            assert_eq!(exec.last_line(), None);
            assert_eq!(
                summary(shell),
                (RemoteEnvStage::WaitForShell, RemoteEnvFailure::Channel)
            );
            assert_eq!(shell.last_line(), Some("Access denied: token=[REDACTED]"));
            assert_eq!(
                summary(pty),
                (RemoteEnvStage::WaitForShell, RemoteEnvFailure::Timeout)
            );
            assert_eq!(pty.last_line(), Some("选择租户 [1-3] >"));
            let debug = format!("{diagnostics:?}");
            assert!(!debug.contains("选择租户") && !debug.contains("Access denied"));
            waiting_for_input.store(false, Ordering::Release);
            assert_eq!(
                handle.command_channel_state(),
                crate::CommandChannelState::Unavailable
            );
            assert!(handle.ensure_command_channel().await.is_err());
            registry.retry_remote_env_detection(handle.connection_id());
            assert_eq!(handle.ensure_remote_env().await, None);
            assert!(Arc::ptr_eq(
                &diagnostics,
                &handle.remote_env_diagnostics().unwrap()
            ));
            assert_eq!(prompts.load(Ordering::SeqCst), 1);
            handle.clear_physical().await;
            server.abort();
            let _ = server.await;
            return;
        }
        let emitter = crate::NodeEventEmitter::new();
        let (_subscription, events) = emitter.subscribe_bounded(2);
        registry.set_node_event_emitter(emitter);
        registry.ensure_remote_env_detection(handle.connection_id());
        let (first, second) = tokio::join!(handle.ensure_remote_env(), handle.ensure_remote_env());
        assert_eq!(
            events.try_recv().unwrap(),
            crate::NodeStateEvent::CommandChannelChanged {
                connection_id: handle.connection_id().into()
            }
        );
        assert_eq!(
            events.try_recv().unwrap(),
            crate::NodeStateEvent::RemoteEnvironmentReady {
                connection_id: handle.connection_id().into()
            }
        );
        let env = first.unwrap();
        assert_eq!(second.as_ref(), Some(&env));
        assert_eq!(env.os_type, "Linux");
        assert_eq!(env.arch.as_deref(), Some("x86_64"));
        assert_eq!(env.shell.as_deref(), Some("/bin/bash"));
        assert_eq!(env.home.as_deref(), Some("/home/fixture"));
        assert_eq!(handle.remote_env(), Some(env));
        assert_eq!(handle.remote_env_diagnostics(), None);
        let mut sample = handle.open_shell("", Duration::from_secs(2)).await.unwrap();
        for _ in 0..if login { 2 } else { 1 } {
            assert_eq!(
                sample
                    .sample_until(
                        "echo sample-ok; echo '===END==='\n",
                        "===END===",
                        Duration::from_secs(2),
                        1024
                    )
                    .await
                    .unwrap(),
                "echo sample-ok; echo '===END==='\nsample-ok\n===END===\n"
            );
        }
        sample.close().await.unwrap();
        let profiler = oxideterm_connection_monitor::ProfilerRegistry::new();
        let (updates, mut updated) = tokio::sync::mpsc::channel(1);
        profiler.start_with_sampler_on_config(
            "fixture",
            Arc::new(handle.clone()),
            "Linux",
            oxideterm_connection_monitor::ResourceSamplingConfig {
                system: true,
                gpu: false,
                processes: false,
                docker: false,
                containers: false,
                ..oxideterm_connection_monitor::ResourceSamplingConfig::default()
            },
            Some(updates),
            tokio::runtime::Handle::current(),
        );
        tokio::time::timeout(Duration::from_secs(5), updated.recv())
            .await
            .unwrap()
            .unwrap();
        let metrics = profiler.latest("fixture").unwrap();
        assert_eq!(metrics.memory_total, Some(1_048_576));
        assert_eq!(metrics.memory_used, Some(524_288));
        assert_eq!(profiler.failure("fixture"), None);
        if login {
            // Only the first request should try the unavailable non-PTY shell.
            assert_eq!(
                logins.each_ref().map(|count| count.load(Ordering::SeqCst)),
                [1, 3]
            );
        }
        assert_eq!(prompts.load(std::sync::atomic::Ordering::SeqCst), 1);
        profiler.stop("fixture");
        assert_eq!(
            handle.info().consumers,
            vec![ConnectionConsumer::NodeRouter("fixture".into())]
        );
        handle.clear_physical().await;
        server.abort();
        let _ = server.await;
    }

    #[tokio::test]
    async fn audit_follows_shared_connection_after_terminal_release_and_new_connection() {
        use oxideterm_audit::*;
        struct Keys;
        impl AuditKeyProvider for Keys {
            fn load(&self, _: &str) -> Result<zeroize::Zeroizing<Vec<u8>>, AuditError> {
                Ok(zeroize::Zeroizing::new(vec![9; 32]))
            }
            fn create(&self, id: &str) -> Result<zeroize::Zeroizing<Vec<u8>>, AuditError> {
                self.load(id)
            }
        }
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let registry = SshConnectionRegistry::with_audit(
            ConnectionPoolConfig::default(),
            Some(AuditContext::new(service.client(), AuditSource::User)),
        );
        let config = SshConfig::password("old.example", 22, "alice", "secret-not-for-audit");
        let terminal_consumer = ConnectionConsumer::Terminal("term".into());
        let terminal = registry.acquire(config.clone(), terminal_consumer.clone());
        registry.acquire(config.clone(), terminal_consumer.clone());
        let sftp = registry.acquire(config, ConnectionConsumer::Sftp("files".into()));
        let terminal_context = terminal.audit_context().unwrap().consumer();
        let sftp_context = sftp.audit_context().unwrap().consumer();
        assert_eq!(terminal_context.session_id, sftp_context.session_id);
        assert_ne!(terminal_context.consumer_id, sftp_context.consumer_id);
        let upload =
            sftp_context.operation(AuditCategory::File, "file_upload", Some("/tmp/report"));
        registry.release(terminal.connection_id(), &terminal_consumer);
        registry.release(sftp.connection_id(), &terminal_consumer);
        drop(terminal);
        assert_eq!(sftp.info().ref_count, 1);
        let next = registry.acquire(
            SshConfig::password("new.example", 2222, "bob", "other-secret"),
            ConnectionConsumer::Terminal("next".into()),
        );
        let next_context = next.audit_context().unwrap().consumer();
        assert_ne!(sftp_context.session_id, next_context.session_id);
        next_context
            .operation(AuditCategory::Command, "command_execute", Some("pwd"))
            .finish(
                AuditOutcome::Succeeded,
                AuditEvidence::Protocol,
                Some(0),
                None,
            );
        upload.finish(
            AuditOutcome::Succeeded,
            AuditEvidence::Protocol,
            None,
            Some(42),
        );
        registry.mark_state(sftp.connection_id(), ConnectionState::Active);
        registry.mark_state(sftp.connection_id(), ConnectionState::Active);
        registry.mark_state(sftp.connection_id(), ConnectionState::LinkDown);
        registry.mark_state(
            sftp.connection_id(),
            ConnectionState::Error("sensitive-state-error".into()),
        );
        let page = service
            .client()
            .query(AuditQuery {
                limit: 20,
                ..Default::default()
            })
            .await
            .unwrap();
        let rows = page
            .records
            .iter()
            .filter(|record| {
                matches!(
                    record.category,
                    AuditCategory::File | AuditCategory::Command
                )
            })
            .map(|record| {
                let op = record.details.operation.as_ref().unwrap();
                (
                    record.details.target.as_ref().unwrap().as_str(),
                    record.details.connection_id.as_ref().unwrap().as_str(),
                    op.session_id.as_deref(),
                    op.consumer_id.as_deref(),
                    op.outcome,
                    op.bytes,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                (
                    "alice@old.example:22",
                    sftp.connection_id(),
                    sftp_context.session_id.as_deref(),
                    sftp_context.consumer_id.as_deref(),
                    AuditOutcome::Succeeded,
                    Some(42)
                ),
                (
                    "bob@new.example:2222",
                    next.connection_id(),
                    next_context.session_id.as_deref(),
                    next_context.consumer_id.as_deref(),
                    AuditOutcome::Succeeded,
                    None
                ),
                (
                    "bob@new.example:2222",
                    next.connection_id(),
                    next_context.session_id.as_deref(),
                    next_context.consumer_id.as_deref(),
                    AuditOutcome::Started,
                    None
                ),
                (
                    "alice@old.example:22",
                    sftp.connection_id(),
                    sftp_context.session_id.as_deref(),
                    sftp_context.consumer_id.as_deref(),
                    AuditOutcome::Started,
                    None
                ),
            ]
        );
        let consumers = page
            .records
            .iter()
            .rev()
            .filter_map(|record| {
                let op = record.details.operation.as_ref().unwrap();
                op.action.starts_with("ssh_consumer_").then(|| {
                    (
                        op.action.as_str(),
                        serde_json::from_str::<ConnectionConsumer>(
                            record.details.detail.as_ref().unwrap(),
                        )
                        .unwrap(),
                    )
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            consumers,
            [
                (
                    "ssh_consumer_attached",
                    ConnectionConsumer::Terminal("term".into())
                ),
                (
                    "ssh_consumer_attached",
                    ConnectionConsumer::Sftp("files".into())
                ),
                (
                    "ssh_consumer_detached",
                    ConnectionConsumer::Terminal("term".into())
                ),
                (
                    "ssh_consumer_attached",
                    ConnectionConsumer::Terminal("next".into())
                ),
            ]
        );
        let states = page
            .records
            .iter()
            .rev()
            .filter(|record| {
                record.details.operation.as_ref().unwrap().action == "ssh_connection_state"
            })
            .map(|record| {
                serde_json::from_str::<serde_json::Value>(record.details.detail.as_ref().unwrap())
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            states,
            [
                serde_json::json!({"from":"connecting","to":"active"}),
                serde_json::json!({"from":"active","to":"link_down"}),
                serde_json::json!({"from":"link_down","to":"error"})
            ]
        );
        assert!(
            !serde_json::to_string(&page.records)
                .unwrap()
                .contains("sensitive-state-error")
        );
        let debug = format!("{sftp_context:?}");
        assert!(
            !debug.contains("alice")
                && !debug.contains("old.example")
                && !debug.contains("secret-not-for-audit")
        );
    }

    #[test]
    fn remote_env_is_stored_once_on_connection_entry() {
        let registry = SshConnectionRegistry::default();
        let emitter = NodeEventEmitter::new();
        let (_subscription, events) = emitter.subscribe_bounded(4);
        registry.set_node_event_emitter(emitter);
        let handle = registry.acquire(
            SshConfig::password("host", 22, "me", "pw"),
            ConnectionConsumer::Terminal("a".into()),
        );
        let first = RemoteEnvInfo {
            os_type: "Linux".to_string(),
            os_version: Some("Ubuntu".to_string()),
            kernel: Some("6.0".to_string()),
            arch: Some("x86_64".to_string()),
            shell: Some("/bin/bash".to_string()),
            home: Some("/home/me".to_string()),
            zdotdir: None,
            xdg_config_home: None,
            detected_at: 1,
        };
        let second = RemoteEnvInfo {
            os_type: "macOS".to_string(),
            os_version: Some("14".to_string()),
            kernel: None,
            arch: None,
            shell: Some("/bin/zsh".to_string()),
            home: Some("/Users/me".to_string()),
            zdotdir: None,
            xdg_config_home: None,
            detected_at: 2,
        };

        assert!(handle.set_remote_env(first.clone()));
        assert!(!handle.set_remote_env(second));

        assert_eq!(handle.remote_env(), Some(first.clone()));
        assert_eq!(handle.info().remote_env, Some(first));
        assert_eq!(
            events.try_recv().unwrap(),
            crate::router::NodeStateEvent::RemoteEnvironmentReady {
                connection_id: handle.connection_id().to_owned(),
            }
        );
        assert!(matches!(
            events.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }

    #[test]
    fn unknown_remote_env_is_not_cached_and_detection_can_retry() {
        let registry = SshConnectionRegistry::default();
        let handle = registry.acquire(
            SshConfig::password("host", 22, "me", "pw"),
            ConnectionConsumer::Terminal("a".into()),
        );

        assert!(handle.entry.try_begin_remote_env_detection(false).is_some());
        assert!(handle.remote_env_detection_running());
        assert!(!handle.set_remote_env(RemoteEnvInfo::unknown()));
        assert_eq!(handle.remote_env(), None);
        assert!(!handle.remote_env_detection_running());
        assert!(handle.entry.try_begin_remote_env_detection(false).is_some());
    }

    #[tokio::test]
    async fn visible_terminal_ready_is_recorded_once_per_transport() {
        let registry = SshConnectionRegistry::default();
        let handle = registry.acquire(
            SshConfig::password("host", 22, "me", "pw"),
            ConnectionConsumer::Terminal("a".into()),
        );

        handle.set_physical(Arc::new("first"));
        let mut awaiting_env = std::pin::pin!(handle.wait_for_remote_env(Duration::from_secs(2)));
        assert!(futures_util::poll!(&mut awaiting_env).is_pending());
        let mut pending = std::pin::pin!(handle.wait_for_first_terminal());
        assert!(futures_util::poll!(&mut pending).is_pending());
        assert_eq!(
            registry.mark_visible_terminal_ready(handle.connection_id()),
            Some(true)
        );
        pending.await;
        assert_eq!(
            registry.mark_visible_terminal_ready(handle.connection_id()),
            Some(false)
        );
        assert_eq!(registry.mark_visible_terminal_ready("missing"), None);
        handle.set_physical(Arc::new("replacement"));
        let mut fresh = std::pin::pin!(handle.wait_for_remote_env(Duration::from_secs(2)));
        assert!(futures_util::poll!(&mut fresh).is_pending());
        let mut env = RemoteEnvInfo::unknown();
        env.os_type = "Linux".into();
        assert!(handle.set_remote_env(env));
        assert_eq!(awaiting_env.await, None);
        assert_eq!(fresh.await.unwrap().os_type, "Linux");
        let mut next = std::pin::pin!(handle.wait_for_first_terminal());
        assert!(futures_util::poll!(&mut next).is_pending());
        registry.release(
            handle.connection_id(),
            &ConnectionConsumer::Terminal("a".into()),
        );
        assert!(futures_util::poll!(&mut next).is_ready());
    }

    #[test]
    fn remote_platform_parser_ignores_echoed_probe_branches() {
        for (output, expected) in [
            (
                format!(
                    "{REMOTE_ENV_PHASE_A_CMD}\r\n===DETECT===\r\nPLATFORM=Linux\r\n===END===\r\n"
                ),
                Some("Linux"),
            ),
            (
                format!("{REMOTE_ENV_PHASE_A_CMD}\n===DETECT===\nPLATFORM=windows\n===END===\n"),
                Some("windows"),
            ),
            (format!("{REMOTE_ENV_PHASE_A_CMD}\n"), None),
            ("===DETECT===\nPLATFORM=Linux\n".to_owned(), None),
        ] {
            assert_eq!(parse_remote_platform(&output), expected);
        }
    }

    #[test]
    fn windows_environment_probe_requires_windows_platform_evidence() {
        let unix_output = format!(
            "{REMOTE_ENV_PHASE_B_WINDOWS_CMD}\n===PLATFORM===\n===ENV===\n===ARCH===\n:PROCESSOR_ARCHITECTURE\n===SHELL===\nPowerShell\n===HOME===\n/home/fixture\n===ZDOTDIR===\n===XDG_CONFIG_HOME===\n===END===\n"
        );
        assert_eq!(parse_remote_windows_env(&unix_output).os_type, "Unknown");
        let windows_output = format!(
            "{REMOTE_ENV_PHASE_B_WINDOWS_CMD}\r\n===PLATFORM===\r\nWin32NT\r\n===ENV===\r\nMicrosoft Windows NT 10.0.22631.0\r\n===ARCH===\r\nAMD64\r\n===SHELL===\r\nPowerShell 7.5.0\r\n===HOME===\r\nC:\\Users\\fixture\r\n===ZDOTDIR===\r\n===XDG_CONFIG_HOME===\r\n===END===\r\n"
        );
        let windows = parse_remote_windows_env(&windows_output);
        assert_eq!(windows.os_type, "Windows");
        assert_eq!(windows.arch.as_deref(), Some("AMD64"));
        assert_eq!(windows.shell.as_deref(), Some("PowerShell 7.5.0"));
    }

    #[test]
    fn remote_env_parser_preserves_shell_configuration_directories() {
        let output = "===ENV===\nLinux\n===ARCH===\nx86_64\n===KERNEL===\n6.8\n===SHELL===\n/bin/zsh\n===HOME===\n/home/alice\n===ZDOTDIR===\n/home/alice/.config/zsh\n===XDG_CONFIG_HOME===\n/home/alice/.config\n===DISTRO===\nPRETTY_NAME=Ubuntu\nID=ubuntu\n===END===\n";
        let parsed = parse_remote_unix_env(output, "Linux");

        assert_eq!(parsed.shell.as_deref(), Some("/bin/zsh"));
        assert_eq!(parsed.home.as_deref(), Some("/home/alice"));
        assert_eq!(parsed.zdotdir.as_deref(), Some("/home/alice/.config/zsh"));
        assert_eq!(
            parsed.xdg_config_home.as_deref(),
            Some("/home/alice/.config")
        );
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires Fish installed"]
    fn remote_env_probe_runs_under_fish() {
        let run = |command: &str| {
            let output = std::process::Command::new("fish")
                .args(["--no-config", "-c", command])
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("SHELL", "/usr/bin/fish")
                .env("HOME", "/home/fish-test")
                .env("XDG_CONFIG_HOME", "/home/fish-test/config")
                .output()
                .expect("run Fish environment probe");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };
        let platform_output = run(REMOTE_ENV_PHASE_A_CMD);
        let platform = parse_remote_platform(&platform_output).unwrap();
        assert!(matches!(
            platform,
            "Linux" | "Darwin" | "FreeBSD" | "OpenBSD" | "NetBSD"
        ));
        let env = parse_remote_unix_env(&run(REMOTE_ENV_PHASE_B_UNIX_CMD), platform);
        assert_eq!(env.shell.as_deref(), Some("/usr/bin/fish"));
        assert_eq!(env.home.as_deref(), Some("/home/fish-test"));
        assert_eq!(
            env.xdg_config_home.as_deref(),
            Some("/home/fish-test/config")
        );
    }

    #[test]
    fn release_ignores_unknown_consumer_without_decrementing_ref_count() {
        let registry = SshConnectionRegistry::default();
        let consumer = ConnectionConsumer::Terminal("a".into());
        let handle = registry.acquire(
            SshConfig::password("host", 22, "me", "pw"),
            consumer.clone(),
        );

        registry.release(
            handle.connection_id(),
            &ConnectionConsumer::Sftp("missing".into()),
        );

        assert_eq!(handle.info().ref_count, 1);
        assert_eq!(handle.state(), ConnectionState::Connecting);
        registry.release(handle.connection_id(), &consumer);
        assert_eq!(handle.info().ref_count, 0);
        assert_eq!(handle.state(), ConnectionState::Idle);
    }

    #[tokio::test]
    async fn idle_timeout_disconnects_unused_connection() {
        let registry = SshConnectionRegistry::new(ConnectionPoolConfig {
            idle_timeout: Some(Duration::from_millis(10)),
            protect_on_exit: true,
        });
        registry.set_task_runtime(tokio::runtime::Handle::current());
        let consumer = ConnectionConsumer::Terminal("term-1".into());
        let handle = registry.acquire(
            SshConfig::password("idle-timeout.example", 22, "alice", "pw"),
            consumer.clone(),
        );
        registry.mark_state(handle.connection_id(), ConnectionState::Active);

        registry.release(handle.connection_id(), &consumer);
        sleep(Duration::from_millis(40)).await;

        assert!(registry.get(handle.connection_id()).is_none());
    }

    #[tokio::test]
    async fn discovery_single_terminal_cannot_open_extra_channels_or_share_another_instances_transport()
     {
        let registry = SshConnectionRegistry::default();
        let first_origin = oxideterm_discovery::DiscoveryOrigin::new(
            "source".into(),
            "asset".into(),
            Uuid::new_v4(),
        );
        let second_origin = oxideterm_discovery::DiscoveryOrigin::new(
            "source".into(),
            "asset".into(),
            first_origin.epoch,
        );
        let config = |origin| SshConfig {
            host: "gateway.invalid".into(),
            username: "operator".into(),
            discovery_origin: Some(origin),
            ..Default::default()
        };
        let terminal = ConnectionConsumer::Terminal("first".into());
        let target = registry.acquire(config(first_origin.clone()), terminal.clone());
        let second = registry.acquire(
            config(second_origin.clone()),
            ConnectionConsumer::Terminal("second".into()),
        );
        first_origin.connected();
        second_origin.connected();
        target.set_physical(Arc::new(()));
        second.set_physical(Arc::new(()));
        registry.mark_state(target.connection_id(), ConnectionState::Active);
        registry.mark_state(second.connection_id(), ConnectionState::Active);
        assert_ne!(second.connection_id(), target.connection_id());
        assert!(matches!(
            second.acquire_transfer_sftp().await,
            Err(SftpError::PermissionDenied(_))
        ));
        assert!(matches!(
            second
                .open_direct_tcpip("asset.invalid", 80, "127.0.0.1", 0)
                .await,
            Err(crate::SshTransportError::CommandChannelUnavailable)
        ));
        // The first shell can consume the instance admission exactly once.
        let first = registry
            .admit_initial_terminal(second.connection_id())
            .unwrap();
        let shell = ConnectionConsumer::Terminal("shell".into());
        assert!(
            registry
                .attach_admitted_terminal(target.connection_id(), &shell, &first)
                .is_none()
        );
        let initial = registry
            .attach_admitted_terminal(second.connection_id(), &shell, &first)
            .unwrap();
        assert!(initial.info().consumers.contains(&shell));
        assert!(
            registry
                .admit_initial_terminal(second.connection_id())
                .is_none()
        );
        assert!(registry.admit_terminal(second.connection_id()).is_none());
        registry.release(second.connection_id(), &shell);
        drop(first);
        assert!(target.allows_target_operations());
        let files = ConnectionConsumer::Sftp("files".into());
        assert!(
            registry
                .lease_consumer(second.connection_id(), files.clone())
                .is_none()
        );
        assert!(
            registry
                .acquire_consumer_for_connection(target.connection_id(), files)
                .is_none()
        );
        registry.release(target.connection_id(), &terminal);
        assert!(registry.get(target.connection_id()).is_none());
        assert!(registry.get(second.connection_id()).is_some());
    }

    #[tokio::test]
    async fn discovery_asset_channels_share_only_the_selected_live_transport() {
        let registry = SshConnectionRegistry::default();
        let first = ConnectionConsumer::Terminal("first".into());
        let asset = |id: &str, user: &str| {
            let origin = oxideterm_discovery::DiscoveryOrigin::new(
                "source".into(),
                id.into(),
                Uuid::new_v4(),
            )
            .with_asset_session(true);
            let handle = registry.acquire(
                SshConfig {
                    host: "gateway.invalid".into(),
                    username: user.into(),
                    discovery_origin: Some(origin.clone()),
                    ..Default::default()
                },
                first.clone(),
            );
            handle.set_physical(Arc::new(()));
            registry.mark_state(handle.connection_id(), ConnectionState::Active);
            origin.connected();
            (handle, origin)
        };
        let (selected, origin) = asset("asset-a", "alice");
        let id = selected.connection_id();
        let admission = registry.admit_terminal(id).unwrap();
        let split = ConnectionConsumer::Terminal("split".into());
        for (target, login) in [("asset-b", "alice"), ("asset-a", "bob")] {
            let (other, _) = asset(target, login);
            assert!(
                registry
                    .attach_admitted_terminal(other.connection_id(), &split, &admission)
                    .is_none()
            );
        }
        assert_eq!(
            registry
                .attach_admitted_terminal(id, &split, &admission)
                .unwrap()
                .connection_id(),
            id
        );
        let files = registry
            .lease_consumer(id, ConnectionConsumer::Sftp("files".into()))
            .unwrap();
        registry.release(id, &first);
        registry.release(id, &split);
        drop(admission);
        assert!(files.handle().allows_additional_channels());
        assert!(files.handle().allows_target_operations());
        drop(files);
        let reopened = registry.admit_terminal(id).unwrap();
        origin.invalidation().cancel();
        assert!(!selected.allows_target_operations());
        assert!(!selected.allows_additional_channels());
        assert!(
            registry
                .attach_admitted_terminal(id, &split, &reopened)
                .is_none()
        );
        drop(reopened);
        assert!(registry.get(id).is_none());
    }

    #[test]
    fn acquire_is_idempotent_for_the_same_consumer() {
        let registry = SshConnectionRegistry::default();
        let config = SshConfig::password("idempotent.example", 22, "alice", "pw");
        let consumer = ConnectionConsumer::Terminal("term-1".into());

        let first = registry.acquire(config.clone(), consumer.clone());
        let second = registry.acquire(config, consumer.clone());

        assert_eq!(first.connection_id(), second.connection_id());
        assert_eq!(first.info().ref_count, 1);
        assert_eq!(first.info().consumers, vec![consumer.clone()]);

        registry.release(first.connection_id(), &consumer);
        assert_eq!(first.info().ref_count, 0);
    }

    #[test]
    fn registry_preserves_connections_beyond_the_former_display_capacity() {
        let registry = SshConnectionRegistry::default();
        let observer = registry.clone();
        assert!(observer.list().is_empty());
        assert_eq!(observer.stats().total, 0);
        assert_eq!(observer.monitor_stats().total_connections, 0);
        assert!(LazyLock::get(&registry.inner.by_id).is_none());
        assert!(LazyLock::get(&registry.inner.by_key).is_none());

        let handles = (0..129)
            .map(|index| {
                registry.acquire(
                    SshConfig {
                        host: format!("host-{index}.example.invalid"),
                        username: "test".into(),
                        ..SshConfig::default()
                    },
                    ConnectionConsumer::Terminal(format!("term-{index}")),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(observer.stats().total, 129);
        let stats = observer.monitor_stats();
        assert_eq!(
            (
                stats.total_connections,
                stats.total_terminals,
                stats.total_ref_count
            ),
            (129, 129, 129)
        );
        for (index, handle) in handles.iter().enumerate() {
            let info = registry.get(handle.connection_id()).unwrap().info();
            assert_eq!(info.host, format!("host-{index}.example.invalid"));
            assert_eq!(
                info.consumers,
                vec![ConnectionConsumer::Terminal(format!("term-{index}"))]
            );
        }
    }

    #[test]
    fn monitor_counts_connections_with_live_sftp_users() {
        let registry = SshConnectionRegistry::default();
        let node = registry.acquire(
            SshConfig::default(),
            ConnectionConsumer::NodeRouter("node".into()),
        );
        let connection = node.connection_id();
        registry.mark_sftp_session(connection, true, None).unwrap();
        let page = registry
            .lease_consumer(connection, ConnectionConsumer::Sftp("page".into()))
            .unwrap();
        let transfer = registry
            .lease_consumer(connection, ConnectionConsumer::Sftp("transfer".into()))
            .unwrap();

        assert_eq!(registry.monitor_stats().total_sftp_sessions, 1);
        drop(page);
        assert_eq!(registry.monitor_stats().total_sftp_sessions, 1);
        drop(transfer);
        assert_eq!(registry.monitor_stats().total_sftp_sessions, 0);
        assert!(!registry.list_connection_summaries()[0].has_sftp_session);
    }

    #[test]
    fn acquire_dedicated_isolates_a_terminal_from_the_shared_pool_entry() {
        let registry = SshConnectionRegistry::default();
        let config = SshConfig::password("dedicated.example", 22, "alice", "pw");
        let node_consumer = ConnectionConsumer::NodeRouter("node-1".into());
        let terminal_consumer = ConnectionConsumer::Terminal("term-1".into());

        let shared = registry.acquire(config.clone(), node_consumer.clone());
        let dedicated = registry.acquire_dedicated(config.clone(), terminal_consumer.clone());
        let pooled_again = registry.acquire(config, node_consumer);

        assert_ne!(shared.connection_id(), dedicated.connection_id());
        assert_eq!(shared.connection_id(), pooled_again.connection_id());
        assert_eq!(dedicated.info().consumers, vec![terminal_consumer.clone()]);
        assert!(dedicated.key().contains("|dedicated="));
        registry.release(dedicated.connection_id(), &terminal_consumer);
        assert!(registry.get(dedicated.connection_id()).is_none());
        assert_eq!(
            registry
                .get(shared.connection_id())
                .unwrap()
                .info()
                .consumers,
            vec![ConnectionConsumer::NodeRouter("node-1".into())]
        );
    }

    #[test]
    fn dedicated_lease_retires_connection_on_drop() {
        let registry = SshConnectionRegistry::default();
        let consumer = ConnectionConsumer::Sftp("node-1:browse".into());
        let handle = registry.acquire_dedicated(
            SshConfig::password("dedicated.example", 22, "alice", "pw"),
            consumer.clone(),
        );
        let connection_id = handle.connection_id().to_string();
        let lease = DedicatedConnectionLease::new(registry.clone(), handle, consumer);

        drop(lease);

        assert!(registry.get(&connection_id).is_none());
    }

    #[test]
    fn dedicated_child_retirement_releases_parent_ownership() {
        let registry = SshConnectionRegistry::default();
        let parent_owner = ConnectionConsumer::NodeRouter("parent".into());
        let parent = registry.acquire(
            SshConfig::password("jump.example", 22, "alice", "pw"),
            parent_owner.clone(),
        );
        let terminal_consumer = ConnectionConsumer::Terminal("term-1".into());
        let child = registry.acquire_dedicated(
            SshConfig::password("target.example", 22, "alice", "pw"),
            terminal_consumer.clone(),
        );
        let ancestor_consumer =
            ConnectionConsumer::NodeRouter(format!("{}:ancestor", child.connection_id()));
        registry
            .acquire_consumer_for_connection(parent.connection_id(), ancestor_consumer.clone())
            .expect("parent connection");
        registry
            .set_parent_connection_ownership(
                child.connection_id(),
                parent.connection_id().to_string(),
                ancestor_consumer,
            )
            .expect("dedicated child ownership");

        registry.release(child.connection_id(), &terminal_consumer);

        assert!(registry.get(child.connection_id()).is_none());
        assert_eq!(parent.info().consumers, vec![parent_owner]);
        assert_eq!(parent.info().ref_count, 1);
    }

    #[tokio::test]
    async fn keep_alive_cancels_idle_timeout_disconnect() {
        let registry = SshConnectionRegistry::new(ConnectionPoolConfig {
            idle_timeout: Some(Duration::from_millis(10)),
            protect_on_exit: true,
        });
        registry.set_task_runtime(tokio::runtime::Handle::current());
        let consumer = ConnectionConsumer::Terminal("term-1".into());
        let handle = registry.acquire(
            SshConfig::password("keepalive.example", 22, "alice", "pw"),
            consumer.clone(),
        );
        registry.mark_state(handle.connection_id(), ConnectionState::Active);
        registry.set_keep_alive(handle.connection_id(), true);

        registry.release(handle.connection_id(), &consumer);
        sleep(Duration::from_millis(40)).await;

        let info = registry.get(handle.connection_id()).unwrap().info();
        assert_eq!(info.state, ConnectionState::Idle);
        assert!(info.keep_alive);
    }

    #[tokio::test]
    async fn single_channel_connections_skip_global_keepalive_probes() {
        let registry = SshConnectionRegistry::default();
        let consumer = ConnectionConsumer::NodeRouter("single-channel".into());
        let handle = registry.acquire(
            SshConfig {
                ssh_channel_strategy:
                    oxideterm_connections::SshChannelStrategy::DedicatedPerConsumer,
                ..SshConfig::default()
            },
            consumer,
        );
        registry.mark_state(handle.connection_id(), ConnectionState::Active);

        assert!(
            !registry.has_probe_candidates(),
            "a dedicated device must not arm the pool timer"
        );
        let status = registry
            .probe_single_connection(handle.connection_id(), Duration::from_millis(1))
            .await;

        assert_eq!(status, ProbeConnectionStatus::NotApplicable);
    }

    #[tokio::test(start_paused = true)]
    async fn idle_timer_tasks_end_on_reuse_and_pool_drop() {
        let registry = SshConnectionRegistry::default();
        let metrics = TokioHandle::current().metrics();
        let active_tasks = metrics.num_alive_tasks();
        let consumer = ConnectionConsumer::Terminal("shell".into());
        let handle = registry.acquire(SshConfig::default(), consumer.clone());
        handle.set_physical(Arc::new(()));
        registry.mark_state(handle.connection_id(), ConnectionState::Active);

        registry.release(handle.connection_id(), &consumer);
        tokio::task::yield_now().await;
        assert_eq!(metrics.num_alive_tasks(), active_tasks + 1);
        for _ in 0..3 {
            let lease = registry
                .lease_consumer(handle.connection_id(), consumer.clone())
                .unwrap();
            tokio::task::yield_now().await;
            assert_eq!(metrics.num_alive_tasks(), active_tasks);
            drop(lease);
            tokio::task::yield_now().await;
            assert_eq!(metrics.num_alive_tasks(), active_tasks + 1);
        }

        // A surviving handle must not keep a sleeping task or its pool alive.
        drop(registry);
        tokio::task::yield_now().await;
        assert_eq!(metrics.num_alive_tasks(), active_tasks);
        drop(handle);
    }

    #[tokio::test(start_paused = true)]
    async fn idle_timeout_change_retires_an_existing_idle_connection_before_async_cleanup() {
        let registry = SshConnectionRegistry::default();
        let consumer = ConnectionConsumer::Terminal("term-1".into());
        let config = SshConfig {
            host: "dynamic-timeout.example".into(),
            ..SshConfig::default()
        };
        let handle = registry.acquire(config.clone(), consumer.clone());
        registry.mark_state(handle.connection_id(), ConnectionState::Active);
        registry.release(handle.connection_id(), &consumer);

        let clone = registry.clone();
        clone.set_idle_timeout(None);
        tokio::time::advance(DEFAULT_IDLE_TIMEOUT * 2).await;
        assert_eq!(
            registry.get(handle.connection_id()).unwrap().state(),
            ConnectionState::Idle
        );

        // Hold channel cleanup open while a new consumer requests the same pool key.
        let channel = handle.entry.sftp.lock().await;
        clone.set_idle_timeout(Some(Duration::ZERO));
        tokio::task::yield_now().await;
        let replacement = registry.acquire(config, consumer.clone());
        assert_ne!(replacement.connection_id(), handle.connection_id());
        drop(channel);
        tokio::task::yield_now().await;
        assert_eq!(handle.state(), ConnectionState::Disconnected);
        assert_eq!(
            registry
                .get(replacement.connection_id())
                .unwrap()
                .info()
                .consumers,
            vec![consumer]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn idle_deadline_tracks_users_of_a_bound_node() {
        let registry = SshConnectionRegistry::default();
        registry.set_idle_timeout(Some(Duration::from_secs(5)));
        let router = crate::NodeRouter::new(registry.clone());
        let config = SshConfig::default();
        let id = crate::NodeId::new("target");
        router.upsert_node(id.clone(), config.clone());
        let node = registry.acquire(config, ConnectionConsumer::NodeRouter(id.0.clone()));
        node.set_physical(Arc::new(()));
        let connection = node.connection_id();
        registry.mark_state(connection, ConnectionState::Active);
        router.bind_connection(&id, connection).unwrap();
        let terminal = registry
            .lease_consumer(connection, ConnectionConsumer::Terminal("shell".into()))
            .unwrap();
        let sftp = registry
            .lease_consumer(connection, ConnectionConsumer::Sftp("transfer".into()))
            .unwrap();
        drop(terminal);
        tokio::time::advance(Duration::from_secs(6)).await;
        assert_eq!(
            registry.get(connection).unwrap().state(),
            ConnectionState::Active
        );
        drop(sftp);
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(4)).await;
        let forward = registry
            .lease_consumer(connection, ConnectionConsumer::PortForward("tunnel".into()))
            .unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(
            registry.get(connection).unwrap().state(),
            ConnectionState::Active
        );
        drop(forward);
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(4)).await;
        assert_eq!(
            registry.get(connection).unwrap().state(),
            ConnectionState::Idle
        );
        registry.release(
            connection,
            &ConnectionConsumer::Terminal("already closed".into()),
        );
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert!(registry.get(connection).is_none());
    }

    #[tokio::test]
    async fn idle_retirement_notifies_shared_routes_after_the_jump_child_releases() {
        let registry = SshConnectionRegistry::default();
        registry.set_idle_timeout(Some(Duration::ZERO));
        let router = crate::NodeRouter::new(registry.clone());
        let config = SshConfig::default();
        let routes = [crate::NodeId::new("first"), crate::NodeId::new("second")];
        let (sender, events) = std::sync::mpsc::channel();
        router.emitter().subscribe(sender);
        let handles = routes.each_ref().map(|id| {
            router.upsert_node(id.clone(), config.clone());
            let handle =
                registry.acquire(config.clone(), ConnectionConsumer::NodeRouter(id.0.clone()));
            router.bind_connection(id, handle.connection_id()).unwrap();
            handle
        });
        let connection = handles[0].connection_id();
        assert_eq!(handles[1].connection_id(), connection);
        registry.mark_state(connection, ConnectionState::Active);
        let child_consumer = ConnectionConsumer::Terminal("jumped-shell".into());
        let child = registry.acquire_dedicated(config, child_consumer.clone());
        let parent_lease =
            ConnectionConsumer::NodeRouter(format!("{}:ancestor", child.connection_id()));
        registry
            .acquire_consumer_for_connection(connection, parent_lease.clone())
            .unwrap();
        registry
            .set_parent_connection_ownership(child.connection_id(), connection.into(), parent_lease)
            .unwrap();
        let terminals = routes.each_ref().map(|id| {
            registry
                .lease_consumer(connection, ConnectionConsumer::Terminal(id.0.clone()))
                .unwrap()
        });
        drop(terminals);
        tokio::task::yield_now().await;
        assert_eq!(
            registry.get(connection).unwrap().state(),
            ConnectionState::Active
        );

        registry.release(child.connection_id(), &child_consumer);
        tokio::task::yield_now().await;
        assert!(registry.get(connection).is_none());
        let retired = events
            .try_iter()
            .filter_map(|event| match event {
                crate::NodeStateEvent::ConnectionStateChanged {
                    node_id,
                    retired_connection_id: Some(id),
                    ..
                } if id == connection => Some(crate::NodeId::new(node_id)),
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(retired, std::collections::HashSet::from(routes.clone()));
        let store = router.runtime_store();
        store.clear_retired_connection(&routes[1], connection);
        assert_eq!(
            router.node_id_for_connection(connection),
            Some(routes[0].clone())
        );
        store.clear_retired_connection(&routes[0], connection);
        assert_eq!(router.connection_id_for_node(&routes[0]), None);
        assert_eq!(router.connection_id_for_node(&routes[1]), None);
    }

    #[tokio::test]
    async fn idle_teardown_releases_only_the_retired_childs_parent_lease() {
        let registry = SshConnectionRegistry::default();
        let emitter = NodeEventEmitter::default();
        registry.set_node_event_emitter(emitter.clone());
        let parent_owner = ConnectionConsumer::NodeRouter("jump".into());
        let parent = registry.acquire(SshConfig::default(), parent_owner.clone());
        let target = SshConfig {
            host: "target.invalid".into(),
            ..Default::default()
        };
        let child_owner = ConnectionConsumer::NodeRouter("target".into());
        let old = registry.acquire(target.clone(), child_owner.clone());
        emitter.register(old.connection_id(), crate::NodeId::new("target"));
        let bind_parent = |child: &SshConnectionHandle, consumer: ConnectionConsumer| {
            registry
                .acquire_consumer_for_connection(parent.connection_id(), consumer.clone())
                .unwrap();
            registry
                .set_parent_connection_ownership(
                    child.connection_id(),
                    parent.connection_id().into(),
                    consumer,
                )
                .unwrap();
        };
        bind_parent(
            &old,
            ConnectionConsumer::NodeRouter(old.connection_id().into()),
        );
        assert!(registry.detach_connection(&old, RetirementCondition::Unconditional));
        let new = registry.acquire(target, child_owner);
        let replacement_lease = ConnectionConsumer::NodeRouter("target:ancestor".into());
        bind_parent(&new, replacement_lease.clone());
        registry.finish_idle_retirement(old, "idle timeout").await;
        assert_eq!(
            parent.info().consumers,
            vec![parent_owner.clone(), replacement_lease]
        );
        registry.retire_connection(new.connection_id()).unwrap();
        assert_eq!(parent.info().consumers, vec![parent_owner]);
    }

    #[test]
    fn connection_topology_snapshot_uses_registry_parent_edges_and_consumer_counts() {
        let registry = SshConnectionRegistry::default();
        let root = registry.acquire(
            SshConfig::password("jump.example", 22, "me", "pw"),
            ConnectionConsumer::NodeRouter("jump".into()),
        );
        registry.mark_state(root.connection_id(), ConnectionState::Active);
        let child = registry.acquire(
            SshConfig::password("target.example", 22, "me", "pw"),
            ConnectionConsumer::Terminal("term-target".into()),
        );
        registry.set_parent_connection_id(
            child.connection_id(),
            Some(root.connection_id().to_string()),
        );
        registry.acquire_consumer_for_connection(
            child.connection_id(),
            ConnectionConsumer::Sftp("target:sftp".into()),
        );
        registry.acquire_consumer_for_connection(
            child.connection_id(),
            ConnectionConsumer::PortForward("target:forward".into()),
        );
        registry.acquire_consumer_for_connection(
            child.connection_id(),
            ConnectionConsumer::Ide("target:ide".into()),
        );

        let snapshot = registry.connection_topology_snapshot();

        let (stats, summaries, topology) = registry.monitor_pool_snapshot(true);
        assert_eq!(stats.total_terminals, 1);
        assert_eq!(stats.total_sftp_sessions, 1);
        assert_eq!(
            summaries
                .iter()
                .find(|row| row.id == child.connection_id())
                .unwrap()
                .forward_count,
            1
        );
        assert_eq!(topology.as_ref(), Some(&snapshot));
        assert!(registry.monitor_pool_snapshot(false).2.is_none());
        assert_eq!(snapshot.root_count, 1);
        assert_eq!(snapshot.child_count, 1);
        assert_eq!(
            snapshot.edges,
            vec![ConnectionTopologyEdge {
                parent_connection_id: root.connection_id().to_string(),
                child_connection_id: child.connection_id().to_string(),
            }]
        );
        let root_node = snapshot
            .nodes
            .iter()
            .find(|node| node.connection_id == root.connection_id())
            .expect("root topology node");
        assert_eq!(root_node.depth, 0);
        assert_eq!(root_node.status, ConnectionTopologyStatus::Active);
        assert_eq!(root_node.consumers.node_router, 1);
        let child_node = snapshot
            .nodes
            .iter()
            .find(|node| node.connection_id == child.connection_id())
            .expect("child topology node");
        assert_eq!(child_node.depth, 1);
        assert_eq!(
            child_node.parent_connection_id.as_deref(),
            Some(root.connection_id())
        );
        assert_eq!(child_node.consumers.terminals, 1);
        assert_eq!(child_node.consumers.sftp, 1);
        assert_eq!(child_node.consumers.port_forwards, 1);
        assert_eq!(child_node.consumers.ide, 1);
        assert_eq!(child_node.consumers.total(), 4);
    }

    #[test]
    fn stores_one_physical_connection_slot_per_entry() {
        let registry = SshConnectionRegistry::default();
        let first = registry.acquire(
            SshConfig::password("host", 22, "me", "pw"),
            ConnectionConsumer::Terminal("a".into()),
        );
        let second = registry.acquire(
            SshConfig::password("host", 22, "me", "pw"),
            ConnectionConsumer::Sftp("b".into()),
        );
        assert_eq!(first.connection_id(), second.connection_id());
        assert_eq!(first.info().ref_count, 2);
        assert_eq!(first.state(), ConnectionState::Connecting);
        first.set_physical(Arc::new(String::from("authenticated")));

        assert_eq!(
            second.physical::<String>().as_deref().map(String::as_str),
            Some("authenticated")
        );
    }

    #[test]
    fn link_down_cascade_follows_parent_connection_ids_not_proxy_hosts() {
        let registry = SshConnectionRegistry::default();
        let root = registry.acquire(
            SshConfig::password("jump", 22, "me", "pw"),
            ConnectionConsumer::NodeRouter("root".into()),
        );
        let child = registry.acquire(
            SshConfig::password("target", 22, "me", "pw"),
            ConnectionConsumer::NodeRouter("child".into()),
        );
        let unrelated = registry.acquire(
            SshConfig::password("target", 22, "other", "pw"),
            ConnectionConsumer::NodeRouter("unrelated".into()),
        );
        registry.mark_state(root.connection_id(), ConnectionState::Active);
        registry.mark_state(child.connection_id(), ConnectionState::Active);
        registry.mark_state(unrelated.connection_id(), ConnectionState::Active);
        registry.set_parent_connection_id(
            child.connection_id(),
            Some(root.connection_id().to_string()),
        );

        let changed = registry.mark_link_down_cascade(root.connection_id());
        let changed_ids = changed
            .iter()
            .map(|info| info.connection_id.as_str())
            .collect::<Vec<_>>();

        assert!(changed_ids.contains(&root.connection_id()));
        assert!(changed_ids.contains(&child.connection_id()));
        assert!(!changed_ids.contains(&unrelated.connection_id()));
        assert_eq!(root.state(), ConnectionState::LinkDown);
        assert_eq!(child.state(), ConnectionState::LinkDown);
        assert_eq!(unrelated.state(), ConnectionState::Active);

        // A stale cycle must neither duplicate the child nor include the root.
        registry.set_parent_connection_id(root.connection_id(), Some(child.connection_id().into()));
        assert_eq!(
            registry.descendant_connection_ids(root.connection_id()),
            [child.connection_id()]
        );
        registry.set_parent_connection_id(root.connection_id(), None);
        registry.set_parent_connection_id(
            child.connection_id(),
            Some(unrelated.connection_id().into()),
        );
        assert!(!registry.detach_connection(
            &child,
            RetirementCondition::ChildOf(root.connection_id().into())
        ));
        assert_eq!(
            registry.descendant_connection_ids(unrelated.connection_id()),
            [child.connection_id()]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn active_probes_overlap_and_ignore_a_replaced_transport() {
        let registry = SshConnectionRegistry::default();
        let handles = ["first", "second", "rebound"].map(|host| {
            let handle = registry.acquire(
                SshConfig::password(host, 22, "me", "pw"),
                ConnectionConsumer::NodeRouter(host.into()),
            );
            registry.mark_state(handle.connection_id(), ConnectionState::Active);
            handle
        });
        let cancelled = tokio_util::sync::CancellationToken::new();
        let visible = HashSet::from(["first".to_owned()]);
        let (changes, ()) = tokio::join!(
            biased;
            registry.probe_network_round(Duration::from_secs(1), true, &visible, &cancelled),
            async { cancelled.cancel(); }
        );
        assert!(changes.is_empty());
        assert!(
            handles
                .iter()
                .all(|handle| handle.state() == ConnectionState::Active)
        );
        // Missing slots enter the IO-error confirmation delay. Replace one
        // after the first poll, before its confirmation can run.
        let started = tokio::time::Instant::now();
        let (failed, ()) = tokio::join!(
            biased;
            registry.probe_active_connections(Duration::from_secs(1)),
            async { handles[2].set_physical(Arc::new(42_u32)); }
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        let ids = failed
            .iter()
            .map(|info| info.connection_id.as_str())
            .collect::<HashSet<_>>();
        assert_eq!(
            ids,
            HashSet::from([handles[0].connection_id(), handles[1].connection_id()])
        );
        assert_eq!(handles[2].state(), ConnectionState::Active);
        assert_eq!(handles[2].physical::<u32>().as_deref(), Some(&42));
        let old = handles[2].transport_identity().unwrap();
        handles[2].set_physical(Arc::new(43_u32));
        registry.mark_state(handles[2].connection_id(), ConnectionState::LinkDown);
        assert!(
            registry
                .recover_probed_transport(handles[2].connection_id(), &old)
                .is_none()
        );
        assert_eq!(handles[2].state(), ConnectionState::LinkDown);
    }

    #[tokio::test]
    async fn transport_lost_cascade_clears_stale_physical_slots() {
        let registry = SshConnectionRegistry::default();
        let root = registry.acquire(
            SshConfig::password("jump", 22, "me", "pw"),
            ConnectionConsumer::NodeRouter("root".into()),
        );
        let child = registry.acquire(
            SshConfig::password("target", 22, "me", "pw"),
            ConnectionConsumer::NodeRouter("child".into()),
        );
        let unrelated = registry.acquire(
            SshConfig::password("other", 22, "me", "pw"),
            ConnectionConsumer::NodeRouter("other".into()),
        );
        registry.mark_state(root.connection_id(), ConnectionState::Active);
        registry.mark_state(child.connection_id(), ConnectionState::Active);
        registry.mark_state(unrelated.connection_id(), ConnectionState::Active);
        registry.set_parent_connection_id(
            child.connection_id(),
            Some(root.connection_id().to_string()),
        );
        root.set_physical(Arc::new(String::from("root-transport")));
        child.set_physical(Arc::new(String::from("child-transport")));
        unrelated.set_physical(Arc::new(String::from("unrelated-transport")));

        let emitter = NodeEventEmitter::new();
        emitter.register(root.connection_id(), crate::NodeId::new("root"));
        let (_subscription, events) = emitter.subscribe_bounded(8);
        registry.set_node_event_emitter(emitter);

        let changed = registry
            .mark_transport_lost_cascade(root.connection_id(), "terminal input write failed")
            .await;
        let mut failures = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let crate::NodeStateEvent::ConnectionStateChanged {
                node_id, reason, ..
            } = event
            {
                failures.push((node_id, reason));
            }
        }
        assert_eq!(
            failures,
            [(
                "root".to_string(),
                "terminal input write failed".to_string()
            )]
        );
        let changed_ids = changed
            .iter()
            .map(|info| info.connection_id.as_str())
            .collect::<Vec<_>>();

        assert!(changed_ids.contains(&root.connection_id()));
        assert!(changed_ids.contains(&child.connection_id()));
        assert!(!changed_ids.contains(&unrelated.connection_id()));
        assert_eq!(root.state(), ConnectionState::LinkDown);
        assert_eq!(child.state(), ConnectionState::LinkDown);
        assert_eq!(unrelated.state(), ConnectionState::Active);
        assert!(root.physical::<String>().is_none());
        assert!(child.physical::<String>().is_none());
        assert_eq!(
            unrelated
                .physical::<String>()
                .as_deref()
                .map(String::as_str),
            Some("unrelated-transport")
        );
    }

    #[test]
    fn retiring_connection_allows_same_config_to_receive_new_id() {
        let registry = SshConnectionRegistry::default();
        let config = SshConfig::password("host", 22, "me", "pw");
        let first = registry.acquire(
            config.clone(),
            ConnectionConsumer::NodeRouter("node-a".into()),
        );
        let first_id = first.connection_id().to_string();

        let retired = registry.retire_connection(&first_id).unwrap();
        let second = registry.acquire(config, ConnectionConsumer::NodeRouter("node-a".into()));

        assert_eq!(retired.connection_id, first_id);
        assert_ne!(second.connection_id(), first_id);
        assert!(registry.get(&first_id).is_none());
        assert!(registry.get(second.connection_id()).is_some());
    }

    #[test]
    fn remote_env_timeouts_scale_mildly_with_rtt_and_cap() {
        for (rtt, expected) in [
            (
                None,
                RemoteEnvTimeouts {
                    phase_a: Duration::from_secs(6),
                    phase_b: Duration::from_secs(9),
                    total: Duration::from_secs(15),
                },
            ),
            (
                Some(Duration::from_millis(500)),
                RemoteEnvTimeouts {
                    phase_a: Duration::from_millis(6_500),
                    phase_b: Duration::from_millis(9_500),
                    total: Duration::from_secs(16),
                },
            ),
            (
                Some(Duration::from_secs(2)),
                RemoteEnvTimeouts {
                    phase_a: Duration::from_secs(8),
                    phase_b: Duration::from_secs(11),
                    total: Duration::from_secs(19),
                },
            ),
            (
                Some(Duration::from_secs(10)),
                RemoteEnvTimeouts {
                    phase_a: Duration::from_secs(9),
                    phase_b: Duration::from_secs(12),
                    total: Duration::from_secs(21),
                },
            ),
        ] {
            assert_eq!(remote_env_timeouts_for_rtt(rtt), expected, "rtt={rtt:?}");
        }
    }

    #[test]
    fn active_probe_timeout_scales_for_high_rtt_and_respects_cap() {
        let base = Duration::from_secs(8);
        for (rtt, expected) in [
            (None, Duration::from_secs(8)),
            (Some(Duration::from_millis(200)), Duration::from_secs(8)),
            (
                Some(Duration::from_millis(3_500)),
                Duration::from_millis(10_500),
            ),
            (Some(Duration::from_secs(6)), Duration::from_secs(12)),
        ] {
            assert_eq!(
                effective_active_probe_timeout(base, rtt),
                expected,
                "rtt={rtt:?}"
            );
        }
    }
}
