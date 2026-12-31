// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use oxideterm_sftp::{SftpChannelOpener, SftpError, SftpExecChannelOpener};
use oxideterm_x11_forwarding::{
    X11AuthSpoofRegistry, X11ForwardPolicy, X11LocalEndpoint, X11RegisteredSetupDecision,
    X11RemoteDisplayAllocator, X11RemoteXauthUpdate, X11SetupBuffer, X11SpoofedAuth, X11SshRequest,
};
use parking_lot::RwLock;
use russh::{
    Channel, ChannelMsg, MethodKind, Pty, Signer as RusshSigner, client,
    keys::{
        Algorithm, Certificate, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyBase64,
        agent::{
            AgentIdentity,
            client::{AgentClient, AgentStream},
        },
        load_openssh_certificate,
        ssh_key::private::KeypairData,
    },
};
use signature::Signer as SignatureSigner;
use ssh_encoding::Encode;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::Semaphore,
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{Instant, sleep_until, timeout},
};
use zeroize::Zeroizing;

use crate::{
    AuthMethod, ConnectionConsumer, ConnectionProgressReporter, ConnectionState,
    ConnectionTraceStage, ConnectionTransportStatus, DedicatedConnectionLease,
    KeepaliveProbeResult, ProxyHopConfig, SshConfig, SshConnectionHandle, SshConnectionRegistry,
    agent_endpoint::{
        SshAgentEndpoint, resolve_ssh_agent_endpoint, resolve_ssh_agent_forwarding_endpoint,
    },
    connection_registry::ProbeCapture,
    host_key::{
        HostKeyStatus, HostKeyVerification, accept_host_key_for_session, check_host_key_via_stream,
        learn_host_key, public_key_fingerprint, verify_host_key,
    },
    upstream_proxy::{UpstreamProxyConfig, UpstreamProxyProtocol, dial_initial_tcp},
};

mod gssapi;
mod totp;

pub fn kerberos_credentials_available() -> bool {
    gssapi::credentials_available()
}

pub const DEFAULT_PTY_MODES: &[(Pty, u32)] = &[
    (Pty::VINTR, 0x03),
    (Pty::VQUIT, 0x1c),
    (Pty::VERASE, 0x7f),
    (Pty::VKILL, 0x15),
    (Pty::VEOF, 0x04),
    (Pty::VEOL, 0x00),
    (Pty::VEOL2, 0x00),
    (Pty::VSTART, 0x11),
    (Pty::VSTOP, 0x13),
    (Pty::VSUSP, 0x1a),
    (Pty::VREPRINT, 0x12),
    (Pty::VWERASE, 0x17),
    (Pty::VLNEXT, 0x16),
    (Pty::VDISCARD, 0x0f),
    (Pty::ICRNL, 1),
    (Pty::IXON, 1),
    (Pty::IMAXBEL, 1),
    (Pty::IUTF8, 1),
    (Pty::ISIG, 1),
    (Pty::ICANON, 1),
    (Pty::ECHO, 1),
    (Pty::ECHOE, 1),
    (Pty::ECHOK, 1),
    (Pty::IEXTEN, 1),
    (Pty::ECHOCTL, 1),
    (Pty::ECHOKE, 1),
    (Pty::OPOST, 1),
    (Pty::ONLCR, 1),
    (Pty::CS8, 1),
    (Pty::TTY_OP_ISPEED, 38400),
    (Pty::TTY_OP_OSPEED, 38400),
];

const NONE_AUTH_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const SHELL_OPEN_TIMEOUT: Duration = Duration::from_secs(8);
const SHELL_CLOSE_TIMEOUT: Duration = Duration::from_secs(3);
const PASSWORD_RETRY_DELAY: Duration = Duration::from_millis(500);
const AUTH_NETWORK_TIMEOUT: Duration = Duration::from_secs(30);
const GSSAPI_AUTH_TIMEOUT: Duration = Duration::from_secs(30);
const KBI_USER_PROMPT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PASSWORD_KBI_FALLBACK_ROUNDS: usize = 5;
const RSA_AUTH_ALGORITHMS: [Option<HashAlg>; 3] =
    [Some(HashAlg::Sha512), Some(HashAlg::Sha256), None];

fn log_upstream_proxy_path(
    target_host: &str,
    target_port: u16,
    proxy: Option<&UpstreamProxyConfig>,
) {
    if let Some(proxy) = proxy {
        tracing::info!(
            target_host,
            target_port,
            proxy_protocol = upstream_proxy_protocol_label(proxy.protocol),
            proxy_host = proxy.host.as_str(),
            proxy_port = proxy.port,
            proxy_remote_dns = proxy.remote_dns,
            proxy_no_proxy_configured = !proxy.no_proxy.trim().is_empty(),
            "Connecting through upstream proxy"
        );
    }
}

