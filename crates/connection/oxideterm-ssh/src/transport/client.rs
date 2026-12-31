const AGENT_FORWARDING_RESPONSE_TIMEOUT: Duration = Duration::from_secs(5);
const X11_FORWARDING_RESPONSE_TIMEOUT: Duration = Duration::from_secs(5);
const OXIDETERM_PRIVATE_OSC_SESSION_ENV: &str = "LC_OXIDETERM_SESSION";
const OXIDETERM_PRIVATE_OSC_SESSION_VALUE: &str = "1";
const CHILD_CONNECTION_RETIRED_DURING_CONNECT: &str =
    "child connection was retired while its SSH transport was connecting";

enum ShellRequestConfig {
    Owned(SshConfig),
    Registry {
        connection: SshConnectionHandle,
        // None inherits the shared entry; Some(None) explicitly disables X11.
        x11_forwarding_override: Option<Option<X11ForwardPolicy>>,
    },
}

#[derive(Clone, Copy)]
enum ShellRegistryAcquisition {
    Shared,
    Dedicated,
}

impl ShellRequestConfig {
    fn registry(
        connection: SshConnectionHandle,
        x11_forwarding_override: Option<Option<X11ForwardPolicy>>,
    ) -> Self {
        Self::Registry {
            connection,
            x11_forwarding_override,
        }
    }

    fn config(&self) -> &SshConfig {
        match self {
            Self::Owned(config) => config,
            Self::Registry { connection, .. } => connection.config(),
        }
    }

    fn x11_forwarding(&self) -> Option<X11ForwardPolicy> {
        match self {
            Self::Registry {
                x11_forwarding_override: Some(x11_forwarding),
                ..
            } => *x11_forwarding,
            Self::Owned(_) | Self::Registry { .. } => self.config().x11_forwarding,
        }
    }
}

fn validate_agent_forwarding_response(
    response: Option<ChannelMsg>,
) -> Result<(), SshTransportError> {
    match response {
        Some(ChannelMsg::Success) => Ok(()),
        Some(ChannelMsg::Failure) => Err(SshTransportError::Channel(
            "SSH server rejected agent forwarding".to_string(),
        )),
        Some(_) => Err(SshTransportError::Channel(
            "SSH server returned an unexpected response while enabling agent forwarding"
                .to_string(),
        )),
        None => Err(SshTransportError::Channel(
            "SSH channel closed while enabling agent forwarding".to_string(),
        )),
    }
}

fn commit_child_registry_ownership(
    registry: &SshConnectionRegistry,
    connection_id: &str,
    parent_connection_id: &str,
    parent_consumer: &ConnectionConsumer,
    parent_release_guard: &mut RegistryConsumerGuard,
) -> Result<(), SshTransportError> {
    let child_still_registered = registry
        .set_parent_connection_ownership(
            connection_id,
            parent_connection_id.to_string(),
            parent_consumer.clone(),
        )
        .is_some()
        && registry
            .mark_state(connection_id, ConnectionState::Active)
            .is_some();
    if !child_still_registered {
        // A retired child cannot own the ancestor consumer acquired for its tunnel.
        parent_release_guard.release_now();
        return Err(SshTransportError::ConnectionFailed(
            CHILD_CONNECTION_RETIRED_DURING_CONNECT.to_string(),
        ));
    }

    parent_release_guard.disarm();
    Ok(())
}

async fn request_agent_forwarding_for_shell(
    channel: &mut russh::Channel<client::Msg>,
) -> Result<(), SshTransportError> {
    channel
        .agent_forward(true)
        .await
        .map_err(|error| SshTransportError::Channel(error.to_string()))?;
    let response = timeout(AGENT_FORWARDING_RESPONSE_TIMEOUT, channel.wait())
        .await
        .map_err(|_| {
            SshTransportError::Channel(
                "SSH server did not respond to the agent forwarding request".to_string(),
            )
        })?;
    validate_agent_forwarding_response(response)
}

fn validate_x11_forwarding_response(
    response: Option<ChannelMsg>,
) -> Result<(), X11ForwardingFailure> {
    match response {
        Some(ChannelMsg::Success) => Ok(()),
        Some(ChannelMsg::Failure) => Err(X11ForwardingFailure::ServerRejected),
        Some(_) | None => Err(X11ForwardingFailure::ChannelUnavailable),
    }
}

#[cfg(test)]
mod x11_request_response_tests {
    use super::*;

    #[test]
    fn x11_request_requires_explicit_success() {
        assert!(validate_x11_forwarding_response(Some(ChannelMsg::Success)).is_ok());
        assert!(validate_x11_forwarding_response(Some(ChannelMsg::Failure)).is_err());
        assert!(validate_x11_forwarding_response(None).is_err());
    }

    #[test]
    fn per_shell_x11_override_does_not_mutate_the_shared_connection() {
        let registry = SshConnectionRegistry::default();
        let mut config = SshConfig::password("host", 22, "me", "pw");
        let shared_policy = Some(X11ForwardPolicy::untrusted());
        config.x11_forwarding = shared_policy;
        let connection =
            registry.acquire(config, ConnectionConsumer::NodeRouter("node".to_string()));

        let inherited = ShellRequestConfig::registry(connection.clone(), None);
        let disabled = ShellRequestConfig::registry(connection.clone(), Some(None));
        let overridden_policy = Some(X11ForwardPolicy::trusted());
        let overridden = ShellRequestConfig::registry(connection.clone(), Some(overridden_policy));

        assert_eq!(inherited.x11_forwarding(), shared_policy);
        assert_eq!(disabled.x11_forwarding(), None);
        assert_eq!(overridden.x11_forwarding(), overridden_policy);
        assert_eq!(connection.config().x11_forwarding, shared_policy);
    }
}

async fn request_x11_forwarding_for_shell(
    channel: &mut russh::Channel<client::Msg>,
    request: &X11SshRequest,
) -> Result<(), X11ForwardingFailure> {
    channel
        .request_x11(
            true,
            request.single_connection,
            request.auth_protocol_name(),
            request.auth_cookie_hex.as_str(),
            request.screen_number,
        )
        .await
        .map_err(|_| X11ForwardingFailure::ChannelUnavailable)?;
    let response = timeout(X11_FORWARDING_RESPONSE_TIMEOUT, channel.wait())
        .await
        .map_err(|_| X11ForwardingFailure::RequestTimedOut)?;
    validate_x11_forwarding_response(response)
}

async fn while_channel_open<T>(
    shutdown: &tokio_util::sync::CancellationToken,
    step: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = shutdown.cancelled() => None,
        result = step => Some(result),
    }
}

fn shell_cancelled() -> SshTransportError {
    SshTransportError::Channel("terminal consumer closed".into())
}

const SHELL_CONFIRM_TIMEOUT: Duration = Duration::from_secs(10);

