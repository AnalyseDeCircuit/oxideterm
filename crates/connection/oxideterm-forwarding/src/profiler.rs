// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
        mpsc::Sender,
    },
    time::Duration,
};

use oxideterm_connection_monitor::{
    RESOURCE_CHANNEL_OPEN_TIMEOUT, ResourceSampler, shell_init_command,
};
use oxideterm_ssh::{ConnectionState, ConnectionTransportStatus, SshConnectionHandle};
use tokio::{sync::oneshot, task::JoinHandle};

use crate::{
    DetectedPort, ForwardEvent, ForwardEventDeliverySender, PortDetectionSnapshot,
    PortDetectionTracker,
    detection::{PORT_SCAN_MAX_OUTPUT_SIZE, PORT_SCAN_TIMEOUT_SECS},
};

const PROFILER_INTERVAL: Duration = Duration::from_secs(10);
const PROFILER_SAMPLE_TIMEOUT: Duration = Duration::from_secs(PORT_SCAN_TIMEOUT_SECS);
const PROFILER_END_MARKER: &str = "===END===";
const PROFILER_MAX_CONSECUTIVE_FAILURES: u32 = 3;

#[derive(Debug)]
pub struct PortDetectionProfiler {
    connection_id: String,
    tracker: Arc<Mutex<PortDetectionTracker>>,
    lifecycle: Arc<AtomicU8>,
    stop_tx: Mutex<Option<oneshot::Sender<()>>>,
    task: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProfilerLifecycle {
    Running,
    Degraded,
    Stopped,
}

impl ProfilerLifecycle {
    const fn as_u8(self) -> u8 {
        match self {
            Self::Running => 0,
            Self::Degraded => 1,
            Self::Stopped => 2,
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Running,
            1 => Self::Degraded,
            _ => Self::Stopped,
        }
    }
}

impl PortDetectionProfiler {
    pub fn spawn(
        connection_id: String,
        ssh_connection: SshConnectionHandle,
        event_tx: Sender<ForwardEvent>,
    ) -> Self {
        Self::spawn_with_event_delivery(
            connection_id,
            ssh_connection,
            ForwardEventDeliverySender::new(event_tx),
        )
    }

    pub fn spawn_with_event_delivery(
        connection_id: String,
        ssh_connection: SshConnectionHandle,
        event_tx: ForwardEventDeliverySender,
    ) -> Self {
        Self::spawn_with_lease(connection_id, ssh_connection, event_tx, None)
    }

    pub(crate) fn spawn_with_lease(
        connection_id: String,
        ssh_connection: SshConnectionHandle,
        event_tx: ForwardEventDeliverySender,
        lease: Option<oxideterm_ssh::ConnectionConsumerLease>,
    ) -> Self {
        let tracker = Arc::new(Mutex::new(PortDetectionTracker::default()));
        let lifecycle = Arc::new(AtomicU8::new(ProfilerLifecycle::Running.as_u8()));
        let (stop_tx, stop_rx) = oneshot::channel();
        let task_tracker = tracker.clone();
        let task_lifecycle = lifecycle.clone();
        let task_connection_id = connection_id.clone();
        let task = tokio::spawn(async move {
            let _lease = lease;
            profiler_loop(
                task_connection_id,
                ssh_connection,
                event_tx,
                task_tracker,
                task_lifecycle,
                stop_rx,
            )
            .await;
        });

        Self {
            connection_id,
            tracker,
            lifecycle,
            stop_tx: Mutex::new(Some(stop_tx)),
            task: Mutex::new(Some(task)),
        }
    }

    pub fn connection_id(&self) -> &str {
        &self.connection_id
    }

    pub fn is_running(&self) -> bool {
        self.lifecycle() == ProfilerLifecycle::Running
    }

    pub fn is_stopped(&self) -> bool {
        self.lifecycle() == ProfilerLifecycle::Stopped
    }

    pub fn is_degraded(&self) -> bool {
        self.lifecycle() == ProfilerLifecycle::Degraded
    }

    fn lifecycle(&self) -> ProfilerLifecycle {
        ProfilerLifecycle::from_u8(self.lifecycle.load(Ordering::Acquire))
    }

    pub fn detected_ports(&self) -> Vec<DetectedPort> {
        self.snapshot().all_ports
    }

    pub fn snapshot(&self) -> PortDetectionSnapshot {
        self.tracker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot()
    }

    pub fn ignore_port(&self, port: u16) {
        self.tracker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ignore_port(port);
    }

    pub fn stop(&self) {
        self.lifecycle
            .store(ProfilerLifecycle::Stopped.as_u8(), Ordering::Release);
        if let Some(tx) = self
            .stop_tx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = tx.send(());
        }
        if let Some(task) = self
            .task
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            task.abort();
        }
    }
}