fn upstream_proxy_protocol_label(protocol: UpstreamProxyProtocol) -> &'static str {
    match protocol {
        UpstreamProxyProtocol::Socks5 => "socks5",
        UpstreamProxyProtocol::HttpConnect => "http_connect",
    }
}
const SSH_COMMAND_CHANNEL_CAPACITY: usize = 1024;
const SSH_OUTPUT_CHANNEL_CAPACITY: usize = 1024;
// Bound each handoff so parser turns and cancellation remain responsive.
const SSH_OUTPUT_BATCH_MAX_BYTES: usize = 16 * 1024;
const SSH_OUTPUT_BACKLOG_BYTES: usize = 1024 * 1024;
const SSH_OUTPUT_FLUSH_MS: u64 = 4;
const SSH_OUTPUT_INTERACTIVE_FLUSH_MS: u64 = 1;
const SSH_OUTPUT_INTERACTIVE_WINDOW_MS: u64 = 120;
const MAX_PROXY_CHAIN_DEPTH: usize = 32;
const MAX_AUTH_BANNER_BYTES: usize = 16 * 1024;

type AuthBannerSink = Arc<parking_lot::Mutex<Vec<String>>>;

fn new_auth_banner_sink() -> AuthBannerSink {
    Arc::new(parking_lot::Mutex::new(Vec::new()))
}

fn sanitize_auth_banner(banner: &str) -> Option<String> {
    let mut out = String::with_capacity(banner.len().min(MAX_AUTH_BANNER_BYTES));
    for ch in banner.chars() {
        if out.len() >= MAX_AUTH_BANNER_BYTES {
            break;
        }
        match ch {
            '\r' | '\n' | '\t' => out.push(ch),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let trimmed = out.trim_matches(['\r', '\n']).to_string();
    if trimmed.trim().is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn take_auth_banners(sink: &AuthBannerSink) -> Vec<String> {
    std::mem::take(&mut *sink.lock())
}

fn auth_banner_prelude_bytes(banners: Vec<String>) -> Vec<u8> {
    if banners.is_empty() {
        return Vec::new();
    }

    let mut prelude = Vec::new();
    for banner in banners {
        if !prelude.is_empty() {
            prelude.extend_from_slice(b"\r\n");
        }
        let normalized = banner.replace("\r\n", "\n").replace('\r', "\n");
        let normalized = normalized.replace('\n', "\r\n");
        prelude.extend_from_slice(normalized.as_bytes());
    }
    prelude.extend_from_slice(b"\r\n");
    prelude
}

#[derive(Debug, thiserror::Error)]
pub enum SshTransportError {
    #[error("DNS resolution failed for {address}: {message}")]
    DnsResolution { address: String, message: String },
    #[error("SSH connection timed out")]
    Timeout,
    #[error("SSH login action failed ({0:?})")]
    LoginAction(crate::RemoteEnvFailure),
    #[error("SSH shell readiness check failed ({0:?})")]
    ShellReadiness(crate::RemoteEnvFailure),
    #[error("Sample output exceeded the size limit")]
    SampleOutputLimit { channel_reusable: bool },
    #[error("No verified SSH command channel is available")]
    CommandChannelUnavailable,
    #[error("The server rejected the command request")]
    CommandRejected,
    #[error("The command may have executed, but its result could not be confirmed")]
    CommandOutcomeUnknown,
    #[error("SSH connection failed: {0}")]
    ConnectionFailed(String),
    #[error("SSH connection failed: {0}")]
    Protocol(#[source] russh::Error),
    #[error(
        "SSH algorithm negotiation failed: no common {kind} algorithm. Client offered: {client_algorithms:?}; server offered: {server_algorithms:?}{hint}",
        hint = crate::connection_trace::guomi_negotiation_hint(.server_algorithms)
    )]
    AlgorithmNegotiationFailed {
        kind: SshAlgorithmKind,
        client_algorithms: Vec<String>,
        server_algorithms: Vec<String>,
    },
    #[error("SSH authentication failed: {0}")]
    AuthenticationFailed(String),
    #[error("SSH authentication method is not implemented in native yet: {0}")]
    UnsupportedAuth(&'static str),
    #[error("SSH host key is unknown for {host}:{port}: {fingerprint}")]
    HostKeyUnknown {
        host: String,
        port: u16,
        fingerprint: String,
        key_type: String,
    },
    #[error(
        "SSH host key changed for {host}:{port}: expected {expected_fingerprint}, got {actual_fingerprint}"
    )]
    HostKeyChanged {
        host: String,
        port: u16,
        expected_fingerprint: String,
        actual_fingerprint: String,
        key_type: String,
    },
    #[error("SSH host key check failed: {0}")]
    HostKeyCheckFailed(String),
    #[error("SSH preflight complete")]
    PreflightComplete,
    #[error("SSH channel error: {0}")]
    Channel(String),
}

pub struct ManagedKeyMaterial {
    pub private_key: Zeroizing<String>,
    pub certificate: Option<String>,
}

pub type ManagedKeyResolver =
    Arc<dyn Fn(&str) -> Result<ManagedKeyMaterial, SshTransportError> + Send + Sync>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshAlgorithmKind {
    KeyExchange,
    HostKey,
    Cipher,
    Mac,
    Compression,
}

impl std::fmt::Display for SshAlgorithmKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::KeyExchange => "key exchange",
            Self::HostKey => "host key",
            Self::Cipher => "cipher",
            Self::Mac => "MAC",
            Self::Compression => "compression",
        })
    }
}

impl From<russh::Error> for SshTransportError {
    fn from(error: russh::Error) -> Self {
        match error {
            russh::Error::NoCommonAlgo { kind, ours, theirs } => {
                // Keep both sides' advertised lists structured so the UI can
                // explain the exact negotiation gap instead of showing a flat
                // "connection failed" string.
                Self::AlgorithmNegotiationFailed {
                    kind: SshAlgorithmKind::from(kind),
                    client_algorithms: ours,
                    server_algorithms: theirs,
                }
            }
            error => Self::Protocol(error),
        }
    }
}

