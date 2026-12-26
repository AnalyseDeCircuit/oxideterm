// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::time::Instant as StdInstant;

use oxideterm_x11_forwarding::{
    BoxedX11Stream, X11_SETUP_TIMEOUT, X11AuthMaterial, X11PreparedForwarding, X11RuntimeError,
    connect_local_x11_endpoint, prepare_x11_forwarding,
};
use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const X11_CHANNEL_READ_BUFFER_BYTES: usize = 32 * 1024;
const X11_CHANNEL_LIMIT: usize = 32;

/// Contains categories only; display paths and authorization cookies stay transport-owned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum X11ForwardingFailure {
    LocalServerNotInstalled,
    LocalDisplayUnavailable,
    LocalAuthorizationUnavailable,
    ServerRejected,
    RequestTimedOut,
    ChannelUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum X11ForwardingStatus {
    Accepted,
    Unavailable(X11ForwardingFailure),
}

#[derive(Clone)]
struct X11ForwardDispatcher {
    state: Arc<Mutex<X11ForwardDispatcherState>>,
}

struct X11ForwardDispatcherState {
    auth_registry: X11AuthSpoofRegistry<String>,
    routes: HashMap<String, X11ForwardRoute>,
}

#[derive(Clone)]
struct X11ForwardRoute {
    endpoint: X11LocalEndpoint,
    expires_at: Option<StdInstant>,
    connection_owner: Option<X11ConnectionOwner>,
}

#[derive(Clone)]
enum X11ConnectionOwner {
    Registry {
        registry: SshConnectionRegistry,
        connection_id: String,
    },
    Standalone(std::sync::Weak<dyn Send + Sync>),
}

struct X11ForwardRouteGuard {
    dispatcher: X11ForwardDispatcher,
    route_id: String,
}

impl std::fmt::Debug for X11ForwardRouteGuard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("X11ForwardRouteGuard(<redacted route>)")
    }
}

