// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod security;
mod server;

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{net::TcpStream, time::timeout};
use zeroize::Zeroizing;

use crate::{
    X11AuthCookie, X11AuthMaterial, X11AuthorityEnvironment, X11AuthorityFile,
    X11AuthorityMatchContext, X11Display, X11ForwardConfig, X11ForwardPolicy, X11ForwardingError,
    X11LocalAuthorityResolver, X11LocalEndpoint, X11PreparedForwarding, X11Result,
    parse_xauthority_file, select_xauthority_entry,
    windows_runtime::{
        WindowsSystemX11Server, WindowsX11ServerKind, discover_windows_system_x11_server,
    },
};

const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
const LOCAL_ZERO_PROBE_TIMEOUT: Duration = Duration::from_millis(150);

/// The workspace owns the approved plugin executable, and falls back to a
/// discovered system VcXsrv/Xming server when no plugin or external X server is active.
/// SSH consumers share one lazy server, independent of any particular tab or connection.
#[derive(Clone, Default)]
pub struct WindowsX11Runtime(Arc<Mutex<RuntimeInner>>);

#[derive(Default)]
struct RuntimeInner {
    managed: Option<Arc<Provider>>,
    system: Option<Arc<Provider>>,
}

impl std::fmt::Debug for WindowsX11Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WindowsX11Runtime")
    }
}

struct Provider {
    kind: WindowsX11ServerKind,
    executable: PathBuf,
    retired: AtomicBool,
    server: tokio::sync::Mutex<Option<server::Server>>,
}

impl WindowsX11Runtime {
    /// Revoke admission synchronously. Plugin replacement joins the worker
    /// before touching executable files, without blocking the UI thread.
    pub fn configure(&self, executable: Option<PathBuf>) -> Option<std::thread::JoinHandle<()>> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let managed_changed =
            current.managed.as_ref().map(|p| &p.executable) != executable.as_ref();
        let previous_managed = if managed_changed {
            let previous = current.managed.take();
            current.managed = executable.map(|executable| {
                Arc::new(Provider {
                    kind: WindowsX11ServerKind::VcXsrv,
                    executable,
                    retired: AtomicBool::new(false),
                    server: Default::default(),
                })
            });
            previous
        } else {
            None
        };
        // Retire any auto-started system server when a managed plugin takes over
        // or when the workspace tears down X11 runtimes via `configure(None)`.
        let previous_system = if managed_changed || current.managed.is_none() {
            current.system.take()
        } else {
            None
        };
        drop(current);
        if previous_managed.is_none() && previous_system.is_none() {
            return None;
        }
        if let Some(provider) = &previous_managed {
            provider.retired.store(true, Ordering::Release);
        }
        if let Some(provider) = &previous_system {
            provider.retired.store(true, Ordering::Release);
        }
        Some(std::thread::spawn(move || {
            if let Some(provider) = previous_managed {
                provider.server.blocking_lock().take();
            }
            if let Some(provider) = previous_system {
                provider.server.blocking_lock().take();
            }
        }))
    }

    pub async fn prepare(&self, policy: X11ForwardPolicy) -> X11Result<X11PreparedForwarding> {
        if explicit_display().is_some() {
            return prepare_external(policy).await;
        }
        let managed = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .managed
            .clone();
        if let Some(provider) = managed {
            return prepare_managed_provider(provider, policy).await;
        }
        if local_display_zero_is_listening().await {
            return prepare_external(policy).await;
        }
        if let Some(provider) = self.resolve_system_provider().await {
            return prepare_managed_provider(provider, policy).await;
        }
        Err(X11ForwardingError::LocalServerNotInstalled)
    }

    async fn resolve_system_provider(&self) -> Option<Arc<Provider>> {
        let discovered: WindowsSystemX11Server =
            tokio::task::spawn_blocking(discover_windows_system_x11_server)
                .await
                .ok()
                .flatten()?;
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = current.system.as_ref()
            && existing.kind == discovered.kind
            && existing.executable == discovered.executable
            && !existing.retired.load(Ordering::Acquire)
        {
            return Some(existing.clone());
        }
        let previous = current.system.take();
        let next = Arc::new(Provider {
            kind: discovered.kind,
            executable: discovered.executable,
            retired: AtomicBool::new(false),
            server: Default::default(),
        });
        current.system = Some(next.clone());
        drop(current);
        if let Some(previous) = previous {
            previous.retired.store(true, Ordering::Release);
            std::thread::spawn(move || {
                previous.server.blocking_lock().take();
            });
        }
        Some(next)
    }
}