impl SshTransportError {
    pub(crate) fn with_context(self, context: impl Into<String>) -> Self {
        match self {
            Self::Protocol(error) => Self::ConnectionFailed(format!("{}: {error}", context.into())),
            Self::ConnectionFailed(message) => {
                Self::ConnectionFailed(format!("{}: {message}", context.into()))
            }
            error => error,
        }
    }
}

impl From<russh::AlgorithmKind> for SshAlgorithmKind {
    fn from(kind: russh::AlgorithmKind) -> Self {
        match kind {
            russh::AlgorithmKind::Kex => Self::KeyExchange,
            russh::AlgorithmKind::Key => Self::HostKey,
            russh::AlgorithmKind::Cipher => Self::Cipher,
            russh::AlgorithmKind::Compression => Self::Compression,
            russh::AlgorithmKind::Mac => Self::Mac,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshCommandOutput {
    // Keep direct SSH command execution aligned with Tauri nodeIdeExecCommand:
    // exit status is structured output, not a transport-level failure.
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
}

pub struct SshSecretCommandOutput {
    /// Secret-bearing stdout is zeroized when the bootstrap consumer releases it.
    pub stdout: Zeroizing<Vec<u8>>,
    /// Stderr can repeat command output, so it follows the same secret lifetime.
    pub stderr: Zeroizing<Vec<u8>>,
    pub exit_code: Option<i32>,
    pub truncated: bool,
}

impl std::fmt::Debug for SshSecretCommandOutput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SshSecretCommandOutput")
            .field("stdout_bytes", &self.stdout.len())
            .field("stderr_bytes", &self.stderr.len())
            .field("exit_code", &self.exit_code)
            .field("truncated", &self.truncated)
            .finish()
    }
}

// The guard runs around a synchronous poll of the first write. A pending writer must
// revalidate when woken, and no parser lock is held across a network await.
pub type SshWriteGuard = Box<dyn FnMut(&mut dyn FnMut() -> bool) -> bool + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshTrackedWriteOutcome {
    Rejected,
    PartiallyDelivered(usize),
    Completed,
}

pub enum SshTransportCommand {
    Data(Vec<u8>),
    TrackedData {
        bytes: Zeroizing<Vec<u8>>,
        /// Screen-dependent automation cannot wait behind unread output.
        /// A route-only guard instead revalidates when credit becomes available.
        require_idle_output: bool,
        guard: Option<(tokio_util::sync::CancellationToken, SshWriteGuard)>,
        completed: Box<dyn FnOnce(SshTrackedWriteOutcome) + Send>,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    Close,
}

impl std::fmt::Debug for SshTransportCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Data(_) | Self::TrackedData { .. } => f.write_str("SSH terminal data"),
            Self::Resize { cols, rows } => f.debug_tuple("Resize").field(cols).field(rows).finish(),
            Self::Close => f.write_str("Close"),
        }
    }
}

fn ssh_channel_error_is_transport_lost(error: &str) -> bool {
    let normalized = error.to_ascii_lowercase();
    [
        "connection is closed",
        "connection closed",
        "connection reset",
        "reset by peer",
        "broken pipe",
        "not connected",
        "disconnected",
        "eof",
    ]
    .iter()
    .any(|needle| normalized.contains(needle))
}

pub trait SshForwardStream: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T> SshForwardStream for T where T: AsyncRead + AsyncWrite + Unpin + Send {}

pub type BoxedSshForwardStream = Box<dyn SshForwardStream>;

pub struct RemoteForwardedTcpIp {
    pub connection_id: String,
    pub connected_address: String,
    pub connected_port: u16,
    pub originator_address: String,
    pub originator_port: u16,
    pub stream: BoxedSshForwardStream,
}

