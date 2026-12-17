// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::Sender,
    },
    time::Duration,
};

use oxideterm_ssh::{ConnectionState, ConnectionTransportStatus, SshConnectionHandle};
use tokio::{sync::oneshot, task::JoinHandle};

use crate::{
    DetectedPort, ForwardEvent, ForwardEventDeliverySender, PortDetectionSnapshot,
    detection::{
        PORT_SCAN_MAX_OUTPUT_SIZE, PORT_SCAN_TIMEOUT_SECS, REMOTE_OS_PROBE_TIMEOUT_SECS,
        REMOTE_OS_PROBE_UNIX, REMOTE_OS_PROBE_WINDOWS, RemotePortScanPlatform,
    },
};

const PROFILER_INTERVAL: Duration = Duration::from_secs(10);
const PROFILER_CHANNEL_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const PROFILER_SAMPLE_TIMEOUT: Duration = Duration::from_secs(PORT_SCAN_TIMEOUT_SECS);
const PROFILER_END_MARKER: &str = "===END===";
const PROFILER_MAX_CONSECUTIVE_FAILURES: u32 = 3;
const PROFILER_INIT_UNIX: &str =
    "export PS1=''; export PS2=''; stty -echo 2>/dev/null; export LANG=C\n";
const PROFILER_INIT_WINDOWS: &str = "set PROMPT=\r\n";

#[derive(Debug)]
pub struct PortDetectionProfiler {
    connection_id: String,
    detected_ports: Arc<Mutex<Vec<DetectedPort>>>,
    ignored_ports: Arc<Mutex<HashSet<u16>>>,
    has_scanned: Arc<AtomicBool>,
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
        let detected_ports = Arc::new(Mutex::new(Vec::new()));
        let ignored_ports = Arc::new(Mutex::new(HashSet::new()));
        let has_scanned = Arc::new(AtomicBool::new(false));
        let lifecycle = Arc::new(AtomicU8::new(ProfilerLifecycle::Running.as_u8()));
        let (stop_tx, stop_rx) = oneshot::channel();
        let task_detected_ports = detected_ports.clone();
        let task_ignored_ports = ignored_ports.clone();
        let task_has_scanned = has_scanned.clone();
        let task_lifecycle = lifecycle.clone();
        let task_connection_id = connection_id.clone();
        let task = tokio::spawn(async move {
            let _lease = lease;
            profiler_loop(
                task_connection_id,
                ssh_connection,
                event_tx,
                task_detected_ports,
                task_ignored_ports,
                task_has_scanned,
                task_lifecycle,
                stop_rx,
            )
            .await;
        });

