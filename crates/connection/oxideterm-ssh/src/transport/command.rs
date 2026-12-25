use super::*;

mod selection;
pub(super) use selection::CommandCapabilities;
pub use selection::CommandChannelState;
mod snapshot;
pub use snapshot::{SshSnapshotDiagnostics, SshSnapshotShell};

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshCommandChannel {
    Exec,
    Shell,
    PtyShell,
}

pub struct SshCommandExecution {
    pub output: SshCommandOutput,
    pub channel: SshCommandChannel,
    /// PTYs carry stderr on their terminal output stream.
    pub stderr_merged: bool,
}

impl std::fmt::Debug for SshCommandExecution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshCommandExecution")
            .field("channel", &self.channel)
            .field("stderr_merged", &self.stderr_merged)
            .field("exit_code", &self.output.exit_code)
            .field("truncated", &self.output.truncated)
            .finish_non_exhaustive()
    }
}

impl SshConnectionHandle {
    /// Selects a verified channel before submitting the command. Never replays it.
    pub async fn execute_command(
        &self,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
    ) -> Result<SshCommandExecution, SshTransportError> {
        self.execute_command_inner(command, timeout, max_output_size, None, None)
            .await
    }

    async fn execute_command_inner(
        &self,
        command: &str,
        timeout: Duration,
        max_output_size: usize,
        snapshot: Option<&SshSnapshotShell>,
        mut report: Option<&mut SshSnapshotDiagnostics>,
    ) -> Result<SshCommandExecution, SshTransportError> {
        let lifetime = self.transport_lifetime();
        let pooled = self.sampling_transport()?;
        let mut slot = match snapshot {
            Some(request) => Some(request.idle.lock().await),
            None => None,
        };
        let idle = slot
            .as_mut()
            .and_then(|slot| slot.take())
            .filter(|idle| idle.belongs_to(&pooled));
        let known = self.remote_env();
        let init = known.as_ref().and_then(|env| shell_init(&env.os_type));
        let mut local = Vec::new();
        let failures = report
            .as_deref_mut()
            .map(|r| &mut r.attempts)
            .unwrap_or(&mut local);
        let resumed = match idle {
            Some(parked) => {
                let kind = parked.kind;
                parked.resume().await.map(|shell| (kind, shell))
            }
            _ => None,
        };
        let (channel, session) = match resumed {
            Some(session) => session,
            None => {
                self.open_execution(&pooled, init.unwrap_or_default(), failures)
                    .await?
            }
        };
        if !self
            .physical::<PooledSshConnection>()
            .is_some_and(|current| Arc::ptr_eq(&current, &pooled))
        {
            return Err(SshTransportError::CommandChannelUnavailable);
        }
        if let Some(report) = report.as_deref_mut() {
            report.attempts.clear();
            report.channel = Some(channel);
        }
        if channel == SshCommandChannel::Exec {
            let captured = Self::capture_exec_channel(
                session,
                command,
                timeout,
                max_output_size,
                None,
                None,
                None,
            )
            .await;
            let captured = captured.map_err(|error| {
                if let Some(report) = report.as_deref_mut()
                    && matches!(error, SshTransportError::Timeout)
                {
                    report.failure = Some(crate::RemoteEnvFailure::Timeout);
                }
                match error {
                    SshTransportError::CommandRejected => error,
                    _ => SshTransportError::CommandOutcomeUnknown,
                }
            })?;
            if captured.exit_code.is_none() {
                return Err(SshTransportError::CommandOutcomeUnknown);
            }
            return Ok(SshCommandExecution {
                output: SshCommandOutput {
                    stdout: String::from_utf8_lossy(&captured.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&captured.stderr).into_owned(),
                    exit_code: captured.exit_code,
                    truncated: captured.truncated,
                },
                channel,
                stderr_merged: false,
            });
        }
        let with_pty = channel == SshCommandChannel::PtyShell;
        let mut opened = SshShellChannel {
            channel: session,
            with_pty,
        };
        let environment = match known {
            Some(env) => env,
            None => {
                crate::connection_registry::identify_environment(self, Some((channel, &mut opened)))
                    .await
            }
        };
        let Some(initialization) = shell_init(&environment.os_type) else {
            if let Some(report) = report.as_deref_mut()
                && let Some(failure) = self.remote_env_diagnostics()
            {
                report.attempts.clone_from(&failure.attempts);
            }
            return Err(SshTransportError::CommandChannelUnavailable);
        };
        let windows = environment.os_type == "Windows";
        let mut shell = opened.channel;
        if init.is_none() {
            // Platform detection used the same channel before its dialect was known.
            let input = shell_input(initialization, with_pty);
            tokio::time::timeout(SHELL_OPEN_TIMEOUT, shell.get_mut().data(input.as_bytes()))
                .await
                .map_err(|_| SshTransportError::Timeout)?
                .map_err(|error| SshTransportError::Channel(error.to_string()))?;
        }
        if !self
            .physical::<PooledSshConnection>()
            .is_some_and(|current| Arc::ptr_eq(&current, &pooled))
        {
            return Err(SshTransportError::CommandChannelUnavailable);
        }
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let begin = format!("__OXIDE_BEGIN_{nonce}__");
        let end = format!("__OXIDE_DONE_{nonce}__");
        let script = framed_script(command, &begin, &end, windows, with_pty);
        let input = Zeroizing::new(if with_pty {
            script.replace("\r\n", "\n").replace('\n', "\r")
        } else {
            script.to_string()
        });
        let mut capture = FramedCapture::new(begin, end, max_output_size, with_pty, windows);
        // Everything below may have executed the command. No alternative channel
        // is attempted on send failure, timeout, truncation, or disconnect.
        let result = tokio::time::timeout(timeout, async {
            shell
                .get_mut()
                .data(input.as_bytes())
                .await
                .map_err(|_| SshTransportError::CommandOutcomeUnknown)?;
            loop {
                match shell.get_mut().wait().await {
                    Some(ChannelMsg::Data { data }) => {
                        capture.data(&data);
                        if capture.complete() {
                            return Ok(capture.finish());
                        }
                    }
                    Some(ChannelMsg::ExtendedData { data, ext: 1 }) => {
                        capture.stderr_data(&data);
                        if capture.complete() {
                            return Ok(capture.finish());
                        }
                    }
                    Some(ChannelMsg::Eof | ChannelMsg::Close) | None => {
                        return Err(SshTransportError::CommandOutcomeUnknown);
                    }
                    Some(ChannelMsg::Failure) => {
                        return Err(SshTransportError::CommandOutcomeUnknown);
                    }
                    _ => {}
                }
            }
        })
        .await;
        if result.is_err()
            && let Some(report) = report
        {
            report.failure = Some(crate::RemoteEnvFailure::Timeout);
        }
        if let (Some(request), Some(mut slot), Ok(Ok(_))) = (snapshot, slot, &result) {
            *slot = Some(request.park(&pooled, channel, lifetime, shell));
        } else {
            let _ = tokio::time::timeout(SHELL_CLOSE_TIMEOUT, shell.get_mut().close()).await;
            shell.take();
        }
        Ok(SshCommandExecution {
            output: result.map_err(|_| SshTransportError::CommandOutcomeUnknown)??,
            channel,
            stderr_merged: with_pty,
        })
    }
}