pub trait RemoteForwardHandler: std::any::Any + Send + Sync {
    fn handle_remote_forward(
        &self,
        event: RemoteForwardedTcpIp,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>>;
}

#[derive(Clone)]
struct RemoteForwardRegistration {
    connection_id: String,
    handler: Arc<dyn RemoteForwardHandler>,
}

type RemoteForwardHandlerSlot = Arc<RwLock<Option<RemoteForwardRegistration>>>;

pub struct X11ForwardedChannel {
    pub connection_id: String,
    pub originator_address: String,
    pub originator_port: u16,
    pub stream: BoxedSshForwardStream,
}

pub trait X11ForwardHandler: Send + Sync {
    fn handle_x11_forward(
        &self,
        event: X11ForwardedChannel,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>>;
}

#[derive(Clone)]
struct X11ForwardRegistration {
    connection_id: String,
    handler: Arc<dyn X11ForwardHandler>,
}

type X11ForwardHandlerSlot = Arc<RwLock<Option<X11ForwardRegistration>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardInteractivePrompt {
    pub prompt: String,
    pub echo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardInteractivePromptRequest {
    pub flow_id: String,
    pub name: String,
    pub instructions: String,
    pub prompts: Vec<KeyboardInteractivePrompt>,
    pub chained: bool,
}

pub type KeyboardInteractiveResponses = Zeroizing<Vec<String>>;

#[derive(Clone, PartialEq, Eq)]
pub struct SshPasswordPrompt {
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Shared credentials can only be changed in the credential manager.
    pub allow_profile_save: bool,
}

impl SshPasswordPrompt {
    pub fn challenge(&self) -> KeyboardInteractivePromptRequest {
        KeyboardInteractivePromptRequest {
            flow_id: uuid::Uuid::new_v4().to_string(),
            name: format!("{}@{}:{}", self.username, self.host, self.port),
            instructions: String::new(),
            prompts: vec![KeyboardInteractivePrompt {
                prompt: "ssh.form.password".into(),
                echo: false,
            }],
            chained: false,
        }
    }
}

pub struct SshPasswordResponse {
    pub password: Zeroizing<String>,
    // The authentication attempt owns this callback and secret until full authentication succeeds.
    pub on_authenticated: Option<Box<dyn FnOnce(Zeroizing<String>) + Send>>,
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum SshPromptError {
    #[error("keyboard-interactive authentication cancelled")]
    Cancelled,
    #[error("keyboard-interactive authentication timed out")]
    Timeout,
    #[error("keyboard-interactive prompt failed: {0}")]
    Failed(String),
}

pub trait SshPromptHandler: Send + Sync {
    fn security_key_provider(
        &self,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Arc<oxideterm_security_key::SecurityKeyProvider>, String>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async { Err(oxideterm_security_key::SecurityKeyError::Unavailable.to_string()) })
    }

    fn security_key_interaction(
        &self,
    ) -> Option<Arc<dyn oxideterm_security_key::SecurityKeyInteraction>> {
        None
    }
    /// A successful login may bypass or replace configured credentials; persistence needs this distinction.
    fn authentication_completed(&self, _configured_credentials_confirmed: bool) {}

    /// The login succeeded via other answers after the user asked to remember a prompted password.
    fn prompted_password_unconfirmed(&self) {}

    fn password(
        &self,
        prompt: SshPasswordPrompt,
    ) -> Pin<Box<dyn Future<Output = Result<SshPasswordResponse, SshPromptError>> + Send + '_>>
    {
        Box::pin(async move {
            let mut responses = self.keyboard_interactive(prompt.challenge()).await?;
            if responses.len() != 1 {
                return Err(SshPromptError::Failed("Invalid password response".into()));
            }
            Ok(SshPasswordResponse {
                password: Zeroizing::new(std::mem::take(&mut responses[0])),
                on_authenticated: None,
            })
        })
    }

    fn keyboard_interactive(
        &self,
        request: KeyboardInteractivePromptRequest,
    ) -> Pin<
        Box<dyn Future<Output = Result<KeyboardInteractiveResponses, SshPromptError>> + Send + '_>,
    >;
}

// Close bypasses the data queue so a stalled channel cannot delay consumer teardown.
#[derive(Clone)]
pub struct SshCommandSender {
    tx: mpsc::Sender<SshTransportCommand>,
    shutdown: Option<Arc<ChannelShutdown>>,
}

struct ChannelShutdown(tokio_util::sync::CancellationToken);
impl Drop for ChannelShutdown {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl From<mpsc::Sender<SshTransportCommand>> for SshCommandSender {
    fn from(tx: mpsc::Sender<SshTransportCommand>) -> Self {
        Self { tx, shutdown: None }
    }
}

impl SshCommandSender {
    fn close_channel(&self, command: &SshTransportCommand) -> bool {
        if matches!(command, SshTransportCommand::Close)
            && let Some(shutdown) = &self.shutdown
        {
            shutdown.0.cancel();
            return true;
        }
        false
    }

    pub async fn send(
        &self,
        command: SshTransportCommand,
    ) -> Result<(), mpsc::error::SendError<SshTransportCommand>> {
        if self.close_channel(&command) {
            Ok(())
        } else {
            self.tx.send(command).await
        }
    }

    pub fn try_send(
        &self,
        command: SshTransportCommand,
    ) -> Result<(), mpsc::error::TrySendError<SshTransportCommand>> {
        if self.close_channel(&command) {
            Ok(())
        } else {
            self.tx.try_send(command)
        }
    }

    pub fn try_reserve(
        &self,
    ) -> Result<mpsc::Permit<'_, SshTransportCommand>, mpsc::error::TrySendError<()>> {
        self.tx.try_reserve()
    }
    pub async fn wait_writable(&self) {
        let _ = self.tx.reserve().await;
    }
}

pub struct SshPtyHandle {
    terminal_route: Option<Arc<crate::ConnectionConsumerLease>>,
    audit: Option<oxideterm_audit::AuditContext>,
    pub session_id: String,
    pub command_tx: SshCommandSender,
    pub output_rx: SshOutputReceiver,
    auth_banners: AuthBannerSink,
    shell_start: Arc<std::sync::OnceLock<Result<(), ConnectionTraceStage>>>,
    x11_status: Arc<parking_lot::Mutex<Option<X11ForwardingStatus>>>,
    ssh_connection: Option<SshConnectionHandle>,
    registry_release: Option<(SshConnectionRegistry, String, ConnectionConsumer)>,
}

pub struct SshOutputChunk {
    sequence: u64,
    bytes: bytes::Bytes,
    _byte_permit: tokio::sync::OwnedSemaphorePermit,
}

type SshOutputActivityCallbackSlot = Arc<RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>;

impl SshOutputChunk {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl std::ops::Deref for SshOutputChunk {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.bytes
    }
}

#[derive(Clone)]
pub struct SshOutputBoundary(Arc<std::sync::atomic::AtomicU64>);
impl SshOutputBoundary {
    pub fn capture(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

pub struct SshOutputReceiver {
    published: Arc<std::sync::atomic::AtomicU64>,
    byte_permits: Arc<tokio::sync::Semaphore>,
    cancelled: tokio_util::sync::CancellationToken,
    receiver: mpsc::Receiver<SshOutputChunk>,
    activity_callback: SshOutputActivityCallbackSlot,
}

impl SshOutputReceiver {
    pub fn boundary_handle(&self) -> SshOutputBoundary {
        SshOutputBoundary(self.published.clone())
    }
    /// Captures a finite prefix without receiving chunks or releasing their byte permits.
    pub fn published_sequence(&self) -> u64 {
        self.published.load(Ordering::Acquire)
    }

    pub fn cancellation_handle(&self) -> SshOutputCancellation {
        SshOutputCancellation {
            permits: self.byte_permits.clone(),
            cancelled: self.cancelled.clone(),
        }
    }

    pub fn close(&mut self) {
        self.cancellation_handle().cancel();
        self.receiver.close();
    }
    pub fn try_recv(&mut self) -> Result<SshOutputChunk, mpsc::error::TryRecvError> {
        self.receiver.try_recv()
    }

    pub fn is_empty(&self) -> bool {
        self.receiver.is_empty()
    }

    /// Registers the terminal-consumer wakeup without transferring transport ownership.
    pub fn set_activity_callback(&mut self, callback: Arc<dyn Fn() + Send + Sync>) {
        *self.activity_callback.write() = Some(callback);
    }
}

impl Drop for SshOutputReceiver {
    fn drop(&mut self) {
        self.close();
    }
}

#[derive(Clone)]
pub struct SshOutputCancellation {
    permits: Arc<tokio::sync::Semaphore>,
    cancelled: tokio_util::sync::CancellationToken,
}

impl SshOutputCancellation {
    pub fn cancel(&self) {
        self.permits.close();
        self.cancelled.cancel();
    }
}

#[derive(Clone)]
struct SshOutputSender {
    published: Arc<std::sync::atomic::AtomicU64>,
    sender: Option<mpsc::Sender<SshOutputChunk>>,
    byte_permits: Arc<tokio::sync::Semaphore>,
    cancelled: tokio_util::sync::CancellationToken,
    activity_callback: SshOutputActivityCallbackSlot,
}

impl SshOutputSender {
    async fn send<B: AsRef<[u8]> + Into<bytes::Bytes>>(&self, bytes: B) -> Result<(), B> {
        let Ok(byte_count) = u32::try_from(bytes.as_ref().len()) else {
            return Err(bytes);
        };
        let permit = match tokio::select! {
            biased;
            _ = self.cancelled.cancelled() => return Err(bytes),
            permit = self.byte_permits.clone().acquire_many_owned(byte_count) => permit,
        } {
            Ok(permit) => permit,
            Err(_) => return Err(bytes),
        };

        if self.byte_permits.is_closed() {
            return Err(bytes);
        }
        let slot = tokio::select! {
            biased;
            _ = self.cancelled.cancelled() => return Err(bytes),
            slot = self.sender.as_ref().expect("live SSH publisher").reserve() => match slot {
                Ok(slot) => slot,
                Err(_) => return Err(bytes),
            },
        };
        // One transport task publishes this stream. Reserve before assigning
        // the sequence so a rejected send cannot leave an unfillable boundary.
        let sequence = self.published.fetch_add(1, Ordering::AcqRel) + 1;
        slot.send(SshOutputChunk {
            bytes: bytes.into(),
            sequence,
            _byte_permit: permit,
        });
        let callback = self.activity_callback.read().clone();
        if let Some(callback) = callback {
            callback();
        }
        Ok(())
    }
}

impl Drop for SshOutputSender {
    fn drop(&mut self) {
        drop(self.sender.take());
        if let Some(callback) = self.activity_callback.read().clone() {
            callback();
        }
    }
}

fn ssh_output_channel() -> (SshOutputSender, SshOutputReceiver) {
    let (sender, receiver) = mpsc::channel(SSH_OUTPUT_CHANNEL_CAPACITY);
    let byte_permits = Arc::new(tokio::sync::Semaphore::new(SSH_OUTPUT_BACKLOG_BYTES));
    let activity_callback = Arc::new(RwLock::new(None));
    let published = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let cancelled = tokio_util::sync::CancellationToken::new();
    (
        SshOutputSender {
            published: published.clone(),
            sender: Some(sender),
            cancelled: cancelled.clone(),
            byte_permits: byte_permits.clone(),
            activity_callback: activity_callback.clone(),
        },
        SshOutputReceiver {
            published,
            cancelled,
            byte_permits,
            receiver,
            activity_callback,
        },
    )
}

#[cfg(test)]
mod output_activity_tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use super::ssh_output_channel;

    #[tokio::test]
    async fn successful_output_publication_notifies_the_consumer() {
        let (sender, mut receiver) = ssh_output_channel();
        let notifications = Arc::new(AtomicUsize::new(0));
        let callback_notifications = notifications.clone();
        receiver.set_activity_callback(Arc::new(move || {
            callback_notifications.fetch_add(1, Ordering::Relaxed);
        }));

        sender.send(vec![1, 2, 3]).await.unwrap();

        assert_eq!(notifications.load(Ordering::Relaxed), 1);
        assert_eq!(&*receiver.try_recv().unwrap(), &[1, 2, 3]);
    }
}

struct RegistryConsumerGuard {
    release: Option<(SshConnectionRegistry, String, ConnectionConsumer)>,
}

impl RegistryConsumerGuard {
    fn new(
        registry: SshConnectionRegistry,
        connection_id: String,
        consumer: ConnectionConsumer,
    ) -> Self {
        Self {
            release: Some((registry, connection_id, consumer)),
        }
    }

    fn release_tuple(&self) -> Option<(SshConnectionRegistry, String, ConnectionConsumer)> {
        self.release.clone()
    }

    fn release_now(&mut self) {
        if let Some((registry, connection_id, consumer)) = self.release.take() {
            registry.release(&connection_id, &consumer);
        }
    }

    fn disarm(&mut self) {
        self.release = None;
    }
}

impl Drop for RegistryConsumerGuard {
    fn drop(&mut self) {
        // Terminal setup can be cancelled after the pool consumer is acquired
        // but before an SshPtyHandle exists. Tauri close_terminal releases the
        // terminal's connection ref in that in-flight window, so native keeps
        // the same ownership invariant with a short-lived guard.
        self.release_now();
    }
}

pub struct SshShellChannel {
    channel: ChannelCloseGuard,
    with_pty: bool,
}

struct ShellSampleCapture<'a> {
    output: Zeroizing<Vec<u8>>,
    marker: &'a [u8],
    marker_position: usize,
    line_matches: bool,
    limit: usize,
    overflow: bool,
}

impl<'a> ShellSampleCapture<'a> {
    fn new(marker: &'a str, limit: usize) -> Self {
        Self {
            output: Zeroizing::new(Vec::new()),
            marker: marker.as_bytes(),
            marker_position: 0,
            line_matches: true,
            limit,
            overflow: false,
        }
    }

    fn feed(&mut self, data: &[u8]) -> bool {
        for &byte in data {
            if self.output.len() < self.limit {
                self.output.push(byte);
            } else {
                self.overflow = true;
            }
            if matches!(byte, b'\r' | b'\n') {
                let done = self.line_matches && self.marker_position == self.marker.len();
                self.marker_position = 0;
                self.line_matches = true;
                if done {
                    return true;
                }
            } else if self.line_matches {
                if self.marker.get(self.marker_position) == Some(&byte) {
                    self.marker_position += 1;
                } else {
                    self.line_matches = false;
                }
            }
        }
        false
    }
}

fn shell_input(command: &str, with_pty: bool) -> std::borrow::Cow<'_, str> {
    // PTY gateways consume terminal Enter (CR), while pipe shells consume LF.
    if with_pty {
        std::borrow::Cow::Owned(command.replace("\r\n", "\n").replace('\n', "\r"))
    } else {
        std::borrow::Cow::Borrowed(command)
    }
}

impl SshShellChannel {
    pub(crate) fn kind(&self) -> SshCommandChannel {
        if self.with_pty {
            SshCommandChannel::PtyShell
        } else {
            SshCommandChannel::Shell
        }
    }

