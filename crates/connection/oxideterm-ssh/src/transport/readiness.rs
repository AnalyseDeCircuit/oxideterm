// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! A gateway may still be connecting after accepting the last login reply.
//! Only the newly opened channel participates in settling and verification.

use super::{ProbeCapture, ShellSampleCapture, SshConnectionHandle};
use crate::{RemoteEnvFailure as Failure, RemoteEnvStage as Stage};
use futures_util::FutureExt;
use oxideterm_terminal_encoding::{TerminalEncoding, TerminalOutputDecoder};
use oxideterm_terminal_engine_core::parser::{ByteParser, EventSink, Params};
use russh::{Channel, ChannelMsg, client};
use std::{borrow::Cow, time::Duration};
use tokio::time::{Instant, timeout_at};
use zeroize::{Zeroize, Zeroizing};

const QUIET: Duration = Duration::from_secs(1);
const SETTLE_BUDGET: Duration = Duration::from_secs(15);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_ATTEMPTS: usize = 3;
const MAX_RESPONSE: usize = 64 * 1024;

// Track only the current row. Cursor movement alone, including CR before an
// identical redraw, must not postpone verification.
#[derive(Default)]
struct Row {
    cells: Zeroizing<Vec<char>>,
    cursor: usize,
    advanced: bool,
    redrawing: bool,
}

const MAX_COLUMNS: usize = 2048;

impl EventSink for Row {
    const CAPTURE_OSC: bool = false;

    fn print(&mut self, c: char) {
        if self.cursor == MAX_COLUMNS {
            // Keep counting activity on oversized lines without storing more text.
            self.advanced = true;
            return;
        }
        if self.cursor >= self.cells.len() {
            self.cells.resize(self.cursor + 1, ' ');
        }
        self.cells[self.cursor] = c;
        self.cursor += 1;
    }

    fn print_text(&mut self, text: &str) {
        for c in text.chars() {
            self.print(c);
        }
    }

    fn print_indexed_lines(&mut self, _: &str, _: &[usize], _: Option<usize>) {
        // The parser only batches complete CRLF-terminated lines.
        self.execute(b'\n');
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\r' => self.cursor = 0,
            b'\n' => {
                self.cells.zeroize();
                self.cursor = 0;
                self.advanced = true;
            }
            8 => self.cursor = self.cursor.saturating_sub(1),
            b'\t' => self.cursor = ((self.cursor / 8 + 1) * 8).min(MAX_COLUMNS),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params<'_>, inter: &[u8], ignore: bool, action: char) {
        if ignore || !inter.is_empty() {
            return;
        }
        let n = params
            .iter()
            .next()
            .and_then(|p| p.first())
            .copied()
            .unwrap_or(0) as usize;
        match action {
            'G' => self.cursor = n.saturating_sub(1).min(MAX_COLUMNS),
            'C' => self.cursor = (self.cursor + n.max(1)).min(MAX_COLUMNS),
            'D' => self.cursor = self.cursor.saturating_sub(n.max(1)),
            'K' => {
                let len = self.cells.len();
                let range = match n {
                    0 => self.cursor.min(len)..len,
                    1 => 0..(self.cursor + 1).min(len),
                    2 => 0..len,
                    _ => return,
                };
                self.redrawing |= range.start == 0 && range.end == len;
                self.cells[range].fill(' ');
            }
            _ => {}
        }
    }
}

struct Output {
    decoder: TerminalOutputDecoder,
    parser: ByteParser,
    row: Row,
    displayed: Zeroizing<Vec<char>>,
    redraw_until: Option<Instant>,
}

impl Output {
    fn new(encoding: TerminalEncoding) -> Self {
        let mut row = Row::default();
        row.cells.reserve_exact(MAX_COLUMNS);
        Self {
            decoder: TerminalOutputDecoder::new(encoding),
            parser: ByteParser::default(),
            row,
            displayed: Zeroizing::new(Vec::with_capacity(MAX_COLUMNS)),
            redraw_until: None,
        }
    }

