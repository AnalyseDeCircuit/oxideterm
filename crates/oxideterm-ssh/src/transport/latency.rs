// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::sync::Weak;

const DEFAULT_INTERVAL: Duration = Duration::from_secs(10);
pub const SSH_LATENCY_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshLatencySnapshot {
    Pending,
    Measured { millis: u64, measured_at: Instant },
    Timeout,
    Unavailable,
    Unsupported,
    Stale,
}

struct LatencyEntry {
    transport: Weak<PooledSshConnection>,
    sample: Arc<RwLock<SshLatencySnapshot>>,
    started_at: Option<Instant>,
    task: Option<tokio::task::JoinHandle<()>>,
    published: SshLatencySnapshot,
}

impl Drop for LatencyEntry {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Owned by the workspace runtime, never by an individual terminal consumer.
pub struct SshLatencyMonitor {
    interval: Duration,
    entries: HashMap<String, LatencyEntry>,
    visible: HashMap<String, Instant>,
    suspended: bool,
    paused: bool,
}

impl Default for SshLatencyMonitor {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            visible: HashMap::new(),
            suspended: false,
            paused: false,
            interval: DEFAULT_INTERVAL,
        }
    }
}

impl SshLatencyMonitor {
    pub fn set_interval_secs(&mut self, seconds: u16) {
        self.interval = Duration::from_secs(u64::from(seconds.max(5)));
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        let suspended = !enabled;
        if self.suspended == suspended {
            return;
        }
        self.suspended = suspended;
        self.visible.clear();
        // A sent global request cannot be unsent. Drain its reply before another
        // probe, even across rapid off/on toggles, to keep reply slots bounded.
        self.entries
            .retain(|_, entry| entry.task.as_ref().is_some_and(|task| !task.is_finished()));
    }