impl X11ForwardDispatcher {
    fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(X11ForwardDispatcherState {
                auth_registry: X11AuthSpoofRegistry::new(),
                routes: HashMap::new(),
            })),
        }
    }

    fn register(
        &self,
        route_id: String,
        endpoint: X11LocalEndpoint,
        auth: X11AuthMaterial,
        single_connection: bool,
        acceptance_timeout: Option<Duration>,
        connection_owner: Option<X11ConnectionOwner>,
    ) -> X11ForwardRouteGuard {
        let expires_at =
            acceptance_timeout.and_then(|duration| StdInstant::now().checked_add(duration));
        let mut state = self.state.lock();
        prune_expired_x11_routes(&mut state);
        state.auth_registry.insert(X11SpoofedAuth {
            channel_id: route_id.clone(),
            auth,
            single_connection,
        });
        state.routes.insert(
            route_id.clone(),
            X11ForwardRoute {
                endpoint,
                expires_at,
                connection_owner,
            },
        );
        X11ForwardRouteGuard {
            dispatcher: self.clone(),
            route_id,
        }
    }

    fn has_active_routes(&self) -> bool {
        let mut state = self.state.lock();
        prune_expired_x11_routes(&mut state);
        !state.routes.is_empty()
    }

    async fn bridge(&self, mut stream: BoxedSshForwardStream) -> Result<(), X11RuntimeError> {
        let established = tokio::time::timeout(X11_SETUP_TIMEOUT, self.establish(&mut stream))
            .await
            .map_err(|_| X11RuntimeError::Io("X11 setup timed out".to_string()))??;
        if let Some((mut local, _connection_lease)) = established {
            tokio::io::copy_bidirectional(&mut stream, &mut local).await?;
        }
        Ok(())
    }

    fn resolve(
        &self,
        protocol: oxideterm_x11_forwarding::X11AuthProtocol,
        cookie: &oxideterm_x11_forwarding::X11AuthCookie,
    ) -> Option<X11SpoofedAuth<(String, X11ForwardRoute)>> {
        let mut state = self.state.lock();
        prune_expired_x11_routes(&mut state);
        let entry = state.auth_registry.resolve(protocol, cookie)?;
        let route = if entry.single_connection {
            state.routes.remove(&entry.channel_id)?
        } else {
            state.routes.get(&entry.channel_id)?.clone()
        };
        Some(X11SpoofedAuth {
            channel_id: (entry.channel_id, route),
            auth: entry.auth,
            single_connection: entry.single_connection,
        })
    }

    async fn establish(
        &self,
        stream: &mut BoxedSshForwardStream,
    ) -> Result<Option<(BoxedX11Stream, X11BridgeConnectionLease)>, X11RuntimeError> {
        let mut setup = X11SetupBuffer::new();
        let mut buffer = Zeroizing::new(vec![0u8; X11_CHANNEL_READ_BUFFER_BYTES]);
        loop {
            let read = stream.read(&mut buffer).await?;
            if read == 0 {
                return Err(X11RuntimeError::Io(
                    "X11 channel closed before setup packet completed".to_string(),
                ));
            }
            let Some(decision) = setup.push_resolved(&buffer[..read], |protocol, cookie| {
                self.resolve(protocol, cookie)
            })?
            else {
                continue;
            };
            match decision {
                X11RegisteredSetupDecision::Forward(forward) => {
                    let (id, route) = forward.channel_id;
                    let lease = X11BridgeConnectionLease::acquire(route.connection_owner, &id)?;
                    let mut local = connect_local_x11_endpoint(&route.endpoint).await?;
                    local.write_all(&forward.rewrite.rewritten_setup).await?;
                    drop(forward.rewrite.rewritten_setup);
                    if !forward.rewrite.trailing_data.is_empty() {
                        local.write_all(&forward.rewrite.trailing_data).await?;
                    }
                    return Ok(Some((local, lease)));
                }
                X11RegisteredSetupDecision::Reject(reject) => {
                    stream.write_all(&reject.failure_response).await?;
                    let _ = stream.shutdown().await;
                    return Ok(None);
                }
            }
        }
    }

    fn remove(&self, route_id: &str) {
        let mut state = self.state.lock();
        state.routes.remove(route_id);
        state.auth_registry.remove_channel(&route_id.to_string());
    }
}

struct X11BridgeConnectionLease {
    registry_release: Option<(SshConnectionRegistry, String, ConnectionConsumer)>,
    // Standalone shells have no registry entry, so an established bridge keeps
    // the physical transport alive directly until bidirectional copy finishes.
    _standalone_owner: Option<Arc<dyn Send + Sync>>,
}

impl X11BridgeConnectionLease {
    fn acquire(owner: Option<X11ConnectionOwner>, route_id: &str) -> Result<Self, X11RuntimeError> {
        let Some(owner) = owner else {
            return Ok(Self {
                registry_release: None,
                _standalone_owner: None,
            });
        };
        match owner {
            X11ConnectionOwner::Registry {
                registry,
                connection_id,
            } => {
                let consumer =
                    ConnectionConsumer::X11Forward(format!("{route_id}:{}", uuid::Uuid::new_v4()));
                if registry
                    .acquire_consumer_for_connection(&connection_id, consumer.clone())
                    .is_none()
                {
                    return Err(X11RuntimeError::Io(
                        "SSH connection owner disappeared before X11 channel setup".to_string(),
                    ));
                }
                Ok(Self {
                    registry_release: Some((registry, connection_id, consumer)),
                    _standalone_owner: None,
                })
            }
            X11ConnectionOwner::Standalone(owner) => {
                let owner = owner.upgrade().ok_or_else(|| {
                    X11RuntimeError::Io(
                        "standalone SSH connection disappeared before X11 channel setup"
                            .to_string(),
                    )
                })?;
                Ok(Self {
                    registry_release: None,
                    _standalone_owner: Some(owner),
                })
            }
        }
    }
}

impl Drop for X11BridgeConnectionLease {
    fn drop(&mut self) {
        if let Some((registry, connection_id, consumer)) = self.registry_release.take() {
            registry.release(&connection_id, &consumer);
        }
    }
}