    fn changed(&mut self, data: &[u8]) -> bool {
        self.row.advanced = false;
        match self.decoder.decode_to_utf8_bytes(data) {
            Cow::Borrowed(bytes) => self.parser.advance(&mut self.row, bytes),
            Cow::Owned(bytes) => self.parser.advance(&mut self.row, &Zeroizing::new(bytes)),
        }
        let cells = &self.row.cells;
        let end = cells.iter().rposition(|&c| c != ' ').map_or(0, |i| i + 1);
        // A clear and repaint may span several packets. Keep the previous quiet
        // deadline if the prompt is restored, but wait out a genuine clear.
        if self.row.redrawing
            && !self.row.advanced
            && end < self.displayed.len()
            && self.displayed.starts_with(&cells[..end])
        {
            self.redraw_until = Some(Instant::now() + QUIET);
            return false;
        }
        self.row.redrawing = false;
        self.redraw_until = None;
        if self.displayed.as_slice() == &cells[..end] {
            return self.row.advanced;
        }
        self.displayed.zeroize();
        self.displayed.extend_from_slice(&cells[..end]);
        true
    }
}

pub(super) enum Startup<'a> {
    Shell {
        init_command: &'a str,
        frame: Option<&'a str>,
    },
    // An exec stream or a shell that has already passed its line check.
    Stream(&'a str),
}

impl Startup<'_> {
    fn frame(&self) -> Option<&str> {
        match self {
            Self::Stream(token) => Some(token),
            Self::Shell { frame, .. } => *frame,
        }
    }

    fn request(&self, pty: bool, attempt: usize) -> (String, String) {
        let enter = if pty { '\r' } else { '\n' };
        if let Some(token) = self.frame() {
            // A delayed response must never hand the next attempt's frame to the IDE.
            return (
                format!("printf '\\036%s:CHANNEL_READY\\037\\n' '{token}-{attempt}'{enter}"),
                format!("\x1e{token}-{attempt}:CHANNEL_READY\x1f"),
            );
        }
        let marker = format!("__OXIDE_PROBE_{}__", uuid::Uuid::new_v4().simple());
        let command = if pty
            && let Self::Shell { init_command, .. } = self
            && !init_command.is_empty()
            && !init_command.starts_with("set PROMPT=")
        {
            format!("stty -echo -icanon 2>/dev/null; printf '\\n%s\\n' '{marker}'\r")
        } else {
            format!("echo {marker}{enter}")
        };
        (command, marker)
    }
}

enum Response<'a> {
    Line(ShellSampleCapture<'a>),
    Frame { marker: &'a [u8], matched: usize },
}

impl Response<'_> {
    fn feed(&mut self, data: &[u8]) -> bool {
        match self {
            Self::Line(capture) => capture.feed(data),
            Self::Frame { marker, matched } => {
                // The record separator occurs only at the start of an IDE frame.
                for &byte in data {
                    if marker[*matched] == byte {
                        *matched += 1;
                        if *matched == marker.len() {
                            return true;
                        }
                    } else {
                        *matched = usize::from(byte == marker[0]);
                    }
                }
                false
            }
        }
    }
}

