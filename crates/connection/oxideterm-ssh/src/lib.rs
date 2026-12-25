// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! SSH domain model for native OxideTerm.
//!
//! This crate mirrors the Tauri SSH architecture at the model boundary:
//! connection configs, a reference-counted connection registry, node routing,
//! and reconnect orchestration. The actual russh PTY transport plugs into this
//! crate without leaking SSH state into GPUI views.

mod agent_endpoint;
mod algorithms;
mod authorized_keys;
mod capability;
mod config;
mod connection_registry;
mod connection_trace;
mod diagnostic;
pub use diagnostic::{SshFailureDiagnostic, SshFailureKind};
mod host_key;
mod local_paths;
pub mod login;
mod monitor;
mod reconnect;
mod router;
mod session_tree_plan;
mod shared_auth;
mod transport;
mod upstream_proxy;

pub use transport::{SSH_LATENCY_TIMEOUT, SshLatencyMonitor, SshLatencySnapshot};

pub use agent_endpoint::ssh_agent_available;
pub use algorithms::{
    SshAlgorithmCategory, SshAlgorithmPreferenceError, guomi_algorithm_preferences,
    preferred_algorithms, visible_algorithm_names,
};
pub use authorized_keys::{
    AuthorizedKeyDeployError, AuthorizedKeyDeployResult, AuthorizedKeyDeployStatus,
    MergeAuthorizedKeysOutcome, NormalizedPublicKey, RemoteAuthorizedKeysPlatform,
    ResolvedAuthorizedKeysPaths, merge_authorized_keys_content, parse_and_normalize_public_key,
    resolve_authorized_keys_paths,
};
pub use capability::{
    SshAlgorithmOffer, SshCapabilityLayer, SshCapabilityLimitation, SshCapabilityReport,
    SshCapabilityStatus, SshIntegrationCapabilities, ssh_capability_report,
};
pub use config::{AuthMethod, ProxyCommandConfig, ProxyHopConfig, SshConfig};
pub use connection_registry::{
    AcquiredSftpMeta, ConnectionConsumer, ConnectionConsumerLease, ConnectionInfo,
    ConnectionPoolConfig, ConnectionPoolStats, ConnectionState, ConnectionTransportStatus,
    DedicatedConnectionLease, HEARTBEAT_FAIL_THRESHOLD, HEARTBEAT_INTERVAL, KeepaliveProbeResult,
    ProbeCapture, ProbeConnectionStatus, RemoteEnvDiagnostics, RemoteEnvFailure, RemoteEnvInfo,
    RemoteEnvProbe, RemoteEnvStage, SftpSessionState, SshConnectionHandle, SshConnectionRegistry,
    SshTransportIdentity, TerminalRouteAdmission, WS_BRIDGE_HEARTBEAT_INTERVAL,
    WS_BRIDGE_HEARTBEAT_TIMEOUT,
};
pub use connection_trace::{
    ConnectionChainProgress, ConnectionProgressReporter, ConnectionTraceEvent, ConnectionTraceMode,
    ConnectionTracePlan, ConnectionTraceStage, ConnectionTraceState, ConnectionTraceStatus,
    SshAlgorithmDiagnosticKind, SshAlgorithmNegotiationDiagnostic, connection_trace_failure_stage,
    parse_algorithm_negotiation_error, server_offers_guomi_algorithms, server_offers_legacy_cipher,
    server_only_offers_ssh_rsa,
};
pub use host_key::{
    HostKeyReplacement, HostKeyStatus, KnownHostEntry, KnownHostsSnapshot, check_host_key,
    check_host_key_with_route, check_host_key_with_upstream_proxy, list_known_hosts,
    remove_host_key,
};
pub use monitor::SshSamplerDiagnostics;
pub use oxideterm_connection_monitor::ConnectionPoolMonitorStats;
pub use oxideterm_security_key::{
    SECURITY_KEY_PLUGIN_ID, SecurityKeyError, SecurityKeyInteraction, SecurityKeyProvider,
};
pub use oxideterm_sftp::{
    DEFAULT_SFTP_CONCURRENT_TRANSFERS, DEFAULT_SFTP_DIRECTORY_PARALLELISM, FileInfo, FileType,
    ListFilter, MAX_SFTP_CONCURRENT_TRANSFERS, MAX_SFTP_DIRECTORY_PARALLELISM, SftpError,
    SftpSession, SftpTransferManager, SftpTransferPermit, SftpTransferRuntimeSettings, SortOrder,
    TransferDirection, TransferProgress, TransferState,
};
#[cfg(windows)]
pub use oxideterm_x11_forwarding::WindowsX11Runtime;
pub use oxideterm_x11_forwarding::{
    MacOsXQuartzState, MacOsXQuartzStatus, WindowsSystemX11Server, WindowsX11RuntimeSource,
    WindowsX11ServerKind, WindowsX11State, WindowsX11Status, X11ForwardPolicy, X11ForwardTrust,
    XQUARTZ_DOWNLOAD_URL, XQUARTZ_HOMEBREW_COMMAND, probe_macos_xquartz_status,
    probe_windows_x11_status,
};
pub use reconnect::{
    MAX_RETAINED_RECONNECT_JOBS, PhaseEvent, PhaseResult, ReconnectForwardRestorePlan,
    ReconnectForwardRule, ReconnectForwardRuleSnapshot, ReconnectIdeFileFormat,
    ReconnectIdeSnapshot, ReconnectJob, ReconnectNodeConnectionSnapshot,
    ReconnectNodeTerminalSnapshot, ReconnectNodeTransferSnapshot, ReconnectOrchestratorStore,
    ReconnectPhase, ReconnectProgress, ReconnectSnapshot, ReconnectTiming,
};
pub use router::{
    FlatNode, NodeEventEmitter, NodeEventReceiver, NodeEventSequencer, NodeEventSubscription,
    NodeId, NodeMetadataSnapshot, NodeOrigin, NodeReadiness, NodeRouter, NodeRuntimeStore,
    NodeState, NodeStateEvent, NodeStateSnapshot, NodeTreeExpansion, NodeTreePersistenceNode,
    NodeTreePersistenceSnapshot, NodeTreeSnapshot, NodeTreeSnapshotNode, ResolvedConnection,
    RouteError, RoutedSftpSession, SessionTreeSummary, TerminalEndpoint,
};
pub use session_tree_plan::{
    NativeSessionTreeConnectAction, NativeSessionTreeConnectChallenge,
    NativeSessionTreeConnectEndpoint, NativeSessionTreeConnectPlan, NativeSessionTreeConnectStep,
};
pub use shared_auth::SharedLoginAuth;
pub use transport::docker_monitor::{DockerMonitor, DockerMonitorError, DockerMonitorSample};
pub use transport::kerberos_credentials_available;
pub use transport::{
    BoxedSshForwardStream, CommandChannelState, KeyboardInteractivePrompt,
    KeyboardInteractivePromptRequest, KeyboardInteractiveResponses, ManagedKeyMaterial,
    ManagedKeyResolver, RemoteForwardHandler, RemoteForwardedTcpIp, SshCommandChannel,
    SshCommandExecution, SshCommandOutput, SshCommandSender, SshForwardStream, SshOutputBoundary,
    SshOutputCancellation, SshOutputChunk, SshPasswordPrompt, SshPasswordResponse, SshPromptError,
    SshPromptHandler, SshPtyHandle, SshSecretCommandOutput, SshShellChannel,
    SshSnapshotDiagnostics, SshSnapshotShell, SshTrackedWriteOutcome, SshTransportClient,
    SshTransportCommand, SshTransportError, SshWriteGuard, X11ForwardHandler, X11ForwardedChannel,
    X11ForwardingFailure, X11ForwardingStatus,
};
pub use upstream_proxy::{
    UpstreamProxyAuth, UpstreamProxyConfig, UpstreamProxyError, UpstreamProxyProtocol,
    dial_initial_tcp, parse_http_proxy_value, parse_socks5_proxy_value, probe_upstream_proxy_route,
    socks5_proxy_from_env, upstream_proxy_from_env,
};
