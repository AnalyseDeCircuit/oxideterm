use super::*;
use std::sync::Weak;
use tokio::sync::{Mutex, watch};

/// Only channel setup may retain a sanitized prompt. Inventory output, command
/// text and transport error strings never enter the diagnostic record.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct SshSnapshotDiagnostics {
    pub attempts: Vec<(SshCommandChannel, crate::RemoteEnvProbe)>,
    pub channel: Option<SshCommandChannel>,
    pub failure: Option<crate::RemoteEnvFailure>,
    pub input_unverified: bool,
}

impl SshConnectionHandle {
    pub async fn capture_snapshot_observed(
        &self,
        shell: Option<&SshSnapshotShell>,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
        report: &mut SshSnapshotDiagnostics,
    ) -> Result<SshCommandOutput, SshTransportError> {
        self.capture_command_observed(shell, None, command, timeout, max_output_size, report)
            .await
    }

    pub async fn capture_command_observed(
        &self,
        shell: Option<&SshSnapshotShell>,
        expected: Option<&crate::SshTransportIdentity>,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
        report: &mut SshSnapshotDiagnostics,
    ) -> Result<SshCommandOutput, SshTransportError> {
        *report = SshSnapshotDiagnostics::default();
        let result = self
            .execute_command_inner(
                command,
                timeout,
                max_output_size,
                shell,
                expected,
                Some(report),
            )
            .await;
        if let Err(error) = &result {
            if report.failure.is_none() && report.attempts.is_empty() {
                report.failure = Some(crate::RemoteEnvFailure::from_transport(error));
            }
        }
        result.map(|execution| execution.output)
    }
}

/// One read-only tool owns one reusable shell on its current transport.
pub struct SshSnapshotShell {
    pub(super) idle: Mutex<Option<IdleShell>>,
    timeout: watch::Sender<Duration>,
}

impl SshSnapshotShell {
    pub fn new(idle_timeout: Duration) -> Self {
        Self {
            idle: Mutex::new(None),
            timeout: watch::Sender::new(idle_timeout),
        }
    }

    pub fn set_idle_timeout(&self, timeout: Duration) {
        self.timeout.send_if_modified(|old| {
            if *old == timeout {
                return false;
            }
            *old = timeout;
            true
        });
    }

    pub async fn capture(
        &self,
        handle: &SshConnectionHandle,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
    ) -> Result<SshCommandOutput, SshTransportError> {
        handle
            .capture_snapshot_observed(
                Some(self),
                command,
                timeout,
                max_output_size,
                &mut Default::default(),
            )
            .await
    }

    pub(super) fn park(
        &self,
        pooled: &Arc<PooledSshConnection>,
        kind: SshCommandChannel,
        lifetime: tokio_util::sync::CancellationToken,
        mut shell: ChannelCloseGuard,
    ) -> IdleShell {
        let (resume, mut requested) = oneshot::channel();
        let mut timeout = self.timeout.subscribe();
        let since = Instant::now();
        let task = tokio::spawn(async move {
            loop {
                // Settings changes adjust the deadline relative to the last completed frame.
                let deadline = since + *timeout.borrow_and_update();
                tokio::select! {
                    biased;
                    _ = lifetime.cancelled() => break,
                    changed = timeout.changed() => if changed.is_err() { break },
                    _ = sleep_until(deadline) => break,
                    message = shell.get_mut().wait() => match message {
                        None | Some(ChannelMsg::Eof | ChannelMsg::Close | ChannelMsg::Failure
                            | ChannelMsg::ExitStatus { .. } | ChannelMsg::ExitSignal { .. }) => break,
                        // A prompt following the trailer never belongs to the next capture.
                        Some(_) => {}
                    },
                    request = &mut requested => {
                        if request.is_ok() {
                            return Some(shell);
                        }
                        break;
                    }
                }
            }
            if let Some(channel) = shell.take() {
                let _ = tokio::time::timeout(SHELL_CLOSE_TIMEOUT, channel.close()).await;
            }
            None
        });
        IdleShell {
            kind,
            transport: Arc::downgrade(pooled),
            resume,
            task,
        }
    }
}

pub(in crate::transport) struct IdleShell {
    pub(super) kind: SshCommandChannel,
    transport: Weak<PooledSshConnection>,
    // Dropping the sender retires the parked channel even outside a Tokio context.
    resume: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<Option<ChannelCloseGuard>>,
}

impl IdleShell {
    pub(super) fn belongs_to(&self, pooled: &Arc<PooledSshConnection>) -> bool {
        self.transport.ptr_eq(&Arc::downgrade(pooled))
    }

    pub(super) async fn resume(self) -> Option<ChannelCloseGuard> {
        self.resume.send(()).ok()?;
        self.task.await.ok()?
    }
}