    pub async fn sample_until(
        &mut self,
        command: &str,
        end_marker: &str,
        timeout: Duration,
        max_output_size: usize,
    ) -> Result<String, SshTransportError> {
        self.sample_until_observed(command, end_marker, timeout, max_output_size, None)
            .await
    }

    pub(crate) async fn sample_until_observed(
        &mut self,
        command: &str,
        end_marker: &str,
        timeout: Duration,
        max_output_size: usize,
        mut probe: Option<&mut ProbeCapture>,
    ) -> Result<String, SshTransportError> {
        let input = shell_input(command, self.with_pty);
        let mut capture = ShellSampleCapture::new(end_marker, max_output_size);
        let result = tokio::time::timeout(timeout, async {
            self.channel
                .get_mut()
                .data(input.as_bytes())
                .await
                .map_err(|error| SshTransportError::Channel(error.to_string()))?;
            loop {
                let message = self.channel.get_mut().wait().await;
                if let (Some(probe), Some(message)) = (probe.as_deref_mut(), message.as_ref()) {
                    probe.observe(message);
                }
                match message {
                    Some(ChannelMsg::Data { data }) => {
                        // Continue draining after overflow so this persistent shell stays framed.
                        if capture.feed(&data) {
                            break;
                        }
                    }
                    Some(ChannelMsg::ExtendedData { .. }) => {}
                    Some(ChannelMsg::Failure) => {
                        return Err(SshTransportError::Channel(
                            "persistent shell request rejected".to_string(),
                        ));
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) => {
                        return Err(SshTransportError::Channel(
                            "persistent shell channel closed".to_string(),
                        ));
                    }
                    Some(_) => {}
                    None => {
                        return Err(SshTransportError::Channel(
                            "persistent shell channel ended".to_string(),
                        ));
                    }
                }
            }
            Ok(())
        })
        .await
        .map_err(|_| SshTransportError::Timeout)
        .and_then(|result| result);

        if result.is_err() && capture.overflow {
            // Only retire the sampling channel, never the shared SSH connection.
            let _ = tokio::time::timeout(timeout, self.close()).await;
        }
        if capture.overflow {
            return Err(SshTransportError::SampleOutputLimit {
                channel_reusable: result.is_ok(),
            });
        }
        result?;

        String::from_utf8(std::mem::take(&mut *capture.output))
            .map(|output| {
                if self.with_pty {
                    // Keep terminal Enter/echo framing out of the line-based metrics parser.
                    output.replace("\r\n", "\n").replace('\r', "\n")
                } else {
                    output
                }
            })
            .map_err(|error| {
                SshTransportError::Channel(format!("remote shell output was not UTF-8: {error}"))
            })
    }

