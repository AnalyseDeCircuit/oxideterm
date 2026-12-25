// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{sync::Arc, time::Duration};

use oxideterm_connection_monitor::{
    ProfilerFailure, RESOURCE_CHANNEL_OPEN_TIMEOUT, ResourceSampleError, ResourceSampleShell,
    ResourceSampler, ResourceSamplerFuture,
};

fn login_failure(reason: crate::RemoteEnvFailure) -> String {
    match reason {
        crate::RemoteEnvFailure::CredentialRequired => ProfilerFailure::CredentialRequired,
        _ => ProfilerFailure::LoginAction,
    }
    .label_key()
    .to_owned()
}

use crate::{
    SshCommandChannel, SshConnectionHandle, SshShellChannel, SshSnapshotDiagnostics,
    SshTransportError,
};

/// A new slot belongs to one profiler or GPU worker. Dropped workers cannot
/// overwrite the next page's diagnostics even when the node id is unchanged.
#[derive(Clone, Default)]
pub struct SshSamplerDiagnostics(Arc<parking_lot::Mutex<Option<SshSnapshotDiagnostics>>>);

impl SshSamplerDiagnostics {
    pub fn failure(&self) -> Option<SshSnapshotDiagnostics> {
        self.0.lock().clone()
    }

    pub fn sampler(&self, connection: SshConnectionHandle) -> Arc<dyn ResourceSampler> {
        Arc::new(ObservedSampler {
            connection,
            report: self.clone(),
        })
    }
}

struct ObservedSampler {
    connection: SshConnectionHandle,
    report: SshSamplerDiagnostics,
}

impl ResourceSampler for ObservedSampler {
    fn open_shell<'a>(
        &'a self,
        init: &'a str,
        timeout: Duration,
    ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
        Box::pin(open_sampler(
            &self.connection,
            init,
            timeout,
            self.report.clone(),
        ))
    }
}

impl ResourceSampler for SshConnectionHandle {
    fn open_shell<'a>(
        &'a self,
        init: &'a str,
        timeout: Duration,
    ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
        Box::pin(open_sampler(self, init, timeout, Default::default()))
    }
}

async fn open_sampler(
    connection: &SshConnectionHandle,
    init: &str,
    timeout: Duration,
    diagnostics: SshSamplerDiagnostics,
) -> Result<Box<dyn ResourceSampleShell>, String> {
    let fish = connection.remote_login_shell_is_fish();
    let init = if fish {
        fish_sampling_init_command(init)
    } else {
        init.to_owned()
    };
    let mut sampler = SshResourceSampleShell {
        diagnostics,
        channel: SampleChannel::Closed,
        lifetime: connection.transport_lifetime(),
        connection: connection.clone(),
        init,
        fish,
    };
    sampler.open(timeout, &[]).await?;
    Ok(Box::new(sampler))
}

enum SampleChannel {
    Shell(SshShellChannel),
    Exec,
    Closed,
}

struct SshResourceSampleShell {
    diagnostics: SshSamplerDiagnostics,
    channel: SampleChannel,
    lifetime: tokio_util::sync::CancellationToken,
    connection: SshConnectionHandle,
    init: String,
    fish: bool,
}

impl SshResourceSampleShell {
    async fn open(&mut self, timeout: Duration, tried: &[SshCommandChannel]) -> Result<(), String> {
        let mut report = SshSnapshotDiagnostics::default();
        let shell = self
            .connection
            .prepare_sampler(&self.init, timeout, self.fish, tried, &mut report.attempts)
            .await
            .map_err(|error| {
                *self.diagnostics.0.lock() = Some(report);
                match error {
                    SshTransportError::LoginAction(reason) => login_failure(reason),
                    _ => ProfilerFailure::OpenSession.label_key().to_owned(),
                }
            })?;
        self.channel = shell.map_or(SampleChannel::Exec, SampleChannel::Shell);
        *self.diagnostics.0.lock() = None;
        Ok(())
    }
}

