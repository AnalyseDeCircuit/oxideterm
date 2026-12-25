// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_ssh::SshCommandChannel;
#[cfg(test)]
use oxideterm_ssh::{RemoteEnvFailure, RemoteEnvStage};
use zeroize::Zeroizing;

/// Only the selected existing terminal has restoration duties toward an interactive parent.
pub(super) enum IdeChannel {
    Terminal(oxideterm_terminal::ShellChannel),
    Dedicated(DedicatedIdeChannel),
}

pub(super) struct DedicatedIdeChannel {
    channel: Option<russh::Channel<russh::client::Msg>>,
    token: String,
    kind: SshCommandChannel,
    restored: bool,
    tail: Zeroizing<Vec<u8>>,
    _owner: Arc<BoundNodeOwner>,
    runtime: tokio::runtime::Handle,
}

impl Drop for DedicatedIdeChannel {
    fn drop(&mut self) {
        if let Some(channel) = self.channel.take() {
            let owner = self._owner.clone();
            // A picker can drop its prepared channel on the UI thread. Retain the
            // consumer until bounded cleanup completes on the original runtime.
            self.runtime.spawn(async move {
                let _owner = owner;
                let _ = tokio::time::timeout(Duration::from_secs(5), channel.close()).await;
            });
        }
    }
}

impl IdeChannel {
    pub(super) fn token(&self) -> &str {
        match self {
            Self::Terminal(c) => &c.token,
            Self::Dedicated(c) => &c.token,
        }
    }
    pub(super) fn with_pty(&self) -> bool {
        match self {
            Self::Terminal(_) => true,
            Self::Dedicated(c) => c.kind == SshCommandChannel::PtyShell,
        }
    }
    pub(super) fn dedicated_kind(&self) -> Option<SshCommandChannel> {
        match self {
            Self::Terminal(_) => None,
            Self::Dedicated(c) => Some(c.kind),
        }
    }
    pub(super) fn is_ssh_shell(&self) -> bool {
        matches!(self, Self::Dedicated(c) if c.kind != SshCommandChannel::Exec)
    }
    pub(super) async fn write(&self, bytes: &[u8]) -> anyhow::Result<()> {
        self.write_with_timeout(bytes, Duration::from_secs(5)).await
    }

    pub(super) async fn write_with_timeout(
        &self,
        bytes: &[u8],
        timeout: Duration,
    ) -> anyhow::Result<()> {
        match self {
            Self::Terminal(c) => c.write_with_timeout(bytes, timeout).await,
            Self::Dedicated(c) => {
                let channel = c
                    .channel
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("IDE channel closed"))?;
                for chunk in bytes.chunks(4096) {
                    tokio::time::timeout(timeout, channel.data(chunk)).await??;
                }
                Ok(())
            }
        }
    }
    pub(super) async fn recv(&mut self) -> Option<Zeroizing<Vec<u8>>> {
        match self {
            Self::Terminal(c) => c.output.recv().await,
            Self::Dedicated(c) => {
                let marker = format!("\x1e{}:RESTORED\x1f", c.token);
                loop {
                    if c.restored {
                        return None;
                    }
                    let message = c.channel.as_mut()?.wait().await?;
                    match message {
                        ChannelMsg::Data { data } => {
                            c.tail.extend_from_slice(&data);
                            if memchr::memmem::find(&c.tail, marker.as_bytes()).is_some() {
                                c.restored = true;
                                zeroize::Zeroize::zeroize(&mut *c.tail);
                                return None;
                            }
                            let retained = (1..marker.len())
                                .rev()
                                .find(|&n| c.tail.ends_with(&marker.as_bytes()[..n]))
                                .unwrap_or(0);
                            let count = c.tail.len() - retained;
                            if count > 0 {
                                let bytes = Zeroizing::new(c.tail[..count].to_vec());
                                zeroize::Zeroize::zeroize(&mut c.tail[..count]);
                                c.tail.drain(..count);
                                return Some(bytes);
                            }
                        }
                        ChannelMsg::Failure | ChannelMsg::Close => return None,
                        _ => {}
                    }
                }
            }
        }
    }
    pub(super) async fn restore(&mut self) -> anyhow::Result<()> {
        if let Self::Terminal(channel) = self {
            return channel.restore().await;
        }
        // Wait for the bootstrap trap before showing a startup error or releasing its consumer.
        let recovery = tokio::time::timeout(Duration::from_secs(5), async {
            let cancel = format!("\n#oxideterm-cancel-{}\n", self.token());
            self.write(cancel.as_bytes()).await?;
            while self.recv().await.is_some() {}
            Ok::<_, anyhow::Error>(())
        })
        .await;
        if let Self::Dedicated(c) = self {
            if let Some(channel) = c.channel.as_ref() {
                let _ = tokio::time::timeout(Duration::from_secs(5), async {
                    if !matches!(recovery, Ok(Ok(()))) {
                        let _ = channel.signal(russh::Sig::TERM).await;
                    }
                    channel.close().await
                })
                .await;
            }
            c.channel.take();
            c.restored = true;
        }
        Ok(())
    }

    pub(super) async fn open(
        handle: &SshConnectionHandle,
        owner: Arc<BoundNodeOwner>,
    ) -> Result<Self, IdeBindError> {
        let mut failures = Vec::new();
        let (kind, channel, token) =
            handle
                .open_command_stream(&mut failures)
                .await
                .map_err(|_| IdeBindError {
                    error: ide_error_from_agent_error(AgentError::StartFailed(
                        "SSH command channel unavailable".into(),
                    )),
                    stage: if failures.is_empty() {
                        IdeBindStage::Connect
                    } else {
                        IdeBindStage::ProbeChannels(failures)
                    },
                })?;
        Ok(Self::Dedicated(DedicatedIdeChannel {
            channel: Some(channel),
            token,
            kind,
            restored: false,
            tail: Zeroizing::new(Vec::new()),
            _owner: owner,
            runtime: tokio::runtime::Handle::current(),
        }))
    }
}

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;