async fn prepare_managed_provider(
    provider: Arc<Provider>,
    policy: X11ForwardPolicy,
) -> X11Result<X11PreparedForwarding> {
    let mut server = provider.server.lock().await;
    if provider.retired.load(Ordering::Acquire) {
        return Err(X11ForwardingError::LocalServerNotInstalled);
    }
    if server.as_mut().is_none_or(|s| !s.running()) {
        *server = None;
        let candidate = server::Server::start(&provider.executable, provider.kind).await?;
        // Do not cache a process that bound the port but failed its first
        // authenticated handshake. Cancellation also drops the candidate.
        let prepared = prepare_local(
            candidate.display.clone(),
            Some(candidate.cookie.clone()),
            policy,
        )
        .await?;
        if provider.retired.load(Ordering::Acquire) {
            return Err(X11ForwardingError::LocalServerNotInstalled);
        }
        *server = Some(candidate);
        return Ok(prepared);
    }
    let server = server.as_ref().expect("running X server");
    let prepared =
        prepare_local(server.display.clone(), Some(server.cookie.clone()), policy).await?;
    if provider.retired.load(Ordering::Acquire) {
        return Err(X11ForwardingError::LocalServerNotInstalled);
    }
    Ok(prepared)
}

async fn local_display_zero_is_listening() -> bool {
    timeout(
        LOCAL_ZERO_PROBE_TIMEOUT,
        TcpStream::connect(("127.0.0.1", X11Display::TCP_PORT_BASE)),
    )
    .await
    .is_ok_and(|result| result.is_ok())
}

fn explicit_display() -> Option<String> {
    std::env::var("DISPLAY")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn windows_display(value: &str) -> X11Result<X11Display> {
    let mut display = X11Display::parse(value)?;
    if value.trim_start().starts_with(':')
        && matches!(display.transport, crate::X11DisplayTransport::Unix)
    {
        display.transport = crate::X11DisplayTransport::Tcp {
            host: "127.0.0.1".into(),
        };
    }
    if !matches!(display.transport, crate::X11DisplayTransport::Tcp { .. }) {
        return Err(X11ForwardingError::InvalidDisplay(
            "Windows requires TCP".into(),
        ));
    }
    Ok(display)
}

#[test]
fn windows_display_maps_local_numbers_to_tcp_without_redirecting_explicit_hosts() {
    for (value, host, port, screen) in [
        (":0", "127.0.0.1", 6000, 0),
        (":12.3", "127.0.0.1", 6012, 3),
        ("example.org:4", "example.org", 6004, 0),
    ] {
        let display = windows_display(value).unwrap();
        assert_eq!(
            display.local_endpoint().unwrap(),
            X11LocalEndpoint::Tcp {
                host: host.into(),
                port
            }
        );
        assert_eq!(display.screen, screen);
    }
    assert!(matches!(
        windows_display("unix:0"),
        Err(X11ForwardingError::InvalidDisplay(_))
    ));
}

pub(super) async fn prepare_external(policy: X11ForwardPolicy) -> X11Result<X11PreparedForwarding> {
    let value = explicit_display().unwrap_or_else(|| ":0".into());
    let display = windows_display(&value)?;
    if !display.local_endpoint()?.is_loopback_tcp() {
        return crate::prepare::prepare_x11_forwarding_for_display(value, policy).await;
    }
    let env = X11AuthorityEnvironment::from_values(Some(value), std::env::var("XAUTHORITY").ok());
    let resolver = X11LocalAuthorityResolver::new(env, X11AuthorityMatchContext::new());
    let cookie = match tokio::fs::File::open(resolver.authority_path()?).await {
        Ok(file) => {
            use tokio::io::AsyncReadExt;
            const MAX_AUTHORITY_BYTES: u64 = 1024 * 1024;
            let mut bytes = Zeroizing::new(Vec::new());
            file.take(MAX_AUTHORITY_BYTES + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| X11ForwardingError::AuthorityFileUnavailable("local".into()))?;
            if bytes.len() as u64 > MAX_AUTHORITY_BYTES {
                return Err(X11ForwardingError::AuthorityFileUnavailable("local".into()));
            }
            let entries = parse_xauthority_file(&bytes)?;
            select_xauthority_entry(&entries, &display, &resolver.context).map(|e| e.cookie.clone())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(X11ForwardingError::AuthorityFileUnavailable("local".into())),
    };
    if cookie.is_none() && matches!(resolver.env.authority_file, X11AuthorityFile::Path(_)) {
        return Err(X11ForwardingError::MissingAuthEntry);
    }
    prepare_local(display, cookie, policy).await
}

async fn prepare_local(
    display: X11Display,
    cookie: Option<X11AuthCookie>,
    policy: X11ForwardPolicy,
) -> X11Result<X11PreparedForwarding> {
    let endpoint = display.local_endpoint()?;
    let X11LocalEndpoint::Tcp { host, port } = &endpoint else {
        return Err(X11ForwardingError::MissingDisplay);
    };
    let real = timeout(AUTH_TIMEOUT, async {
        let stream = TcpStream::connect((host.as_str(), *port))
            .await
            .map_err(|_| X11ForwardingError::MissingDisplay)?;
        security::authorize(stream, cookie, policy).await
    })
    .await
    .map_err(|_| X11ForwardingError::XauthTimedOut)??;
    let auth = X11AuthMaterial::mit_magic_cookie(real);
    let config = X11ForwardConfig::new(display).with_policy(policy);
    Ok(X11PreparedForwarding {
        endpoint,
        request: config.ssh_request(&auth),
        auth,
        acceptance_timeout: policy.timeout_millis.map(Duration::from_millis),
    })
}