impl ResourceSampleShell for SshResourceSampleShell {
    fn sample_until<'a>(
        &'a mut self,
        command: &'a str,
        end_marker: &'a str,
        timeout: Duration,
        max_output_size: usize,
    ) -> ResourceSamplerFuture<'a, Result<String, ResourceSampleError>> {
        Box::pin(async move {
            // Only this existing read-only sampler may retry a submitted command.
            // Setup for an alternative consumes the original sample's remaining time.
            let deadline = tokio::time::Instant::now() + timeout;
            let mut tried = Vec::new();
            let failed =
                || ResourceSampleError::Failed(ProfilerFailure::ReadSample.label_key().to_owned());
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    return Err(failed());
                }
                if self.lifetime.is_cancelled() {
                    return Err(failed());
                }
                let SampleChannel::Shell(shell) = &mut self.channel else {
                    if matches!(self.channel, SampleChannel::Closed) {
                        return Err(failed());
                    }
                    return tokio::time::timeout_at(
                        deadline,
                        sample_exec(
                            &self.connection,
                            command,
                            end_marker,
                            remaining,
                            max_output_size,
                            &self.diagnostics,
                        ),
                    )
                    .await
                    .unwrap_or_else(|_| Err(failed()));
                };
                let kind = shell.kind();
                let error = match shell
                    .sample_until(command, end_marker, remaining, max_output_size)
                    .await
                {
                    Ok(output) => {
                        *self.diagnostics.0.lock() = None;
                        return Ok(output);
                    }
                    Err(error) => error,
                };
                *self.diagnostics.0.lock() = Some(SshSnapshotDiagnostics {
                    channel: Some(kind),
                    failure: Some(crate::RemoteEnvFailure::from_transport(&error)),
                    ..Default::default()
                });
                if let SshTransportError::SampleOutputLimit { channel_reusable } = error {
                    if !channel_reusable {
                        self.channel = SampleChannel::Closed;
                    }
                    return Err(ResourceSampleError::OutputLimit { channel_reusable });
                }
                let _ = tokio::time::timeout_at(deadline, shell.close()).await;
                self.channel = SampleChannel::Closed;
                if matches!(error, SshTransportError::Timeout) {
                    return Err(failed());
                }
                tried.push(kind);
                tokio::time::timeout_at(deadline, self.open(RESOURCE_CHANNEL_OPEN_TIMEOUT, &tried))
                    .await
                    .map_err(|_| failed())??;
            }
        })
    }

    fn close<'a>(&'a mut self) -> ResourceSamplerFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if let SampleChannel::Shell(mut shell) =
                std::mem::replace(&mut self.channel, SampleChannel::Closed)
            {
                shell.close().await.map_err(|error| error.to_string())?;
            }
            Ok(())
        })
    }
}

async fn sample_exec(
    connection: &SshConnectionHandle,
    command: &str,
    end_marker: &str,
    timeout: Duration,
    max_output_size: usize,
    diagnostics: &SshSamplerDiagnostics,
) -> Result<String, ResourceSampleError> {
    let mut report = SshSnapshotDiagnostics::default();
    let result = connection
        .capture_snapshot_observed(None, command, timeout, max_output_size, &mut report)
        .await;
    use crate::RemoteEnvFailure as Failure;
    use zeroize::Zeroize;
    let mut output = match result {
        Ok(output) => output,
        Err(error) => {
            report
                .failure
                .get_or_insert(Failure::from_transport(&error));
            *diagnostics.0.lock() = Some(report);
            return Err(ResourceSampleError::Failed(match error {
                SshTransportError::LoginAction(reason) => login_failure(reason),
                _ => ProfilerFailure::ReadSample.label_key().to_owned(),
            }));
        }
    };
    output.stderr.zeroize();
    let failure = if output.truncated {
        Failure::OutputLimit
    } else if let Some(code) = output.exit_code.filter(|code| *code != 0) {
        Failure::Exit(code as u32)
    } else if output.stdout.trim().is_empty() {
        Failure::NoOutput
    } else if !output
        .stdout
        .lines()
        .any(|line| line.trim_end_matches('\r') == end_marker)
    {
        Failure::Unrecognized
    } else {
        *diagnostics.0.lock() = None;
        return Ok(output.stdout);
    };
    output.stdout.zeroize();
    report.failure = Some(failure);
    *diagnostics.0.lock() = Some(report);
    Err(if failure == Failure::OutputLimit {
        ResourceSampleError::OutputLimit {
            channel_reusable: true,
        }
    } else {
        ResourceSampleError::Failed(ProfilerFailure::ReadSample.label_key().to_owned())
    })
}

fn fish_sampling_init_command(init_command: &str) -> String {
    // Silence echo and replace Fish with /bin/sh on the PTY before running the
    // POSIX sampling init sequence so Fish prompts and syntax do not interfere.
    if init_command.is_empty() {
        "stty -echo 2>/dev/null; exec /bin/sh\n".to_string()
    } else {
        format!("stty -echo 2>/dev/null; exec /bin/sh\n{init_command}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection_registry::is_fish_login_shell;

    #[test]
    fn fish_shell_detection_and_pty_init_handoff() {
        for fish in [
            "/usr/bin/fish",
            "/opt/homebrew/bin/fish",
            "fish",
            "FISH.EXE ",
        ] {
            assert!(is_fish_login_shell(fish), "{fish}");
        }
        for other in ["/bin/bash", "/bin/zsh", "/usr/bin/sh", "starfish", ""] {
            assert!(!is_fish_login_shell(other), "{other}");
        }
        assert_eq!(
            fish_sampling_init_command("export PS1=''\n"),
            "stty -echo 2>/dev/null; exec /bin/sh\nexport PS1=''\n"
        );
    }
}
