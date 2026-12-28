// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::{borrow::Cow, error::Error, fmt};
use zeroize::{Zeroize, Zeroizing};

use crate::{CommandGuard, ControlEvent, ControlParser, Notification};

pub const CONTROL_MODE_ENTER: &[u8] = b"\x1bP1000p";
pub const CONTROL_MODE_EXIT: &[u8] = b"\x1b\\";
const DEFAULT_MAX_CONTROL_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_PROBE_BYTES: usize = 64 * 1024;
const RETAINED_BUFFER_BYTES: usize = 64 * 1024;

// Do not interpret an oversized record's suffix as pane output or shell input.
enum Recovery {
    SeekExit(usize),
    ExitReason,
    Terminator { escape: bool },
}

impl Recovery {
    fn consume(&mut self, byte: u8) -> bool {
        const EXIT: &[u8] = b"\n%exit";
        match self {
            Self::SeekExit(n) if *n == EXIT.len() => {
                *self = match byte {
                    b'\n' => Self::Terminator { escape: false },
                    b' ' | b'\r' => Self::ExitReason,
                    _ => Self::SeekExit(0),
                };
            }
            Self::SeekExit(n) => {
                *n = if byte == EXIT[*n] {
                    *n + 1
                } else {
                    usize::from(byte == b'\n')
                };
            }
            Self::ExitReason => {
                if byte == b'\n' {
                    *self = Self::Terminator { escape: false };
                }
            }
            Self::Terminator { escape } => {
                if *escape && byte == b'\\' {
                    return true;
                }
                *escape = byte == 0x1b;
            }
        }
        false
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ControlStreamMode {
    #[default]
    Terminal,
    Control,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum StreamEvent<'a> {
    TerminalOutput(Cow<'a, [u8]>),
    Passthrough(&'a [u8]),
    ControlModeEntered,
    Control(ControlEvent<'a>),
    ControlModeExited,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControlStreamError {
    pub line_bytes: usize,
    pub maximum_line_bytes: usize,
}

impl fmt::Display for ControlStreamError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "tmux control line has {} bytes, exceeding the {} byte limit",
            self.line_bytes, self.maximum_line_bytes
        )
    }
}

impl Error for ControlStreamError {}

/// Separates ordinary terminal output from an in-band `tmux -CC` session.
///
/// Complete terminal spans and control lines borrow the caller's read buffer.
/// Only a marker or line split across reads is retained internally.
pub struct ControlStream {
    mode: ControlStreamMode,
    enter_match_bytes: usize,
    wrapping: bool,
    string: u8,
    escaped: bool,
    pane_stream: bool,
    envelope: Option<Zeroizing<Vec<u8>>>,
    discarded: bool,
    entry_probe: Option<Zeroizing<Vec<u8>>>,
    entry_guard: Option<CommandGuard>,
    entry_line_start: usize,
    pending_line: Vec<u8>,
    decoded: Vec<u8>,
    recovery: Option<Recovery>,
    pending_control_escape: bool,
    exit_announced: bool,
    maximum_line_bytes: usize,
    parser: ControlParser,
}

impl Default for ControlStream {
    fn default() -> Self {
        Self::with_maximum_line_bytes(DEFAULT_MAX_CONTROL_LINE_BYTES)
    }
}

impl ControlStream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_maximum_line_bytes(maximum_line_bytes: usize) -> Self {
        Self {
            mode: ControlStreamMode::Terminal,
            enter_match_bytes: 0,
            wrapping: false,
            string: 0,
            escaped: false,
            pane_stream: false,
            envelope: None,
            discarded: false,
            entry_probe: None,
            entry_guard: None,
            entry_line_start: 0,
            pending_line: Vec::new(),
            decoded: Vec::new(),
            recovery: None,
            pending_control_escape: false,
            exit_announced: false,
            maximum_line_bytes: maximum_line_bytes.max(1),
            parser: ControlParser::new(),
        }
    }

    pub fn pane() -> Self {
        Self {
            pane_stream: true,
            ..Self::default()
        }
    }

    pub fn mode(&self) -> ControlStreamMode {
        self.mode
    }

    /// Only a stream at a record boundary can bypass a marker-free block.
    pub fn at_terminal_boundary(&self) -> bool {
        self.mode == ControlStreamMode::Terminal
            && self.enter_match_bytes == 0
            && self.string == 0
            && self.envelope.is_none()
            && self.entry_probe.is_none()
    }

    /// Release tentative ordinary output only when no further bytes can arrive.
    pub fn finish_terminal(&mut self, mut emit: impl FnMut(&[u8])) -> bool {
        self.string = 0;
        self.envelope = None;
        self.escaped = false;
        if let Some(probe) = self.entry_probe.take() {
            emit(CONTROL_MODE_ENTER);
            emit(&probe);
            self.entry_guard = None;
            self.entry_line_start = 0;
            self.parser.reset();
            true
        } else if self.enter_match_bytes != 0 {
            let marker = if self.wrapping {
                WRAPPER
            } else {
                CONTROL_MODE_ENTER
            };
            emit(&marker[..std::mem::take(&mut self.enter_match_bytes)]);
            true
        } else {
            false
        }
    }

    pub fn recovering(&self) -> bool {
        self.recovery.is_some()
    }

    pub fn advance(
        &mut self,
        input: &[u8],
        mut emit: impl FnMut(StreamEvent<'_>),
    ) -> Result<(), ControlStreamError> {
        let mut cursor = 0;
        let mut failure = None;
        while cursor < input.len() {
            if let Some(recovery) = &mut self.recovery {
                let ended = recovery.consume(input[cursor]);
                cursor += 1;
                if ended {
                    self.recovery = None;
                    self.mode = ControlStreamMode::Terminal;
                    emit(StreamEvent::ControlModeExited);
                }
                continue;
            }
            match self.mode {
                ControlStreamMode::Terminal => {
                    self.advance_terminal(input, &mut cursor, &mut emit)?;
                }
                ControlStreamMode::Control => {
                    if let Err(error) = self.advance_control(input, &mut cursor, &mut emit) {
                        failure = Some(error);
                        self.pending_line.zeroize();
                        self.pending_line = Vec::new();
                        self.parser.reset();
                        self.pending_control_escape = false;
                        self.exit_announced = false;
                        self.recovery = Some(Recovery::SeekExit(0));
                    }
                }
            }
        }

        failure.map_or(Ok(()), Err)
    }

    fn start_probe(&mut self) {
        self.entry_probe = Some(Zeroizing::new(Vec::with_capacity(64)));
        self.entry_guard = None;
        self.entry_line_start = 0;
        self.parser.reset();
    }

    fn advance_terminal(
        &mut self,
        input: &[u8],
        cursor: &mut usize,
        emit: &mut impl FnMut(StreamEvent<'_>),
    ) -> Result<(), ControlStreamError> {
        while *cursor < input.len() && self.mode == ControlStreamMode::Terminal {
            if self.entry_probe.is_some() {
                self.advance_entry_probe(input, cursor, emit)?;
                continue;
            }
            if self.envelope.is_some() {
                self.advance_envelope(input, cursor, emit);
                continue;
            }
            if self.enter_match_bytes != 0 {
                if self.enter_match_bytes == 2 {
                    self.wrapping = input[*cursor] == b't';
                }
                let marker = if self.wrapping {
                    WRAPPER
                } else {
                    CONTROL_MODE_ENTER
                };
                if marker[self.enter_match_bytes] == input[*cursor] {
                    *cursor += 1;
                    self.enter_match_bytes += 1;
                    if self.enter_match_bytes == marker.len() {
                        self.enter_match_bytes = 0;
                        if self.string != 0 {
                            // A complete marker inside an opaque string is payload.
                            emit(StreamEvent::TerminalOutput(Cow::Borrowed(marker)));
                        } else if self.wrapping {
                            self.envelope = Some(Zeroizing::new(Vec::new()));
                            self.discarded = !self.pane_stream;
                            self.escaped = false;
                        } else {
                            self.start_probe();
                        }
                    }
                } else {
                    let length = std::mem::take(&mut self.enter_match_bytes);
                    if self.string == 0 {
                        if length >= 2 {
                            self.string = b'P';
                        } else if matches!(input[*cursor], b']' | b'_' | b'X' | b'^') {
                            self.string = input[*cursor];
                        }
                    }
                    emit(StreamEvent::TerminalOutput(Cow::Borrowed(
                        &marker[..length],
                    )));
                }
                continue;
            }
            // Search only at ground level. Keep ordinary runs borrowed, including
            // CSI sequences, and remember string boundaries across transport reads.
            let start = *cursor;
            while *cursor < input.len() {
                let tail = &input[*cursor..];
                if self.string != 0 {
                    if self.escaped {
                        self.escaped = false;
                        if tail[0] == b'\\' {
                            self.string = 0;
                        }
                        *cursor += 1;
                        continue;
                    }
                    let stop = if self.string == b']' {
                        memchr::memchr3(0x1b, 7, 0x18, tail)
                    } else {
                        memchr::memchr3(0x1b, 0x18, 0x1a, tail)
                    };
                    let Some(stop) = stop else {
                        *cursor = input.len();
                        break;
                    };
                    // Preserve the same partial-prefix/EOF contract inside a rejected DCS,
                    // without allowing its contents to start a control session.
                    if tail[stop] == 0x1b && tail.get(stop + 1) == Some(&b'P') {
                        *cursor += stop;
                        break;
                    }
                    *cursor += stop + 1;
                    if tail[stop] == 0x1b {
                        self.escaped = true;
                    } else {
                        self.string = 0;
                    }
                } else if let Some(offset) = memchr::memchr(0x1b, tail) {
                    *cursor += offset;
                    match input.get(*cursor + 1) {
                        Some(b'P') | None => break,
                        Some(c @ (b']' | b'_' | b'X' | b'^')) => {
                            self.string = *c;
                            *cursor += 2;
                        }
                        _ => *cursor += 1,
                    }
                } else {
                    *cursor = input.len();
                }
            }
            if *cursor > start {
                emit(StreamEvent::TerminalOutput(Cow::Borrowed(
                    &input[start..*cursor],
                )));
            }
            if *cursor < input.len() {
                self.enter_match_bytes = 1;
                self.wrapping = false;
                *cursor += 1;
            }
        }
        Ok(())
    }

    fn advance_envelope(
        &mut self,
        input: &[u8],
        cursor: &mut usize,
        emit: &mut impl FnMut(StreamEvent<'_>),
    ) {
        let payload = self.envelope.as_mut().unwrap();
        while *cursor < input.len() {
            if !self.escaped {
                let rest = &input[*cursor..];
                let n = memchr::memchr3(0x1b, 0x18, 0x1a, rest).unwrap_or(rest.len());
                if n > 0 {
                    self.discarded |= n > self.maximum_line_bytes.saturating_sub(payload.len());
                    if !self.discarded {
                        payload.extend_from_slice(&rest[..n]);
                    }
                    *cursor += n;
                    if n == rest.len() {
                        break;
                    }
                }
            }
            let byte = input[*cursor];
            *cursor += 1;
            if self.escaped {
                self.escaped = false;
                if byte == b'\\' {
                    if !self.discarded {
                        emit(StreamEvent::Passthrough(payload));
                    }
                    self.envelope = None;
                    return;
                }
                if byte != 0x1b {
                    self.discarded = true;
                }
            } else if byte == 0x1b {
                self.escaped = true;
                continue;
            } else if matches!(byte, 0x18 | 0x1a) {
                self.envelope = None;
                return;
            }
            if payload.len() >= self.maximum_line_bytes {
                self.discarded = true;
            }
            if !self.discarded {
                payload.push(byte);
            }
        }
    }

    fn advance_entry_probe(
        &mut self,
        input: &[u8],
        cursor: &mut usize,
        emit: &mut impl FnMut(StreamEvent<'_>),
    ) -> Result<(), ControlStreamError> {
        let probe = self.entry_probe.as_mut().expect("entry probe is active");
        let limit = self.maximum_line_bytes.min(MAX_PROBE_BYTES);
        let available = &input[*cursor..];
        let span = &available[..available.len().min(limit + 1 - probe.len())];
        let prefix_remaining = b"%begin ".len().saturating_sub(probe.len());
        let take = if prefix_remaining != 0 {
            let prefix = &b"%begin "[probe.len()..];
            let matched = prefix.iter().zip(span).take_while(|(a, b)| a == b).count();
            if matched < prefix_remaining.min(span.len()) {
                matched + 1
            } else {
                memchr::memchr2(b'\n', 0x1b, span).map_or(span.len(), |i| i + 1)
            }
        } else {
            memchr::memchr2(b'\n', 0x1b, span).map_or(span.len(), |i| i + 1)
        };
        probe.extend_from_slice(&span[..take]);
        *cursor += take;
        let byte = span[take - 1];
        let overflow = probe.len() > limit;
        let prefix_mismatch = self.entry_guard.is_none()
            && !b"%begin ".starts_with(&probe[..probe.len().min(b"%begin ".len())]);
        if byte != b'\n' && byte != 0x1b && !overflow && !prefix_mismatch {
            return Ok(());
        }
        let line = trim_carriage_return(
            &probe[self.entry_line_start..probe.len() - usize::from(byte == b'\n')],
        );
        self.entry_line_start = probe.len();
        let event = self.parser.parse_line(line);
        let confirmed =
            matches!(event, ControlEvent::End(guard) if Some(guard) == self.entry_guard);
        let invalid_end =
            (line.starts_with(b"%end ") && !confirmed) || line.starts_with(b"%error ");
        let rejected = byte == 0x1b
            || overflow
            || prefix_mismatch
            || invalid_end
            || match event {
                ControlEvent::Begin(guard) if self.entry_guard.is_none() => {
                    self.entry_guard = Some(guard);
                    false
                }
                ControlEvent::CommandOutput(_) if self.entry_guard.is_some() => false,
                ControlEvent::End(_) if confirmed => false,
                _ => true,
            };
        if confirmed || rejected {
            let startup = self.entry_guard.take();
            let probe = self.entry_probe.take().expect("entry probe is active");
            self.entry_line_start = 0;
            self.parser.reset();
            if confirmed && !rejected {
                // A DCS marker is ordinary program output until a complete,
                // matching tmux startup reply arrives. No bootstrap commands
                // may be written while the probe is pending.
                self.mode = ControlStreamMode::Control;
                self.exit_announced = false;
                emit(StreamEvent::ControlModeEntered);
                let guard = startup.expect("a confirmed reply has a matching guard");
                emit(StreamEvent::Control(ControlEvent::Begin(guard)));
                // The probe already validated both guards. Only the intervening
                // lines are command output, even if they look like notifications.
                let mut records = probe[..probe.len() - 1].split(|b| *b == b'\n');
                records.next();
                records.next_back();
                for record in records {
                    emit(StreamEvent::Control(ControlEvent::CommandOutput(
                        trim_carriage_return(record),
                    )));
                }
                emit(StreamEvent::Control(ControlEvent::End(guard)));
            } else {
                emit(StreamEvent::TerminalOutput(Cow::Borrowed(
                    CONTROL_MODE_ENTER,
                )));
                emit(StreamEvent::TerminalOutput(Cow::Borrowed(&probe)));
            }
        }
        Ok(())
    }

    fn advance_control(
        &mut self,
        input: &[u8],
        cursor: &mut usize,
        emit: &mut impl FnMut(StreamEvent<'_>),
    ) -> Result<(), ControlStreamError> {
        while *cursor < input.len() && self.mode == ControlStreamMode::Control {
            if self.pending_control_escape {
                if input[*cursor] == b'\\' && self.exit_announced {
                    self.emit_pending_line(emit);
                    self.pending_control_escape = false;
                    self.exit_announced = false;
                    self.mode = ControlStreamMode::Terminal;
                    self.parser.reset();
                    *cursor += 1;
                    emit(StreamEvent::ControlModeExited);
                    continue;
                }

                self.append_pending(&[0x1b])?;
                self.pending_control_escape = false;
                continue;
            }

            let remaining = &input[*cursor..];
            let delimiter = memchr::memchr2(b'\n', 0x1b, remaining);
            let Some(delimiter_offset) = delimiter else {
                self.append_pending(remaining)?;
                *cursor = input.len();
                return Ok(());
            };

            let delimiter_index = *cursor + delimiter_offset;
            match input[delimiter_index] {
                b'\n' => {
                    let line = &input[*cursor..delimiter_index];
                    if self.pending_line.is_empty() {
                        self.check_line_length(line.len())?;
                        self.emit_line(trim_carriage_return(line), emit);
                    } else {
                        self.append_pending(line)?;
                        self.emit_pending_line(emit);
                    }
                    *cursor = delimiter_index + 1;
                }
                0x1b => {
                    self.append_pending(&input[*cursor..delimiter_index])?;
                    self.pending_control_escape = true;
                    *cursor = delimiter_index + 1;
                }
                _ => unreachable!("delimiter search only returns newline or escape"),
            }
        }

        Ok(())
    }

    fn append_pending(&mut self, bytes: &[u8]) -> Result<(), ControlStreamError> {
        self.check_line_length(self.pending_line.len().saturating_add(bytes.len()))?;
        self.pending_line.extend_from_slice(bytes);
        Ok(())
    }

    fn check_line_length(&self, line_bytes: usize) -> Result<(), ControlStreamError> {
        if line_bytes <= self.maximum_line_bytes {
            Ok(())
        } else {
            Err(ControlStreamError {
                line_bytes,
                maximum_line_bytes: self.maximum_line_bytes,
            })
        }
    }

    fn emit_pending_line(&mut self, emit: &mut impl FnMut(StreamEvent<'_>)) {
        if self.pending_line.is_empty() {
            return;
        }
        if self.pending_line.last() == Some(&b'\r') {
            self.pending_line.pop();
        }
        let len = self.pending_line.len();
        let event = self.parser.parse_with(&self.pending_line, Cow::Borrowed);
        match event {
            ControlEvent::Notification(Notification::Output { pane, bytes }) => {
                let start = len - bytes.len();
                let bytes = Cow::Borrowed(crate::output::decode_in_place(
                    &mut self.pending_line[start..],
                ));
                emit(StreamEvent::Control(ControlEvent::Notification(
                    Notification::Output { pane, bytes },
                )));
            }
            ControlEvent::Notification(Notification::ExtendedOutput {
                pane,
                milliseconds_behind,
                bytes,
            }) => {
                let start = len - bytes.len();
                let bytes = Cow::Borrowed(crate::output::decode_in_place(
                    &mut self.pending_line[start..],
                ));
                emit(StreamEvent::Control(ControlEvent::Notification(
                    Notification::ExtendedOutput {
                        pane,
                        milliseconds_behind,
                        bytes,
                    },
                )));
            }
            event => {
                self.exit_announced |= matches!(
                    &event,
                    ControlEvent::Notification(Notification::Exit { .. })
                );
                emit(StreamEvent::Control(event));
            }
        }
        clear_buffer(&mut self.pending_line);
    }

    fn emit_line(&mut self, line: &[u8], emit: &mut impl FnMut(StreamEvent<'_>)) {
        let scratch = &mut self.decoded;
        let event = self.parser.parse_with(line, |bytes| {
            if crate::output::decode_into(bytes, scratch) {
                Cow::Borrowed(scratch.as_slice())
            } else {
                Cow::Borrowed(bytes)
            }
        });
        self.exit_announced |= matches!(
            &event,
            ControlEvent::Notification(Notification::Exit { .. })
        );
        emit(StreamEvent::Control(event));
        clear_buffer(&mut self.decoded);
    }
}

fn clear_buffer(buffer: &mut Vec<u8>) {
    buffer.as_mut_slice().zeroize();
    buffer.clear();
    if buffer.capacity() > RETAINED_BUFFER_BYTES {
        *buffer = Vec::new();
    }
}

fn trim_carriage_return(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

const WRAPPER: &[u8] = b"\x1bPtmux;";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CommandGuard, Notification, PaneId};

    #[derive(Debug, Eq, PartialEq)]
    enum Observed {
        Terminal(Vec<u8>),
        Entered,
        Begin(u64),
        Output(PaneId, Vec<u8>),
        Other(Vec<u8>, Vec<u8>),
        Exited,
    }

    fn observe(event: StreamEvent<'_>, events: &mut Vec<Observed>) {
        match event {
            StreamEvent::TerminalOutput(bytes) => {
                events.push(Observed::Terminal(bytes.into_owned()))
            }
            StreamEvent::ControlModeEntered => events.push(Observed::Entered),
            StreamEvent::Control(ControlEvent::Begin(CommandGuard { number, .. })) => {
                events.push(Observed::Begin(number));
            }
            StreamEvent::Control(ControlEvent::Notification(Notification::Output {
                pane,
                bytes,
            })) => events.push(Observed::Output(pane, bytes.into_owned())),
            StreamEvent::Control(ControlEvent::Notification(Notification::Other {
                name,
                arguments,
            })) => events.push(Observed::Other(name.to_vec(), arguments.to_vec())),
            StreamEvent::ControlModeExited => events.push(Observed::Exited),
            _ => {}
        }
    }

    #[test]
    fn entry_marker_can_span_reads_and_keeps_same_read_control_data() {
        let mut stream = ControlStream::new();
        let mut events = Vec::new();
        stream
            .advance(b"prompt\x1bP10", |event| observe(event, &mut events))
            .unwrap();
        assert!(!stream.at_terminal_boundary());
        stream
            .advance(
                b"00p%begin 1 9 0\n%end 1 9 0\n%output %2 hi\\015\n",
                |event| observe(event, &mut events),
            )
            .unwrap();

        assert_eq!(
            events,
            vec![
                Observed::Terminal(b"prompt".to_vec()),
                Observed::Entered,
                Observed::Begin(9),
                Observed::Output(PaneId(2), b"hi\r".to_vec()),
            ]
        );
        assert_eq!(stream.mode(), ControlStreamMode::Control);
    }

    #[test]
    fn failed_entry_candidate_returns_every_terminal_byte() {
        let mut stream = ControlStream::new();
        let mut events = Vec::new();
        stream
            .advance(b"a\x1bP10", |event| observe(event, &mut events))
            .unwrap();
        stream
            .advance(b"Xb", |event| observe(event, &mut events))
            .unwrap();
        let joined = events
            .into_iter()
            .filter_map(|event| match event {
                Observed::Terminal(bytes) => Some(bytes),
                _ => None,
            })
            .flatten()
            .collect::<Vec<_>>();
        assert_eq!(joined, b"a\x1bP10Xb");
        for candidate in [b"\x1bP10".as_slice(), b"\x1bP1000p%begin 1 9 0\nunfinished"] {
            let mut tail = Vec::new();
            stream
                .advance(candidate, |_| panic!("unconfirmed startup"))
                .unwrap();
            stream.finish_terminal(|bytes| tail.extend_from_slice(bytes));
            stream.finish_terminal(|_| panic!("tail emitted twice"));
            assert_eq!(tail, candidate);
            assert!(stream.at_terminal_boundary());
        }
    }

    #[test]
    fn oversized_record_discards_the_partial_reply_until_a_split_exit() {
        let mut stream = ControlStream::with_maximum_line_bytes(32);
        stream
            .advance(
                b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n%begin 1 1 1\n1234567890",
                |_| {},
            )
            .unwrap();
        let mut events = Vec::new();
        let error = stream
            .advance(b"12345678901234567890123\n%output %5 ignored\n%ex", |e| {
                observe(e, &mut events)
            })
            .unwrap_err();
        assert_eq!(error.line_bytes, 33);
        assert!(stream.recovering());
        stream
            .advance(b"it detached\r\n\x1b", |e| observe(e, &mut events))
            .unwrap();
        stream
            .advance(b"\\prompt", |e| observe(e, &mut events))
            .unwrap();
        assert_eq!(
            events,
            [Observed::Exited, Observed::Terminal(b"prompt".to_vec())]
        );
        assert!(stream.at_terminal_boundary());
    }

    #[test]
    fn escaped_output_preserves_bytes_across_splits_and_releases_large_buffers() {
        let mut stream = ControlStream::new();
        stream
            .advance(b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n", |_| {})
            .unwrap();
        let line = b"%extended-output %2 1 future : \x80\\033a\\\\b\\777 :\r\n";
        for split in 0..line.len() {
            let mut decoded = Vec::new();
            for part in [&line[..split], &line[split..]] {
                stream
                    .advance(part, |event| {
                        if let StreamEvent::Control(ControlEvent::Notification(
                            Notification::ExtendedOutput { bytes, .. },
                        )) = event
                        {
                            assert!(matches!(bytes, Cow::Borrowed(_)));
                            decoded.extend_from_slice(&bytes);
                        }
                    })
                    .unwrap();
            }
            assert_eq!(decoded, b"\x80\x1ba\\b\\777 :", "split at {split}");
        }
        let mut large = b"%output %2 \\033".to_vec();
        large.resize(RETAINED_BUFFER_BYTES * 2, b'z');
        large.push(b'\n');
        for split in [0, 10] {
            let mut count = 0;
            for part in [&large[..split], &large[split..]] {
                stream
                    .advance(part, |event| {
                        if let StreamEvent::Control(ControlEvent::Notification(
                            Notification::Output { bytes, .. },
                        )) = event
                        {
                            assert_eq!(&bytes[..2], b"\x1bz");
                            count += bytes.len();
                        }
                    })
                    .unwrap();
            }
            assert_eq!(count, large.len() - b"%output %2 ".len() - 4);
            assert!(stream.decoded.capacity() <= RETAINED_BUFFER_BYTES);
            assert!(stream.pending_line.capacity() <= RETAINED_BUFFER_BYTES);
        }
    }

    #[test]
    fn marker_alone_does_not_authorize_control_mode() {
        for suffix in [
            b"".as_slice(),
            b"ordinary shell output\n",
            b"%begin 1 9 0\n%end 1 10 0\n",
        ] {
            let mut stream = ControlStream::new();
            let mut events = Vec::new();
            for chunk in [CONTROL_MODE_ENTER, suffix] {
                stream
                    .advance(chunk, |event| observe(event, &mut events))
                    .unwrap();
            }
            assert_eq!(stream.mode(), ControlStreamMode::Terminal);
            assert!(
                !events
                    .iter()
                    .any(|event| matches!(event, Observed::Entered | Observed::Begin(_)))
            );
            if !suffix.is_empty() {
                let restored = events
                    .into_iter()
                    .filter_map(|event| match event {
                        Observed::Terminal(bytes) => Some(bytes),
                        _ => None,
                    })
                    .flatten()
                    .collect::<Vec<_>>();
                assert_eq!(restored, [CONTROL_MODE_ENTER, suffix].concat());
            }
        }
    }

    #[test]
    fn lines_and_exit_marker_can_span_reads() {
        let mut stream = ControlStream::new();
        let mut events = Vec::new();
        stream
            .advance(
                b"\x1bP1000p%begin 1 0 0\n%end 1 0 0\n%output %5 hel",
                |event| observe(event, &mut events),
            )
            .unwrap();
        stream
            .advance(
                b"lo\\033\nopaque\x1b\\text\n%future arg\n%exit\n\x1b",
                |event| observe(event, &mut events),
            )
            .unwrap();
        stream
            .advance(b"\\shell prompt", |event| observe(event, &mut events))
            .unwrap();

        assert_eq!(
            events,
            vec![
                Observed::Entered,
                Observed::Begin(0),
                Observed::Output(PaneId(5), b"hello\x1b".to_vec()),
                Observed::Other(b"future".to_vec(), b"arg".to_vec()),
                Observed::Exited,
                Observed::Terminal(b"shell prompt".to_vec()),
            ]
        );
        assert_eq!(stream.mode(), ControlStreamMode::Terminal);
    }
}
