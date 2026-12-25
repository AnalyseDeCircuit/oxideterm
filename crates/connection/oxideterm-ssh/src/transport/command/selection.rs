// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{RemoteEnvFailure, RemoteEnvProbe};
use SshCommandChannel::{Exec, PtyShell, Shell};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandChannelState {
    Disabled,
    Unknown,
    Probing,
    Available,
    Unavailable,
    NeedsConfirmation,
}

impl CommandChannelState {
    pub fn blocked(self) -> bool {
        matches!(
            self,
            Self::Disabled | Self::Unavailable | Self::NeedsConfirmation
        )
    }
}

type Attempts = Vec<(SshCommandChannel, RemoteEnvProbe)>;

// Only the first discovery can publish a verdict. Actual sessions belong to
// their callers. Only environment identification can inherit the initial shell.
#[derive(Default)]
pub(in crate::transport) struct CommandCapabilities {
    initial: std::sync::OnceLock<Discovery>,
    started: AtomicBool,
    ready: tokio::sync::Notify,
    // The file protocol can be unavailable even when one-shot commands work.
    stream: std::sync::OnceLock<Result<SshCommandChannel, Attempts>>,
    stream_selection: tokio::sync::Mutex<()>,
}

struct Discovery {
    kind: Option<SshCommandChannel>,
    failures: Attempts,
}

impl Discovery {
    fn failed(&self, kind: SshCommandChannel) -> bool {
        self.failures
            .iter()
            .any(|(candidate, _)| *candidate == kind)
    }

    fn blocked(&self) -> Option<RemoteEnvFailure> {
        self.failures
            .last()
            .map(|(_, p)| p.failure)
            .filter(|f| f.blocks_shell_retry())
    }
}

impl SshConnectionHandle {
    pub fn command_channel_state(&self) -> CommandChannelState {
        use CommandChannelState::*;
        if !self.remote_env_detection_enabled() {
            return Disabled;
        }
        let Some(pooled) = self.physical::<PooledSshConnection>() else {
            return Unknown;
        };
        if pooled.target.is_closed() {
            return Unknown;
        }
        match pooled.commands.initial.get() {
            Some(result) if result.kind.is_some() => Available,
            Some(result) if result.blocked() == Some(RemoteEnvFailure::CredentialRequired) => {
                NeedsConfirmation
            }
            Some(_) => Unavailable,
            None if pooled.commands.started.load(Ordering::Acquire)
                || self.remote_env_detection_running() =>
            {
                Probing
            }
            None => Unknown,
        }
    }

    pub fn command_channel_failures(&self) -> Attempts {
        self.physical::<PooledSshConnection>()
            .and_then(|p| {
                p.commands
                    .initial
                    .get()
                    .map(|result| result.failures.clone())
            })
            .unwrap_or_default()
    }

    pub fn command_stream_failures(&self) -> Option<Attempts> {
        let pooled = self.physical::<PooledSshConnection>()?;
        let result = pooled.commands.initial.get()?;
        if result.kind.is_none() {
            return Some(result.failures.clone());
        }
        pooled.commands.stream.get()?.as_ref().err().cloned()
    }