    /// Pauses launching new probes (e.g. when all windows are hidden or occluded)
    /// while preserving cached snapshots and draining already in-flight replies.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn has_pending_work(&self, registry: &SshConnectionRegistry) -> bool {
        if self
            .entries
            .values()
            .any(|entry| entry.task.as_ref().is_some_and(|task| !task.is_finished()))
        {
            return true;
        }
        if self.suspended || self.paused {
            return false;
        }
        registry.list().into_iter().any(|info| {
            if !matches!(info.state, ConnectionState::Active | ConnectionState::Idle)
                || !info
                    .consumers
                    .iter()
                    .any(|c| matches!(c, ConnectionConsumer::Terminal(_)))
            {
                return false;
            }
            let Some(handle) = registry.get(&info.connection_id) else {
                return false;
            };
            if handle
                .config()
                .ssh_channel_strategy
                .requires_dedicated_consumers()
            {
                return false;
            }
            handle
                .physical::<PooledSshConnection>()
                .is_some_and(|transport| !transport.target.is_closed())
        })
    }

    pub fn mark_visible(&mut self, connection_id: &str) {
        self.visible
            .insert(connection_id.to_owned(), Instant::now());
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.visible.clear();
    }

    pub fn snapshot(&self, handle: &SshConnectionHandle) -> SshLatencySnapshot {
        if self.suspended
            || !matches!(
                handle.state(),
                ConnectionState::Active | ConnectionState::Idle
            )
        {
            return SshLatencySnapshot::Unavailable;
        }
        if handle
            .config()
            .ssh_channel_strategy
            .requires_dedicated_consumers()
        {
            return SshLatencySnapshot::Unsupported;
        }
        let Some(transport) = handle.physical::<PooledSshConnection>() else {
            return SshLatencySnapshot::Unavailable;
        };
        if transport.target.is_closed() {
            return SshLatencySnapshot::Unavailable;
        }
        let Some(entry) = self.entries.get(handle.connection_id()) else {
            return SshLatencySnapshot::Pending;
        };
        // Reconnect may replace the transport without replacing its registry id.
        if !Weak::ptr_eq(&entry.transport, &Arc::downgrade(&transport)) {
            return SshLatencySnapshot::Pending;
        }
        let sample = *entry.sample.read();
        match sample {
            SshLatencySnapshot::Measured { measured_at, .. }
                if measured_at.elapsed() > self.interval * 6 =>
            {
                SshLatencySnapshot::Stale
            }
            _ => sample,
        }
    }

    pub fn refresh(
        &mut self,
        registry: &SshConnectionRegistry,
        runtime: &tokio::runtime::Handle,
    ) -> bool {
        let now = Instant::now();
        let previous_count = self.entries.len();
        let mut changed = false;
        let mut retained = HashSet::new();
        for info in registry.list() {
            if !matches!(info.state, ConnectionState::Active | ConnectionState::Idle)
                || !info
                    .consumers
                    .iter()
                    .any(|c| matches!(c, ConnectionConsumer::Terminal(_)))
            {
                continue;
            }
            let Some(handle) = registry.get(&info.connection_id) else {
                continue;
            };
            if handle
                .config()
                .ssh_channel_strategy
                .requires_dedicated_consumers()
            {
                continue;
            }
            let Some(transport) = handle.physical::<PooledSshConnection>() else {
                continue;
            };
            if transport.target.is_closed() {
                continue;
            }
            retained.insert(info.connection_id.clone());
            let identity = Arc::downgrade(&transport);
            if self
                .entries
                .get(&info.connection_id)
                .is_some_and(|e| !Weak::ptr_eq(&e.transport, &identity))
            {
                self.entries.remove(&info.connection_id);
                changed = true;
            }
            if self.suspended {
                continue;
            }
            if self.paused {
                if let Some(entry) = self.entries.get_mut(&info.connection_id) {
                    let sample = *entry.sample.read();
                    if sample != entry.published {
                        entry.published = sample;
                        changed = true;
                    }
                }
                continue;
            }
            let entry = self
                .entries
                .entry(info.connection_id.clone())
                .or_insert_with(|| LatencyEntry {
                    transport: identity,
                    sample: Arc::new(RwLock::new(SshLatencySnapshot::Pending)),
                    started_at: None,
                    task: None,
                    published: SshLatencySnapshot::Pending,
                });
            let sample = *entry.sample.read();
            if sample != entry.published {
                entry.published = sample;
                changed = true;
            }
            let interval = if self
                .visible
                .get(&info.connection_id)
                .is_some_and(|at| now.duration_since(*at) < self.interval * 2)
            {
                self.interval
            } else {
                self.interval * 3
            };
            if entry.task.as_ref().is_some_and(|task| !task.is_finished())
                || entry
                    .started_at
                    .is_some_and(|at| now.duration_since(at) < interval)
            {
                continue;
            }
            entry.started_at = Some(now);
            let sample = entry.sample.clone();
            let transport_for_rtt = transport.clone();
            entry.task = Some(runtime.spawn(async move {
                measure_reply(
                    async {
                        // Either protocol success or rejection proves the peer replied. Unlike
                        // send_keepalive, this API also reports a closed reply channel as an error.
                        match transport
                            .target
                            .send_global_request("keepalive@openssh.com", &[], true)
                            .await
                        {
                            Ok(_) | Err(russh::Error::RequestDenied) => Ok(()),
                            Err(error) => Err(error),
                        }
                    },
                    sample,
                    Some(transport_for_rtt),
                )
                .await;
            }));
        }
        self.entries.retain(|id, entry| {
            retained.contains(id)
                && (!self.suspended || entry.task.as_ref().is_some_and(|task| !task.is_finished()))
        });
        self.visible
            .retain(|id, at| retained.contains(id) && now.duration_since(*at) < self.interval * 2);
        changed || previous_count != self.entries.len()
    }
}