    pub async fn close(&mut self) -> Result<(), SshTransportError> {
        let Some(channel) = self.channel.take() else {
            return Ok(());
        };
        channel
            .close()
            .await
            .map_err(|error| SshTransportError::Channel(error.to_string()))
    }
}

impl SshPtyHandle {
    pub fn take_x11_forwarding_status(&self) -> Option<X11ForwardingStatus> {
        self.x11_status.lock().take()
    }

    pub fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.audit.clone()
    }

    pub fn shell_started(&self) -> bool {
        matches!(self.shell_start.get(), Some(Ok(())))
    }

    pub fn failed_shell_stage(&self) -> Option<ConnectionTraceStage> {
        self.shell_start
            .get()
            .and_then(|result| result.as_ref().err().copied())
    }

    pub fn ssh_connection_handle(&self) -> Option<SshConnectionHandle> {
        self.ssh_connection.clone()
    }

    pub fn take_auth_banner_prelude(&self) -> Vec<u8> {
        auth_banner_prelude_bytes(take_auth_banners(&self.auth_banners))
    }
}

impl Drop for SshPtyHandle {
    fn drop(&mut self) {
        self.output_rx.close();
        if let Some((registry, connection_id, consumer)) = self.registry_release.take() {
            registry.release(&connection_id, &consumer);
        }
    }
}

#[derive(Clone)]
pub struct SshTransportClient {
    // Channel metadata never participates in pooled transport identity.
    term_type: Option<String>,
    audit: Option<oxideterm_audit::AuditContext>,
    config: SshConfig,
    prompt_handler: Option<Arc<dyn SshPromptHandler>>,
    managed_key_resolver: Option<ManagedKeyResolver>,
    connection_progress: Option<ConnectionProgressReporter>,
}

mod command;
mod controlled_input;
mod readiness;
pub use command::{
    CommandChannelState, SshCommandChannel, SshCommandExecution, SshSnapshotDiagnostics,
    SshSnapshotShell,
};

mod latency;
pub use latency::{SSH_LATENCY_TIMEOUT, SshLatencyMonitor, SshLatencySnapshot};

include!("transport/connection.rs");
pub(crate) mod docker_monitor;
include!("transport/signers.rs");
include!("transport/security_key.rs");
include!("transport/output.rs");
include!("transport/x11.rs");
include!("transport/client.rs");
include!("transport/handler.rs");
include!("transport/auth_audit.rs");
include!("transport/auth.rs");
include!("transport/identities.rs");
include!("transport/paths.rs");
include!("transport/proxy_command.rs");

#[cfg(test)]
mod transport_lost_tests {
    use super::{RegistryConsumerGuard, SshTransportClient, ssh_channel_error_is_transport_lost};
    use crate::{ConnectionConsumer, SshConfig, SshConnectionRegistry};