// A channel request acknowledgement is independent of output. Retain early banners in
// wire order, with the same bounded waiting policy for quiet and noisy peers.
async fn confirm_shell_channel_request(
    shutdown: &tokio_util::sync::CancellationToken,
    channel: &mut russh::Channel<client::Msg>,
    request: &'static str,
    early: &mut Zeroizing<Vec<u8>>,
) -> Result<(), SshTransportError> {
    let result = timeout(SHELL_CONFIRM_TIMEOUT, async {
        loop {
            match while_channel_open(shutdown, channel.wait())
                .await
                .ok_or_else(shell_cancelled)?
            {
                Some(ChannelMsg::Success) => return Ok(()),
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, ext: 1 })
                    if data.len() <= (256 * 1024usize).saturating_sub(early.len()) =>
                {
                    early.extend_from_slice(&data)
                }
                Some(ChannelMsg::WindowAdjusted { .. } | ChannelMsg::XonXoff { .. }) => {}
                _ => {
                    return Err(SshTransportError::Channel(format!(
                        "SSH {request} request was not accepted"
                    )));
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        Err(SshTransportError::Channel(format!(
            "SSH {request} confirmation timed out"
        )))
    });
    if result.is_err() {
        let _ = channel.close().await;
    }
    result
}

async fn open_pty_channel(
    term: &str,
    shutdown: &tokio_util::sync::CancellationToken,
    pooled: &Arc<PooledSshConnection>,
    cols: u32,
    rows: u32,
    pty_modes: &[(Pty, u32)],
    early: &mut Zeroizing<Vec<u8>>,
) -> Result<russh::Channel<client::Msg>, Box<(&'static str, SshTransportError)>> {
    let mut opening = std::pin::pin!(pooled.target.channel_open_session());
    let mut started = false;
    let mut channel = tokio::select! {
        biased;
        _ = shutdown.cancelled() => {
            // russh exposes the channel ID only on confirmation. Reap an in-flight
            // open without requesting a PTY or retaining the node indefinitely.
            if started && let Ok(Ok(late)) = timeout(SHELL_CONFIRM_TIMEOUT, opening.as_mut()).await {
                let _ = late.close().await;
            }
            return Err(Box::new(("open-channel", shell_cancelled())));
        }
        result = async { started = true; opening.as_mut().await } => {
            result.map_err(|error| ("open-channel", SshTransportError::Channel(error.to_string())))?
        }
    };
    let requested = while_channel_open(
        shutdown,
        channel.request_pty(true, term, cols, rows, 0, 0, pty_modes),
    )
    .await;
    if let Err(error) = requested
        .map(|result| result.map_err(|e| SshTransportError::Channel(e.to_string())))
        .unwrap_or_else(|| Err(shell_cancelled()))
    {
        let _ = channel.close().await;
        return Err(Box::new(("request-pty", error)));
    }
    confirm_shell_channel_request(shutdown, &mut channel, "PTY", early)
        .await
        .map_err(|error| ("request-pty", error))?;
    Ok(channel)
}

async fn open_interactive_shell_channel(
    term: &str,
    shutdown: &tokio_util::sync::CancellationToken,
    pooled: &Arc<PooledSshConnection>,
    cols: u32,
    rows: u32,
    pty_modes: &[(Pty, u32)],
    agent_forwarding: bool,
    x11_forwarding: Option<X11ForwardPolicy>,
    x11_route_id: &str,
    x11_connection_owner: Option<X11ConnectionOwner>,
    early: &mut Zeroizing<Vec<u8>>,
) -> Result<
    (
        russh::Channel<client::Msg>,
        Option<X11ForwardRouteGuard>,
        Option<X11ForwardingStatus>,
    ),
    Box<(&'static str, SshTransportError)>,
> {
    let mut x11_audit = x11_forwarding.as_ref().map(|_| {
        oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Forward,
            "enable_x11_forwarding",
            None,
            Some("SSH X11 forwarding request"),
        )
    });
    // Resolve device-local X11 state before allocating a remote session. X11 is
    // optional, so local preparation failures must not block the regular shell.
    let mut x11_status = None;
    let prepared_x11 = match x11_forwarding {
        Some(policy) => match while_channel_open(
            shutdown,
            prepare_x11_material(policy, x11_connection_owner.as_ref()),
        )
        .await
        .ok_or_else(|| ("x11", shell_cancelled()))?
        {
            Ok(prepared) => Some(prepared),
            Err(failure) => {
                x11_status = Some(X11ForwardingStatus::Unavailable(failure));
                if let Some(audit) = x11_audit.take() {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                // Keep this log fixed because preparation errors can contain
                // device-local display or xauth details.
                tracing::warn!(
                    reason = ?failure,
                    "X11 forwarding is unavailable; continuing with a regular SSH shell"
                );
                None
            }
        },
        None => None,
    };
    let mut channel = match open_pty_channel(term, shutdown, pooled, cols, rows, pty_modes, early).await {
        Ok(channel) => channel,
        Err(error) => {
            if let Some(audit) = x11_audit.take() {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Failed,
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
            }
            return Err(error);
        }
    };
    let mut x11_route_guard = None;
    if let Some(prepared) = prepared_x11 {
        let (request, guard) = register_x11_route(
            &pooled.x11_dispatcher,
            x11_route_id.to_string(),
            prepared,
            x11_connection_owner,
        );
        let Some(result) = while_channel_open(
            shutdown,
            request_x11_forwarding_for_shell(&mut channel, &request),
        )
        .await
        else {
            let _ = channel.close().await;
            return Err(Box::new(("x11", shell_cancelled())));
        };
        if let Err(failure) = result {
            x11_status = Some(X11ForwardingStatus::Unavailable(failure));
            if let Some(audit) = x11_audit.take() {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Failed,
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
            }
            // Remove the route and its bearer cookie before awaiting channel
            // cleanup. A fresh PTY also isolates any delayed X11 reply from
            // later Agent forwarding requests.
            drop(request);
            drop(guard);
            tracing::warn!(reason = ?failure, "X11 forwarding is unavailable; continuing with a regular SSH shell");
            let _ = channel.close().await;
            zeroize::Zeroize::zeroize(&mut **early);
            channel =
                open_pty_channel(term, shutdown, pooled, cols, rows, pty_modes, early).await?;
        } else {
            x11_status = Some(X11ForwardingStatus::Accepted);
            if let Some(audit) = x11_audit.take() {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Succeeded,
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
            }
            x11_route_guard = Some(guard);
        }
    }
    if agent_forwarding {
        // OpenSSH accepts Agent forwarding once per physical connection. Serialize
        // first-time requests so concurrently opened PTYs also reuse that acceptance.
        let Some(_request) =
            while_channel_open(shutdown, pooled.agent_forwarding_request.lock()).await
        else {
            let _ = channel.close().await;
            return Err(Box::new(("request-agent-forwarding", shell_cancelled())));
        };
        if !pooled.agent_forwarding_accepted.load(Ordering::Acquire) {
            if let Err(error) =
                while_channel_open(shutdown, request_agent_forwarding_for_shell(&mut channel))
                    .await
                    .unwrap_or_else(|| Err(shell_cancelled()))
            {
                let _ = channel.close().await;
                return Err(Box::new(("request-agent-forwarding", error)));
            }
            pooled
                .agent_forwarding_accepted
                .store(true, Ordering::Release);
        }
    }
    Ok((channel, x11_route_guard, x11_status))
}

async fn open_plain_shell(
    term: &str,
    shutdown: &tokio_util::sync::CancellationToken,
    pooled: &Arc<PooledSshConnection>,
    cols: u32,
    rows: u32,
    agent_forwarding: bool,
    x11_forwarding: Option<X11ForwardPolicy>,
    x11_route_id: &str,
    x11_connection_owner: Option<X11ConnectionOwner>,
) -> Result<
    (
        russh::Channel<client::Msg>,
        Option<X11ForwardRouteGuard>,
        Option<X11ForwardingStatus>,
        Zeroizing<Vec<u8>>,
    ),
    SshTransportError,
> {
    let mut early = Zeroizing::new(Vec::new());
    let (mut channel, x11_route_guard, x11_status) = open_interactive_shell_channel(
        term,
        shutdown,
        pooled,
        cols,
        rows,
        DEFAULT_PTY_MODES,
        agent_forwarding,
        x11_forwarding,
        x11_route_id,
        x11_connection_owner,
        &mut early,
    )
    .await
    .map_err(|failure| {
        let (step, error) = *failure;
        if step == "request-pty"
            && crate::SshFailureDiagnostic::shell_stage(&error.to_string()).is_none()
        {
            SshTransportError::Channel(format!("SSH PTY request failed: {error}"))
        } else {
            error
        }
    })?;
    // This marker belongs to this PTY channel, not the shared physical node.
    // Servers may reject optional environment requests; private editor OSC then
    // stays disabled while the regular shell and standard OSC 7 remain usable.
    let Some(env_result) = while_channel_open(
        shutdown,
        channel.set_env(
            false,
            OXIDETERM_PRIVATE_OSC_SESSION_ENV,
            OXIDETERM_PRIVATE_OSC_SESSION_VALUE,
        ),
    )
    .await
    else {
        let _ = channel.close().await;
        return Err(shell_cancelled());
    };
    if env_result.is_err() {
        tracing::debug!("optional SSH shell integration marker could not be requested");
    }
    let Some(result) = while_channel_open(shutdown, channel.request_shell(true)).await else {
        let _ = channel.close().await;
        return Err(shell_cancelled());
    };
    if let Err(error) = result {
        let _ = channel.close().await;
        return Err(SshTransportError::Channel(format!(
            "SSH shell request failed: {error}"
        )));
    }
    confirm_shell_channel_request(shutdown, &mut channel, "shell", &mut early).await?;
    Ok((channel, x11_route_guard, x11_status, early))
}

fn begin_connection_audit(
    context: Option<&oxideterm_audit::AuditContext>,
) -> (
    oxideterm_audit::AuditOperation,
    Option<oxideterm_audit::AuditContext>,
) {
    let context = context
        .map(oxideterm_audit::AuditContext::for_request)
        .map(|mut context| {
            context.transport_id = Some(uuid::Uuid::new_v4().to_string());
            context
        });
    let operation = oxideterm_audit::AuditOperation::in_context(
        context.as_ref(),
        oxideterm_audit::AuditCategory::Connection,
        "ssh_connect",
        None,
    );
    let audit = context.map(|mut context| {
        context.parent_id = operation.id().map(str::to_owned);
        context
    });
    (operation, audit)
}

fn node_connection_audit(
    owner: Option<oxideterm_audit::AuditContext>,
    consumer: &ConnectionConsumer,
    connection_id: &str,
) -> Option<oxideterm_audit::AuditContext> {
    let mut owner = owner?;
    if let ConnectionConsumer::NodeRouter(node_id) = consumer
        && let Some(resolved) = oxideterm_audit::AuditContext::current_request()
        && resolved.node_id.as_deref().map(String::as_str) == Some(node_id.as_str())
        && resolved.connection_id.as_deref().map(String::as_str) == Some(connection_id)
        && resolved.session_id.is_some()
    {
        // Only this node's resolved request can bind its stable logical session to the physical connection.
        owner.session_id = resolved.session_id;
        owner.node_id = resolved.node_id;
    }
    Some(owner)
}

#[cfg(test)]
mod node_audit_tests {
    use super::*;
    use oxideterm_audit::{AuditError, AuditKeyProvider, AuditService, AuditSource};
    use zeroize::Zeroizing;

    struct Keys;
    impl AuditKeyProvider for Keys {
        fn load(&self, _: &str) -> Result<Zeroizing<Vec<u8>>, AuditError> {
            Ok(Zeroizing::new(vec![21; 32]))
        }
        fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, AuditError> {
            self.load(id)
        }
    }

    #[tokio::test]
    async fn only_the_resolved_node_can_bind_a_logical_session_to_its_connection() {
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
        let base = oxideterm_audit::AuditContext::new(service.client(), AuditSource::User);
        let mut owner = base.session("ssh", "physical@target");
        owner.connection_id = Some(Zeroizing::new("actual-connection".into()));
        owner.transport_id = Some("actual-transport".into());
        let mut request = base.session("ssh", "source@other");
        request.node_id = Some(Zeroizing::new("other-node".into()));
        request.connection_id = Some(Zeroizing::new("other-connection".into()));
        let consumer = ConnectionConsumer::NodeRouter("target-node".into());

        let foreign = request
            .scope(async {
                node_connection_audit(Some(owner.clone()), &consumer, "actual-connection").unwrap()
            })
            .await;
        assert_eq!(foreign.session_id, owner.session_id);
        assert_eq!(foreign.node_id, owner.node_id);

        request.node_id = Some(Zeroizing::new("target-node".into()));
        request.connection_id = Some(Zeroizing::new("actual-connection".into()));
        let bound = request
            .scope(async {
                node_connection_audit(Some(owner.clone()), &consumer, "actual-connection").unwrap()
            })
            .await;
        assert_eq!(bound.session_id, request.session_id);
        assert_eq!(bound.node_id, request.node_id);
        assert_eq!(bound.connection_id, owner.connection_id);
        assert_eq!(bound.transport_id, owner.transport_id);
        assert_eq!(bound.target, owner.target);
    }
}

type DirectHandshake = Pin<
    Box<dyn Future<Output = Result<client::Handle<NativeClientHandler>, SshTransportError>> + Send>,
>;

struct PendingHandshake {
    host: String,
    port: u16,
    connection_key: String,
    resume: oneshot::Sender<Box<NativeClientHandler>>,
    handshake: DirectHandshake,
}

/// A clone only shares the right to resume this particular handshake once.
#[derive(Clone, Default)]
pub struct DirectPreflight(Option<Arc<parking_lot::Mutex<Option<PendingHandshake>>>>);

// Like the socket itself, the rendezvous is not a configuration setting.
impl PartialEq for DirectPreflight {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for DirectPreflight {}

impl SshConfig {
    fn can_resume_direct(&self) -> bool {
        self.strict_host_key_checking
            && self.trust_host_key.is_none()
            && self.expected_host_key_fingerprint.is_none()
            && self.host_key_replacement.is_none()
            && self.discovery_origin.is_none()
            && self.proxy_chain.as_ref().is_none_or(Vec::is_empty)
            && self.proxy_command.is_none()
            && self.upstream_proxy.is_none()
            // Only the one-shot attempt which already passed its local gate may resume.
            && (self.pre_connect_command.is_none() || self.pre_connect_completed)
    }

    pub async fn preflight_direct_terminal(&mut self) -> HostKeyStatus {
        self.direct_preflight = Default::default();
        if self.discovery_origin.is_some()
            || self
                .proxy_chain
                .as_ref()
                .is_some_and(|hops| !hops.is_empty())
        {
            return HostKeyStatus::Error {
                message: "Routed SSH connections require route-aware host key verification".into(),
            };
        }
        if !self.can_resume_direct() {
            return crate::check_host_key_with_route(
                &self.host,
                self.port,
                self.timeout_secs,
                self.upstream_proxy.as_ref(),
                self.proxy_command.as_ref(),
                self.legacy_ssh_compatibility,
                &self.ssh_algorithms,
            )
            .await;
        }
        self.start_direct_preflight()
            .await
            .unwrap_or_else(|error| HostKeyStatus::Error {
                message: error.to_string(),
            })
    }

    async fn start_direct_preflight(&mut self) -> Result<HostKeyStatus, SshTransportError> {
        let options = self.direct_client_options()?;
        let stream = dial_initial_tcp(&self.host, self.port, self.timeout_secs, None).await?;
        let mut handler = NativeClientHandler::new(
            self.host.clone(),
            self.port,
            true,
            None,
            None,
            false,
            None,
            None,
            Arc::new(RwLock::new(None)),
            Arc::new(RwLock::new(None)),
        )?;
        let (report, mut status) = oneshot::channel();
        let (resume, wait) = oneshot::channel();
        let budget = Duration::from_secs(self.timeout_secs);
        let slot = Arc::new(parking_lot::Mutex::new(None));
        handler.preflight = Some(PreflightGate {
            owner: Arc::downgrade(&slot),
            report,
            resume: wait,
            timeout: budget,
        });
        let mut handshake: DirectHandshake =
            Box::pin(client::connect_stream(Arc::new(options), stream, handler));
        // Poll only to the server-key boundary. The normal transport continues the
        // same future, with its own authorization, forwarding slots and audit sink.
        let status = timeout(budget, async {
            tokio::select! {
                biased;
                status = &mut status => match status {
                    Ok(status) => Ok(status),
                    Err(_) => handshake.as_mut().await.and(Err(SshTransportError::PreflightComplete)),
                },
                result = &mut handshake => match status.try_recv() {
                    Ok(status) => Ok(status),
                    Err(_) => result.and(Err(SshTransportError::PreflightComplete)),
                }
            }
        }).await.map_err(|_| SshTransportError::Timeout)??;
        if status == HostKeyStatus::Verified {
            *slot.lock() = Some(PendingHandshake {
                host: self.host.clone(),
                port: self.port,
                connection_key: self.connection_key(),
                resume,
                handshake,
            });
            self.direct_preflight.0 = Some(slot);
        }
        Ok(status)
    }

    fn direct_client_options(&self) -> Result<client::Config, SshTransportError> {
        ssh_client_config_with_keepalive(
            self.legacy_ssh_compatibility,
            &self.ssh_algorithms,
            self.keep_alive_interval_secs,
            self.keep_alive_count_max,
            self.ssh_channel_strategy.requires_dedicated_consumers(),
        )
    }

    fn take_direct_preflight(&self) -> Option<PendingHandshake> {
        let pending = self.direct_preflight.0.as_ref()?.lock().take()?;
        (self.can_resume_direct()
            && pending.host == self.host
            && pending.port == self.port
            && !pending.resume.is_closed()
            && pending.connection_key == self.connection_key())
        .then_some(pending)
    }
}

impl SshTransportClient {
    pub fn new(config: SshConfig) -> Self {
        let audit = oxideterm_audit::AuditContext::current().map(|context| {
            let mut session = context.session(
                "ssh",
                &format!("{}@{}:{}", config.username, config.host, config.port),
            );
            session.remote_account = Some(oxideterm_audit::redact(&config.username));
            session
        });
        Self {
            audit,
            term_type: None,
            config,
            prompt_handler: None,
            managed_key_resolver: None,
            connection_progress: None,
        }
    }

    pub fn with_terminal_type(mut self, term_type: Option<String>) -> Self {
        self.term_type = term_type;
        self
    }

    pub fn with_audit_context(mut self, audit: Option<oxideterm_audit::AuditContext>) -> Self {
        self.audit = audit;
        self
    }

    fn audit_for_hop(
        &self,
        hop: &ProxyHopConfig,
        audit: Option<&oxideterm_audit::AuditContext>,
    ) -> Option<oxideterm_audit::AuditContext> {
        audit.map(|context| {
            let mut context = context.clone();
            context.target = Some(oxideterm_audit::redact(&format!(
                "{}@{}:{}",
                hop.username, hop.host, hop.port
            )));
            context
        })
    }

    pub fn with_prompt_handler(mut self, prompt_handler: Arc<dyn SshPromptHandler>) -> Self {
        self.prompt_handler = Some(prompt_handler);
        self
    }

    pub fn with_managed_key_resolver(mut self, resolver: ManagedKeyResolver) -> Self {
        self.managed_key_resolver = Some(resolver);
        self
    }

    pub fn with_connection_progress(mut self, reporter: ConnectionProgressReporter) -> Self {
        self.connection_progress = Some(reporter);
        self
    }

    fn report_connection_progress(&self, stage: ConnectionTraceStage) {
        if let Some(reporter) = self.connection_progress.as_ref() {
            reporter.report(stage);
        }
    }

    pub async fn connect_shell(self) -> Result<SshPtyHandle, SshTransportError> {
        self.connect_shell_inner(None).await
    }

    pub async fn connect_shell_with_registry(
        self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
    ) -> Result<SshPtyHandle, SshTransportError> {
        self.require_fresh_discovery_instance()?;
        self.connect_shell_with_registry_acquisition(
            registry,
            consumer,
            ShellRegistryAcquisition::Shared,
        )
        .await
    }

    pub async fn connect_shell_with_dedicated_registry(
        self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        parent_connection_id: Option<String>,
    ) -> Result<SshPtyHandle, SshTransportError> {
        self.require_fresh_discovery_instance()?;
        self.open_dedicated_shell(registry, consumer, parent_connection_id)
            .await
    }

    pub async fn connect_admitted_dedicated_terminal(
        self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        parent_connection_id: Option<String>,
        admission: crate::TerminalRouteAdmission,
    ) -> Result<SshPtyHandle, SshTransportError> {
        if !admission.current()
            || !matches!(consumer, ConnectionConsumer::Terminal(_))
            || admission.lease.handle().config().discovery_origin.is_some()
            || self.config.discovery_origin.is_some()
        {
            return Err(SshTransportError::CommandChannelUnavailable);
        }
        let mut handle = self
            .open_dedicated_shell(registry, consumer, parent_connection_id)
            .await?;
        handle.terminal_route = Some(admission.lease);
        Ok(handle)
    }

    async fn open_dedicated_shell(
        self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        parent_connection_id: Option<String>,
    ) -> Result<SshPtyHandle, SshTransportError> {
        if let Some(parent_connection_id) = parent_connection_id {
            return self
                .connect_shell_with_dedicated_parent(registry, consumer, parent_connection_id)
                .await;
        }
        self.connect_shell_with_registry_acquisition(
            registry,
            consumer,
            ShellRegistryAcquisition::Dedicated,
        )
        .await
    }

    async fn connect_shell_with_registry_acquisition(
        mut self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        acquisition: ShellRegistryAcquisition,
    ) -> Result<SshPtyHandle, SshTransportError> {
        self.config.refresh_shared_login_revisions()?;
        let connection = match acquisition {
            ShellRegistryAcquisition::Shared => {
                registry.acquire(self.config.clone(), consumer.clone())
            }
            ShellRegistryAcquisition::Dedicated => {
                registry.acquire_dedicated(self.config.clone(), consumer.clone())
            }
        };
        self.audit = node_connection_audit(
            connection.base_audit_context(),
            &consumer,
            connection.connection_id(),
        );
        let connection_id = connection.connection_id().to_string();
        let mut release_guard =
            RegistryConsumerGuard::new(registry.clone(), connection_id.clone(), consumer.clone());

        let pooled = match self.connect_direct_transport(&registry, &connection).await {
            Ok(pooled) => pooled,
            Err(error) => {
                release_guard.disarm();
                registry.release_failed_attempt(&connection_id, &consumer, &error.to_string());
                return Err(error);
            }
        };

        let result = Self::open_shell_from_pooled(
            self.term_type,
            ShellRequestConfig::registry(connection.clone(), None),
            pooled,
            None,
            release_guard.release_tuple(),
            Some(connection.clone()),
        )
        .await;

        match &result {
            Ok(_) => {
                let _ = registry.mark_state(&connection_id, ConnectionState::Active);
                release_guard.disarm();
            }
            Err(error) => {
                if ssh_channel_error_is_transport_lost(&error.to_string()) {
                    let _ = registry
                        .mark_transport_lost_cascade(&connection_id, "channel open failed")
                        .await;
                }
                // A PTY, shell, or forwarding request failure belongs to this
                // terminal consumer. Preserve the node-owned physical transport
                // and let release select Active or Idle from remaining owners.
                release_guard.release_now();
            }
        }

        result
    }

    async fn connect_shell_with_dedicated_parent(
        mut self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        parent_connection_id: String,
    ) -> Result<SshPtyHandle, SshTransportError> {
        self.config.refresh_shared_login_revisions()?;
        let connection = registry.acquire_dedicated(self.config.clone(), consumer.clone());
        let connection_id = connection.connection_id().to_string();
        // The parent consumer is tied to the dedicated child entry. Retiring
        // that entry releases this ancestor ownership in the registry.
        let parent_consumer = ConnectionConsumer::NodeRouter(format!("{connection_id}:ancestor"));
        let Some(parent) = registry
            .acquire_consumer_for_connection(&parent_connection_id, parent_consumer.clone())
        else {
            registry.release(&connection_id, &consumer);
            return Err(SshTransportError::ConnectionFailed(
                "parent SSH connection is unavailable for dedicated terminal".to_string(),
            ));
        };

        let term_type = self.term_type.take();
        let connection = self
            .connect_child_node_via_parent_with_registry(
                registry.clone(),
                consumer.clone(),
                connection,
                parent,
                parent_consumer,
            )
            .await?;
        let Some(pooled) = connection.physical::<PooledSshConnection>() else {
            registry.release(&connection_id, &consumer);
            return Err(SshTransportError::ConnectionFailed(
                "dedicated terminal SSH transport is unavailable".to_string(),
            ));
        };
        let mut release_guard =
            RegistryConsumerGuard::new(registry.clone(), connection_id.clone(), consumer);
        let result = Self::open_shell_from_pooled(
            term_type,
            ShellRequestConfig::registry(connection.clone(), None),
            pooled,
            None,
            release_guard.release_tuple(),
            Some(connection),
        )
        .await;
        match &result {
            Ok(_) => release_guard.disarm(),
            Err(error) => {
                if ssh_channel_error_is_transport_lost(&error.to_string()) {
                    let _ = registry
                        .mark_transport_lost_cascade(
                            &connection_id,
                            "dedicated terminal channel open failed",
                        )
                        .await;
                }
                release_guard.release_now();
            }
        }
        result
    }

    pub async fn connect_shell_on_existing_connection(
        registry: SshConnectionRegistry,
        connection_id: String,
        consumer: ConnectionConsumer,
        cols: u32,
        rows: u32,
    ) -> Result<SshPtyHandle, SshTransportError> {
        Self::connect_shell_on_existing_connection_with_x11_override(
            registry,
            connection_id,
            consumer,
            cols,
            rows,
            None,
        )
        .await
    }

    /// Opens a new channel with the node's current non-secret X11 policy.
    pub async fn connect_shell_on_existing_connection_with_x11_forwarding(
        registry: SshConnectionRegistry,
        connection_id: String,
        consumer: ConnectionConsumer,
        cols: u32,
        rows: u32,
        x11_forwarding: Option<X11ForwardPolicy>,
    ) -> Result<SshPtyHandle, SshTransportError> {
        Self::connect_shell_on_existing_connection_with_x11_override(
            registry,
            connection_id,
            consumer,
            cols,
            rows,
            Some(x11_forwarding),
        )
        .await
    }

    async fn connect_shell_on_existing_connection_with_x11_override(
        registry: SshConnectionRegistry,
        connection_id: String,
        consumer: ConnectionConsumer,
        cols: u32,
        rows: u32,
        x11_forwarding_override: Option<Option<X11ForwardPolicy>>,
    ) -> Result<SshPtyHandle, SshTransportError> {
        let admission = registry
            .admit_terminal(&connection_id)
            .ok_or(SshTransportError::CommandChannelUnavailable)?;
        Self::connect_admitted_terminal(
            registry,
            connection_id,
            consumer,
            cols,
            rows,
            x11_forwarding_override,
            admission,
        )
        .await
    }

    pub async fn connect_admitted_terminal(
        registry: SshConnectionRegistry,
        connection_id: String,
        consumer: ConnectionConsumer,
        cols: u32,
        rows: u32,
        x11_forwarding_override: Option<Option<X11ForwardPolicy>>,
        admission: crate::TerminalRouteAdmission,
    ) -> Result<SshPtyHandle, SshTransportError> {
        Self::connect_terminal_channel(
            registry,
            connection_id,
            consumer,
            (cols, rows),
            x11_forwarding_override,
            Some(admission),
            None,
        )
        .await
    }

    pub async fn connect_terminal_channel(
        registry: SshConnectionRegistry,
        connection_id: String,
        consumer: ConnectionConsumer,
        (cols, rows): (u32, u32),
        x11_forwarding_override: Option<Option<X11ForwardPolicy>>,
        admission: Option<crate::TerminalRouteAdmission>,
        term_type: Option<String>,
    ) -> Result<SshPtyHandle, SshTransportError> {
        let admission = admission
            .or_else(|| registry.admit_terminal(&connection_id))
            .ok_or(SshTransportError::CommandChannelUnavailable)?;
        let connection = registry
            .attach_admitted_terminal(&connection_id, &consumer, &admission)
            .ok_or(SshTransportError::CommandChannelUnavailable)?;
        let mut release_guard =
            RegistryConsumerGuard::new(registry.clone(), connection_id.clone(), consumer);
        let Some(pooled) = connection.physical::<PooledSshConnection>() else {
            release_guard.release_now();
            return Err(SshTransportError::ConnectionFailed(
                "node SSH transport is unavailable".to_string(),
            ));
        };
        if pooled.is_closed().await {
            let _ = registry
                .mark_transport_lost_cascade(&connection_id, "terminal found closed transport")
                .await;
            release_guard.release_now();
            return Err(SshTransportError::ConnectionFailed(
                "node SSH transport is closed".to_string(),
            ));
        }

        // Existing terminals borrow only a new session channel. Authentication
        // remains owned by the node's physical connection.
        let result = Self::open_shell_from_pooled(
            term_type,
            ShellRequestConfig::registry(connection.clone(), x11_forwarding_override),
            pooled,
            Some((cols, rows)),
            release_guard.release_tuple(),
            Some(connection),
        )
        .await;

        match &result {
            Ok(_) => {
                let _ = registry.mark_state(&connection_id, ConnectionState::Active);
                release_guard.disarm();
            }
            Err(error) => {
                if ssh_channel_error_is_transport_lost(&error.to_string()) {
                    let _ = registry
                        .mark_transport_lost_cascade(&connection_id, "channel open failed")
                        .await;
                }
                release_guard.release_now();
            }
        }

        result
    }

    pub async fn connect_node_with_registry(
        mut self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
    ) -> Result<SshConnectionHandle, SshTransportError> {
        self.config.refresh_shared_login_revisions()?;
        let connection = registry.acquire(self.config.clone(), consumer.clone());
        self.connect_existing_node_with_registry(registry, consumer, connection)
            .await
    }

    /// Establish an isolated registry-owned SSH transport for short-lived work.
    ///
    /// Callers must release the consumer after the command completes. Dedicated
    /// entries retire immediately, so bootstrap traffic cannot join the saved
    /// SSH node pool or inherit its long-lived capabilities.
    pub async fn connect_dedicated_node_with_registry(
        mut self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
    ) -> Result<SshConnectionHandle, SshTransportError> {
        self.require_fresh_discovery_instance()?;
        self.run_pre_connect_for_dedicated_transport().await?;
        self.config.refresh_shared_login_revisions()?;
        let connection = registry.acquire_dedicated(self.config.clone(), consumer.clone());
        self.connect_existing_node_with_registry(registry, consumer, connection)
            .await
    }

    async fn run_pre_connect_for_dedicated_transport(&mut self) -> Result<(), SshTransportError> {
        if std::mem::take(&mut self.config.pre_connect_completed) {
            return Ok(());
        }
        if let Some(command) = self.config.pre_connect_command.as_deref() {
            oxideterm_local_command::run(
                command,
                oxideterm_local_command::PRE_CONNECT_COMMAND_TIMEOUT,
            )
            .await
            .map_err(|failure| SshTransportError::ConnectionFailed(failure.to_string()))?;
        }
        Ok(())
    }

    fn require_fresh_discovery_instance(&self) -> Result<(), SshTransportError> {
        if self
            .config
            .discovery_origin
            .as_ref()
            .is_some_and(|origin| origin.is_established())
        {
            Err(SshTransportError::CommandChannelUnavailable)
        } else {
            Ok(())
        }
    }

    pub async fn connect_dedicated_consumer_with_registry(
        mut self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        parent_connection_id: Option<String>,
    ) -> Result<DedicatedConnectionLease, SshTransportError> {
        // A consumer lease opens a fresh transport; a marker from the node's
        // original preflight cannot authorize this attempt.
        self.config.pre_connect_completed = false;
        let handle = if let Some(parent_connection_id) = parent_connection_id {
            self.require_fresh_discovery_instance()?;
            self.run_pre_connect_for_dedicated_transport().await?;
            self.config.refresh_shared_login_revisions()?;
            let connection = registry.acquire_dedicated(self.config.clone(), consumer.clone());
            let connection_id = connection.connection_id().to_string();
            let parent_consumer =
                ConnectionConsumer::NodeRouter(format!("{connection_id}:ancestor"));
            let Some(parent) = registry
                .acquire_consumer_for_connection(&parent_connection_id, parent_consumer.clone())
            else {
                registry.release(&connection_id, &consumer);
                return Err(SshTransportError::ConnectionFailed(
                    "parent SSH connection is unavailable for dedicated consumer".to_string(),
                ));
            };
            self.connect_child_node_via_parent_with_registry(
                registry.clone(),
                consumer.clone(),
                connection,
                parent,
                parent_consumer,
            )
            .await?
        } else {
            self.connect_dedicated_node_with_registry(registry.clone(), consumer.clone())
                .await?
        };
        Ok(DedicatedConnectionLease::new(registry, handle, consumer))
    }

    pub async fn connect_existing_node_with_registry(
        self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        connection: SshConnectionHandle,
    ) -> Result<SshConnectionHandle, SshTransportError> {
        self.connect_registered_node(registry, consumer, connection, None)
            .await
    }

    pub async fn connect_child_node_via_parent_with_registry(
        self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        connection: SshConnectionHandle,
        parent: SshConnectionHandle,
        parent_consumer: ConnectionConsumer,
    ) -> Result<SshConnectionHandle, SshTransportError> {
        self.connect_registered_node(
            registry,
            consumer,
            connection,
            Some((parent, parent_consumer)),
        )
        .await
    }

    async fn connect_registered_node(
        self,
        registry: SshConnectionRegistry,
        consumer: ConnectionConsumer,
        connection: SshConnectionHandle,
        parent: Option<(SshConnectionHandle, ConnectionConsumer)>,
    ) -> Result<SshConnectionHandle, SshTransportError> {
        let connection_id = connection.connection_id().to_owned();
        let host = self.config.host.clone();
        let port = self.config.port;
        let is_jump_child = parent.is_some();
        let span = tracing::info_span!(
            "ssh_connect",
            connection_id = %connection_id,
            host = %host,
            port,
            is_jump_child
        );
        let mut owner =
            RegistryConsumerGuard::new(registry.clone(), connection_id.clone(), consumer.clone());
        let result = {
            use tracing::Instrument as _;
            Box::pin(
                self.establish_node_transport(&registry, &consumer, &connection, parent)
                    .instrument(span.clone()),
            )
            .await
        };
        owner.disarm();
        match result {
            Ok(()) => {
                let _entered = span.enter();
                tracing::info!("SSH node transport established");
                Ok(connection)
            }
            Err(error) => {
                let _entered = span.enter();
                tracing::warn!(error = %error, "SSH node transport establishment failed");
                registry.release_failed_attempt(&connection_id, &consumer, &error.to_string());
                Err(error)
            }
        }
    }

    /// The caller owns the node consumer across cancellation and completion.
    /// Each jump attempt transfers its independently acquired parent consumer on success.
    pub async fn establish_node_transport(
        mut self,
        registry: &SshConnectionRegistry,
        consumer: &ConnectionConsumer,
        connection: &SshConnectionHandle,
        parent: Option<(SshConnectionHandle, ConnectionConsumer)>,
    ) -> Result<(), SshTransportError> {
        self.audit = node_connection_audit(
            connection.base_audit_context(),
            consumer,
            connection.connection_id(),
        );
        if let Some((parent, parent_consumer)) = parent {
            // Box the large transport setup state machines so nested callers
            // (including debug-mode tests on 2 MiB stacks) do not inline both
            // direct and tunneled handshake futures into one stack frame.
            Box::pin(self.establish_child_transport(registry, connection, parent, parent_consumer))
                .await
        } else {
            Box::pin(self.connect_direct_transport(registry, connection)).await?;
            Ok(())
        }
    }

    async fn connect_direct_transport(
        &self,
        registry: &SshConnectionRegistry,
        connection: &SshConnectionHandle,
    ) -> Result<Arc<PooledSshConnection>, SshTransportError> {
        let _setup = connection.lock_transport_setup().await;
        if let Some(existing) = self.reusable_transport(registry, connection)? {
            return Ok(existing);
        }
        let (signal, disconnected) = self.discovery_disconnect_signal();
        let pooled = Box::pin(self.connect_authenticated_connection(signal)).await?;
        connection.set_physical_with_audit(pooled.clone(), pooled.audit.clone());
        if let Some(origin) = &self.config.discovery_origin {
            origin.connected();
        }
        if registry
            .mark_state(connection.connection_id(), ConnectionState::Active)
            .is_none()
        {
            connection.clear_physical().await;
            return Err(SshTransportError::ConnectionFailed(
                "SSH connection retired during authentication".into(),
            ));
        }
        self.watch_discovery_transport(registry, connection, &pooled, disconnected);
        Ok(pooled)
    }

    fn reusable_transport(
        &self,
        registry: &SshConnectionRegistry,
        connection: &SshConnectionHandle,
    ) -> Result<Option<Arc<PooledSshConnection>>, SshTransportError> {
        if self
            .config
            .discovery_origin
            .as_ref()
            .is_some_and(|origin| !origin.usable())
        {
            return Err(SshTransportError::ConnectionFailed(
                "discovery session expired".into(),
            ));
        }
        // A caller supplying a handle must honor the same policy as pool admission.
        if self.config.connection_key() != connection.config().connection_key() {
            return Err(SshTransportError::ConnectionFailed(
                "SSH route does not match the acquired connection".into(),
            ));
        }
        let state = connection.state();
        if !state.accepts_connection_attempt() {
            return Err(SshTransportError::ConnectionFailed(
                "SSH connection became unavailable during setup".into(),
            ));
        }
        let pooled = connection.physical::<PooledSshConnection>();
        if pooled.is_none() && state == ConnectionState::Connecting {
            return Ok(None);
        }
        let Some(pooled) = pooled.filter(|pooled| !pooled.target.is_closed()) else {
            // This handle may already belong to queued callers. Never publish a different
            // socket under the ID still addressed by their terminal and heartbeat events.
            registry.mark_link_down_cascade(connection.connection_id());
            return Err(SshTransportError::ConnectionFailed(
                "SSH transport closed before setup completed".into(),
            ));
        };
        if self.config.discovery_origin.is_some() {
            return Err(SshTransportError::CommandChannelUnavailable);
        }
        if !matches!(state, ConnectionState::Active | ConnectionState::Idle) {
            return Err(SshTransportError::ConnectionFailed(
                "SSH transport is not ready for reuse".into(),
            ));
        }
        Ok(Some(pooled))
    }

    async fn establish_child_transport(
        &self,
        registry: &SshConnectionRegistry,
        connection: &SshConnectionHandle,
        parent: SshConnectionHandle,
        parent_consumer: ConnectionConsumer,
    ) -> Result<(), SshTransportError> {
        let connection_id = connection.connection_id().to_string();
        let parent_connection_id = parent.connection_id().to_string();
        let mut parent_release_guard = RegistryConsumerGuard::new(
            registry.clone(),
            parent_connection_id.clone(),
            parent_consumer.clone(),
        );
        let _setup = connection.lock_transport_setup().await;
        if self.reusable_transport(registry, connection)?.is_some() {
            if connection.info().parent_connection_id.as_deref() != Some(&parent_connection_id) {
                return Err(SshTransportError::ConnectionFailed(
                    "SSH connection belongs to another jump host".into(),
                ));
            }
            return Ok(());
        }
        self.check_discovery_handshake()?;
        let remote_forward_handler = Arc::new(RwLock::new(None));
        let x11_forward_handler = Arc::new(RwLock::new(None));

        // This is the native equivalent of Tauri establish_tunneled_connection:
        // the child SSH transport is opened over the parent's direct-tcpip
        // channel, then stored in the child's registry entry. The child node
        // still gets its own physical target connection and is resolved through
        // NodeRouter afterwards.
        let (operation, audit) = begin_connection_audit(self.audit.as_ref());
        let (signal, disconnected) = self.discovery_disconnect_signal();
        let attempt = async {
            if parent.config().discovery_origin.is_some() {
                return Err(SshTransportError::CommandChannelUnavailable);
            }
            let Some(parent_pooled) = parent.physical::<PooledSshConnection>() else {
                return Err(SshTransportError::ConnectionFailed(
                    "parent node has no active SSH transport for tunneled connect".to_string(),
                ));
            };
            if parent_pooled.is_closed().await {
                return Err(SshTransportError::ConnectionFailed(
                    "parent SSH transport is closed and cannot open child tunnel".to_string(),
                ));
            }

            let _turn = self.totp_turn(self.config.totp.as_ref()).await?;
            self.report_connection_progress(ConnectionTraceStage::OpeningTransport);
            let stream = open_proxy_tunnel(
                &parent_pooled.target,
                &self.config.host,
                self.config.port,
                self.config.timeout_secs,
            )
            .await?;
            let mut handler = NativeClientHandler::new(
                self.config.host.clone(),
                self.config.port,
                self.config.strict_host_key_checking,
                self.config.trust_host_key,
                self.config.expected_host_key_fingerprint.clone(),
                self.config.agent_forwarding,
                self.config.identity_agent.clone(),
                self.config.agent_forwarding_socket.clone(),
                remote_forward_handler.clone(),
                x11_forward_handler.clone(),
            )?
            .with_connection_progress(self.connection_progress.clone())
            .with_host_key_replacement(self.config.host_key_replacement.clone())
            .with_audit_context(audit.clone());
            handler.discovery_disconnect = signal;
            let auth_banners = handler.auth_banners();
            let agent_forwarding_accepted = handler.agent_forwarding_acceptance();
            let x11_dispatcher = handler.x11_dispatcher();
            self.report_connection_progress(ConnectionTraceStage::SshHandshake);
            let mut target = tokio::time::timeout(
                Duration::from_secs(self.config.timeout_secs),
                client::connect_stream(
                    Arc::new(ssh_client_config_with_keepalive(
                        self.config.legacy_ssh_compatibility,
                        &self.config.ssh_algorithms,
                        self.config.keep_alive_interval_secs,
                        self.config.keep_alive_count_max,
                        self.config
                            .ssh_channel_strategy
                            .requires_dedicated_consumers(),
                    )?),
                    stream,
                    handler,
                ),
            )
            .await
            .map_err(|_| SshTransportError::Timeout)?
            .map_err(|error| {
                error.with_context("failed to connect child node via parent tunnel")
            })?;
            self.report_connection_progress(ConnectionTraceStage::Authentication);
            authenticate(
                &mut target,
                &self.config,
                self.prompt_handler.as_deref(),
                self.managed_key_resolver.as_ref(),
                self.connection_progress.as_ref(),
                audit.as_ref(),
            )
            .await?;
            Ok(Arc::new(PooledSshConnection::tunneled(
                target,
                Vec::new(),
                remote_forward_handler,
                x11_forward_handler,
                x11_dispatcher,
                auth_banners,
                agent_forwarding_accepted,
                audit.clone(),
            )))
        };
        let pooled = self.await_authorized_handshake(attempt).await;
        operation.result(&pooled);

        let pooled = pooled?;
        self.check_discovery_handshake()?;
        connection.set_physical_with_audit(pooled.clone(), pooled.audit.clone());
        if let Some(origin) = &self.config.discovery_origin {
            origin.connected();
        }
        if let Err(error) = commit_child_registry_ownership(
            registry,
            &connection_id,
            &parent_connection_id,
            &parent_consumer,
            &mut parent_release_guard,
        ) {
            connection.clear_physical().await;
            return Err(error);
        }
        self.watch_discovery_transport(registry, connection, &pooled, disconnected);
        Ok(())
    }

    async fn connect_shell_inner(
        self,
        registry_release: Option<(SshConnectionRegistry, String, ConnectionConsumer)>,
    ) -> Result<SshPtyHandle, SshTransportError> {
        // Discovery shells need a registry handle to authorize later target-specific operations.
        if self.config.discovery_origin.is_some() {
            return Err(SshTransportError::CommandChannelUnavailable);
        }
        let pooled = self.connect_authenticated_connection(None).await?;
        Self::open_shell_from_pooled(
            self.term_type,
            ShellRequestConfig::Owned(self.config),
            pooled,
            None,
            registry_release,
            None,
        )
        .await
    }

    async fn connect_authenticated_connection(
        &self,
        disconnect_signal: Option<oneshot::Sender<()>>,
    ) -> Result<Arc<PooledSshConnection>, SshTransportError> {
        self.check_discovery_handshake()?;
        let (operation, audit) = begin_connection_audit(self.audit.as_ref());
        // Keep the large direct/jump authentication future out of the authorization
        // select and its callers' stack frames. Dropping it still cancels the handshake.
        let attempt = Box::pin(
            self.connect_authenticated_connection_with_audit(audit.as_ref(), disconnect_signal),
        );
        let result = self
            .await_authorized_handshake(attempt)
            .await
            .and_then(|pooled| {
                self.check_discovery_handshake()?;
                Ok(pooled)
            });
        operation.result(&result);
        match &result {
            Ok(_) => tracing::info!(
                host = %self.config.host,
                port = self.config.port,
                "SSH connection authenticated"
            ),
            Err(error) => tracing::warn!(
                host = %self.config.host,
                port = self.config.port,
                error = %error,
                "SSH connection handshake or authentication failed"
            ),
        }
        result
    }

    async fn await_authorized_handshake<T>(
        &self,
        attempt: impl std::future::Future<Output = Result<T, SshTransportError>>,
    ) -> Result<T, SshTransportError> {
        if let Some(origin) = &self.config.discovery_origin {
            let invalid = origin.invalidation();
            let authority = origin.source_authority();
            tokio::select! {biased;
                _=invalid.cancelled()=>Err(SshTransportError::ConnectionFailed("discovery session expired".into())),
                _=origin.binding_changed()=>Err(SshTransportError::ConnectionFailed("discovery identity changed".into())),
                _=authority.cancelled()=>Err(SshTransportError::ConnectionFailed("discovery authorization changed".into())),
                result=async {
                    self.check_discovery_handshake()?;
                    attempt.await
                }=>result,
            }
        } else {
            attempt.await
        }
    }

    fn check_discovery_handshake(&self) -> Result<(), SshTransportError> {
        if !self.config.discovery_login_matches_source() {
            return Err(SshTransportError::UnsupportedAuth(
                "the discovery source did not authorize this SSH login credential",
            ));
        }
        if self.config.discovery_origin.as_ref().is_some_and(|origin| {
            !origin.can_handshake()
                || !origin.matches_endpoint(
                    &self.config.host,
                    self.config.port,
                    &self.config.username,
                )
        }) {
            return Err(SshTransportError::ConnectionFailed(
                "reopen the discovery target to authorize a connection".into(),
            ));
        }
        Ok(())
    }

    fn discovery_disconnect_signal(
        &self,
    ) -> (Option<oneshot::Sender<()>>, Option<oneshot::Receiver<()>>) {
        self.config
            .discovery_origin
            .as_ref()
            .map(|_| oneshot::channel())
            .unzip()
    }

    fn watch_discovery_transport(
        &self,
        registry: &SshConnectionRegistry,
        connection: &SshConnectionHandle,
        pooled: &Arc<PooledSshConnection>,
        disconnected: Option<oneshot::Receiver<()>>,
    ) {
        let (Some(origin), Some(mut disconnected)) = (&self.config.discovery_origin, disconnected)
        else {
            return;
        };
        let invalid = origin.invalidation();
        let authority = origin.source_authority();
        let origin = origin.clone();
        let mut removed = connection.replace_discovery_watch();
        if registry.get(connection.connection_id()).is_none() {
            return;
        }
        let registry = registry.weak_handle();
        let id = connection.connection_id().to_owned();
        let transport = Arc::downgrade(pooled);
        tokio::spawn(async move {
            let authority_changed = async {
                tokio::select! {
                    _ = authority.cancelled() => {},
                    _ = origin.binding_changed() => {},
                }
            };
            tokio::pin!(authority_changed);
            let mut source_revoked = false;
            let expired = loop {
                tokio::select! { biased;
                    _ = &mut removed => return,
                    _ = invalid.cancelled() => break true,
                    _ = &mut disconnected => break false,
                    _ = &mut authority_changed, if !source_revoked => {
                        source_revoked = true;
                        let Some(registry) = registry() else { return };
                        registry.retire_discovery_after_authority_change(&id);
                    }
                }
            };
            if expired && let Some(transport) = transport.upgrade() {
                let _ = transport
                    .target
                    .disconnect(
                        russh::Disconnect::ByApplication,
                        "discovery session expired",
                        "en",
                    )
                    .await;
            }
            if let Some(registry) = registry()
                && registry
                    .get(&id)
                    .and_then(|handle| handle.physical::<PooledSshConnection>())
                    .is_some_and(|current| Arc::downgrade(&current).ptr_eq(&transport))
            {
                let reason = if expired {
                    "discovery session expired"
                } else {
                    "discovery transport closed"
                };
                registry.mark_transport_lost_cascade(&id, reason).await;
            }
        });
    }

    async fn connect_authenticated_connection_with_audit(
        &self,
        audit: Option<&oxideterm_audit::AuditContext>,
        disconnect_signal: Option<oneshot::Sender<()>>,
    ) -> Result<Arc<PooledSshConnection>, SshTransportError> {
        let remote_forward_handler = Arc::new(RwLock::new(None));
        let x11_forward_handler = Arc::new(RwLock::new(None));
        if self
            .config
            .proxy_chain
            .as_ref()
            .is_some_and(|chain| !chain.is_empty())
        {
            return self
                .connect_authenticated_proxy_connection(
                    remote_forward_handler,
                    x11_forward_handler,
                    audit,
                    disconnect_signal,
                )
                .await;
        }

        self.connect_direct_authenticated_handle(
            &self.config,
            remote_forward_handler.clone(),
            x11_forward_handler.clone(),
            audit,
            disconnect_signal,
        )
        .await
        .map(
            |(handle, auth_banners, agent_forwarding_accepted, x11_dispatcher)| {
                PooledSshConnection::direct(
                    handle,
                    remote_forward_handler,
                    x11_forward_handler,
                    x11_dispatcher,
                    auth_banners,
                    agent_forwarding_accepted,
                    audit.cloned(),
                )
            },
        )
        .map(Arc::new)
    }

    async fn connect_direct_authenticated_handle(
        &self,
        config: &SshConfig,
        remote_forward_handler: RemoteForwardHandlerSlot,
        x11_forward_handler: X11ForwardHandlerSlot,
        audit: Option<&oxideterm_audit::AuditContext>,
        disconnect_signal: Option<oneshot::Sender<()>>,
    ) -> Result<
        (
            client::Handle<NativeClientHandler>,
            AuthBannerSink,
            Arc<AtomicBool>,
            X11ForwardDispatcher,
        ),
        SshTransportError,
    > {
        tracing::debug!(
            target_host = config.host.as_str(),
            target_port = config.port,
            timeout_secs = config.timeout_secs,
            upstream_proxy = config.upstream_proxy.is_some(),
            proxy_command = config.proxy_command.is_some(),
            legacy_ssh_compatibility = config.legacy_ssh_compatibility,
            "SSH direct connection starting"
        );
        let _turn = self.totp_turn(config.totp.as_ref()).await?;
        self.report_connection_progress(ConnectionTraceStage::OpeningTransport);
        let mut handler = NativeClientHandler::new(
            config.host.clone(),
            config.port,
            config.strict_host_key_checking,
            config.trust_host_key,
            config.expected_host_key_fingerprint.clone(),
            config.agent_forwarding,
            config.identity_agent.clone(),
            config.agent_forwarding_socket.clone(),
            remote_forward_handler,
            x11_forward_handler,
        )?
        .with_connection_progress(self.connection_progress.clone())
        .with_host_key_replacement(config.host_key_replacement.clone())
        .with_audit_context(audit.cloned());
        handler.discovery_disconnect = disconnect_signal;
        let auth_banners = handler.auth_banners();
        let agent_forwarding_accepted = handler.agent_forwarding_acceptance();
        let x11_dispatcher = handler.x11_dispatcher();
        tracing::debug!(
            target_host = config.host.as_str(),
            target_port = config.port,
            "SSH protocol handshake starting"
        );
        let resumed = if let Some(pending) = config.take_direct_preflight() {
            self.report_connection_progress(ConnectionTraceStage::SshHandshake);
            pending
                .resume
                .send(Box::new(handler))
                .map(|()| pending.handshake)
                .map_err(|original| *original)
        } else {
            Err(handler)
        };
        let handshake = match resumed {
            Ok(handshake) => handshake,
            Err(handler) => {
                let stream: BoxedSshForwardStream = if let Some(proxy_command) =
                    &config.proxy_command
                {
                    if config.upstream_proxy.is_some() {
                        return Err(SshTransportError::ConnectionFailed(
                            "ProxyCommand cannot be combined with an upstream proxy".to_string(),
                        ));
                    }
                    Box::new(dial_proxy_command(proxy_command).await?)
                } else {
                    log_upstream_proxy_path(
                        &config.host,
                        config.port,
                        config.upstream_proxy.as_ref(),
                    );
                    Box::new(
                        dial_initial_tcp(
                            &config.host,
                            config.port,
                            config.timeout_secs,
                            config.upstream_proxy.as_ref(),
                        )
                        .await?,
                    )
                };
                self.report_connection_progress(ConnectionTraceStage::SshHandshake);
                Box::pin(client::connect_stream(
                    Arc::new(config.direct_client_options()?),
                    stream,
                    handler,
                )) as DirectHandshake
            }
        };
        let mut handle = tokio::time::timeout(Duration::from_secs(config.timeout_secs), handshake)
            .await
            .map_err(|_| SshTransportError::Timeout)??;
        tracing::debug!(
            target_host = config.host.as_str(),
            target_port = config.port,
            "SSH protocol handshake established"
        );

        self.report_connection_progress(ConnectionTraceStage::Authentication);
        authenticate(
            &mut handle,
            config,
            self.prompt_handler.as_deref(),
            self.managed_key_resolver.as_ref(),
            self.connection_progress.as_ref(),
            audit,
        )
        .await?;
        tracing::debug!(
            target_host = config.host.as_str(),
            target_port = config.port,
            "SSH authentication completed"
        );
        Ok((
            handle,
            auth_banners,
            agent_forwarding_accepted,
            x11_dispatcher,
        ))
    }

    async fn connect_authenticated_proxy_connection(
        &self,
        remote_forward_handler: RemoteForwardHandlerSlot,
        x11_forward_handler: X11ForwardHandlerSlot,
        audit: Option<&oxideterm_audit::AuditContext>,
        disconnect_signal: Option<oneshot::Sender<()>>,
    ) -> Result<Arc<PooledSshConnection>, SshTransportError> {
        let jump_handles = self.connect_proxy_hops(audit, &mut None).await?;
        // The target's authentication deadline starts when direct-tcpip opens.
        let _turn = self.totp_turn(self.config.totp.as_ref()).await?;
        let stream = self.open_target_tunnel(&jump_handles).await?;
        let (target, auth_banners, agent_forwarding_accepted, x11_dispatcher) = self
            .connect_target_via_proxy_stream(
                stream,
                self.config.timeout_secs,
                remote_forward_handler.clone(),
                x11_forward_handler.clone(),
                audit,
                disconnect_signal,
            )
            .await?;
        tracing::debug!(
            target_host = self.config.host.as_str(),
            target_port = self.config.port,
            proxy_hops = jump_handles.len(),
            "SSH proxy chain connection established"
        );
        Ok(Arc::new(PooledSshConnection::tunneled(
            target,
            jump_handles,
            remote_forward_handler,
            x11_forward_handler,
            x11_dispatcher,
            auth_banners,
            agent_forwarding_accepted,
            audit.cloned(),
        )))
    }

    async fn connect_proxy_hops(
        &self,
        audit: Option<&oxideterm_audit::AuditContext>,
        checking_hop: &mut Option<usize>,
    ) -> Result<Vec<client::Handle<NativeClientHandler>>, SshTransportError> {
        let chain = self.config.proxy_chain.as_deref().unwrap_or_default();
        if chain.is_empty() {
            return Err(SshTransportError::ConnectionFailed(
                "proxy chain is empty".to_string(),
            ));
        }
        validate_proxy_chain_depth(chain)?;
        tracing::debug!(
            target_host = self.config.host.as_str(),
            target_port = self.config.port,
            proxy_hops = chain.len(),
            "SSH proxy chain connection starting"
        );

        let mut jump_handles = Vec::with_capacity(chain.len());

        for (index, hop) in chain.iter().enumerate() {
            *checking_hop = Some(index);
            tracing::debug!(
                proxy_hop_index = index + 1,
                proxy_hop_count = chain.len(),
                hop_host = hop.host.as_str(),
                hop_port = hop.port,
                via_existing_stream = !jump_handles.is_empty(),
                "SSH proxy hop connection starting"
            );
            // Never hold two turns: adjacent hops may share one credential.
            let _turn = self.totp_turn(hop.totp.as_ref()).await?;
            let handle = if let Some(parent) = jump_handles.last() {
                let stream =
                    open_proxy_tunnel(parent, &hop.host, hop.port, self.config.timeout_secs)
                        .await?;
                self.connect_proxy_hop_via_stream(hop, stream, audit)
                    .await?
            } else {
                self.connect_proxy_hop_direct(hop, audit).await?
            };
            jump_handles.push(handle);
        }
        *checking_hop = None;
        Ok(jump_handles)
    }

    async fn open_target_tunnel(
        &self,
        jumps: &[client::Handle<NativeClientHandler>],
    ) -> Result<russh::ChannelStream<client::Msg>, SshTransportError> {
        let parent = jumps.last().ok_or_else(|| {
            SshTransportError::ConnectionFailed(
                "no proxy stream available for target connection".to_string(),
            )
        })?;
        open_proxy_tunnel(
            parent,
            &self.config.host,
            self.config.port,
            self.config.timeout_secs,
        )
        .await
    }

    fn route_key_replacement(
        &self,
        approved_fingerprint: Option<&str>,
    ) -> Option<crate::HostKeyReplacement> {
        // The same address can name different servers before and after a jump.
        self.config
            .host_key_replacement
            .as_ref()
            .filter(|key| {
                self.config.discovery_origin.is_none()
                    || Some(key.fingerprint.as_str()) == approved_fingerprint
            })
            .cloned()
    }

    async fn connect_proxy_hop_direct(
        &self,
        hop: &ProxyHopConfig,
        audit: Option<&oxideterm_audit::AuditContext>,
    ) -> Result<client::Handle<NativeClientHandler>, SshTransportError> {
        tracing::debug!(
            hop_host = hop.host.as_str(),
            hop_port = hop.port,
            upstream_proxy = self.config.upstream_proxy.is_some(),
            legacy_ssh_compatibility = hop.legacy_ssh_compatibility,
            "SSH proxy hop direct connection starting"
        );
        log_upstream_proxy_path(&hop.host, hop.port, self.config.upstream_proxy.as_ref());
        let stream = dial_initial_tcp(
            &hop.host,
            hop.port,
            self.config.timeout_secs,
            self.config.upstream_proxy.as_ref(),
        )
        .await?;
        tracing::debug!(
            hop_host = hop.host.as_str(),
            hop_port = hop.port,
            "SSH proxy hop TCP stream established"
        );
        let audit = self.audit_for_hop(hop, audit);
        let handler = proxy_hop_handler(hop)?
            .with_host_key_replacement(
                self.route_key_replacement(hop.expected_host_key_fingerprint.as_deref()),
            )
            .with_audit_context(audit.clone());
        let mut handle = tokio::time::timeout(
            Duration::from_secs(self.config.timeout_secs),
            client::connect_stream(
                Arc::new(ssh_client_config_with_keepalive(
                    hop.legacy_ssh_compatibility,
                    &hop.ssh_algorithms,
                    self.config.keep_alive_interval_secs,
                    self.config.keep_alive_count_max,
                    false,
                )?),
                stream,
                handler,
            ),
        )
        .await
        .map_err(|_| SshTransportError::Timeout)??;

        authenticate_proxy_hop(
            &mut handle,
            hop,
            self.prompt_handler.as_deref(),
            self.managed_key_resolver.as_ref(),
            audit.as_ref(),
        )
        .await?;
        tracing::debug!(
            hop_host = hop.host.as_str(),
            hop_port = hop.port,
            "SSH proxy hop authenticated"
        );
        Ok(handle)
    }

    async fn connect_proxy_hop_via_stream(
        &self,
        hop: &ProxyHopConfig,
        stream: russh::ChannelStream<client::Msg>,
        audit: Option<&oxideterm_audit::AuditContext>,
    ) -> Result<client::Handle<NativeClientHandler>, SshTransportError> {
        tracing::debug!(
            hop_host = hop.host.as_str(),
            hop_port = hop.port,
            legacy_ssh_compatibility = hop.legacy_ssh_compatibility,
            "SSH proxy hop tunneled connection starting"
        );
        let audit = self.audit_for_hop(hop, audit);
        let handler = proxy_hop_handler(hop)?
            .with_host_key_replacement(
                self.route_key_replacement(hop.expected_host_key_fingerprint.as_deref()),
            )
            .with_audit_context(audit.clone());
        let mut handle = tokio::time::timeout(
            Duration::from_secs(self.config.timeout_secs),
            client::connect_stream(
                Arc::new(ssh_client_config_with_keepalive(
                    hop.legacy_ssh_compatibility,
                    &hop.ssh_algorithms,
                    self.config.keep_alive_interval_secs,
                    self.config.keep_alive_count_max,
                    false,
                )?),
                stream,
                handler,
            ),
        )
        .await
        .map_err(|_| SshTransportError::Timeout)?
        .map_err(|error| {
            error.with_context(format!(
                "failed to connect via proxy stream to {}:{}",
                hop.host, hop.port
            ))
        })?;

        authenticate_proxy_hop(
            &mut handle,
            hop,
            self.prompt_handler.as_deref(),
            self.managed_key_resolver.as_ref(),
            audit.as_ref(),
        )
        .await?;
        tracing::debug!(
            hop_host = hop.host.as_str(),
            hop_port = hop.port,
            "SSH proxy hop tunneled authentication completed"
        );
        Ok(handle)
    }

    async fn connect_target_via_proxy_stream(
        &self,
        stream: russh::ChannelStream<client::Msg>,
        timeout_secs: u64,
        remote_forward_handler: RemoteForwardHandlerSlot,
        x11_forward_handler: X11ForwardHandlerSlot,
        audit: Option<&oxideterm_audit::AuditContext>,
        disconnect_signal: Option<oneshot::Sender<()>>,
    ) -> Result<
        (
            client::Handle<NativeClientHandler>,
            AuthBannerSink,
            Arc<AtomicBool>,
            X11ForwardDispatcher,
        ),
        SshTransportError,
    > {
        tracing::debug!(
            target_host = self.config.host.as_str(),
            target_port = self.config.port,
            legacy_ssh_compatibility = self.config.legacy_ssh_compatibility,
            "SSH target connection over proxy stream starting"
        );
        let mut handler = NativeClientHandler::new(
            self.config.host.clone(),
            self.config.port,
            self.config.strict_host_key_checking,
            self.config.trust_host_key,
            self.config.expected_host_key_fingerprint.clone(),
            self.config.agent_forwarding,
            self.config.identity_agent.clone(),
            self.config.agent_forwarding_socket.clone(),
            remote_forward_handler,
            x11_forward_handler,
        )?
        .with_host_key_replacement(
            self.route_key_replacement(self.config.expected_host_key_fingerprint.as_deref()),
        )
        .with_audit_context(audit.cloned());
        handler.discovery_disconnect = disconnect_signal;
        let auth_banners = handler.auth_banners();
        let agent_forwarding_accepted = handler.agent_forwarding_acceptance();
        let x11_dispatcher = handler.x11_dispatcher();
        let mut handle = tokio::time::timeout(
            Duration::from_secs(timeout_secs),
            client::connect_stream(
                Arc::new(ssh_client_config_with_keepalive(
                    self.config.legacy_ssh_compatibility,
                    &self.config.ssh_algorithms,
                    self.config.keep_alive_interval_secs,
                    self.config.keep_alive_count_max,
                    self.config
                        .ssh_channel_strategy
                        .requires_dedicated_consumers(),
                )?),
                stream,
                handler,
            ),
        )
        .await
        .map_err(|_| SshTransportError::Timeout)?
        .map_err(|error| error.with_context("failed to connect to target via proxy stream"))?;

        authenticate(
            &mut handle,
            &self.config,
            self.prompt_handler.as_deref(),
            self.managed_key_resolver.as_ref(),
            self.connection_progress.as_ref(),
            audit,
        )
        .await?;
        tracing::debug!(
            target_host = self.config.host.as_str(),
            target_port = self.config.port,
            "SSH target over proxy stream authenticated"
        );
        Ok((
            handle,
            auth_banners,
            agent_forwarding_accepted,
            x11_dispatcher,
        ))
    }

    async fn open_shell_from_pooled(
        term_type: Option<String>,
        request_config: ShellRequestConfig,
        pooled: Arc<PooledSshConnection>,
        dimensions: Option<(u32, u32)>,
        registry_release: Option<(SshConnectionRegistry, String, ConnectionConsumer)>,
        ssh_connection: Option<SshConnectionHandle>,
    ) -> Result<SshPtyHandle, SshTransportError> {
        let session_id = uuid::Uuid::new_v4().to_string();
        let (command_tx, mut command_rx) =
            mpsc::channel::<SshTransportCommand>(SSH_COMMAND_CHANNEL_CAPACITY);
        // Output is bounded by retained bytes rather than message count. The
        // permit stays attached until the terminal finishes processing a chunk,
        // so a slow or hidden pane cannot accumulate tens of MiB per session.
        let (output_tx, output_rx) = ssh_output_channel();
        let shutdown = output_rx.cancelled.clone();
        let command_tx = SshCommandSender {
            tx: command_tx,
            shutdown: Some(Arc::new(ChannelShutdown(shutdown.clone()))),
        };
        let task_session_id = session_id.clone();
        let term = term_type
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "xterm-256color".to_owned());
        if term.len() > 128
            || !term
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
        {
            return Err(SshTransportError::ConnectionFailed(
                "Invalid SSH TERM name".into(),
            ));
        }
        let x11_forwarding = request_config.x11_forwarding();
        let shell_config = request_config.config();
        let (cols, rows) = dimensions.unwrap_or((shell_config.cols, shell_config.rows));
        let deferred_pty = cols == 0 || rows == 0;
        let initial_cols = cols.clamp(1, 500);
        let initial_rows = rows.clamp(1, 200);
        let transport_lost_registry = registry_release
            .as_ref()
            .map(|(registry, _, _)| registry.clone());
        let transport_lost_connection_id = ssh_connection
            .as_ref()
            .map(|connection| connection.connection_id().to_string());
        let visible_terminal_registry = registry_release
            .as_ref()
            .map(|(registry, _, _)| registry.clone());
        let visible_terminal_connection_id = ssh_connection
            .as_ref()
            .map(|connection| connection.connection_id().to_string());
        let auth_banners = pooled.auth_banners.clone();
        // Standalone shells have no registry consumer to retain their physical
        // connection. Keep one explicit owner for the terminal task, while the
        // route holds only a weak reference to avoid a dispatcher cycle.
        let standalone_x11_owner =
            (registry_release.is_none() && x11_forwarding.is_some()).then(|| {
                let owner: Arc<dyn Send + Sync> = pooled.clone();
                owner
            });
        let x11_connection_owner = registry_release
            .as_ref()
            .and_then(|(registry, _, _)| {
                ssh_connection
                    .as_ref()
                    .map(|connection| X11ConnectionOwner::Registry {
                        registry: registry.clone(),
                        connection_id: connection.connection_id().to_string(),
                    })
            })
            .or_else(|| {
                standalone_x11_owner
                    .as_ref()
                    .map(|owner| X11ConnectionOwner::Standalone(Arc::downgrade(owner)))
            });

        let opened_shell = if deferred_pty {
            None
        } else {
            Some(
                open_plain_shell(
                    &term,
                    &shutdown,
                    &pooled,
                    initial_cols,
                    initial_rows,
                    shell_config.agent_forwarding,
                    x11_forwarding,
                    &session_id,
                    x11_connection_owner.clone(),
                )
                .await?,
            )
        };
        let shell_start = Arc::new(std::sync::OnceLock::new());
        let x11_status = Arc::new(parking_lot::Mutex::new(None));
        let task_x11_status = x11_status.clone();
        let task_shell_start = shell_start.clone();
        let mut deferred_request_config = deferred_pty.then_some(request_config);

        let audit = pooled.audit.clone();
        tokio::spawn(async move {
            // The bridge lease upgrades the route's weak owner before this guard
            // drops, allowing an established X11 client to outlive the terminal.
            let _standalone_x11_owner = standalone_x11_owner;
            let mut output_batcher = SshOutputBatcher::new();
            let mark_transport_lost = |detail: String| {
                let registry = transport_lost_registry.clone();
                let connection_id = transport_lost_connection_id.clone();
                async move {
                    if let (Some(registry), Some(connection_id)) = (registry, connection_id) {
                        let _ = registry
                            .mark_transport_lost_cascade(&connection_id, detail)
                            .await;
                    }
                }
            };
            let (mut channel, _x11_route_guard, forwarding_status, early) = if let Some(
                opened_shell,
            ) = opened_shell
            {
                opened_shell
            } else {
                let (pty_cols, pty_rows) = tokio::select! {
                    biased;
                    _ = shutdown.cancelled() => return,
                    command = command_rx.recv() => {
                        match command {
                            Some(SshTransportCommand::Resize { cols, rows }) => {
                                ((cols as u32).clamp(1, 500), (rows as u32).clamp(1, 200))
                            }
                            Some(SshTransportCommand::Close) => {
                                let _ = output_tx
                                    .send(format!("\r\n[ssh session {task_session_id} closed]\r\n").into_bytes())
                                    .await;
                                return;
                            }
                            Some(SshTransportCommand::Data(_) | SshTransportCommand::TrackedData { .. }) => {
                                tracing::warn!(
                                    "data arrived before deferred SSH PTY resize for session {}, using fallback 120x40",
                                    task_session_id
                                );
                                (120, 40)
                            }
                            None => {
                                let _ = output_tx
                                    .send(format!("\r\n[ssh session {task_session_id} closed]\r\n").into_bytes())
                                    .await;
                                return;
                            }
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_secs(15)) => {
                        tracing::warn!(
                            "deferred SSH PTY resize timed out for session {}, using fallback 120x40",
                            task_session_id
                        );
                        (120, 40)
                    }
                };
                let request_config = deferred_request_config
                    .take()
                    .expect("deferred SSH shell config must remain owned until channel open");
                let open_result = {
                    let shell_config = request_config.config();
                    open_plain_shell(
                        &term,
                        &shutdown,
                        &pooled,
                        pty_cols,
                        pty_rows,
                        shell_config.agent_forwarding,
                        x11_forwarding,
                        &task_session_id,
                        x11_connection_owner,
                    )
                    .await
                };
                // New direct sessions may own authentication material here.
                // Drop it immediately after the deferred channel is opened.
                drop(request_config);
                match open_result {
                    Ok(opened_shell) => opened_shell,
                    Err(error) => {
                        if shutdown.is_cancelled() {
                            return;
                        }
                        if let Some(stage) =
                            crate::SshFailureDiagnostic::shell_stage(&error.to_string())
                        {
                            let _ = task_shell_start.set(Err(stage));
                        }
                        if ssh_channel_error_is_transport_lost(&error.to_string()) {
                            mark_transport_lost(format!("deferred shell startup failed: {error}"))
                                .await;
                        }
                        let _ = output_tx
                            .send(
                                format!("\r\nFailed to initialize shell: {error}\r\n").into_bytes(),
                            )
                            .await;
                        return;
                    }
                }
            };
            if shutdown.is_cancelled() {
                let _ = channel.close().await;
                return;
            }
            // Share the result with this terminal only, using its existing activity wake.
            if !early.is_empty() {
                output_batcher.push(&early);
            }
            drop(early);
            *task_x11_status.lock() = forwarding_status;
            let _ = task_shell_start.set(Ok(()));
            let callback = output_tx.activity_callback.read().clone();
            if let Some(callback) = callback {
                callback();
            }
            if let (Some(registry), Some(connection_id)) = (
                visible_terminal_registry.as_ref(),
                visible_terminal_connection_id.as_deref(),
            ) {
                // Environment probes start only after the visible shell request
                // so they cannot consume first-login output before the terminal.
                let _ = registry.mark_visible_terminal_ready(connection_id);
            }
            // One pending batch keeps output bounded while the task continues
            // servicing input and close on this same terminal channel.
            let mut pending_output = std::pin::pin!(None);
            let mut remote_closed = false;
            let mut cancelled = false;
            loop {
                if remote_closed && pending_output.is_none() {
                    break;
                }
                let flush_deadline = output_batcher.flush_due();
                tokio::select! {
                    _ = shutdown.cancelled() => { cancelled = true; let _ = channel.eof().await; break; },
                    sent = async {
                        match pending_output.as_mut().as_pin_mut() {
                            Some(send) => send.await,
                            None => std::future::pending::<Result<(), bytes::Bytes>>().await,
                        }
                    } => {
                        pending_output.set(None);
                        if sent.is_err() {
                            cancelled = true;
                            break;
                        }
                    }
                    _ = async move {
                        if let Some(deadline) = flush_deadline {
                            sleep_until(deadline).await;
                        } else {
                            std::future::pending::<()>().await;
                        }
                    }, if pending_output.is_none() && !remote_closed => {
                        if let Some(bytes) = output_batcher.take_flush() {
                            pending_output.set(Some(output_tx.send(bytes)));
                        }
                    }
                    command = command_rx.recv() => {
                        let Some(command) = command else { cancelled = true; break };
                        match command {
                            SshTransportCommand::Data(data) => {
                                // PTY data may contain shell-agent file contents as well as credentials.
                                let data = zeroize::Zeroizing::new(data);
                                output_batcher.note_interaction();
                                if let Err(error) = channel.data(data.as_slice()).await {
                                    mark_transport_lost(format!(
                                        "terminal input write failed: {error}"
                                    ))
                                    .await;
                                    break;
                                }
                            }
                            SshTransportCommand::TrackedData { bytes, guard, require_idle_output, completed } => {
                                use std::task::Poll;
                                use SshTrackedWriteOutcome::*;
                                let mut offset = 0;
                                let mut failed = None;
                                let (token, mut guard) = match guard {
                                    Some((token, guard)) => (token, Some(guard)),
                                    None => (shutdown.clone(), None),
                                };
                                if require_idle_output && (pending_output.is_some() || !output_batcher.is_empty()) {
                                    completed(Rejected);
                                    continue;
                                }
                                while offset < bytes.len() && !remote_closed {
                                    // Check credit before constructing ChannelTx: dropping a pending writer
                                    // during window exhaustion must not debit the pinned russh channel.
                                    let writable = tokio::select! {
                                        biased;
                                        _ = shutdown.cancelled() => break,
                                        _ = token.cancelled() => break,
                                        size = channel.writable_packet_size() => size,
                                    };
                                    if writable == 0 {
                                        if offset == 0 && require_idle_output { break; }
                                        // The outer flush deadline is not polled while waiting for credit.
                                        if pending_output.is_none() && let Some(bytes) = output_batcher.take_flush() {
                                            pending_output.set(Some(output_tx.send(bytes)));
                                        }
                                        if let Some(send) = pending_output.as_mut().as_pin_mut() {
                                            let sent = tokio::select! {
                                                biased;
                                                _ = shutdown.cancelled() => break,
                                                _ = token.cancelled() => break,
                                                sent = send => sent,
                                            };
                                            pending_output.set(None);
                                            if sent.is_err() { break; }
                                        }
                                        let message = tokio::select! {
                                            biased;
                                            _ = shutdown.cancelled() => break,
                                            _ = token.cancelled() => break,
                                            message = channel.wait() => message,
                                        };
                                        match message {
                                            None | Some(ChannelMsg::Eof | ChannelMsg::Close) => remote_closed = true,
                                            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, ext: 1 }) => {
                                                if let Some(bytes) = output_batcher.push_channel(data, true) {
                                                    pending_output.set(Some(output_tx.send(bytes)));
                                                }
                                            }
                                            _ => {}
                                        }
                                        continue;
                                    }
                                    let end = offset + writable.min(bytes.len() - offset);
                                    let mut writer = channel.make_writer();
                                    let write = std::future::poll_fn(|cx| {
                                        let mut poll = Poll::Pending;
                                        let mut attempt = || {
                                            poll = Pin::new(&mut writer).poll_write(cx, &bytes[offset..end]);
                                            matches!(poll, Poll::Ready(Ok(n)) if n > 0)
                                        };
                                        if offset == 0 && let Some(guard) = guard.as_mut() {
                                            if !guard(&mut attempt) { return Poll::Ready(Ok(0)); }
                                        } else { attempt(); }
                                        poll
                                    });
                                    match tokio::select! {
                                        biased;
                                        _ = shutdown.cancelled() => break,
                                        _ = token.cancelled() => break,
                                        n = write => n,
                                    } {
                                        Ok(0) => break,
                                        Ok(n) => offset += n,
                                        Err(error) => { failed = Some(error); break; }
                                    }
                                }
                                completed(if offset == bytes.len() { Completed } else if offset == 0 { Rejected } else { PartiallyDelivered(offset) });
                                if let Some(error) = failed {
                                    if pooled.is_closed().await {
                                        mark_transport_lost(format!("terminal input write failed: {error}")).await;
                                    }
                                    break;
                                }
                                if offset > 0 { output_batcher.note_interaction(); }
                            }
                            SshTransportCommand::Resize { cols, rows } => {
                                output_batcher.note_interaction();
                                let _ = channel.window_change(cols as u32, rows as u32, 0, 0).await;
                            }
                            SshTransportCommand::Close => {
                                cancelled = true;
                                let _ = channel.eof().await;
                                break;
                            }
                        }
                    }
                    message = channel.wait(), if pending_output.is_none() && !remote_closed => {
                        match message {
                            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, ext: 1 }) => {
                                if let Some(bytes) = output_batcher.push_channel(data, false) {
                                    pending_output.set(Some(output_tx.send(bytes)));
                                }
                            }
                            None | Some(ChannelMsg::Eof | ChannelMsg::Close) => {
                                remote_closed = true;
                                if let Some(bytes) = output_batcher.take_flush() {
                                    pending_output.set(Some(output_tx.send(bytes)));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            pending_output.set(None);
            // EOF alone leaves the server session allocated. Close only this
            // consumer channel; other consumers retain the shared transport.
            let _ = channel.close().await;
            if !cancelled {
                if pooled.is_closed().await {
                    // Only report transport loss when the physical SSH transport
                    // itself is closed; a clean shell exit keeps the shared node alive.
                    mark_transport_lost("SSH transport closed".to_string()).await;
                }
                if let Some(bytes) = output_batcher.take_flush() {
                    let _ = output_tx.send(bytes).await;
                }
                let _ = output_tx
                    .send(format!("\r\n[ssh session {task_session_id} closed]\r\n").into_bytes())
                    .await;
            }
        });

        Ok(SshPtyHandle {
            terminal_route: None,
            audit,
            session_id,
            command_tx,
            output_rx,
            auth_banners,
            shell_start,
            x11_status,
            ssh_connection,
            registry_release,
        })
    }

    pub async fn test_connection(self) -> Result<(), SshTransportError> {
        self.connect_authenticated_connection(None)
            .await
            .map(|_| ())
    }

    /// Reports the first untrusted host key along the route.
    pub async fn preflight_route_host_keys(&self) -> (String, u16, HostKeyStatus) {
        let (host, port, _, status) = self.preflight_route_host_key_step().await;
        (host, port, status)
    }

    pub async fn preflight_route_host_key_step(
        &self,
    ) -> (String, u16, Option<usize>, HostKeyStatus) {
        let mut checking_hop = None;
        let result = if self.config.discovery_origin.is_some() {
            // Authenticate only the jumps needed to reach the final host's key. Passwords and
            // one-time challenges on the target belong to the node's actual connection.
            self.await_authorized_handshake(async {
                if self.config.proxy_chain.as_ref().is_none_or(Vec::is_empty) {
                    // Direct dials and local proxy helpers require the same live discovery grant.
                    return Ok(crate::check_host_key_with_route(
                        &self.config.host,
                        self.config.port,
                        self.config.timeout_secs,
                        self.config.upstream_proxy.as_ref(),
                        self.config.proxy_command.as_ref(),
                        self.config.legacy_ssh_compatibility,
                        &self.config.ssh_algorithms,
                    )
                    .await);
                }
                let jumps = self
                    .connect_proxy_hops(self.audit.as_ref(), &mut checking_hop)
                    .await?;
                let stream = self.open_target_tunnel(&jumps).await?;
                Ok(check_host_key_via_stream(
                    &self.config.host,
                    self.config.port,
                    stream,
                    self.config.timeout_secs,
                    self.config.legacy_ssh_compatibility,
                    &self.config.ssh_algorithms,
                )
                .await)
            })
            .await
        } else {
            self.connect_authenticated_connection(None)
                .await
                .map(|_| HostKeyStatus::Verified)
        };
        match result {
            Ok(status) => (self.config.host.clone(), self.config.port, None, status),
            Err(SshTransportError::HostKeyUnknown {
                host,
                port,
                fingerprint,
                key_type,
            }) => (
                host,
                port,
                checking_hop,
                HostKeyStatus::Unknown {
                    fingerprint,
                    key_type,
                },
            ),
            Err(SshTransportError::HostKeyChanged {
                host,
                port,
                expected_fingerprint,
                actual_fingerprint,
                key_type,
            }) => (
                host,
                port,
                checking_hop,
                HostKeyStatus::Changed {
                    expected_fingerprint,
                    actual_fingerprint,
                    key_type,
                },
            ),
            Err(error) => (
                self.config.host.clone(),
                self.config.port,
                None,
                HostKeyStatus::Error {
                    message: error.to_string(),
                },
            ),
        }
    }
}

#[cfg(test)]
mod agent_forwarding_tests {
    use super::*;

    #[test]
    fn forwarding_response_distinguishes_server_success_and_rejection() {
        assert!(validate_agent_forwarding_response(Some(ChannelMsg::Success)).is_ok());

        let error = validate_agent_forwarding_response(Some(ChannelMsg::Failure)).unwrap_err();

        assert!(
            error
                .to_string()
                .contains("server rejected agent forwarding")
        );
    }

    #[test]
    fn retired_child_releases_parent_ancestor_consumer_before_success_handoff() {
        let registry = SshConnectionRegistry::new(Default::default());
        let parent_consumer = ConnectionConsumer::NodeRouter("parent".to_string());
        let parent = registry.acquire(
            SshConfig {
                host: "parent.example.test".to_string(),
                ..SshConfig::default()
            },
            parent_consumer.clone(),
        );
        let child_consumer = ConnectionConsumer::NodeRouter("child".to_string());
        let child = registry.acquire(
            SshConfig {
                host: "child.example.test".to_string(),
                ..SshConfig::default()
            },
            child_consumer.clone(),
        );
        let parent_connection_id = parent.connection_id().to_string();
        let child_connection_id = child.connection_id().to_string();
        let ancestor_consumer = ConnectionConsumer::NodeRouter("child:ancestor".to_string());
        registry
            .acquire_consumer_for_connection(&parent_connection_id, ancestor_consumer.clone())
            .expect("parent ancestor consumer");
        let mut parent_guard = RegistryConsumerGuard::new(
            registry.clone(),
            parent_connection_id.clone(),
            ancestor_consumer.clone(),
        );
        registry
            .retire_connection(&child_connection_id)
            .expect("retired child connection");

        let result = commit_child_registry_ownership(
            &registry,
            &child_connection_id,
            &parent_connection_id,
            &ancestor_consumer,
            &mut parent_guard,
        );

        assert!(result.is_err());
        let parent_info = registry
            .get(&parent_connection_id)
            .expect("parent remains registered")
            .info();
        assert!(parent_info.consumers.contains(&parent_consumer));
        assert!(!parent_info.consumers.contains(&ancestor_consumer));
    }

    #[test]
    fn retired_child_releases_parent_ancestor_consumer_after_success_handoff() {
        let registry = SshConnectionRegistry::new(Default::default());
        let parent = registry.acquire(
            SshConfig {
                host: "parent.example.test".to_string(),
                ..SshConfig::default()
            },
            ConnectionConsumer::NodeRouter("parent".to_string()),
        );
        let child_consumer = ConnectionConsumer::NodeRouter("child".to_string());
        let child = registry.acquire(
            SshConfig {
                host: "child.example.test".to_string(),
                ..SshConfig::default()
            },
            child_consumer.clone(),
        );
        let parent_connection_id = parent.connection_id().to_string();
        let child_connection_id = child.connection_id().to_string();
        let ancestor_consumer = ConnectionConsumer::NodeRouter("child:ancestor".to_string());
        registry
            .acquire_consumer_for_connection(&parent_connection_id, ancestor_consumer.clone())
            .expect("parent ancestor consumer");
        let mut parent_guard = RegistryConsumerGuard::new(
            registry.clone(),
            parent_connection_id.clone(),
            ancestor_consumer.clone(),
        );

        commit_child_registry_ownership(
            &registry,
            &child_connection_id,
            &parent_connection_id,
            &ancestor_consumer,
            &mut parent_guard,
        )
        .expect("child ownership handoff");
        registry
            .retire_connection(&child_connection_id)
            .expect("retired child connection");

        let parent_info = registry
            .get(&parent_connection_id)
            .expect("parent remains registered")
            .info();
        assert!(!parent_info.consumers.contains(&ancestor_consumer));
    }
}