impl SshConnectionHandle {
    /// Only the idempotent readiness marker is retried. The caller owns the payload.
    pub(super) async fn verify_ready(
        &self,
        channel: &mut Channel<client::Msg>,
        startup: Startup<'_>,
        pty: bool,
        probe: &mut ProbeCapture,
    ) -> Result<(), Failure> {
        let encoding = self
            .config()
            .shell_login
            .as_ref()
            .map_or(self.config().shell_encoding, |plan| plan.encoding);
        let mut stdout = Output::new(encoding);
        let mut stderr = Output::new(encoding);
        let mut remaining = MAX_RESPONSE;
        let mut attempts = 0;
        let start = Instant::now();
        let mut settle_until = start + SETTLE_BUDGET;
        let fresh_shell = matches!(startup, Startup::Shell { .. });
        let mut check_queued = fresh_shell && !self.has_shell_login();
        let mut quiet_until = if fresh_shell && !check_queued {
            start + QUIET
        } else {
            start
        };
        let mut reply_until = None;
        let mut marker;
        let mut response = None;
        loop {
            let now = Instant::now();
            let deadline = if let Some(until) = reply_until {
                if now >= until {
                    if attempts == MAX_ATTEMPTS {
                        return Err(Failure::Timeout);
                    }
                    reply_until = None;
                    quiet_until = now + QUIET;
                    continue;
                }
                until
            } else {
                probe.stage = Stage::WaitForStableOutput;
                if now >= settle_until {
                    return Err(Failure::Timeout);
                }
                let ready_at = [stdout.redraw_until, stderr.redraw_until]
                    .into_iter()
                    .flatten()
                    .fold(quiet_until, Instant::max);
                if !check_queued && now >= ready_at {
                    probe.finish_prompt();
                    let until = now + RESPONSE_TIMEOUT;
                    let command;
                    (command, marker) = startup.request(pty, attempts);
                    response = Some(if startup.frame().is_some() {
                        probe.stage = Stage::WaitForChannel;
                        Response::Frame {
                            marker: marker.as_bytes(),
                            matched: 0,
                        }
                    } else {
                        probe.stage = Stage::WaitForShell;
                        Response::Line(ShellSampleCapture::new(&marker, MAX_RESPONSE))
                    });
                    // An interrupted write has unknown completion. Retry only a missing reply.
                    timeout_at(until, channel.data(command.as_bytes()))
                        .await
                        .map_err(|_| Failure::Timeout)?
                        .map_err(|_| Failure::Channel)?;
                    attempts += 1;
                    reply_until = Some(until);
                    settle_until += RESPONSE_TIMEOUT;
                    continue;
                }
                ready_at.min(settle_until)
            };

            let message = if check_queued {
                // Inspect the output already available without delaying a silent shell.
                let Some(message) = channel.wait().now_or_never() else {
                    check_queued = false;
                    continue;
                };
                message
            } else {
                let Ok(message) = timeout_at(deadline, channel.wait()).await else {
                    continue;
                };
                message
            };
            let message = message.ok_or(Failure::Channel)?;
            probe.observe(&message);
            let changed = match message {
                ChannelMsg::Data { data } => {
                    // A late or fragmented reply can still complete during the next quiet period.
                    if let Some(response) = response.as_mut() {
                        remaining = remaining
                            .checked_sub(data.len())
                            .ok_or(Failure::OutputLimit)?;
                        if response.feed(&data) {
                            return Ok(());
                        }
                    }
                    stdout.changed(&data)
                }
                ChannelMsg::ExtendedData { ext: 1, data } => stderr.changed(&data),
                ChannelMsg::Failure => return Err(Failure::Rejected),
                ChannelMsg::ExitStatus { exit_status } => return Err(Failure::Exit(exit_status)),
                ChannelMsg::Close | ChannelMsg::Eof => return Err(Failure::Channel),
                _ => false,
            };
            if changed {
                quiet_until = Instant::now() + QUIET;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_readiness_distinguishes_progress_from_repainting_the_same_prompt() {
        let mut output = Output::new(TerminalEncoding::Utf8);
        assert!(output.changed(b"Connecting 1"));
        assert!(output.changed(b"\rConnecting 2"));
        assert!(!output.changed(b"\r\x1b[2K\x1b[32mConnecting 2\x1b[0m"));
        assert!(!output.changed(b"\r\x1b[2K"));
        assert!(!output.changed(b"Connect"));
        assert!(!output.changed(b"ing 2"));
        assert_eq!(output.redraw_until, None);
        assert!(!output.changed(b"\r\x1b[2K"));
        assert!(output.changed(b"Connecting 4"));
        assert!(output.changed(b"\x083"));
        assert!(!output.changed(b"\x1b[D3"));
        assert!(output.changed(b"\x1b[D\x1b[K"));
        assert!(output.changed(b"\r\nready$ "));
        assert!(!output.changed(b"\x1b[3"));
        assert!(!output.changed(b"1m\x1b]0;title\x07"));
    }
}