    #[test]
    fn disconnect_diagnostics_preserve_protocol_details_without_remote_text() {
        for (source, expected) in [
            (
                russh::Error::SshEncoding(ssh_encoding::Error::TrailingData { remaining: 4 }),
                "encoding: unexpected trailing data at end of message (4 bytes)",
            ),
            (
                russh::Error::IO(std::io::Error::new(
                    std::io::ErrorKind::ConnectionReset,
                    "synthetic-password=do-not-log",
                )),
                "io: ConnectionReset, os_code=None",
            ),
            (
                russh::Error::InvalidConfig("synthetic-token=do-not-log".into()),
                "invalid_configuration",
            ),
            (
                russh::Error::InvalidServerKeyLength {
                    bits: 1000,
                    min_bits: 1024,
                    max_bits: 8192,
                },
                "Unsupported server RSA host key length (1000 bits; supported range is 1024..=8192 bits)",
            ),
        ] {
            let super::SshTransportError::Protocol(source) = source.into() else {
                panic!("disconnect diagnostics lost the typed protocol error");
            };
            assert_eq!(super::ssh_protocol_diagnostic(&source), expected);
        }
    }

    #[test]
    fn channel_error_classifier_matches_idle_closed_transport() {
        assert!(ssh_channel_error_is_transport_lost(
            "SSH channel error: Connection is closed"
        ));
        assert!(ssh_channel_error_is_transport_lost(
            "write failed: broken pipe"
        ));
        assert!(ssh_channel_error_is_transport_lost("client disconnected"));
        assert!(!ssh_channel_error_is_transport_lost(
            "server refused PTY allocation"
        ));
    }

