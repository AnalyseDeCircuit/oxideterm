// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use SshTransportError::{
    CommandChannelUnavailable as Unavailable, CommandOutcomeUnknown as Unknown,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};

const HELPER: &str = include_str!("controlled_input.sh");
const MAX_LINE: usize = 16 * 1024;

/// The caller owns this channel for one request or one authorized monitor.
/// A Shell is never returned to a pool after entering the input protocol.
pub(super) struct ControlledInput {
    channel: ChannelCloseGuard,
    pending: Option<Zeroizing<Vec<u8>>>,
}

// Login shells may parse each newline independently. Keep the fixed helper in
// one quoted argument and transfer all variable command/input data afterwards.
fn bootstrap(nonce: &str, mode: &str) -> String {
    let script = HELPER
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "exec /bin/sh -c {} oxide {nonce} {mode}",
        command::unix_quote(&script).as_str()
    )
}

impl ControlledInput {
    pub(super) async fn open(
        owner: &SshConnectionHandle,
        report: &mut SshSnapshotDiagnostics,
        stream: bool,
    ) -> Result<Self, SshTransportError> {
        let pooled = owner.sampling_transport()?;
        let (kind, channel) = owner
            .open_execution(&pooled, Some(""), &mut report.attempts)
            .await?;
        report.attempts.clear();
        report.channel = Some(kind);
        let pty = kind == SshCommandChannel::PtyShell;
        let mut input = Self {
            channel,
            pending: None,
        };
        if kind != SshCommandChannel::Exec {
            report.input_unverified = true;
            input.pending = Some(Zeroizing::new(Vec::new()));
            timeout(SHELL_OPEN_TIMEOUT, input.handshake(pty, stream))
                .await
                .map_err(|_| SshTransportError::Timeout)?
                .map_err(|_| Unavailable)?;
            report.input_unverified = false;
        }
        if !owner
            .physical::<PooledSshConnection>()
            .is_some_and(|current| Arc::ptr_eq(&pooled, &current))
        {
            return Err(Unavailable);
        }
        Ok(input)
    }

    async fn handshake(&mut self, pty: bool, stream: bool) -> Result<(), SshTransportError> {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let mode = if stream { "stream" } else { "once" };
        let enter = if pty { '\r' } else { '\n' };
        let mut bootstrap = bootstrap(&nonce, mode);
        bootstrap.push(enter);
        self.channel
            .get_mut()
            .data(bootstrap.as_bytes())
            .await
            .map_err(|_| Unavailable)?;
        // Ignore a bounded banner / bootstrap echo only before the unique ready line.
        let ready = format!("READY-{nonce}");
        let mut remaining = MAX_LINE;
        loop {
            let line = self.line().await?;
            remaining = remaining.checked_sub(line.len() + 1).ok_or(Unavailable)?;
            if line.as_slice() == ready.as_bytes() {
                break;
            }
        }
        let challenge = uuid::Uuid::new_v4().simple().to_string();
        self.write(challenge.as_bytes()).await?;
        let response = format!("OK-{challenge}");
        if self.line().await?.as_slice() != response.as_bytes()
            || self.pending.as_ref().is_some_and(|bytes| !bytes.is_empty())
        {
            return Err(Unavailable);
        }
        Ok(())
    }

    async fn line(&mut self) -> Result<Zeroizing<Vec<u8>>, SshTransportError> {
        let bytes = self.pending.as_mut().ok_or(Unknown)?;
        loop {
            if let Some(end) = bytes.iter().position(|b| *b == b'\n') {
                if end > MAX_LINE {
                    return Err(Unknown);
                }
                let rest = Zeroizing::new(bytes.split_off(end + 1));
                let mut line = std::mem::replace(bytes, rest);
                line.pop();
                return Ok(line);
            }
            if bytes.len() > MAX_LINE {
                return Err(Unknown);
            }
            match self.channel.get_mut().wait().await {
                Some(ChannelMsg::Data { data }) => bytes.extend_from_slice(&data),
                Some(ChannelMsg::Success | ChannelMsg::WindowAdjusted { .. }) => {}
                _ => return Err(Unknown),
            }
        }
    }

    pub(super) async fn start(&mut self, command: &str) -> Result<(), SshTransportError> {
        if self.pending.is_some() {
            return self.write(command.as_bytes()).await;
        }
        let channel = self.channel.get_mut();
        channel.exec(true, command).await.map_err(|_| Unknown)?;
        // Do not submit stdin to an Exec request that has not been accepted.
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => return Ok(()),
                Some(ChannelMsg::Failure) => {
                    return Err(SshTransportError::CommandRejected);
                }
                Some(ChannelMsg::WindowAdjusted { .. }) => {}
                _ => return Err(Unknown),
            }
        }
    }

    pub(super) async fn write(&mut self, data: &[u8]) -> Result<(), SshTransportError> {
        let mut encoded = Zeroizing::new(String::new());
        let bytes = if self.pending.is_some() {
            encoded.reserve(data.len().div_ceil(3) * 4 + 1);
            STANDARD.encode_string(data, &mut encoded);
            encoded.push('\n');
            encoded.as_bytes()
        } else {
            data
        };
        self.channel
            .get_mut()
            .data(bytes)
            .await
            .map_err(|_| Unknown)
    }

    pub(super) async fn wait(&mut self) -> Option<ChannelMsg> {
        if self.pending.is_none() {
            return self.channel.get_mut().wait().await;
        }
        let line = self.line().await.ok()?;
        let (&tag, value) = line.split_first()?;
        Some(match tag {
            b'O' => ChannelMsg::Data {
                data: STANDARD.decode(value).ok()?.into(),
            },
            b'E' => ChannelMsg::ExtendedData {
                ext: 1,
                data: STANDARD.decode(value).ok()?.into(),
            },
            b'X' => ChannelMsg::ExitStatus {
                exit_status: std::str::from_utf8(value).ok()?.parse().ok()?,
            },
            _ => return None,
        })
    }
}