        Self {
            connection_id,
            detected_ports,
            ignored_ports,
            has_scanned,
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
        self.detected_ports
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn snapshot(&self) -> PortDetectionSnapshot {
        PortDetectionSnapshot {
            new_ports: Vec::new(),
            closed_ports: Vec::new(),
            all_ports: self.detected_ports(),
            // Stay false until the first remote sample finishes so the Forwards
            // UI keeps showing "scanning" instead of an empty completed list.
            has_scanned: self.has_scanned.load(Ordering::Acquire),
        }
    }

    pub fn ignore_port(&self, port: u16) {
        self.ignored_ports
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(port);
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
    detected_ports: Arc<Mutex<Vec<DetectedPort>>>,
    ignored_ports: Arc<Mutex<HashSet<u16>>>,
    has_scanned: Arc<AtomicBool>,
    lifecycle: Arc<AtomicU8>,
    mut stop_rx: oneshot::Receiver<()>,
) {
    let platform = match detect_remote_port_scan_platform(&ssh_connection).await {
        Some(platform) => platform,
        None => {
            lifecycle.store(ProfilerLifecycle::Degraded.as_u8(), Ordering::Release);
            return;
        }
    };
    let scan_command = platform.scan_command();
    let shell_command = format!("{scan_command}\n");
    let init_command = match platform {
        RemotePortScanPlatform::Windows => PROFILER_INIT_WINDOWS,
        _ => PROFILER_INIT_UNIX,
    };
    let mut transport = open_profiler_transport(&ssh_connection, platform, init_command).await;

    let mut previous_ports = HashSet::new();
    let mut initial_scan = true;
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
                if consecutive_failures >= PROFILER_MAX_CONSECUTIVE_FAILURES {
                    lifecycle.store(ProfilerLifecycle::Degraded.as_u8(), Ordering::Release);
                    tracing::warn!("port detection profiler degraded for {connection_id} after {consecutive_failures} consecutive failures");
                    continue;
                }
                let sample_result = match &mut transport {
                    ProfilerTransport::Exec => ssh_connection
                        .run_command(scan_command, PROFILER_SAMPLE_TIMEOUT, PORT_SCAN_MAX_OUTPUT_SIZE)
                        .await,
                    ProfilerTransport::Shell(shell) => {
                        match shell
                            .sample_until(
                                &shell_command,
                                PROFILER_END_MARKER,
                                PROFILER_SAMPLE_TIMEOUT,
                                PORT_SCAN_MAX_OUTPUT_SIZE,
                            )
                            .await
                        {
                            Ok(output) => Ok(output),
                            Err(error) if platform != RemotePortScanPlatform::Windows => {
                                // Non-PTY persistent shells block on login shells such as Fish.
                                // Promote to one-shot exec if exec succeeds so periodic scans stop timing out.
                                match ssh_connection
                                    .run_command(
                                        scan_command,
                                        PROFILER_SAMPLE_TIMEOUT,
                                        PORT_SCAN_MAX_OUTPUT_SIZE,
                                    )
                                    .await
                                {
                                    Ok(output) => {
                                        let _ = tokio::time::timeout(
                                            PROFILER_SAMPLE_TIMEOUT,
                                            shell.close(),
                                        )
                                        .await;
                                        transport = ProfilerTransport::Exec;
                                        tracing::debug!(
                                            "port detection profiler switched to one-shot exec for {connection_id} after persistent shell error: {error}"
                                        );
                                        Ok(output)
                                    }
                                    Err(_) => Err(error),
                                }
                            }
                            Err(error) => Err(error),
                        }
                    }
                };
                let output = match sample_result {
                    Ok(output) => {
                        consecutive_failures = 0;
                        lifecycle.store(ProfilerLifecycle::Running.as_u8(), Ordering::Release);
                        output
                    }
                    Err(error) => {
                        consecutive_failures += 1;
                        tracing::warn!(
                            "port detection profiler sample failed for {connection_id} ({consecutive_failures}/{PROFILER_MAX_CONSECUTIVE_FAILURES}): {error}"
                        );
                        if matches!(transport, ProfilerTransport::Shell(_)) {
                            transport =
                                open_profiler_transport(&ssh_connection, platform, init_command)
                                    .await;
                            tracing::debug!("port detection profiler reopened sampling transport for {connection_id}");
                        }
                        continue;
                    }
                };
                if !output.contains(PROFILER_END_MARKER) {
                    tracing::warn!("port detection profiler sample for {connection_id} was truncated; skipping diff");
                    continue;
                }
                let current_ports = crate::detection::parse_listening_ports(&output, platform);
                let current_port_numbers = current_ports.iter().map(|port| port.port).collect::<HashSet<_>>();
                if initial_scan {
                    previous_ports = current_port_numbers;
                    *detected_ports.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                        current_ports.clone();
                    has_scanned.store(true, Ordering::Release);
                    initial_scan = false;
                    // Publish the baseline without marking every listener as "new"
                    // so the Forwards page can render immediately.
                    let _ = event_tx.send(ForwardEvent::PortDetected {
                        connection_id: connection_id.clone(),
                        new_ports: Vec::new(),
                        closed_ports: Vec::new(),
                        all_ports: current_ports,
                    });
                    continue;
                }

                let new_port_numbers = current_port_numbers
                    .difference(&previous_ports)
                    .copied()
                    .collect::<HashSet<_>>();
                let closed_port_numbers = previous_ports
                    .difference(&current_port_numbers)
                    .copied()
                    .collect::<HashSet<_>>();
                let ignored = ignored_ports
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                let new_ports = current_ports
                    .iter()
                    .filter(|port| {
                        new_port_numbers.contains(&port.port)
                            && port.port != 22
                            && !ignored.contains(&port.port)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let closed_ports = closed_port_numbers
                    .iter()
                    .map(|port| DetectedPort {
                        port: *port,
                        bind_addr: String::new(),
                        process_name: None,
                        pid: None,
                    })
                    .collect::<Vec<_>>();
                *detected_ports.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = current_ports.clone();
                previous_ports = current_port_numbers;
                if !new_ports.is_empty() || !closed_ports.is_empty() {
                    let _ = event_tx.send(ForwardEvent::PortDetected {
                        connection_id: connection_id.clone(),
                        new_ports,
                        closed_ports,
                        all_ports: current_ports,
                    });
                }
            }
            _ = &mut stop_rx => {
                break;
            }
        }
    }
    if let ProfilerTransport::Shell(mut shell) = transport {
        let _ = shell.close().await;
    }
    lifecycle.store(ProfilerLifecycle::Stopped.as_u8(), Ordering::Release);
}

enum ProfilerTransport {
    Shell(oxideterm_ssh::SshShellChannel),
    Exec,
}

async fn open_profiler_transport(
    ssh_connection: &SshConnectionHandle,
    platform: RemotePortScanPlatform,
    init_command: &str,
) -> ProfilerTransport {
    // Non-PTY Fish buffers stdin until EOF, so persistent shell channels time out
    // on every tick. Use one-shot exec directly when Fish is already detected.
    if platform != RemotePortScanPlatform::Windows && ssh_connection.remote_login_shell_is_fish() {
        return ProfilerTransport::Exec;
    }
    match open_profiler_shell(ssh_connection, init_command).await {
        Ok(shell) => ProfilerTransport::Shell(shell),
        Err(error) => {
            tracing::debug!("port detection profiler using one-shot exec fallback: {error}");
            ProfilerTransport::Exec
        }
    }
}

async fn open_profiler_shell(
    ssh_connection: &SshConnectionHandle,
    init_command: &str,
) -> Result<oxideterm_ssh::SshShellChannel, oxideterm_ssh::SshTransportError> {
    tokio::time::timeout(
        PROFILER_CHANNEL_OPEN_TIMEOUT,
        ssh_connection.open_persistent_shell_channel(init_command),
    )
    .await
    .map_err(|_| oxideterm_ssh::SshTransportError::Timeout)?
}

async fn detect_remote_port_scan_platform(
    ssh_connection: &SshConnectionHandle,
) -> Option<RemotePortScanPlatform> {
    if !connection_is_profileable(ssh_connection).await {
        return None;
    }
    match ssh_connection
        .run_command(
            REMOTE_OS_PROBE_UNIX,
            Duration::from_secs(REMOTE_OS_PROBE_TIMEOUT_SECS),
            PORT_SCAN_MAX_OUTPUT_SIZE,
        )
        .await
    {
        Ok(output) => {
            let platform = crate::detection::classify_remote_platform(&output);
            if platform == RemotePortScanPlatform::Unknown {
                detect_windows_port_scan_platform(ssh_connection).await
            } else {
                Some(platform)
            }
        }
        Err(_) => detect_windows_port_scan_platform(ssh_connection).await,
    }
}

async fn detect_windows_port_scan_platform(
    ssh_connection: &SshConnectionHandle,
) -> Option<RemotePortScanPlatform> {
    match ssh_connection
        .run_command(
            REMOTE_OS_PROBE_WINDOWS,
            Duration::from_secs(REMOTE_OS_PROBE_TIMEOUT_SECS),
            PORT_SCAN_MAX_OUTPUT_SIZE,
        )
        .await
    {
        Ok(output) => {
            let platform = crate::detection::classify_remote_platform(&output);
            if platform == RemotePortScanPlatform::Windows {
                Some(RemotePortScanPlatform::Windows)
            } else {
                Some(RemotePortScanPlatform::Unknown)
            }
        }
        Err(_) => None,
    }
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