    fn channel_order(&self) -> &'static [SshCommandChannel] {
        if self.has_shell_login() {
            &[Shell, PtyShell]
        } else {
            &[Exec, Shell, PtyShell]
        }
    }

    async fn discover(&self, pooled: &PooledSshConnection) -> (Discovery, Option<SshShellChannel>) {
        let mut failures = Vec::new();
        for &kind in self.channel_order() {
            let mut probe = ProbeCapture::for_connection(self);
            let opened = if kind == Exec {
                probe_exec(pooled, &mut probe).await.map(|_| None)
            } else {
                self.open_command_shell(
                    pooled,
                    "",
                    kind == PtyShell,
                    SHELL_OPEN_TIMEOUT,
                    None,
                    &mut probe,
                )
                .await
                .map(Some)
            };
            match opened {
                Ok(shell) => {
                    return (
                        Discovery {
                            kind: Some(kind),
                            failures,
                        },
                        shell,
                    );
                }
                Err(error) => {
                    probe.record_error(&error);
                    let failure = probe.finish();
                    let stop = failure.failure.blocks_shell_retry();
                    failures.push((kind, failure));
                    if stop {
                        break;
                    }
                }
            }
        }
        (
            Discovery {
                kind: None,
                failures,
            },
            None,
        )
    }

    // Connection setup owns discovery. Consumers may join a pending verdict but cannot
    // start a probe by opening a dialog, resuming a sampler or restoring an IDE.
    async fn selected_channel<'a>(
        &self,
        pooled: &'a Arc<PooledSshConnection>,
        failures: &mut Attempts,
    ) -> Result<(SshCommandChannel, &'a Discovery), SshTransportError> {
        let capabilities = &pooled.commands;
        if capabilities.initial.get().is_none() {
            let lifetime = self
                .lifetime_for_transport(pooled)
                .ok_or(SshTransportError::CommandChannelUnavailable)?;
            // A restored workspace can request the stream while its terminal is opening.
            tokio::select! {
                biased;
                _ = lifetime.cancelled() => return Err(SshTransportError::CommandChannelUnavailable),
                _ = self.wait_for_first_terminal() => {}
            }
            let ready = capabilities.ready.notified();
            if capabilities.initial.get().is_none()
                && (capabilities.started.load(Ordering::Acquire)
                    || self.remote_env_detection_running())
            {
                tokio::select! {
                    _ = lifetime.cancelled() => return Err(SshTransportError::CommandChannelUnavailable),
                    _ = ready => {}
                }
            }
        }
        if pooled.target.is_closed()
            || !self
                .physical::<PooledSshConnection>()
                .is_some_and(|p| Arc::ptr_eq(&p, pooled))
        {
            return Err(SshTransportError::CommandChannelUnavailable);
        }
        let result = capabilities
            .initial
            .get()
            .ok_or(SshTransportError::CommandChannelUnavailable)?;
        if let Some(kind) = result.kind {
            return Ok((kind, result));
        }
        failures.clone_from(&result.failures);
        Err(result.blocked().map_or(
            SshTransportError::CommandChannelUnavailable,
            SshTransportError::LoginAction,
        ))
    }

    async fn initial_channel(
        &self,
        pooled: &Arc<PooledSshConnection>,
        failures: &mut Attempts,
    ) -> Result<(SshCommandChannel, Option<SshShellChannel>), SshTransportError> {
        let mut opened = None;
        if !pooled.commands.started.load(Ordering::Acquire) {
            let lifetime = self
                .lifetime_for_transport(pooled)
                .ok_or(SshTransportError::CommandChannelUnavailable)?;
            tokio::select! {
                biased;
                _ = lifetime.cancelled() => return Err(SshTransportError::CommandChannelUnavailable),
                _ = self.wait_for_first_terminal() => {}
            }
            if !pooled.commands.started.swap(true, Ordering::AcqRel) {
                let owner = self.clone();
                let transport = pooled.clone();
                // Cancelling the first reader must not cancel other consumers' discovery.
                opened = tokio::spawn(async move {
                    let (result, shell) = tokio::select! {
                        biased;
                        _ = lifetime.cancelled() => return None,
                        result = owner.discover(&transport) => result,
                    };
                    let _ = transport.commands.initial.set(result);
                    transport.commands.ready.notify_waiters();
                    if !lifetime.is_cancelled() {
                        owner.notify_command_change();
                    }
                    shell
                })
                .await
                .map_err(|_| SshTransportError::CommandChannelUnavailable)?;
            }
        }
        let (kind, _) = self.selected_channel(pooled, failures).await?;
        Ok((kind, opened))
    }

    pub async fn ensure_command_channel(&self) -> Result<SshCommandChannel, SshTransportError> {
        let pooled = self.sampling_transport()?;
        let (kind, shell) = self.initial_channel(&pooled, &mut Vec::new()).await?;
        if let Some(mut shell) = shell {
            let _ = timeout(SHELL_CLOSE_TIMEOUT, shell.close()).await;
        }
        Ok(kind)
    }

    async fn open_selected_shell(
        &self,
        pooled: &PooledSshConnection,
        kind: SshCommandChannel,
        init: &str,
        failures: &mut Attempts,
    ) -> Result<SshShellChannel, SshTransportError> {
        let mut probe = ProbeCapture::for_connection(self);
        self.open_command_shell(
            pooled,
            init,
            kind == PtyShell,
            SHELL_OPEN_TIMEOUT,
            None,
            &mut probe,
        )
        .await
        .inspect_err(|error| {
            probe.record_error(error);
            failures.push((kind, probe.finish()));
        })
    }

    pub(crate) async fn prepare_command(
        &self,
        failures: &mut Attempts,
    ) -> Result<(SshCommandChannel, Option<SshShellChannel>), SshTransportError> {
        let pooled = self.sampling_transport()?;
        let (kind, shell) = self.initial_channel(&pooled, failures).await?;
        if kind == Exec || shell.is_some() {
            return Ok((kind, shell));
        }
        let opened = self
            .open_selected_shell(&pooled, kind, "", failures)
            .await?;
        Ok((kind, Some(opened)))
    }

    pub(in crate::transport) async fn open_execution(
        &self,
        pooled: &Arc<PooledSshConnection>,
        init: Option<&str>,
        failures: &mut Attempts,
    ) -> Result<(SshCommandChannel, ChannelCloseGuard), SshTransportError> {
        let (kind, _) = self.selected_channel(pooled, failures).await?;
        if kind != Exec {
            // Controlled input supplies its own bootstrap. Ordinary shell commands
            // join the registry's identification before selecting a command dialect.
            let init = match init {
                Some(script) => Some(script),
                None => self
                    .identified_environment()
                    .await
                    .and_then(|env| shell_init(&env.os_type)),
            };
            let Some(init) = init else {
                if let Some(report) = self.remote_env_diagnostics() {
                    failures.clone_from(&report.attempts);
                }
                return Err(SshTransportError::CommandChannelUnavailable);
            };
            let shell = self
                .open_selected_shell(pooled, kind, init, failures)
                .await?;
            return Ok((kind, shell.channel));
        }
        let channel = timeout(SHELL_OPEN_TIMEOUT, pooled.target.channel_open_session())
            .await
            .map_err(|_| SshTransportError::Timeout)?
            .map_err(|error| {
                let mut probe = ProbeCapture::default();
                probe.fail(if matches!(error, russh::Error::ChannelOpenFailure(_)) {
                    RemoteEnvFailure::Rejected
                } else {
                    RemoteEnvFailure::Channel
                });
                failures.push((Exec, probe.finish()));
                SshTransportError::CommandChannelUnavailable
            })?;
        Ok((Exec, ChannelCloseGuard::new(channel)))
    }

    pub(crate) async fn prepare_sampler(
        &self,
        init: &str,
        open_timeout: Duration,
        fish: bool,
        tried: &[SshCommandChannel],
        failures: &mut Attempts,
    ) -> Result<Option<SshShellChannel>, SshTransportError> {
        let pooled = self.sampling_transport()?;
        let (_, result) = self.selected_channel(&pooled, failures).await?;
        let order: &[SshCommandChannel] = match (fish, self.has_shell_login()) {
            (true, true) => &[PtyShell],
            (true, false) => &[Exec],
            (false, true) => &[Shell, PtyShell],
            (false, false) => &[Shell, PtyShell, Exec],
        };
        for &kind in order {
            if tried.contains(&kind) || result.failed(kind) {
                continue;
            }
            if kind == Exec {
                return Ok(None);
            }
            let mut probe = ProbeCapture::for_connection(self);
            match self
                .open_command_shell(
                    &pooled,
                    init,
                    kind == PtyShell,
                    open_timeout,
                    None,
                    &mut probe,
                )
                .await
            {
                Ok(shell) => return Ok(Some(shell)),
                Err(error) => {
                    probe.record_error(&error);
                    let failure = probe.finish();
                    let stop = failure.failure.blocks_shell_retry();
                    failures.push((kind, failure));
                    if stop {
                        return Err(error);
                    }
                }
            }
        }
        if failures.is_empty() {
            failures.clone_from(&result.failures);
        }
        Err(SshTransportError::CommandChannelUnavailable)
    }

    /// The stream handshake applies only to this file protocol. It never
    /// revises the command channel selected by initial discovery.
    pub async fn open_command_stream(
        &self,
        failures: &mut Attempts,
    ) -> Result<(SshCommandChannel, Channel<client::Msg>, String), SshTransportError> {
        let pooled = self.sampling_transport()?;
        let (_, result) = self.selected_channel(&pooled, failures).await?;
        let stream = &pooled.commands.stream;
        // Only negotiate the first stream once. After publication, every IDE
        // opens its own session without serializing on another IDE's handshake.
        let lifetime = self
            .lifetime_for_transport(&pooled)
            .ok_or(SshTransportError::CommandChannelUnavailable)?;
        let selection = if stream.get().is_none() {
            let guard = tokio::select! {
                biased;
                _ = lifetime.cancelled() => return Err(SshTransportError::CommandChannelUnavailable),
                guard = pooled.commands.stream_selection.lock() => guard,
            };
            stream.get().is_none().then_some(guard)
        } else {
            None
        };
        let order = match stream.get() {
            Some(Err(previous)) => {
                failures.clone_from(previous);
                return Err(SshTransportError::CommandChannelUnavailable);
            }
            Some(Ok(kind)) => std::slice::from_ref(kind),
            None => self.channel_order(),
        };
        let token = uuid::Uuid::new_v4().simple().to_string();
        for &kind in order {
            if result.failed(kind) {
                continue;
            }
            let mut probe = ProbeCapture::for_connection(self);
            let opened = if kind == Exec {
                self.open_exec_stream(&pooled, &token, &mut probe).await
            } else {
                self.open_command_shell(
                    &pooled,
                    "",
                    kind == PtyShell,
                    SHELL_OPEN_TIMEOUT,
                    Some(&token),
                    &mut probe,
                )
                .await
            };
            if lifetime.is_cancelled()
                || !self
                    .physical::<PooledSshConnection>()
                    .is_some_and(|p| Arc::ptr_eq(&p, &pooled))
            {
                return Err(SshTransportError::CommandChannelUnavailable);
            }
            match opened {
                Ok(mut shell) => {
                    if selection.is_some() {
                        stream.get_or_init(|| Ok(kind));
                    }
                    return Ok((
                        kind,
                        shell
                            .channel
                            .take()
                            .ok_or(SshTransportError::CommandChannelUnavailable)?,
                        token,
                    ));
                }
                Err(error) => {
                    probe.record_error(&error);
                    let failure = probe.finish();
                    let stop = failure.failure.blocks_shell_retry();
                    failures.push((kind, failure));
                    if stop {
                        break;
                    }
                }
            }
        }
        if selection.is_some() && stream.set(Err(failures.clone())).is_ok() {
            self.notify_command_change();
        }
        Err(SshTransportError::CommandChannelUnavailable)
    }

    async fn open_exec_stream(
        &self,
        pooled: &PooledSshConnection,
        token: &str,
        probe: &mut ProbeCapture,
    ) -> Result<SshShellChannel, SshTransportError> {
        let mut guard = ChannelCloseGuard::new(
            timeout(SHELL_OPEN_TIMEOUT, pooled.target.channel_open_session())
                .await
                .map_err(|_| SshTransportError::Timeout)?
                .map_err(|e| SshTransportError::Channel(e.to_string()))?,
        );
        probe.stage = crate::RemoteEnvStage::StartShell;
        let result = async {
            timeout(SHELL_OPEN_TIMEOUT, guard.get_mut().exec(true, "/bin/sh"))
                .await
                .map_err(|_| SshTransportError::Timeout)?
                .map_err(|e| SshTransportError::Channel(e.to_string()))?;
            self.verify_stream(guard.get_mut(), token, false, probe)
                .await
        }
        .await;
        if let Err(error) = result {
            if let Some(channel) = guard.take() {
                let _ = timeout(SHELL_CLOSE_TIMEOUT, channel.close()).await;
            }
            return Err(error);
        }
        Ok(SshShellChannel {
            channel: guard,
            with_pty: false,
        })
    }
}

async fn probe_exec(
    pooled: &PooledSshConnection,
    capture: &mut ProbeCapture,
) -> Result<(), SshTransportError> {
    let marker = format!("__OXIDE_PROBE_{}__", uuid::Uuid::new_v4().simple());
    let output = SshConnectionHandle::capture_exec_on(
        pooled,
        &format!("echo {marker}"),
        PROBE_TIMEOUT,
        8192,
        None,
        None,
        Some(capture),
    )
    .await?;
    let stdout = Zeroizing::new(output.stdout);
    let _stderr = Zeroizing::new(output.stderr);
    if output.exit_code == Some(0)
        && !output.truncated
        && String::from_utf8_lossy(&stdout)
            .lines()
            .any(|line| line.trim() == marker)
    {
        return Ok(());
    }
    capture.fail(if output.truncated {
        RemoteEnvFailure::OutputLimit
    } else {
        capture.output_failure()
    });
    Err(SshTransportError::CommandChannelUnavailable)
}