impl Drop for X11ForwardRouteGuard {
    fn drop(&mut self) {
        self.dispatcher.remove(&self.route_id);
    }
}

fn prune_expired_x11_routes(state: &mut X11ForwardDispatcherState) {
    let now = StdInstant::now();
    let expired = state
        .routes
        .iter()
        .filter_map(|(route_id, route)| {
            route
                .expires_at
                .is_some_and(|expires_at| expires_at <= now)
                .then(|| route_id.clone())
        })
        .collect::<Vec<_>>();
    for route_id in expired {
        state.routes.remove(&route_id);
        state.auth_registry.remove_channel(&route_id);
    }
}

async fn prepare_x11_material(
    policy: X11ForwardPolicy,
    _owner: Option<&X11ConnectionOwner>,
) -> Result<X11PreparedForwarding, X11ForwardingFailure> {
    #[cfg(windows)]
    if let Some(X11ConnectionOwner::Registry { registry, .. }) = _owner {
        return registry
            .x11_runtime()
            .prepare(policy)
            .await
            .map_err(map_x11_prepare_error);
    }
    prepare_x11_forwarding(policy)
        .await
        .map_err(map_x11_prepare_error)
}

fn map_x11_prepare_error(
    error: oxideterm_x11_forwarding::X11ForwardingError,
) -> X11ForwardingFailure {
    match error {
        oxideterm_x11_forwarding::X11ForwardingError::LocalServerNotInstalled => {
            X11ForwardingFailure::LocalServerNotInstalled
        }
        oxideterm_x11_forwarding::X11ForwardingError::EmptyDisplay
        | oxideterm_x11_forwarding::X11ForwardingError::MissingDisplay
        | oxideterm_x11_forwarding::X11ForwardingError::InvalidDisplay(_)
        | oxideterm_x11_forwarding::X11ForwardingError::DisplayPortOutOfRange(_) => {
            X11ForwardingFailure::LocalDisplayUnavailable
        }
        _ => X11ForwardingFailure::LocalAuthorizationUnavailable,
    }
}

fn register_x11_route(
    dispatcher: &X11ForwardDispatcher,
    route_id: String,
    prepared: X11PreparedForwarding,
    connection_owner: Option<X11ConnectionOwner>,
) -> (X11SshRequest, X11ForwardRouteGuard) {
    let X11PreparedForwarding {
        endpoint,
        auth,
        request,
        acceptance_timeout,
    } = prepared;
    let guard = dispatcher.register(
        route_id,
        endpoint,
        auth,
        request.single_connection,
        acceptance_timeout,
        connection_owner,
    );
    (request, guard)
}

#[cfg(test)]
mod x11_dispatcher_tests {
    use super::*;
    use oxideterm_x11_forwarding::{X11AuthCookie, X11AuthMaterial, X11AuthProtocol};

    #[test]
    fn route_guard_controls_channel_admission() {
        let dispatcher = X11ForwardDispatcher::new();
        let fake_cookie = X11AuthCookie::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let auth = X11AuthMaterial::with_fake_cookie(
            fake_cookie.clone(),
            X11AuthCookie::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap(),
        );

        let guard = dispatcher.register(
            "terminal-route".to_string(),
            X11LocalEndpoint::unix_socket_for_display(0),
            auth,
            false,
            None,
            None,
        );
        assert!(dispatcher.has_active_routes());
        drop(guard);
        assert!(!dispatcher.has_active_routes());
        assert!(
            dispatcher
                .state
                .lock()
                .auth_registry
                .resolve(X11AuthProtocol::MitMagicCookie1, &fake_cookie)
                .is_none()
        );
    }