fn shell_init(os: &str) -> Option<&'static str> {
    match os {
        "Windows" => Some(
            "set PROMPT=\r\nif (Get-Module PSReadLine) { Set-PSReadLineOption -HistorySaveStyle SaveNothing }\r\n",
        ),
        "Linux" | "macOS" | "FreeBSD" | "OpenBSD" | "NetBSD" | "SunOS" | "Windows_MinGW"
        | "Windows_MSYS" | "Windows_Cygwin" => {
            Some("unset HISTFILE; export PS1='' PS2=''; stty -echo 2>/dev/null\n")
        }
        _ => None,
    }
}

pub(super) fn unix_quote(value: &str) -> Zeroizing<String> {
    let mut quoted = Zeroizing::new(String::from("'"));
    for ch in value.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

fn encoded_powershell(script: &str) -> Zeroizing<String> {
    use base64::Engine as _;
    let bytes = Zeroizing::new(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(bytes.as_slice()))
}

fn framed_script(
    command: &str,
    begin: &str,
    end: &str,
    windows: bool,
    merged: bool,
) -> Zeroizing<String> {
    if windows {
        // A child process keeps explicit `exit` inside the payload from skipping the trailer.
        let payload = encoded_powershell(command);
        let stderr_end = if merged {
            String::new()
        } else {
            format!("; [Console]::Error.WriteLine(''); [Console]::Error.WriteLine('{end}_ERR')")
        };
        let script = Zeroizing::new(format!(
            "Write-Output ''; Write-Output '{begin}'; & powershell -NoProfile -NonInteractive -EncodedCommand {}; $code=$LASTEXITCODE; Write-Output ''; Write-Output ('{end}:'+$code){stderr_end}",
            payload.as_str()
        ));
        let encoded = encoded_powershell(&script);
        Zeroizing::new(format!(
            "powershell -NoProfile -NonInteractive -EncodedCommand {}\r\n",
            encoded.as_str()
        ))
    } else {
        let payload = unix_quote(command);
        let stderr_end = if merged {
            String::new()
        } else {
            format!("; printf '\\n{end}_ERR\\n' >&2")
        };
        let body = Zeroizing::new(format!(
            "printf '\\n{begin}\\n'; sh -c {}; __oxide_code=$?; printf '\\n{end}:%s\\n' \"$__oxide_code\"{stderr_end}",
            payload.as_str()
        ));
        let body = unix_quote(&body);
        Zeroizing::new(format!("sh -c {}\n", body.as_str()))
    }
}

struct FramedCapture {
    begin: String,
    end: String,
    line: Zeroizing<Vec<u8>>,
    stdout: Zeroizing<Vec<u8>>,
    stderr: Zeroizing<Vec<u8>>,
    stdout_tail: Zeroizing<Vec<u8>>,
    stderr_tail: Zeroizing<Vec<u8>>,
    stderr_line: Zeroizing<Vec<u8>>,
    stderr_long_line: bool,
    stderr_done: bool,
    limit: usize,
    total: usize,
    started: bool,
    long_line: bool,
    truncated: bool,
    pty: bool,
    previous_cr: bool,
    crlf_separator: bool,
    exit_code: Option<i32>,
}

impl FramedCapture {
    fn new(begin: String, end: String, limit: usize, pty: bool, windows: bool) -> Self {
        Self {
            begin,
            end,
            line: Zeroizing::new(Vec::new()),
            stdout: Zeroizing::new(Vec::new()),
            stderr: Zeroizing::new(Vec::new()),
            stdout_tail: Zeroizing::new(Vec::new()),
            stderr_tail: Zeroizing::new(Vec::new()),
            stderr_line: Zeroizing::new(Vec::new()),
            stderr_long_line: false,
            stderr_done: false,
            limit,
            total: 0,
            started: false,
            long_line: false,
            truncated: false,
            pty,
            previous_cr: false,
            crlf_separator: windows && !pty,
            exit_code: None,
        }
    }

    fn stdout(&mut self, data: &[u8]) {
        self.stdout_tail.extend_from_slice(data);
        let payload_len = self
            .stdout_tail
            .len()
            .saturating_sub(if self.crlf_separator { 2 } else { 1 });
        if payload_len == 0 {
            return;
        }
        // Hold back the framing newline so it never consumes the payload budget.
        append_limited_command_output(
            &mut self.stdout,
            &self.stdout_tail[..payload_len],
            self.limit,
            &mut self.total,
            &mut self.truncated,
        );
        self.stdout_tail.drain(..payload_len);
    }

    fn stderr(&mut self, data: &[u8]) {
        self.stderr_tail.extend_from_slice(data);
        let payload_len = self
            .stderr_tail
            .len()
            .saturating_sub(if self.crlf_separator { 2 } else { 1 });
        if payload_len == 0 {
            return;
        }
        append_limited_command_output(
            &mut self.stderr,
            &self.stderr_tail[..payload_len],
            self.limit,
            &mut self.total,
            &mut self.truncated,
        );
        self.stderr_tail.drain(..payload_len);
    }

    fn complete(&self) -> bool {
        self.exit_code.is_some() && (self.pty || self.stderr_done)
    }

    fn stderr_data(&mut self, bytes: &[u8]) {
        let marker = format!("{}_ERR", self.end);
        for &byte in bytes {
            if self.stderr_done {
                break;
            }
            if byte == b'\n' {
                let line = Zeroizing::new(std::mem::take(&mut *self.stderr_line));
                if !self.stderr_long_line
                    && line.strip_suffix(b"\r").unwrap_or(&line) == marker.as_bytes()
                {
                    self.stderr_tail.clear();
                    self.stderr_done = true;
                } else {
                    self.stderr(&line);
                    self.stderr(b"\n");
                }
                self.stderr_long_line = false;
            } else {
                self.stderr_line.push(byte);
                if self.stderr_line.len() > marker.len() + 2 {
                    let line = Zeroizing::new(std::mem::take(&mut *self.stderr_line));
                    self.stderr(&line);
                    self.stderr_long_line = true;
                }
            }
        }
    }

    fn data(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if self.exit_code.is_some() {
                break;
            }
            let byte = if self.pty {
                let previous_cr = self.previous_cr;
                self.previous_cr = byte == b'\r';
                if byte == b'\n' && previous_cr {
                    continue;
                }
                if byte == b'\r' { b'\n' } else { byte }
            } else {
                byte
            };
            if byte == b'\n' {
                self.line_complete();
            } else {
                self.line.push(byte);
                // Long payload/echo lines must not bypass the output memory bound.
                if self.line.len() > self.end.len() + 32 {
                    if self.started {
                        let line = Zeroizing::new(std::mem::take(&mut *self.line));
                        self.stdout(&line);
                    }
                    self.line.clear();
                    self.long_line = true;
                }
            }
        }
    }

    fn line_complete(&mut self) {
        let line = Zeroizing::new(std::mem::take(&mut *self.line));
        let record = line.strip_suffix(b"\r").unwrap_or(&line);
        if !self.long_line && record == self.begin.as_bytes() {
            self.started = true;
        } else if self.started && !self.long_line {
            let status = std::str::from_utf8(record)
                .ok()
                .and_then(|line| line.strip_prefix(self.end.as_str()))
                .and_then(|value| value.strip_prefix(':'))
                .and_then(|value| value.parse::<i32>().ok());
            if let Some(status) = status {
                self.stdout_tail.clear();
                self.exit_code = Some(status);
            } else {
                self.stdout(&line);
                self.stdout(b"\n");
            }
        } else if self.started {
            self.stdout(&line);
            self.stdout(b"\n");
        }
        self.long_line = false;
    }

    fn finish(mut self) -> SshCommandOutput {
        SshCommandOutput {
            stdout: String::from_utf8_lossy(&self.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&self.stderr).into_owned(),
            exit_code: self.exit_code.take(),
            truncated: self.truncated,
        }
    }
}

#[cfg(test)]
mod tests;