async fn measure_reply(
    reply: impl Future<Output = Result<(), russh::Error>>,
    sample: Arc<RwLock<SshLatencySnapshot>>,
    transport: Option<Arc<PooledSshConnection>>,
) {
    let started = Instant::now();
    tokio::pin!(reply);
    let result = match timeout(SSH_LATENCY_TIMEOUT, &mut reply).await {
        Ok(result) => result,
        Err(_) => {
            *sample.write() = SshLatencySnapshot::Timeout;
            // Keep at most one unanswered request per transport. Dropping and retrying
            // would accumulate global-request reply slots on silent servers.
            reply.await
        }
    };
    *sample.write() = match result {
        Ok(()) => {
            let millis = (started.elapsed().as_millis() as u64).max(1);
            let measured_at = Instant::now();
            if let Some(transport) = transport {
                transport.record_rtt(Duration::from_millis(millis), measured_at);
            }
            SshLatencySnapshot::Measured {
                millis,
                measured_at,
            }
        }
        Err(_) => SshLatencySnapshot::Unavailable,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn live_transport_shares_samples_and_discards_retired_results() {
        struct Peer;
        impl russh::server::Handler for Peer {
            type Error = russh::Error;
            async fn auth_none(&mut self, _: &str) -> Result<russh::server::Auth, Self::Error> {
                Ok(russh::server::Auth::Accept)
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
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let session = russh::server::run_stream(
                Arc::new(russh::server::Config {
                    keys: vec![key],
                    ..Default::default()
                }),
                stream,
                Peer,
            )
            .await
            .unwrap();
            let _ = session.await;
        });
        let registry = SshConnectionRegistry::default();
        let mut config = SshConfig::password("127.0.0.1", port, "fixture", "synthetic-password");
        config.expected_host_key_fingerprint = Some(fingerprint);
        config.trust_host_key = Some(false);
        let handle = timeout(
            Duration::from_secs(5),
            SshTransportClient::new(config.clone()).connect_node_with_registry(
                registry.clone(),
                ConnectionConsumer::Terminal("first".into()),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        registry.mark_state(handle.connection_id(), ConnectionState::Active);
        let second = registry.acquire(config, ConnectionConsumer::Terminal("second".into()));
        assert_eq!(second.connection_id(), handle.connection_id());
        let mut monitor = SshLatencyMonitor::default();
        monitor.set_enabled(false);
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        assert!(
            monitor.entries.is_empty(),
            "disabled sampling must not create a probe"
        );
        assert_eq!(monitor.snapshot(&handle), SshLatencySnapshot::Unavailable);
        assert!(
            !handle
                .physical::<PooledSshConnection>()
                .unwrap()
                .target
                .is_closed()
        );
        monitor.set_enabled(true);
        monitor.mark_visible(handle.connection_id());
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        let started = monitor.entries[handle.connection_id()].started_at;
        monitor.set_enabled(false);
        monitor.set_enabled(true);
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        assert_eq!(monitor.entries[handle.connection_id()].started_at, started);
        let task = monitor
            .entries
            .get_mut(handle.connection_id())
            .unwrap()
            .task
            .take()
            .unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        let sample = monitor.snapshot(&handle);
        assert!(matches!(
            sample,
            SshLatencySnapshot::Measured {
                millis: 1..=3000,
                ..
            }
        ));
        assert_eq!(monitor.snapshot(&second), sample);

        *monitor.entries[handle.connection_id()].sample.write() = SshLatencySnapshot::Measured {
            millis: 128,
            measured_at: Instant::now() - Duration::from_secs(61),
        };
        assert_eq!(monitor.snapshot(&handle), SshLatencySnapshot::Stale);
        let id = handle.connection_id();
        let previous_start = Instant::now() - Duration::from_secs(12);
        monitor.entries.get_mut(id).unwrap().started_at = Some(previous_start);
        monitor.set_interval_secs(30);
        monitor.mark_visible(id);
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        assert_eq!(monitor.entries[id].started_at, Some(previous_start));
        monitor.set_interval_secs(10);
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        assert!(monitor.entries[id].started_at.unwrap() > previous_start);
        handle.clear_physical().await;
        assert_eq!(monitor.snapshot(&handle), SshLatencySnapshot::Unavailable);
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        assert!(monitor.entries.is_empty());
        server.abort();
    }

    #[tokio::test]
    async fn dedicated_devices_do_not_start_latency_probes() {
        let registry = SshConnectionRegistry::default();
        let mut config = SshConfig::password("device.example", 22, "fixture", "synthetic-password");
        config.ssh_channel_strategy =
            oxideterm_connections::SshChannelStrategy::DedicatedPerConsumer;
        let handle = registry.acquire(config, ConnectionConsumer::Terminal("fixture".into()));
        registry.mark_state(handle.connection_id(), ConnectionState::Active);
        let mut monitor = SshLatencyMonitor::default();
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        assert_eq!(monitor.snapshot(&handle), SshLatencySnapshot::Unsupported);
        assert!(monitor.entries.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn latency_waits_for_reply_and_recovers_after_timeout() {
        let sample = Arc::new(RwLock::new(SshLatencySnapshot::Pending));
        let (send, receive) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(measure_reply(
            async move { receive.await.map_err(|_| russh::Error::Disconnect) },
            sample.clone(),
            None,
        ));
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(128)).await;
        assert_eq!(*sample.read(), SshLatencySnapshot::Pending);
        send.send(()).unwrap();
        task.await.unwrap();
        assert!(matches!(
            *sample.read(),
            SshLatencySnapshot::Measured { millis: 128, .. }
        ));

        let (send, receive) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(measure_reply(
            async move { receive.await.map_err(|_| russh::Error::Disconnect) },
            sample.clone(),
            None,
        ));
        tokio::task::yield_now().await;
        tokio::time::advance(SSH_LATENCY_TIMEOUT).await;
        tokio::task::yield_now().await;
        assert_eq!(*sample.read(), SshLatencySnapshot::Timeout);
        assert!(!task.is_finished());
        drop(send);
        task.await.unwrap();
        assert_eq!(*sample.read(), SshLatencySnapshot::Unavailable);

        let (send, receive) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(measure_reply(
            async move { receive.await.map_err(|_| russh::Error::Disconnect) },
            sample.clone(),
            None,
        ));
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(16)).await;
        tokio::task::yield_now().await;
        assert_eq!(*sample.read(), SshLatencySnapshot::Timeout);
        send.send(()).unwrap();
        task.await.unwrap();
        assert!(matches!(
            *sample.read(),
            SshLatencySnapshot::Measured { millis: 16_000, .. }
        ));
    }

    #[tokio::test]
    async fn entry_drop_cancels_unanswered_probe() {
        let (send, receive) = tokio::sync::oneshot::channel();
        let mut entry = LatencyEntry {
            transport: Weak::new(),
            sample: Arc::new(RwLock::new(SshLatencySnapshot::Pending)),
            started_at: None,
            task: None,
            published: SshLatencySnapshot::Pending,
        };
        entry.task = Some(tokio::spawn(measure_reply(
            async move { receive.await.map_err(|_| russh::Error::Disconnect) },
            entry.sample.clone(),
            None,
        )));
        tokio::task::yield_now().await;
        let mut monitor = SshLatencyMonitor::default();
        monitor.entries.insert("unanswered".into(), entry);
        monitor.set_enabled(false);
        tokio::task::yield_now().await;
        assert!(
            !send.is_closed(),
            "disabling must drain the already-sent request"
        );
        monitor.set_enabled(true);
        assert!(
            !send.is_closed(),
            "re-enabling must not replace the pending request"
        );
        monitor.clear();
        tokio::task::yield_now().await;
        assert!(send.send(()).is_err());
    }
}
