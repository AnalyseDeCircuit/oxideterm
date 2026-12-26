// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    EtConnectionState, EtIpFamily, EtSessionCredentials, EtShutdownOutcome, EtTunnelSpec,
    EtTunnelState,
    tunnels::valid_host,
    wire::{self, Event, Request},
};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};
use tokio::{
    process::Command,
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

pub struct EtSessionConfig {
    pub remote_host: String,
    pub remote_port: u16,
    pub ip_family: EtIpFamily,
    pub columns: u16,
    pub rows: u16,
    pub credentials: EtSessionCredentials,
    pub disconnect_timeout_secs: Option<u32>,
    pub local_tunnels: Vec<EtTunnelSpec>,
    pub reverse_tunnels: Vec<EtTunnelSpec>,
    pub env: HashMap<String, String>,
    pub jumphost: bool,
    pub executable: PathBuf,
    pub lease: EtSessionLease,
}

pub enum EtSessionEvent {
    Output(Zeroizing<Vec<u8>>),
    ConnectionStateChanged(EtConnectionState),
    RoundTripEstimate(u16),
    TunnelStateChanged {
        tunnel_id: usize,
        active_connections: usize,
        state: EtTunnelState,
        error: Option<String>,
    },
    ExitStatus(i32),
    Closed(EtShutdownOutcome),
    Failed(String),
}

/// Package management waits for all startup and process owners before replacement.
#[derive(Default)]
pub struct EtPluginSessions {
    state: Mutex<Sessions>,
    completed: Condvar,
}

#[derive(Default)]
struct Sessions {
    blocked: bool,
    next_id: u64,
    active: HashMap<u64, CancellationToken>,
}

impl EtPluginSessions {
    pub fn set_available(&self, available: bool) {
        let mut state = self.state.lock().unwrap();
        state.blocked = !available;
        if !available {
            for cancel in state.active.values() {
                cancel.cancel();
            }
        }
    }

    /// Let the terminal request a graceful close before cancelling a stuck bootstrap.
    pub fn block_new_sessions(&self) {
        self.state.lock().unwrap().blocked = true;
    }

    pub fn finish_shutdown(&self, deadline: std::time::Instant) -> bool {
        let grace = deadline.saturating_duration_since(std::time::Instant::now());
        let (state, _) = self
            .completed
            .wait_timeout_while(
                self.state.lock().unwrap(),
                grace.saturating_sub(std::time::Duration::from_secs(1)),
                |s| !s.active.is_empty(),
            )
            .unwrap();
        if state.active.is_empty() {
            return true;
        }
        drop(state);
        self.set_available(false);
        let (state, _) = self
            .completed
            .wait_timeout_while(
                self.state.lock().unwrap(),
                deadline.saturating_duration_since(std::time::Instant::now()),
                |s| !s.active.is_empty(),
            )
            .unwrap();
        state.active.is_empty()
    }

    pub fn stop(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        self.set_available(false);
        let sessions = self.clone();
        std::thread::spawn(move || {
            let state = sessions.state.lock().unwrap();
            drop(
                sessions
                    .completed
                    .wait_while(state, |state| !state.active.is_empty())
                    .unwrap(),
            );
        })
    }

    pub fn acquire(self: &Arc<Self>) -> Result<EtSessionLease, EtSessionStartError> {
        let mut state = self.state.lock().unwrap();
        if state.blocked {
            return Err(EtSessionStartError::Unavailable);
        }
        state.next_id += 1;
        let id = state.next_id;
        let cancel = CancellationToken::new();
        state.active.insert(id, cancel.clone());
        Ok(EtSessionLease {
            sessions: self.clone(),
            id,
            cancel,
        })
    }
}

/// Acquire before SSH bootstrap so a retiring package cannot launch a stale helper.
pub struct EtSessionLease {
    sessions: Arc<EtPluginSessions>,
    id: u64,
    cancel: CancellationToken,
}

impl EtSessionLease {
    pub fn cancellation(&self) -> EtSessionCancellation {
        EtSessionCancellation(self.cancel.clone())
    }
    pub async fn cancelled(&self) {
        self.cancel.cancelled().await;
    }
}

impl Drop for EtSessionLease {
    fn drop(&mut self) {
        self.sessions.state.lock().unwrap().active.remove(&self.id);
        self.sessions.completed.notify_all();
    }
}

#[derive(Clone)]
pub struct EtSessionCancellation(CancellationToken);

impl EtSessionCancellation {
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

pub struct EtSessionClient {
    commands: mpsc::Sender<Request>,
    events: mpsc::Receiver<EtSessionEvent>,
}

impl EtSessionClient {
    pub async fn send_input(&self, bytes: Vec<u8>) -> Result<(), EtSessionCommandError> {
        let bytes = Zeroizing::new(bytes);
        if bytes.is_empty() {
            return Ok(());
        }
        if bytes.len() <= wire::MAX_FRAME_BYTES {
            return self
                .commands
                .send(Request::Input(bytes))
                .await
                .map_err(|_| EtSessionCommandError);
        }
        for chunk in bytes.chunks(wire::MAX_FRAME_BYTES) {
            self.commands
                .send(Request::Input(Zeroizing::new(chunk.to_vec())))
                .await
                .map_err(|_| EtSessionCommandError)?;
        }
        Ok(())
    }

    pub async fn resize(&self, columns: u16, rows: u16) -> Result<(), EtSessionCommandError> {
        self.commands
            .send(Request::Resize { columns, rows })
            .await
            .map_err(|_| EtSessionCommandError)
    }

    pub async fn next_event(&mut self) -> Option<EtSessionEvent> {
        self.events.recv().await
    }
    pub fn try_next_event(&mut self) -> Option<EtSessionEvent> {
        self.events.try_recv().ok()
    }
}

pub struct EtSessionOwner {
    commands: mpsc::Sender<Request>,
    cancel: CancellationToken,
    task: Option<JoinHandle<()>>,
}

impl EtSessionOwner {
    pub async fn shutdown(mut self, kill_remote: bool) {
        if let Some(mut task) = self.task.take() {
            let graceful = async {
                let _ = self.commands.send(Request::Shutdown { kill_remote }).await;
                let _ = (&mut task).await;
            };
            if tokio::time::timeout(Duration::from_secs(12), graceful)
                .await
                .is_err()
            {
                self.cancel();
                let _ = task.await;
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for EtSessionOwner {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EtSessionStartError {
    #[error("Invalid ET session configuration")]
    InvalidConfig,
    #[error("ET plugin is unavailable")]
    Unavailable,
    #[error("ET plugin could not be started")]
    Launch,
    #[error("ET plugin pipe handshake failed")]
    Protocol,
}

#[derive(Debug, thiserror::Error)]
#[error("ET session is closed")]
pub struct EtSessionCommandError;

pub async fn start_et_session(
    config: EtSessionConfig,
) -> Result<(EtSessionClient, EtSessionOwner), EtSessionStartError> {
    if !valid_host(&config.remote_host)
        || config.remote_port == 0
        || config.columns == 0
        || config.rows == 0
        || config
            .disconnect_timeout_secs
            .is_some_and(|seconds| i32::try_from(seconds).is_err())
        || config
            .local_tunnels
            .iter()
            .any(|rule| rule.validate(false).is_err())
        || config
            .reverse_tunnels
            .iter()
            .any(|rule| rule.validate(true).is_err())
    {
        return Err(EtSessionStartError::InvalidConfig);
    }
    let cancel = config.lease.cancel.clone();
    if cancel.is_cancelled() {
        return Err(EtSessionStartError::Unavailable);
    }
    let (client_id, passkey) = config.credentials.into_parts();
    let start = Request::Start {
        version: wire::PROTOCOL_VERSION,
        host: config.remote_host,
        port: config.remote_port,
        ip_family: config.ip_family,
        columns: config.columns,
        rows: config.rows,
        client_id,
        passkey,
        disconnect_timeout_secs: config.disconnect_timeout_secs,
        local_tunnels: config.local_tunnels,
        reverse_tunnels: config.reverse_tunnels,
        env: config.env,
        jumphost: config.jumphost,
    };
    let (commands, mut command_rx) = mpsc::channel(16);
    let (event_tx, events) = mpsc::channel(17);
    // Reserve one FIFO slot for a terminal failure, even under output backpressure.
    let failure = event_tx
        .clone()
        .try_reserve_owned()
        .expect("new ET mailbox");
    let (ready_tx, ready) = oneshot::channel();
    let owner = EtSessionOwner {
        commands: commands.clone(),
        cancel,
        task: Some(tokio::spawn(async move {
            let lease = config.lease;
            let mut command = Command::new(config.executable);
            command
                .arg("--stdio")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            #[cfg(windows)]
            command.creation_flags(0x08000000);
            if lease.cancel.is_cancelled() {
                let _ = ready_tx.send(Err(EtSessionStartError::Unavailable));
                return;
            }
            let Ok(mut child) = command.spawn() else {
                let _ = ready_tx.send(Err(EtSessionStartError::Launch));
                return;
            };
            let mut graceful = false;
            let result = if let (Some(mut stdin), Some(mut stdout)) =
                (child.stdin.take(), child.stdout.take())
            {
                let handshake = async {
                    wire::write_frame(&mut stdin, &start).await?;
                    match wire::read_frame::<_, Event>(&mut stdout).await? {
                        Event::Ready {
                            version: wire::PROTOCOL_VERSION,
                        } => Ok(()),
                        _ => Err(io::Error::other("ET plugin handshake failed")),
                    }
                };
                let result = tokio::select! {
                    biased;
                    _ = lease.cancelled() => Err(EtSessionStartError::Unavailable),
                    result = tokio::time::timeout(Duration::from_secs(10), handshake) => {
                        result.ok().and_then(Result::ok).ok_or(EtSessionStartError::Protocol)
                    }
                };
                drop(start);
                let ready = result.is_ok();
                if ready_tx.send(result).is_ok() && ready {
                    tokio::select! {
                        _ = lease.cancelled() => Ok(()),
                        result = relay(&mut stdout, &mut stdin, &mut command_rx, &event_tx) => {
                            graceful = result.is_ok();
                            result
                        },
                    }
                } else {
                    Ok(())
                }
            } else {
                let _ = ready_tx.send(Err(EtSessionStartError::Launch));
                Ok(())
            };
            // The lease remains registered until the supervisor has reaped the child.
            let exited = graceful
                && tokio::select! {
                    _ = lease.cancelled() => false,
                    result = tokio::time::timeout(Duration::from_secs(1), child.wait()) => matches!(result, Ok(Ok(_))),
                };
            if !exited {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            if result.is_err() {
                failure.send(EtSessionEvent::Failed("ET plugin transport failed".into()));
            }
        })),
    };
    match ready.await.unwrap_or(Err(EtSessionStartError::Launch)) {
        Ok(()) => Ok((EtSessionClient { commands, events }, owner)),
        Err(error) => {
            let mut owner = owner;
            if let Some(task) = owner.task.take() {
                let _ = task.await;
            }
            Err(error)
        }
    }
}

async fn relay(
    stdout: &mut (impl tokio::io::AsyncRead + Unpin),
    stdin: &mut (impl tokio::io::AsyncWrite + Unpin),
    commands: &mut mpsc::Receiver<Request>,
    events: &mpsc::Sender<EtSessionEvent>,
) -> io::Result<()> {
    let write = async {
        while let Some(request) = commands.recv().await {
            wire::write_frame(stdin, &request).await?;
        }
        Ok(())
    };
    let read = async {
        loop {
            let event = match wire::read_frame(stdout).await? {
                Event::Ready { .. } => {
                    return Err(io::Error::other("Unexpected ET pipe handshake"));
                }
                Event::Output(bytes) => EtSessionEvent::Output(bytes),
                Event::ConnectionStateChanged(state) => {
                    EtSessionEvent::ConnectionStateChanged(state)
                }
                Event::RoundTripEstimate(rtt) => EtSessionEvent::RoundTripEstimate(rtt),
                Event::TunnelStateChanged {
                    tunnel_id,
                    active_connections,
                    state,
                    error,
                } => EtSessionEvent::TunnelStateChanged {
                    tunnel_id,
                    active_connections,
                    state,
                    error,
                },
                Event::ExitStatus(status) => EtSessionEvent::ExitStatus(status),
                Event::Closed(outcome) => EtSessionEvent::Closed(outcome),
                Event::Failed(error) => EtSessionEvent::Failed(error),
            };
            let finished = matches!(event, EtSessionEvent::Closed(_) | EtSessionEvent::Failed(_));
            if events.send(event).await.is_err() || finished {
                return Ok(());
            }
        }
    };
    // Full rendering queues never stop the independent command writer.
    tokio::select! { result = write => result, result = read => result }
}