impl SshConnectionHandle {
    pub async fn capture_host_input(
        &self,
        command: &str,
        stdin: Zeroizing<Vec<u8>>,
        deadline: Duration,
        limit: usize,
        report: &mut SshSnapshotDiagnostics,
    ) -> Result<SshSecretCommandOutput, SshTransportError> {
        *report = Default::default();
        let result = async {
            let mut input = ControlledInput::open(self, report, false).await?;
            // Exec can start at the request. The one-shot helper cannot launch
            // its child until the subsequent payload frame has been sent.
            let mut submitted = input.pending.is_none();
            timeout(deadline, async {
                input
                    .start(command)
                    .await
                    .map_err(|error| if submitted { error } else { Unavailable })?;
                submitted = true;
                input.write(&stdin).await?;
                drop(stdin);
                if input.pending.is_none() {
                    input.channel.get_mut().eof().await.map_err(|_| Unknown)?;
                }
                let mut output = SshSecretCommandOutput {
                    stdout: Zeroizing::new(Vec::new()),
                    stderr: Zeroizing::new(Vec::new()),
                    exit_code: None,
                    truncated: false,
                };
                let mut size = 0;
                while let Some(message) = input.wait().await {
                    let (target, data) = match message {
                        ChannelMsg::Data { data } => (&mut output.stdout, data),
                        ChannelMsg::ExtendedData { data, ext: 1 } => (&mut output.stderr, data),
                        ChannelMsg::ExitStatus { exit_status } => {
                            output.exit_code = Some(exit_status as i32);
                            if input.pending.is_some() {
                                break;
                            }
                            continue;
                        }
                        ChannelMsg::Close => break,
                        ChannelMsg::Failure => return Err(Unknown),
                        _ => continue,
                    };
                    append_limited_command_output(
                        target,
                        &data,
                        limit,
                        &mut size,
                        &mut output.truncated,
                    );
                }
                output.exit_code.ok_or(Unknown)?;
                Ok(output)
            })
            .await
            .map_err(|_| {
                report.failure = Some(crate::RemoteEnvFailure::Timeout);
                if submitted {
                    Unknown
                } else {
                    SshTransportError::Timeout
                }
            })?
        }
        .await;
        if let Err(error) = &result {
            report
                .failure
                .get_or_insert_with(|| crate::RemoteEnvFailure::from_transport(error));
        }
        result
    }
}

#[cfg(all(test, unix))]
#[test]
fn controlled_input_helper_preserves_binary_stdin_and_separates_interactive_stderr() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    // Model a minimal target. Only the actual transport utilities are on PATH.
    let bin = tempfile::tempdir().unwrap();
    let path = std::env::var_os("PATH").unwrap();
    for name in ["base64", "dd", "cat"] {
        let utility = std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|file| file.is_file())
            .unwrap();
        std::os::unix::fs::symlink(utility, bin.path().join(name)).unwrap();
    }
    for mode in ["once", "stream"] {
        let mut child = Command::new("/bin/sh")
            .env_clear()
            .env("PATH", bin.path())
            .args(["-c", &bootstrap("fixture", mode)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut lines = output.lines().map(Result::unwrap);
        let mut send = |bytes: &[u8]| writeln!(&mut input, "{}", STANDARD.encode(bytes)).unwrap();
        assert_eq!(lines.next().unwrap(), "");
        assert_eq!(lines.next().unwrap(), "READY-fixture");
        send(b"0123456789abcdef0123456789abcdef");
        assert_eq!(lines.next().unwrap(), "OK-0123456789abcdef0123456789abcdef");
        if mode == "once" {
            send(b"cat; exit 7");
            send(b"a\nb\0c");
            assert_eq!(lines.next().unwrap(), "OYQpiAGM=");
            assert_eq!(lines.next().unwrap(), "X7");
        } else {
            send(b"printf prompt >&2; read -r reply; [ \"$reply\" = synthetic ] || exit 1; printf ready; read -r action; [ \"$action\" = refresh ] || exit 2; printf next");
            assert_eq!(lines.next().unwrap(), "EcHJvbXB0");
            send(b"synthetic\n");
            assert_eq!(lines.next().unwrap(), "OcmVhZHk=");
            send(b"refresh\n");
            assert_eq!(lines.next().unwrap(), "ObmV4dA==");
            assert_eq!(lines.next().unwrap(), "X0");
        }
        drop(input);
        assert!(child.wait().unwrap().success());
    }

    // An incomplete final line must not run even a command that ignores stdin.
    let mut interrupted = Command::new("/bin/sh")
        .env_clear()
        .env("PATH", bin.path())
        .args(["-c", &bootstrap("fixture", "once")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = interrupted.stdin.take().unwrap();
    write!(
        &mut input,
        "{}\n{}\nYWJj",
        STANDARD.encode(b"0123456789abcdef0123456789abcdef"),
        STANDARD.encode(b"printf executed")
    )
    .unwrap();
    drop(input);
    let stopped = interrupted.wait_with_output().unwrap();
    assert!(!stopped.status.success());
    assert_eq!(
        stopped.stdout,
        b"\nREADY-fixture\nOK-0123456789abcdef0123456789abcdef\n"
    );

    // A missing decoder must halt setup before the client sees a ready line.
    let failed = Command::new("/bin/sh")
        .env_clear()
        .env("PATH", "/nonexistent")
        .args(["-c", &bootstrap("fixture", "once")])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
}
