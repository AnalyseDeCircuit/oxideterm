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

impl LatencyEntry {
    fn latest(&self, transport: &PooledSshConnection) -> SshLatencySnapshot {
        let sample = *self.sample.read();
        let Some((rtt, measured_at)) = *transport.last_rtt.read() else {
            return sample;
        };
        // Never conceal a more recent timeout with a previous success.
        if self.started_at.is_some_and(|start| start > measured_at) {
            return sample;
        }
        SshLatencySnapshot::Measured {
            millis: (rtt.as_millis() as u64).max(1),
            measured_at,
        }
    }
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

    fn target(registry: &SshConnectionRegistry, id: &str) -> Option<Arc<PooledSshConnection>> {
        let handle = registry.get(id)?;
        if !matches!(
            handle.state(),
            ConnectionState::Active | ConnectionState::Idle
        ) || !handle.has_terminal_consumer()
            || handle
                .config()
                .ssh_channel_strategy
                .requires_dedicated_consumers()
        {
            return None;
        }
        handle
            .physical::<PooledSshConnection>()
            .filter(|transport| !transport.target.is_closed())
    }

    pub fn has_pending_work(&self, registry: &SshConnectionRegistry) -> bool {
        !self.suspended
            && !self.paused
            && self.visible.iter().any(|(id, at)| {
                at.elapsed() < self.interval * 2 && Self::target(registry, id).is_some()
            })
    }

    pub fn visible_connections(&self) -> std::collections::HashSet<String> {
        self.visible
            .iter()
            .filter(|(_, at)| at.elapsed() < self.interval * 2)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn mark_visible(&mut self, connection_id: &str) {
        if let Some(at) = self.visible.get_mut(connection_id) {
            *at = Instant::now();
        } else {
            self.visible
                .insert(connection_id.to_owned(), Instant::now());
        }
    }

    pub fn clear_visible(&mut self) {
        self.visible.clear();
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
            return match *transport.last_rtt.read() {
                Some((rtt, measured_at)) if measured_at.elapsed() <= self.interval * 6 => {
                    SshLatencySnapshot::Measured {
                        millis: (rtt.as_millis() as u64).max(1),
                        measured_at,
                    }
                }
                _ => SshLatencySnapshot::Pending,
            };
        };
        // Reconnect may replace the transport without replacing its registry id.
        if !Weak::ptr_eq(&entry.transport, &Arc::downgrade(&transport)) {
            return SshLatencySnapshot::Pending;
        }
        let sample = entry.latest(&transport);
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
        // A hidden chip never starts a request. Retain only live outstanding
        // replies and displayed transports, not a snapshot of the entire registry.
        self.visible
            .retain(|_, at| now.duration_since(*at) < self.interval * 2);
        self.entries.retain(|id, entry| {
            (self.visible.contains_key(id)
                || entry.task.as_ref().is_some_and(|task| !task.is_finished()))
                && Self::target(registry, id).is_some_and(|transport| {
                    Weak::ptr_eq(&entry.transport, &Arc::downgrade(&transport))
                })
        });
        if self.suspended || self.paused {
            return previous_count != self.entries.len();
        }
        for id in self.visible.keys() {
            let Some(transport) = Self::target(registry, id) else {
                continue;
            };
            let entry = self
                .entries
                .entry(id.clone())
                .or_insert_with(|| LatencyEntry {
                    transport: Arc::downgrade(&transport),
                    sample: Arc::new(RwLock::new(SshLatencySnapshot::Pending)),
                    started_at: None,
                    task: None,
                    published: SshLatencySnapshot::Pending,
                });
            let sample = entry.latest(&transport);
            if sample != entry.published {
                entry.published = sample;
                changed = true;
            }
            if entry.task.as_ref().is_some_and(|task| !task.is_finished())
                || entry
                    .started_at
                    .is_some_and(|at| now.duration_since(at) < self.interval)
                || transport.recent_rtt(self.interval).is_some()
            {
                continue;
            }
            entry.started_at = Some(now);
            let sample = entry.sample.clone();
            entry.task = Some(runtime.spawn(async move {
                measure_reply(
                    async {
                        match transport.round_trip(false).await {
                            KeepaliveProbeResult::Ok => Ok(()),
                            _ => Err(russh::Error::Disconnect),
                        }
                    },
                    sample,
                    Some(transport.clone()),
                )
                .await;
            }));
        }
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
            // A joined request may have started earlier than this display waiter.
            let (elapsed, measured_at) = transport
                .and_then(|transport| *transport.last_rtt.read())
                .unwrap_or_else(|| (started.elapsed(), Instant::now()));
            let millis = (elapsed.as_millis() as u64).max(1);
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

        let pooled = handle.physical::<PooledSshConnection>().unwrap();
        let first = pooled.round_trip(false);
        let second_waiter = pooled.round_trip(false);
        assert!(first.ptr_eq(&second_waiter));
        let after_wake = pooled.round_trip(true);
        assert!(!first.ptr_eq(&after_wake));
        let (a, b, fresh) = tokio::join!(first, second_waiter, after_wake);
        assert_eq!([a, b, fresh], [KeepaliveProbeResult::Ok; 3]);
        let id = handle.connection_id();
        let previous_start = Instant::now() - Duration::from_secs(12);
        monitor.entries.get_mut(id).unwrap().started_at = Some(previous_start);
        monitor.mark_visible(id);
        assert_eq!(
            handle.probe_alive(Duration::from_secs(3)).await,
            KeepaliveProbeResult::Ok
        );
        monitor.refresh(&registry, &tokio::runtime::Handle::current());
        assert_eq!(monitor.entries[id].started_at, Some(previous_start));
        let (rtt, measured_at) = pooled.last_rtt.read().unwrap();
        assert_eq!(
            monitor.snapshot(&second),
            SshLatencySnapshot::Measured {
                millis: rtt.as_millis() as u64,
                measured_at
            }
        );
        // Age the physical sample too, not just the monitor's private result.
        pooled.record_rtt(
            Duration::from_millis(128),
            Instant::now() - Duration::from_secs(61),
        );
        *monitor.entries[handle.connection_id()].sample.write() = SshLatencySnapshot::Measured {
            millis: 128,
            measured_at: Instant::now() - Duration::from_secs(61),
        };
        assert_eq!(monitor.snapshot(&handle), SshLatencySnapshot::Stale);
        monitor.clear_visible();
        assert!(!monitor.has_pending_work(&registry));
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
