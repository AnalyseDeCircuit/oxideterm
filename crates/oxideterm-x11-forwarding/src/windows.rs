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
};

const AUTH_TIMEOUT: Duration = Duration::from_secs(5);

/// The workspace owns the approved executable. SSH consumers share one lazy
/// server, independent of the lifetime of any particular tab or connection.
#[derive(Clone, Default)]
pub struct WindowsX11Runtime(Arc<Mutex<Option<Arc<Provider>>>>);

impl std::fmt::Debug for WindowsX11Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WindowsX11Runtime")
    }
}

struct Provider {
    executable: PathBuf,
    retired: AtomicBool,
    server: tokio::sync::Mutex<Option<server::Server>>,
}

impl WindowsX11Runtime {
    /// Revoke admission synchronously. Plugin replacement joins the worker
    /// before touching executable files, without blocking the UI thread.
    pub fn configure(&self, executable: Option<PathBuf>) -> Option<std::thread::JoinHandle<()>> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.as_ref().map(|p| &p.executable) == executable.as_ref() {
            return None;
        }
        let previous = current.take();
        *current = executable.map(|executable| {
            Arc::new(Provider {
                executable,
                retired: AtomicBool::new(false),
                server: Default::default(),
            })
        });
        let previous = previous?;
        previous.retired.store(true, Ordering::Release);
        Some(std::thread::spawn(move || {
            previous.server.blocking_lock().take();
        }))
    }

    pub async fn prepare(&self, policy: X11ForwardPolicy) -> X11Result<X11PreparedForwarding> {
        if explicit_display().is_some() {
            return prepare_external(policy).await;
        }
        let provider = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(provider) = provider else {
            return prepare_external(policy).await;
        };
        let mut server = provider.server.lock().await;
        if provider.retired.load(Ordering::Acquire) {
            return Err(X11ForwardingError::LocalServerNotInstalled);
        }
        if server.as_mut().is_none_or(|s| !s.running()) {
            *server = None;
            let candidate = server::Server::start(&provider.executable).await?;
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
