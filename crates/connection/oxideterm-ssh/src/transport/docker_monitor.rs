// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::ChannelCloseGuard;
use crate::{
    DedicatedConnectionLease, DedicatedNodeResourceSampler, KeyboardInteractivePrompt,
    KeyboardInteractivePromptRequest, SshConnectionHandle, SshPromptHandler, SshTransportIdentity,
};
use oxideterm_connection_monitor::container::{
    Container, ContainerStat, ContainerStatus, docker_monitor_command, parse_snapshot, parse_stats,
};
use russh::ChannelMsg;
use std::time::Duration;
use tokio::time::timeout;
use zeroize::Zeroizing;

pub struct DockerMonitorSample {
    pub containers: Vec<Container>,
    pub stats: Vec<ContainerStat>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DockerMonitorError {
    Authorization,
    Expired,
    Unavailable,
}

use DockerMonitorError::*;

pub struct DockerMonitor {
    channel: ChannelCloseGuard,
    _lease: Option<DedicatedConnectionLease>,
    owner: SshConnectionHandle,
    transport: SshTransportIdentity,
    nonce: u128,
}

fn current(owner: &SshConnectionHandle, transport: &SshTransportIdentity) -> bool {
    owner.transport_identity().as_ref() == Some(transport)
        && owner.has_open_transport()
        && owner.allows_additional_channels()
        && owner.allows_target_operations()
}

impl DockerMonitor {
    /// There is deliberately no arbitrary exec, PTY or reusable credential on this channel.
    pub async fn open(
        owner: SshConnectionHandle,
        transport: SshTransportIdentity,
        dedicated: Option<DedicatedNodeResourceSampler>,
        handler: &dyn SshPromptHandler,
        instructions: String,
        password_label: String,
    ) -> Result<(Self, DockerMonitorSample), DockerMonitorError> {
        if !current(&owner, &transport) {
            return Err(Unavailable);
        }
        let lease = match dedicated {
            Some(sampler) => Some(sampler.acquire().await.map_err(|_| Unavailable)?),
            None => None,
        };
        let target = lease.as_ref().map_or(&owner, |lease| lease.handle());
        let nonce = uuid::Uuid::new_v4().as_u128();
        let channel = timeout(Duration::from_secs(15), async {
            let mut channel = ChannelCloseGuard::new(
                target
                    .open_session_channel()
                    .await
                    .map_err(|_| Unavailable)?,
            );
            if !current(&owner, &transport) {
                return Err(Unavailable);
            }
            channel
                .get_mut()
                .exec(true, docker_monitor_command(nonce))
                .await
                .map_err(|_| Unavailable)?;
            Ok(channel)
        })
        .await
        .map_err(|_| Unavailable)??;
        let mut monitor = Self {
            channel,
            _lease: lease,
            owner,
            transport,
            nonce,
        };
        let sample = timeout(
            Duration::from_secs(150),
            monitor.read(Some((handler, instructions, password_label))),
        )
        .await
        .map_err(|_| Unavailable)??;
        Ok((monitor, sample))
    }

    pub async fn refresh(&mut self) -> Result<DockerMonitorSample, DockerMonitorError> {
        if !current(&self.owner, &self.transport) {
            return Err(Unavailable);
        }
        timeout(Duration::from_secs(30), async {
            self.channel
                .get_mut()
                .data(&b"refresh\n"[..])
                .await
                .map_err(|_| Unavailable)?;
            self.read(None).await
        })
        .await
        .map_err(|_| Unavailable)?
    }

    async fn read(
        &mut self,
        mut prompt: Option<(&dyn SshPromptHandler, String, String)>,
    ) -> Result<DockerMonitorSample, DockerMonitorError> {
        let marker = format!("oxide-password-{}", self.nonce);
        let end = format!("oxide-end-{}\n", self.nonce);
        let mut output = Zeroizing::new(Vec::new());
        let mut diagnostic = Zeroizing::new(Vec::new());
        let initial = prompt.is_some();
        let channel = self.channel.get_mut();
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } => {
                    if output.len() + data.len() > 2 * 1024 * 1024 {
                        return Err(Unavailable);
                    }
                    output.extend_from_slice(&data);
                    if output.ends_with(end.as_bytes()) {
                        if !current(&self.owner, &self.transport) {
                            return Err(Unavailable);
                        }
                        let text = std::str::from_utf8(&output).map_err(|_| Unavailable)?;
                        let mut snapshot = parse_snapshot(text);
                        if snapshot.status != ContainerStatus::Available {
                            return Err(Unavailable);
                        }
                        snapshot.containers.truncate(500);
                        return Ok(DockerMonitorSample {
                            containers: snapshot.containers,
                            stats: parse_stats(text).map_err(|_| Unavailable)?,
                        });
                    }
                }
                ChannelMsg::ExtendedData { ext: 1, data } => {
                    if diagnostic.len() + data.len() > 16 * 1024 {
                        return Err(Unavailable);
                    }
                    diagnostic.extend_from_slice(&data);
                    if diagnostic.ends_with(marker.as_bytes()) {
                        let Some((handler, instructions, password_label)) = prompt.take() else {
                            return Err(Authorization);
                        };
                        if !output.is_empty() || !current(&self.owner, &self.transport) {
                            return Err(Unavailable);
                        }
                        let info = self.owner.info();
                        let answers = handler
                            .keyboard_interactive(KeyboardInteractivePromptRequest {
                                flow_id: uuid::Uuid::new_v4().to_string(),
                                name: format!(
                                    "Docker · {}@{}:{}",
                                    info.username, info.host, info.port
                                ),
                                instructions,
                                prompts: vec![KeyboardInteractivePrompt {
                                    prompt: password_label,
                                    echo: false,
                                }],
                                chained: false,
                            })
                            .await
                            .map_err(|_| Authorization)?;
                        let [password] = answers.as_slice() else {
                            return Err(Authorization);
                        };
                        if password.is_empty()
                            || password.contains(['\r', '\n', '\0'])
                            || !current(&self.owner, &self.transport)
                        {
                            return Err(Authorization);
                        }
                        let mut input = Zeroizing::new(Vec::with_capacity(password.len() + 1));
                        input.extend_from_slice(password.as_bytes());
                        input.push(b'\n');
                        drop(answers);
                        channel
                            .data(input.as_slice())
                            .await
                            .map_err(|_| Unavailable)?;
                    }
                }
                ChannelMsg::ExitStatus { exit_status: 41 } => return Err(Authorization),
                ChannelMsg::ExitStatus {
                    exit_status: 42 | 43,
                } => {
                    let password_required = diagnostic
                        .windows(b"password is required".len())
                        .any(|s| s == b"password is required");
                    return Err(if !password_required {
                        Unavailable
                    } else if initial {
                        Authorization
                    } else {
                        Expired
                    });
                }
                ChannelMsg::Failure | ChannelMsg::Close => break,
                _ => {}
            }
        }
        Err(Unavailable)
    }
}
