// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! A gateway may still be connecting after accepting the last login reply.
//! Only the newly opened channel participates in settling and verification.

use super::{ProbeCapture, ShellSampleCapture, SshConnectionHandle};
use crate::{RemoteEnvFailure as Failure, RemoteEnvStage as Stage};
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
        }
    }

    fn changed(&mut self, data: &[u8]) -> bool {
        self.row.advanced = false;
        match self.decoder.decode_to_utf8_bytes(data) {
            Cow::Borrowed(bytes) => self.parser.advance(&mut self.row, bytes),
            Cow::Owned(bytes) => self.parser.advance(&mut self.row, &Zeroizing::new(bytes)),
        }
        // Compare the completed redraw, not a transient erase before repainting.
        let cells = &self.row.cells;
        let end = cells.iter().rposition(|&c| c != ' ').map_or(0, |i| i + 1);
        if self.displayed.as_slice() == &cells[..end] {
            return self.row.advanced;
        }
        self.displayed.zeroize();
        self.displayed.extend_from_slice(&cells[..end]);
        true
    }
}

enum Response<'a> {
    Line(ShellSampleCapture<'a>),
    Frame { marker: &'a [u8], matched: usize },
}

impl Response<'_> {
    fn start_attempt(&mut self) {
        // A gateway prompt from the preceding timeout can be unterminated.
        // Do not join it to the new command's first line.
        if let Self::Line(capture) = self {
            capture.line_matches = true;
            capture.marker_position = 0;
        }
    }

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
    /// Only an idempotent startup probe may be retried. Never pass a file operation.
    pub async fn confirm_login_channel(
        &self,
        channel: &mut Channel<client::Msg>,
        command: &str,
        marker: &str,
        probe: &mut ProbeCapture,
    ) -> Result<(), Failure> {
        if !marker.starts_with('\x1e') || !marker.ends_with('\x1f') {
            return Err(Failure::InvalidLogin);
        }
        self.verify_ready(
            channel,
            command,
            Response::Frame {
                marker: marker.as_bytes(),
                matched: 0,
            },
            Stage::WaitForChannel,
            Some(probe),
        )
        .await
    }

    pub(super) async fn confirm_login_shell(
        &self,
        channel: &mut Channel<client::Msg>,
        command: &str,
        marker: &str,
        probe: Option<&mut ProbeCapture>,
    ) -> Result<(), Failure> {
        self.verify_ready(
            channel,
            command,
            Response::Line(ShellSampleCapture::new(marker, MAX_RESPONSE)),
            Stage::WaitForShell,
            probe,
        )
        .await
    }

    async fn verify_ready(
        &self,
        channel: &mut Channel<client::Msg>,
        command: &str,
        mut response: Response<'_>,
        stage: Stage,
        mut probe: Option<&mut ProbeCapture>,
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
        let mut quiet_until = start + QUIET;
        let mut reply_until = None;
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
                if let Some(report) = probe.as_deref_mut() {
                    report.stage = Stage::WaitForStableOutput;
                }
                if now >= settle_until {
                    return Err(Failure::Timeout);
                }
                if now >= quiet_until {
                    if let Some(report) = probe.as_deref_mut() {
                        report.finish_prompt();
                        report.stage = stage;
                    }
                    let until = now + RESPONSE_TIMEOUT;
                    response.start_attempt();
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
                quiet_until.min(settle_until)
            };

            let Ok(message) = timeout_at(deadline, channel.wait()).await else {
                continue;
            };
            let message = message.ok_or(Failure::Channel)?;
            if let Some(report) = probe.as_deref_mut() {
                report.observe(&message);
            }
            let changed = match message {
                ChannelMsg::Data { data } => {
                    // A late or fragmented reply can still complete during the next quiet period.
                    if attempts > 0 {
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
        assert!(output.changed(b"\x083"));
        assert!(!output.changed(b"\x1b[D3"));
        assert!(output.changed(b"\x1b[D\x1b[K"));
        assert!(output.changed(b"\r\nready$ "));
        assert!(!output.changed(b"\x1b[3"));
        assert!(!output.changed(b"1m\x1b]0;title\x07"));
    }
}