    #[test]
    fn registry_consumer_guard_releases_cancelled_terminal_setup() {
        let registry = SshConnectionRegistry::default();
        let consumer = ConnectionConsumer::Terminal("term-1".to_string());
        let handle = registry.acquire(
            SshConfig::password("host", 22, "me", "pw"),
            consumer.clone(),
        );
        let connection_id = handle.connection_id().to_string();

        let guard = RegistryConsumerGuard::new(registry, connection_id, consumer);
        drop(guard);

        assert_eq!(handle.info().ref_count, 0);
    }

    #[tokio::test]
    async fn existing_shell_does_not_bootstrap_a_missing_node_transport() {
        let registry = SshConnectionRegistry::default();
        let node_consumer = ConnectionConsumer::NodeRouter("node-1".to_string());
        let handle = registry.acquire(
            SshConfig::password("host", 22, "me", "secret"),
            node_consumer.clone(),
        );
        let connection_id = handle.connection_id().to_string();

        let result = SshTransportClient::connect_shell_on_existing_connection(
            registry,
            connection_id,
            ConnectionConsumer::Terminal("term-1".to_string()),
            80,
            24,
        )
        .await;

        assert!(result.is_err());
        assert_eq!(handle.info().ref_count, 1);
        assert_eq!(handle.info().consumers, vec![node_consumer]);
    }
}

#[cfg(test)]
mod transport_error_tests {
    use super::{SshAlgorithmKind, SshTransportError};

    #[test]
    fn transport_errors_preserve_algorithm_negotiation_details_and_context() {
        let kex = SshTransportError::from(russh::Error::NoCommonAlgo {
            kind: russh::AlgorithmKind::Kex,
            ours: vec!["curve25519-sha256".to_string()],
            theirs: vec!["diffie-hellman-group1-sha1".to_string()],
        });
        match kex {
            SshTransportError::AlgorithmNegotiationFailed {
                kind,
                client_algorithms,
                server_algorithms,
            } => {
                assert_eq!(kind, SshAlgorithmKind::KeyExchange);
                assert_eq!(client_algorithms, ["curve25519-sha256"]);
                assert_eq!(server_algorithms, ["diffie-hellman-group1-sha1"]);
            }
            other => panic!("unexpected error mapping: {other:?}"),
        }

        let mac = SshTransportError::from(russh::Error::NoCommonAlgo {
            kind: russh::AlgorithmKind::Mac,
            ours: vec!["hmac-sha2-256-etm@openssh.com".to_string()],
            theirs: vec!["umac-64-etm@openssh.com".to_string()],
        })
        .to_string();
        assert!(mac.contains("no common MAC algorithm"));
        assert!(mac.contains("hmac-sha2-256-etm@openssh.com"));
        assert!(mac.contains("umac-64-etm@openssh.com"));
        assert!(!mac.contains("Guomi"));

        // Contextual prefixes keep structured negotiation errors intact and prefix plain failures.
        let cipher = SshTransportError::from(russh::Error::NoCommonAlgo {
            kind: russh::AlgorithmKind::Cipher,
            ours: vec!["aes256-gcm@openssh.com".to_string()],
            theirs: vec!["aes128-cbc".to_string()],
        })
        .with_context("proxy stream");
        assert!(matches!(
            cipher,
            SshTransportError::AlgorithmNegotiationFailed {
                kind: SshAlgorithmKind::Cipher,
                ..
            }
        ));

        let plain =
            SshTransportError::ConnectionFailed("unexpected eof".to_string()).with_context("proxy");
        assert_eq!(
            plain.to_string(),
            "SSH connection failed: proxy: unexpected eof"
        );
    }

    #[test]
    fn guomi_negotiation_failure_points_to_per_connection_preferences() {
        let error = SshTransportError::from(russh::Error::NoCommonAlgo {
            kind: russh::AlgorithmKind::Cipher,
            ours: vec!["aes256-gcm@openssh.com".to_string()],
            theirs: vec!["sm4-cbc".to_string()],
        })
        .to_string();
        assert!(error.contains(
            "Select the matching algorithms in this connection's SSH algorithm preferences"
        ));
        assert!(error.contains("Legacy Mode does not enable Guomi"));
        let diagnostic = crate::parse_algorithm_negotiation_error(&error).unwrap();
        assert_eq!(diagnostic.server_algorithms, ["sm4-cbc"]);
        assert!(!crate::server_offers_legacy_cipher(
            &diagnostic.server_algorithms
        ));
    }
}

#[cfg(test)]
mod auth_banner_tests {
    use super::{
        auth_banner_prelude_bytes, new_auth_banner_sink, sanitize_auth_banner, take_auth_banners,
    };

    #[test]
    fn auth_banner_pipeline_sanitizes_formats_and_consumes_once() {
        assert_eq!(
            sanitize_auth_banner("hello\u{0007}\nworld"),
            Some("hello\nworld".to_string())
        );
        assert_eq!(sanitize_auth_banner("\u{0007}\r\n"), None);
        let sink = new_auth_banner_sink();
        sink.lock().push("Banner A".to_string());
        sink.lock().push("Banner B".to_string());

        assert_eq!(
            take_auth_banners(&sink),
            vec!["Banner A".to_string(), "Banner B".to_string()]
        );
        assert!(take_auth_banners(&sink).is_empty());
        assert_eq!(
            auth_banner_prelude_bytes(vec!["one\ntwo".to_string(), "three".to_string()]),
            b"one\r\ntwo\r\nthree\r\n".to_vec()
        );
    }
}