    #[test]
    fn single_use_cookie_retires_the_route_before_its_guard_drops() {
        let dispatcher = X11ForwardDispatcher::new();
        let auth = X11AuthMaterial::with_fake_cookie(
            X11AuthCookie::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
            X11AuthCookie::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap(),
        );
        let cookie = auth.fake_cookie.clone();
        let _guard = dispatcher.register(
            "once".into(),
            X11LocalEndpoint::unix_socket_for_display(3),
            auth,
            true,
            None,
            None,
        );
        let entry = dispatcher
            .resolve(X11AuthProtocol::MitMagicCookie1, &cookie)
            .unwrap();
        assert_eq!(entry.channel_id.0, "once");
        assert_eq!(
            entry.channel_id.1.endpoint,
            X11LocalEndpoint::unix_socket_for_display(3)
        );
        assert!(!dispatcher.has_active_routes());
        assert!(
            dispatcher
                .resolve(X11AuthProtocol::MitMagicCookie1, &cookie)
                .is_none()
        );
    }

    #[test]
    fn expired_routes_fail_closed() {
        let dispatcher = X11ForwardDispatcher::new();
        let auth = X11AuthMaterial::with_fake_cookie(
            X11AuthCookie::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
            X11AuthCookie::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap(),
        );
        let _guard = dispatcher.register(
            "expired-route".to_string(),
            X11LocalEndpoint::unix_socket_for_display(0),
            auth,
            false,
            Some(Duration::ZERO),
            None,
        );

        assert!(!dispatcher.has_active_routes());
    }

    #[test]
    fn shared_dispatcher_keeps_terminal_cookies_isolated() {
        let dispatcher = X11ForwardDispatcher::new();
        let first_cookie = X11AuthCookie::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let second_cookie = X11AuthCookie::from_hex("cccccccccccccccccccccccccccccccc").unwrap();
        let _first_guard = dispatcher.register(
            "first-terminal".to_string(),
            X11LocalEndpoint::unix_socket_for_display(0),
            X11AuthMaterial::with_fake_cookie(
                first_cookie.clone(),
                X11AuthCookie::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap(),
            ),
            false,
            None,
            None,
        );
        let _second_guard = dispatcher.register(
            "second-terminal".to_string(),
            X11LocalEndpoint::unix_socket_for_display(1),
            X11AuthMaterial::with_fake_cookie(
                second_cookie.clone(),
                X11AuthCookie::from_hex("dddddddddddddddddddddddddddddddd").unwrap(),
            ),
            false,
            None,
            None,
        );

        // A physical connection may serve many shells, but each cookie must resolve
        // only to the terminal that registered it.
        let mut state = dispatcher.state.lock();
        assert_eq!(
            state
                .auth_registry
                .resolve(X11AuthProtocol::MitMagicCookie1, &first_cookie)
                .unwrap()
                .channel_id,
            "first-terminal"
        );
        assert_eq!(
            state
                .auth_registry
                .resolve(X11AuthProtocol::MitMagicCookie1, &second_cookie)
                .unwrap()
                .channel_id,
            "second-terminal"
        );
    }

    #[test]
    fn standalone_bridge_lease_retains_physical_connection_owner() {
        let physical_owner: Arc<dyn Send + Sync> = Arc::new(());
        let weak_owner = Arc::downgrade(&physical_owner);
        let lease = X11BridgeConnectionLease::acquire(
            Some(X11ConnectionOwner::Standalone(weak_owner.clone())),
            "standalone-terminal",
        )
        .unwrap();

        drop(physical_owner);

        assert!(weak_owner.upgrade().is_some());
        drop(lease);
        assert!(weak_owner.upgrade().is_none());
    }

    #[test]
    fn prepare_error_mapping_preserves_missing_server_and_invalid_display() {
        assert_eq!(
            map_x11_prepare_error(
                oxideterm_x11_forwarding::X11ForwardingError::LocalServerNotInstalled
            ),
            X11ForwardingFailure::LocalServerNotInstalled
        );
        assert_eq!(
            map_x11_prepare_error(
                oxideterm_x11_forwarding::X11ForwardingError::InvalidDisplay("invalid".into())
            ),
            X11ForwardingFailure::LocalDisplayUnavailable
        );
        assert_eq!(
            map_x11_prepare_error(oxideterm_x11_forwarding::X11ForwardingError::MissingAuthEntry),
            X11ForwardingFailure::LocalAuthorizationUnavailable
        );
    }
}