impl Drop for PortDetectionProfiler {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn profiler_loop(
    connection_id: String,
    ssh_connection: SshConnectionHandle,
    event_tx: ForwardEventDeliverySender,
    tracker: Arc<Mutex<PortDetectionTracker>>,
    lifecycle: Arc<AtomicU8>,
    mut stop_rx: oneshot::Receiver<()>,
) {
    let Some(env) = ssh_connection.remote_env() else {
        lifecycle.store(ProfilerLifecycle::Degraded.as_u8(), Ordering::Release);
        return;
    };
    let platform = crate::detection::classify_unix_platform(&env.os_type);
    let shell_command = format!("{}\n", platform.scan_command());
    let init = shell_init_command(&env.os_type);
    let mut transport = ssh_connection
        .open_shell(init, RESOURCE_CHANNEL_OPEN_TIMEOUT)
        .await;

    let mut consecutive_failures = 0;
    // Keep the first tick immediate so opening Forwards does not wait a full
    // PROFILER_INTERVAL before the baseline remote sample.
    let mut interval = tokio::time::interval(PROFILER_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = interval.tick() => {
                if !connection_is_profileable(&ssh_connection).await {
                    tracing::debug!("port detection profiler stopped for {connection_id}: SSH connection is no longer active");
                    break;
                }
                let sample_result = match &mut transport {
                    Ok(shell) => shell.sample_until(&shell_command, PROFILER_END_MARKER,
                        PROFILER_SAMPLE_TIMEOUT, PORT_SCAN_MAX_OUTPUT_SIZE).await.map_err(|err| err.to_string()),
                    Err(error) => Err(error.clone()),
                };
                let output = match sample_result {
                    Ok(output) if output.contains(PROFILER_END_MARKER) => output,
                    failed => {
                        consecutive_failures += 1;
                        match &failed {
                            Ok(_) => tracing::warn!("port detection profiler sample for {connection_id} was truncated; skipping diff"),
                            Err(error) => tracing::warn!("port detection profiler sample failed for {connection_id} ({consecutive_failures}/{PROFILER_MAX_CONSECUTIVE_FAILURES}): {error}"),
                        }
                    if consecutive_failures >= PROFILER_MAX_CONSECUTIVE_FAILURES || ssh_connection.command_channel_state().blocked() {
                            lifecycle.store(ProfilerLifecycle::Degraded.as_u8(), Ordering::Release);
                            break;
                        }
                    if failed.is_err() {
                        if let Ok(shell) = &mut transport {
                            let _ = tokio::time::timeout(PROFILER_SAMPLE_TIMEOUT, shell.close()).await;
                        }
                        transport = ssh_connection.open_shell(init, RESOURCE_CHANNEL_OPEN_TIMEOUT).await;
                    }
                        continue;
                    }
                };
                consecutive_failures = 0;
                let ports = crate::detection::parse_listening_ports(&output, platform);
                let update = tracker.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
                    .apply_scan_event(ports);
                if let Some(snapshot) = update {
                    let _ = event_tx.send(ForwardEvent::PortDetected {
                        connection_id: connection_id.clone(),
                        new_ports: snapshot.new_ports,
                        closed_ports: snapshot.closed_ports,
                        all_ports: snapshot.all_ports,
                    });
                }
            }
            _ = &mut stop_rx => {
                break;
            }
        }
    }
    if let Ok(mut shell) = transport {
        let _ = tokio::time::timeout(PROFILER_SAMPLE_TIMEOUT, shell.close()).await;
    }
    // Degraded profilers stay observable until an explicit retry replaces them.
    let _ = lifecycle.compare_exchange(
        ProfilerLifecycle::Running.as_u8(),
        ProfilerLifecycle::Stopped.as_u8(),
        Ordering::Release,
        Ordering::Relaxed,
    );
}

async fn connection_is_profileable(ssh_connection: &SshConnectionHandle) -> bool {
    if matches!(
        ssh_connection.state(),
        ConnectionState::LinkDown
            | ConnectionState::Reconnecting
            | ConnectionState::Disconnecting
            | ConnectionState::Disconnected
            | ConnectionState::Error(_)
    ) {
        return false;
    }

    matches!(
        ssh_connection.transport_status().await,
        ConnectionTransportStatus::Open
    )
}

#[tokio::test]
async fn port_scans_do_not_start_environment_detection() {
    use oxideterm_ssh::{ConnectionConsumer, SshConfig, SshConnectionRegistry};

    let registry = SshConnectionRegistry::default();
    let handle = registry.acquire(
        SshConfig::default(),
        ConnectionConsumer::NodeRouter("ports".into()),
    );
    // A probe on this transport would cache a failure before the registry can identify it.
    handle.set_physical(Arc::new(()));
    let manager = crate::ForwardingManager::new("ports", handle.clone());
    let mut scan = Box::pin(manager.scan_remote_ports());
    tokio::select! {
        biased;
        _ = &mut scan => panic!("a ready node must wait for environment identification"),
        _ = std::future::ready(()) => {}
    }
    assert!(!handle.remote_env_detection_running());
    assert!(handle.remote_env_diagnostics().is_none());
    handle.clear_physical().await;
    assert!(matches!(scan.await, Err(crate::ForwardingError::Ssh(_))));
    handle.set_physical(Arc::new(()));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let profiler =
        PortDetectionProfiler::spawn(handle.connection_id().into(), handle.clone(), sender);
    let task = profiler.task.lock().unwrap().take().unwrap();
    task.await.unwrap();
    assert!(profiler.is_degraded());
    assert!(handle.remote_env_diagnostics().is_none());
}
