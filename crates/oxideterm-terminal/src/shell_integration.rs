use std::time::{SystemTime, UNIX_EPOCH};

use alacritty_terminal::{
    event::EventListener,
    grid::Dimensions,
    index::Line,
    term::{Term, TermMode, cell::Flags},
    vte::ansi::Processor,
};
use zeroize::Zeroizing;

mod reflow;

const MAX_COMMAND_TEXT_LENGTH: usize = 4096;
const MAX_MARKS: usize = 2000;
// Private editor clipboard responses can contain 64 KiB of percent-encoded
// UTF-8 text, so the scanner must retain the same bounded protocol envelope.
const OSC_LIMIT: usize = crate::editor_integration::EDITOR_PROTOCOL_PAYLOAD_LIMIT;
const OXIDETERM_REMOTE_METADATA_OSC: &str = "7719";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellIntegrationSource {
    Osc133,
    Osc633,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellIntegrationLifecycleState {
    Idle,
    Prompt,
    Command,
    Output,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellIntegrationEventKind {
    PromptStart,
    CommandStart,
    OutputStart,
    CommandEnd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellIntegrationEvent {
    pub kind: ShellIntegrationEventKind,
    pub source: ShellIntegrationSource,
    pub line: usize,
    pub col: usize,
    pub sequence: String,
    pub raw: String,
    pub command: Option<String>,
    pub exit_code: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalCommandMarkDetectionSource {
    CommandBar,
    QuickCommand,
    Ai,
    Broadcast,
    UserInputObserved,
    Heuristic,
    ShellIntegration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalCommandMarkClosedBy {
    NextCommand,
    ShellIntegration,
    TerminalReset,
    SessionLost,
    InterruptedMode,
    Timeout,
    Manual,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalCommandMarkConfidence {
    High,
    Medium,
    Low,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalCommandMark {
    pub command_id: String,
    pub command: Option<String>,
    pub start_line: usize,
    pub command_line: usize,
    /// A clipped command still owns retained output, but no longer has an input row.
    pub command_line_clipped: bool,
    pub output_start: Option<TerminalCommandPosition>,
    /// Exclusive end of the output, before any following prompt.
    pub output_end: Option<TerminalCommandPosition>,
    pub end_line: Option<usize>,
    pub is_closed: bool,
    pub closed_by: Option<TerminalCommandMarkClosedBy>,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub detection_source: TerminalCommandMarkDetectionSource,
    pub submitted_by: Option<TerminalCommandMarkDetectionSource>,
    pub confidence: TerminalCommandMarkConfidence,
    pub output_confidence: TerminalCommandMarkConfidence,
    pub stale: bool,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TerminalCommandPosition {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalCommandMarkEvent {
    Created(TerminalCommandMark),
    Closed(TerminalCommandMark),
    HistoryTrimmed {
        lines: usize,
    },
    Reflowed {
        cols: usize,
        rows: usize,
        marks: Vec<TerminalCommandMark>,
    },
    /// The terminal cleared saved history, so existing visual line coordinates are invalid.
    Reset,
}

impl TerminalCommandMark {
    /// Rebase retained visual ranges without discarding the running command's identity.
    pub fn trim_history(&mut self, lines: usize) -> bool {
        if self.end_line.is_some_and(|end| end < lines) {
            return false;
        }
        self.command_line_clipped |= self.command_line < lines;
        self.command_line = self.command_line.saturating_sub(lines);
        self.start_line = self.start_line.saturating_sub(lines);
        self.end_line = self.end_line.map(|end| end.saturating_sub(lines));
        for position in [&mut self.output_start, &mut self.output_end]
            .into_iter()
            .flatten()
        {
            if position.line < lines {
                position.column = 0;
            }
            position.line = position.line.saturating_sub(lines);
        }
        true
    }

    pub fn output_start_line(&self) -> usize {
        if let Some(start) = self.output_start {
            start.line
        } else if self.command_line_clipped {
            0
        } else {
            self.command_line.saturating_add(1)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellIntegrationStatus {
    pub detected: bool,
    pub state: ShellIntegrationLifecycleState,
    pub integration_source: Option<ShellIntegrationSource>,
    pub last_seen_at: Option<u64>,
}

#[derive(Clone, Debug)]
struct ShellIntegrationState {
    lifecycle: ShellIntegrationLifecycleState,
    integration_source: Option<ShellIntegrationSource>,
    injected: bool,
    secondary_prompt: bool,
    last_seen_at: Option<u64>,
    prompt_start: Option<TerminalCommandPosition>,
    command_start: Option<TerminalCommandPosition>,
    pending_command_text: Option<String>,
    pending_command_text_from_protocol: bool,
    active_command_id: Option<String>,
    active_start_line: Option<usize>,
    started_at: Option<u64>,
}

impl Default for ShellIntegrationState {
    fn default() -> Self {
        Self {
            lifecycle: ShellIntegrationLifecycleState::Idle,
            integration_source: None,
            injected: false,
            secondary_prompt: false,
            last_seen_at: None,
            prompt_start: None,
            command_start: None,
            pending_command_text: None,
            pending_command_text_from_protocol: false,
            active_command_id: None,
            active_start_line: None,
            started_at: None,
        }
    }
}

#[derive(Default)]
struct OscCapture {
    // Private editor clipboard payloads may contain selected text, so both
    // encoded copies are cleared when the streaming capture leaves scope.
    raw: Zeroizing<Vec<u8>>,
    payload: Zeroizing<Vec<u8>>,
    pending_escape: bool,
    private: bool,
    complete: bool,
}

impl OscCapture {
    fn new(introducer: &[u8]) -> Self {
        Self {
            raw: Zeroizing::new(introducer.to_vec()),
            ..Self::default()
        }
    }

    fn push_payload_byte(&mut self, byte: u8) {
        if !self.private {
            self.raw.push(byte);
        }
        if self.payload.len() < OSC_LIMIT {
            self.payload.push(byte);
            self.private = is_private_oxideterm_osc(&self.payload);
        }
    }

    fn push_payload(&mut self, mut bytes: &[u8]) {
        // Identify the private prefix before copying a run into recordable bytes.
        while self.payload.len() <= OXIDETERM_REMOTE_METADATA_OSC.len() && !bytes.is_empty() {
            self.push_payload_byte(bytes[0]);
            bytes = &bytes[1..];
        }
        if !self.private {
            self.raw.extend_from_slice(bytes);
        }
        let retained = bytes.len().min(OSC_LIMIT - self.payload.len());
        self.payload.extend_from_slice(&bytes[..retained]);
    }

    fn finish(&mut self, terminator: &[u8]) {
        // Once OSC 7719 is identified, retain only its bounded payload and
        // discard the remaining private bytes until the real terminator.
        if !self.private {
            self.raw.extend_from_slice(terminator);
        }
        self.complete = true;
    }
}

fn is_private_oxideterm_osc(payload: &[u8]) -> bool {
    payload
        .strip_prefix(OXIDETERM_REMOTE_METADATA_OSC.as_bytes())
        .is_some_and(|remaining| remaining.first() == Some(&b';'))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CsiScanState {
    #[default]
    Ground,
    Escape,
    Csi,
    SavedHistoryParameter,
}

#[derive(Default)]
struct SavedHistoryClearDetector {
    state: CsiScanState,
}

impl SavedHistoryClearDetector {
    fn advance(&mut self, bytes: &[u8]) -> usize {
        let mut clear_count = 0;
        let mut remaining = bytes;
        while !remaining.is_empty() {
            if matches!(self.state, CsiScanState::Ground) {
                let Some(offset) = memchr::memchr2(0x1b, 0x9b, remaining) else {
                    break;
                };
                remaining = &remaining[offset..];
            }
            let byte = remaining[0];
            remaining = &remaining[1..];
            match self.state {
                CsiScanState::Ground => match byte {
                    0x1b => self.state = CsiScanState::Escape,
                    0x9b => self.state = CsiScanState::Csi,
                    _ => {}
                },
                CsiScanState::Escape => match byte {
                    b'[' => self.state = CsiScanState::Csi,
                    0x1b => {}
                    0x9b => self.state = CsiScanState::Csi,
                    _ => self.state = CsiScanState::Ground,
                },
                CsiScanState::Csi => match byte {
                    b'3' => self.state = CsiScanState::SavedHistoryParameter,
                    0x1b => self.state = CsiScanState::Escape,
                    0x9b => {}
                    _ => self.state = CsiScanState::Ground,
                },
                CsiScanState::SavedHistoryParameter => match byte {
                    b'J' => {
                        clear_count += 1;
                        self.state = CsiScanState::Ground;
                    }
                    0x1b => self.state = CsiScanState::Escape,
                    0x9b => self.state = CsiScanState::Csi,
                    _ => self.state = CsiScanState::Ground,
                },
            }
        }
        clear_count
    }

    fn reset(&mut self) {
        self.state = CsiScanState::Ground;
    }
}

#[derive(Default)]
pub(crate) struct TerminalShellIntegration {
    state: ShellIntegrationState,
    marks: Vec<TerminalCommandMark>,
    pending_osc: Option<OscCapture>,
    pending_escape: bool,
    next_command_sequence: u64,
    committed_evictions: usize,
    saved_history_clear_detector: SavedHistoryClearDetector,
    reflow: reflow::ShellReflow,
}

impl TerminalShellIntegration {
    pub(crate) fn advance<T: EventListener>(
        &mut self,
        parser: &mut Processor,
        term: &mut Term<T>,
        bytes: &[u8],
        mut emit: impl FnMut(crate::TerminalEvent),
    ) -> bool {
        self.advance_inner(parser, term, bytes, None, &mut emit)
    }

    /// Advance terminal state and return bytes that are safe to persist in a recording.
    pub(crate) fn advance_with_recording<T: EventListener>(
        &mut self,
        parser: &mut Processor,
        term: &mut Term<T>,
        bytes: &[u8],
        mut emit: impl FnMut(crate::TerminalEvent),
    ) -> (bool, Vec<u8>) {
        // Recording retains ordinary terminal protocols but excludes private
        // OSC 7719, whose clipboard payload can contain invisible user text.
        let mut recordable = Vec::with_capacity(bytes.len());
        let changed = self.advance_inner(parser, term, bytes, Some(&mut recordable), &mut emit);
        (changed, recordable)
    }

    fn advance_inner<T: EventListener>(
        &mut self,
        parser: &mut Processor,
        term: &mut Term<T>,
        bytes: &[u8],
        mut recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) -> bool {
        self.reflow_command_marks(term, &mut *emit);
        self.apply_history_evictions(term, emit);
        let mut changed = false;
        let mut index = 0usize;
        let mut normal_start = 0usize;

        if self.pending_escape && !bytes.is_empty() {
            self.pending_escape = false;
            if bytes[0] == b']' {
                // Keep an OSC introducer split across transport packets out of
                // the terminal parser until its protocol ownership is known.
                self.saved_history_clear_detector.reset();
                self.pending_osc = Some(OscCapture::new(&[0x1b, b']']));
                index = 1;
                normal_start = 1;
                changed = true;
            } else {
                self.advance_terminal_bytes(parser, term, &[0x1b], recordable.as_deref_mut(), emit);
            }
        }

        while index < bytes.len() {
            if self.pending_osc.is_some() {
                if normal_start < index {
                    self.advance_terminal_bytes(
                        parser,
                        term,
                        &bytes[normal_start..index],
                        recordable.as_deref_mut(),
                        emit,
                    );
                }
                let consumed = self.continue_osc_capture(
                    term,
                    parser,
                    &bytes[index..],
                    recordable.as_deref_mut(),
                    emit,
                );
                changed = true;
                index += consumed;
                normal_start = index;
                continue;
            }

            let Some(offset) = memchr::memchr(0x1b, &bytes[index..]) else {
                break;
            };
            index += offset;
            if bytes[index] == 0x1b {
                if bytes.get(index + 1) == Some(&b']') {
                    if normal_start < index {
                        self.advance_terminal_bytes(
                            parser,
                            term,
                            &bytes[normal_start..index],
                            recordable.as_deref_mut(),
                            emit,
                        );
                    }
                    // OSC payload bytes are opaque metadata, not terminal CSI.
                    self.saved_history_clear_detector.reset();
                    self.pending_osc = Some(OscCapture::new(&[0x1b, b']']));
                    index += 2;
                    normal_start = index;
                    changed = true;
                    continue;
                }
                if index + 1 == bytes.len() {
                    if normal_start < index {
                        self.advance_terminal_bytes(
                            parser,
                            term,
                            &bytes[normal_start..index],
                            recordable.as_deref_mut(),
                            emit,
                        );
                    }
                    self.pending_escape = true;
                    index += 1;
                    normal_start = index;
                    changed = true;
                    continue;
                }
            }

            index += 1;
        }

        if normal_start < bytes.len() {
            self.advance_terminal_bytes(parser, term, &bytes[normal_start..], recordable, emit);
        }
        self.capture_prompt_anchors(term);

        changed
    }

    fn advance_terminal_bytes<T: EventListener>(
        &mut self,
        parser: &mut Processor,
        term: &mut Term<T>,
        bytes: &[u8],
        recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) {
        if let Some(recordable) = recordable {
            recordable.extend_from_slice(bytes);
        }
        let saved_history_clear_count = self.saved_history_clear_detector.advance(bytes);
        parser.advance(term, bytes);
        self.apply_history_evictions(term, emit);
        for _ in 0..saved_history_clear_count {
            self.reset_command_marks_for_saved_history_clear(emit);
        }
    }

    fn apply_history_evictions<T: EventListener>(
        &mut self,
        term: &Term<T>,
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) {
        let total = term.primary_scrolled_out_lines();
        let trimmed = total.wrapping_sub(self.committed_evictions);
        self.committed_evictions = total;
        if trimmed != 0 {
            self.marks.retain_mut(|mark| mark.trim_history(trimmed));
            for position in [&mut self.state.prompt_start, &mut self.state.command_start] {
                if let Some(cursor) = position {
                    if let Some(line) = cursor.line.checked_sub(trimmed) {
                        cursor.line = line;
                    } else {
                        *position = None;
                    }
                }
            }
            self.state.active_start_line = self
                .state
                .active_start_line
                .map(|line| line.saturating_sub(trimmed));
            emit(crate::TerminalEvent::CommandMark(
                TerminalCommandMarkEvent::HistoryTrimmed { lines: trimmed },
            ));
        }
    }

    fn reset_command_marks_for_saved_history_clear(
        &mut self,
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) {
        self.reset_command_marks_for_coordinate_epoch(emit);
    }

    fn reset_command_marks_for_coordinate_epoch(
        &mut self,
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) {
        let now = now_millis();
        let closed_mark = self
            .state
            .active_command_id
            .take()
            .and_then(|command_id| {
                self.marks
                    .iter_mut()
                    .find(|mark| mark.command_id == command_id && !mark.is_closed)
            })
            .map(|mark| {
                mark.is_closed = true;
                mark.closed_by = Some(TerminalCommandMarkClosedBy::TerminalReset);
                mark.output_confidence = TerminalCommandMarkConfidence::Unknown;
                mark.output_start = None;
                mark.output_end = None;
                mark.end_line = Some(mark.start_line);
                mark.finished_at = Some(now);
                mark.duration_ms = Some(now.saturating_sub(mark.started_at));
                mark.stale = true;
                mark.clone()
            });

        if let Some(mark) = closed_mark {
            // Close the durable command fact before clearing visual coordinates.
            emit(crate::TerminalEvent::CommandMark(
                TerminalCommandMarkEvent::Closed(mark),
            ));
        }

        self.marks.clear();
        self.reflow.clear_anchors();
        self.state.lifecycle = ShellIntegrationLifecycleState::Closed;
        self.state.secondary_prompt = false;
        self.state.prompt_start = None;
        self.state.command_start = None;
        self.state.pending_command_text = None;
        self.state.pending_command_text_from_protocol = false;
        self.state.active_start_line = None;
        self.state.started_at = None;
        emit(crate::TerminalEvent::CommandMark(
            TerminalCommandMarkEvent::Reset,
        ));
    }

    #[cfg(test)]
    pub(crate) fn status(&self) -> ShellIntegrationStatus {
        ShellIntegrationStatus {
            detected: self.state.integration_source.is_some() && self.state.last_seen_at.is_some(),
            state: self.state.lifecycle,
            integration_source: self.state.integration_source,
            last_seen_at: self.state.last_seen_at,
        }
    }

    #[cfg(test)]
    pub(crate) fn command_marks(&self) -> Vec<TerminalCommandMark> {
        self.marks.clone()
    }

    fn continue_osc_capture<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        parser: &mut Processor,
        bytes: &[u8],
        mut recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) -> usize {
        let Some(capture) = self.pending_osc.as_mut() else {
            return 0;
        };

        let mut index = 0usize;
        let mut terminated = false;
        if capture.pending_escape && !bytes.is_empty() {
            capture.pending_escape = false;
            if bytes[0] == b'\\' {
                capture.finish(&[0x1b, b'\\']);
                index = 1;
                terminated = true;
            } else {
                capture.push_payload_byte(0x1b);
            }
        }
        while index < bytes.len() && !terminated {
            let run_len =
                memchr::memchr2(0x07, 0x1b, &bytes[index..]).unwrap_or(bytes.len() - index);
            capture.push_payload(&bytes[index..index + run_len]);
            index += run_len;
            if index == bytes.len() {
                break;
            }
            let byte = bytes[index];
            if byte == 0x07 {
                capture.finish(&[byte]);
                index += 1;
                break;
            }
            if byte == 0x1b && bytes.get(index + 1) == Some(&b'\\') {
                capture.finish(&[0x1b, b'\\']);
                index += 2;
                break;
            }
            if byte == 0x1b && index + 1 == bytes.len() {
                capture.pending_escape = true;
                index += 1;
                break;
            }

            capture.push_payload_byte(byte);
            index += 1;
        }

        let complete = self
            .pending_osc
            .as_ref()
            .is_some_and(|capture| capture.complete);
        if complete {
            if let Some(capture) = self.pending_osc.take() {
                if !capture.private
                    && let Some(recordable) = recordable.as_deref_mut()
                {
                    recordable.extend_from_slice(&capture.raw);
                }
                if !self.handle_osc_payload(term, &capture.payload, emit) {
                    parser.advance(term, &capture.raw);
                }
            }
        } else if self
            .pending_osc
            .as_ref()
            .is_some_and(|capture| !capture.private && capture.raw.len() > OSC_LIMIT + 8)
            && let Some(capture) = self.pending_osc.take()
        {
            if let Some(recordable) = recordable {
                recordable.extend_from_slice(&capture.raw);
            }
            parser.advance(term, &capture.raw);
        }

        index
    }

    fn handle_osc_payload<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        payload: &[u8],
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) -> bool {
        let Ok(text) = std::str::from_utf8(payload) else {
            // Invalid private payloads remain consumed without allocating a
            // lossy copy that could duplicate clipboard-derived bytes.
            return is_private_oxideterm_osc(payload);
        };
        let Some((code, data)) = text.split_once(';') else {
            return false;
        };
        if code == OXIDETERM_REMOTE_METADATA_OSC {
            match crate::editor_integration::parse_editor_protocol_message(data) {
                Some(crate::editor_integration::TerminalEditorProtocolMessage::State(event)) => {
                    emit(crate::TerminalEvent::EditorIntegration(event));
                }
                Some(crate::editor_integration::TerminalEditorProtocolMessage::Clipboard(
                    event,
                )) => {
                    emit(crate::TerminalEvent::EditorClipboard(event));
                }
                None => {
                    if let Some((cwd, host)) = self.parse_oxideterm_remote_metadata(data) {
                        emit(crate::TerminalEvent::CwdChanged { cwd, host });
                    }
                }
            }
            // OxideTerm private OSC payloads are control metadata and should
            // never be rendered, even when a malformed payload is ignored.
            return true;
        }
        if code == "7" {
            if let Some((cwd, host)) = parse_osc7_cwd(data) {
                emit(crate::TerminalEvent::CwdChanged { cwd, host });
                return true;
            }
            return false;
        }
        if code == "633"
            && let Some((cwd, host)) = parse_osc633_cwd(data)
        {
            emit(crate::TerminalEvent::CwdChanged { cwd, host });
            return true;
        }
        if code == "1337"
            && let Some((cwd, host)) = parse_osc1337_cwd(data)
        {
            emit(crate::TerminalEvent::CwdChanged { cwd, host });
            return true;
        }
        let source = match code {
            "133" => ShellIntegrationSource::Osc133,
            "633" => ShellIntegrationSource::Osc633,
            _ => return false,
        };
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return true;
        }
        let sequence = data.split(';').next().unwrap_or_default();
        let injected = source == ShellIntegrationSource::Osc133
            && data
                .split(';')
                .skip(1)
                .any(|field| field == "aid=oxideterm");
        let same_producer =
            self.state.integration_source == Some(source) && self.state.injected == injected;
        if matches!(sequence, "A" | "B" | "C" | "D") {
            term.commit_input_cluster();
            self.apply_history_evictions(term, emit);
        }
        let position = cursor_position(term);
        // Duplicate execution/end marks and prompt repaints cannot mutate a
        // running command. A new prompt below its output can be a nested shell.
        if (sequence == "C" && self.state.active_command_id.is_some())
            || (sequence == "D" && self.state.active_command_id.is_none())
        {
            return true;
        }
        if matches!(sequence, "A" | "B")
            && self.state.active_command_id.is_some()
            && self
                .marks
                .last()
                .is_some_and(|mark| mark.output_start.is_some_and(|start| position < start))
        {
            return true;
        }
        if sequence == "A" && data.split(';').skip(1).any(|field| field == "k=s") {
            if same_producer {
                self.state.secondary_prompt = true;
            }
            return true;
        }
        if sequence == "B" && same_producer && self.state.secondary_prompt {
            return true;
        }
        // Native producers take precedence while the prompt is being drawn.
        // The aid tag distinguishes our hooks even when both emit OSC 133.
        let native_takeover = self.state.injected
            && !injected
            && matches!(sequence, "A" | "B")
            && matches!(
                self.state.lifecycle,
                ShellIntegrationLifecycleState::Prompt | ShellIntegrationLifecycleState::Command
            );
        if self.state.integration_source.is_some()
            && !same_producer
            && !native_takeover
            && !matches!(
                self.state.lifecycle,
                ShellIntegrationLifecycleState::Idle | ShellIntegrationLifecycleState::Closed
            )
            && !(self.state.lifecycle == ShellIntegrationLifecycleState::Output
                && matches!(sequence, "A" | "B"))
        {
            return true;
        }
        if source == ShellIntegrationSource::Osc633
            && let Some(arguments) = data.strip_prefix("E;")
        {
            // E supplies text only; C is the execution boundary. The optional
            // nonce is neither command text nor authenticated by this receiver.
            if self.state.active_command_id.is_none() {
                self.state.pending_command_text = arguments
                    .split(';')
                    .next()
                    .and_then(decode_osc633_text)
                    .and_then(sanitize_shell_integration_command_text);
                self.state.pending_command_text_from_protocol = true;
            }
            return true;
        }
        let Some(event) = parse_shell_integration_event(source, data, position) else {
            return true;
        };
        if native_takeover {
            self.state.lifecycle = ShellIntegrationLifecycleState::Idle;
            self.state.prompt_start = None;
            self.state.command_start = None;
        }
        self.state.injected = injected;
        if matches!(sequence, "A" | "C" | "D") {
            self.state.secondary_prompt = false;
        }
        let command_events = self.handle_shell_event(term, &event);
        self.capture_command_anchors(term, &command_events);
        for command_event in command_events {
            emit(crate::TerminalEvent::CommandMark(command_event));
        }
        emit(crate::TerminalEvent::ShellIntegration(event));
        true
    }

    fn handle_shell_event<T: EventListener>(
        &mut self,
        term: &Term<T>,
        event: &ShellIntegrationEvent,
    ) -> Vec<TerminalCommandMarkEvent> {
        let mut command_events = Vec::new();
        let previous = self.state.lifecycle;
        self.state.lifecycle = match event.kind {
            ShellIntegrationEventKind::PromptStart => ShellIntegrationLifecycleState::Prompt,
            ShellIntegrationEventKind::CommandStart => ShellIntegrationLifecycleState::Command,
            ShellIntegrationEventKind::OutputStart => ShellIntegrationLifecycleState::Output,
            ShellIntegrationEventKind::CommandEnd => ShellIntegrationLifecycleState::Closed,
        };
        self.state.integration_source = Some(event.source);
        self.state.last_seen_at = Some(now_millis());

        match event.kind {
            ShellIntegrationEventKind::PromptStart => {
                let prompt_start = prompt_block_start_line(term, event.line);
                if let Some(closed) = self.close_active_mark_before(
                    TerminalCommandPosition {
                        line: event.line,
                        column: event.col,
                    },
                    TerminalCommandMarkClosedBy::NextCommand,
                    None,
                ) {
                    command_events.push(TerminalCommandMarkEvent::Closed(closed));
                }
                self.state.prompt_start = Some(TerminalCommandPosition {
                    line: prompt_start,
                    column: event.col,
                });
                self.state.command_start = None;
                self.state.pending_command_text = None;
                self.state.pending_command_text_from_protocol = false;
                self.state.started_at = None;
            }
            ShellIntegrationEventKind::CommandStart => {
                let prompt_start = prompt_block_start_line(term, event.line);
                if let Some(closed) = self.close_active_mark_before(
                    TerminalCommandPosition {
                        line: event.line,
                        column: event.col,
                    },
                    TerminalCommandMarkClosedBy::NextCommand,
                    None,
                ) {
                    command_events.push(TerminalCommandMarkEvent::Closed(closed));
                }
                if previous != ShellIntegrationLifecycleState::Prompt {
                    self.state.prompt_start = Some(TerminalCommandPosition {
                        line: prompt_start,
                        column: event.col,
                    });
                }
                self.state.command_start = Some(TerminalCommandPosition {
                    line: event.line,
                    column: event.col,
                });
                self.state.pending_command_text = None;
                self.state.pending_command_text_from_protocol = false;
                self.state.started_at = None;
            }
            ShellIntegrationEventKind::OutputStart => {
                if event.command.is_some() {
                    self.state.pending_command_text = event.command.clone();
                    self.state.pending_command_text_from_protocol = true;
                }
                if self.state.active_command_id.is_some() {
                    return command_events;
                }
                self.state.started_at = Some(now_millis());

                let start_line = self
                    .state
                    .prompt_start
                    .as_ref()
                    .map(|position| position.line)
                    .or_else(|| {
                        self.state
                            .command_start
                            .as_ref()
                            .map(|position| position.line)
                    })
                    // Fish may emit C without B, including after a resize
                    // redraw that did not repeat A. C arrives after Enter, so
                    // the submitted command occupies the preceding grid row.
                    .unwrap_or_else(|| event.line.saturating_sub(1));
                let command_line = self
                    .state
                    .command_start
                    .as_ref()
                    .map(|position| position.line)
                    .or_else(|| {
                        self.state
                            .prompt_start
                            .as_ref()
                            .map(|position| position.line)
                    })
                    .unwrap_or(start_line);
                let command = if self.state.pending_command_text_from_protocol {
                    self.state.pending_command_text.clone()
                } else {
                    extract_command_from_visible_buffer(
                        term,
                        self.state.command_start,
                        TerminalCommandPosition {
                            line: event.line,
                            column: event.col,
                        },
                    )
                };
                let mark = self.create_shell_integrated_mark(
                    command,
                    start_line,
                    command_line,
                    TerminalCommandPosition {
                        line: event.line,
                        column: event.col,
                    },
                );
                self.state.active_command_id = Some(mark.command_id.clone());
                self.state.active_start_line = Some(start_line);
                self.state.prompt_start = None;
                command_events.push(TerminalCommandMarkEvent::Created(mark));
            }
            ShellIntegrationEventKind::CommandEnd => {
                if let Some(closed) = self.close_active_mark_before(
                    TerminalCommandPosition {
                        line: event.line,
                        column: event.col,
                    },
                    TerminalCommandMarkClosedBy::ShellIntegration,
                    event.exit_code,
                ) {
                    command_events.push(TerminalCommandMarkEvent::Closed(closed));
                }
                self.state.prompt_start = None;
                self.state.command_start = None;
                self.state.pending_command_text = None;
                self.state.pending_command_text_from_protocol = false;
                self.state.started_at = None;
            }
        }

        command_events
    }

    fn parse_oxideterm_remote_metadata(&self, data: &str) -> Option<(String, Option<String>)> {
        let fields = parse_key_value_fields(data);
        let version = fields
            .iter()
            .find_map(|(key, value)| (*key == "v").then_some(*value))?;
        if version != "2" {
            return None;
        }
        let cwd = fields
            .iter()
            .find_map(|(key, value)| (*key == "cwd").then_some(*value))
            .and_then(percent_decode)?;
        if !is_absolute_remote_cwd(&cwd) || cwd.chars().any(char::is_control) {
            return None;
        }
        let host = fields
            .iter()
            .find_map(|(key, value)| (*key == "host").then_some(*value))
            .and_then(percent_decode)
            .filter(|value| {
                !value.is_empty() && value.len() <= 255 && !value.chars().any(char::is_control)
            });
        Some((cwd, host))
    }

    fn create_shell_integrated_mark(
        &mut self,
        command: Option<String>,
        start_line: usize,
        command_line: usize,
        output_start: TerminalCommandPosition,
    ) -> TerminalCommandMark {
        self.next_command_sequence = self.next_command_sequence.saturating_add(1);
        let now = now_millis();
        let mark = TerminalCommandMark {
            command_id: format!("term-cmd-{}-{}", now, self.next_command_sequence),
            command,
            start_line,
            command_line: command_line.max(start_line),
            command_line_clipped: false,
            output_start: Some(output_start),
            output_end: None,
            end_line: None,
            is_closed: false,
            closed_by: None,
            exit_code: None,
            duration_ms: None,
            detection_source: TerminalCommandMarkDetectionSource::ShellIntegration,
            submitted_by: None,
            confidence: TerminalCommandMarkConfidence::High,
            output_confidence: TerminalCommandMarkConfidence::Unknown,
            stale: false,
            started_at: self.state.started_at.unwrap_or(now),
            finished_at: None,
        };
        self.marks.push(mark.clone());
        if self.marks.len() > MAX_MARKS {
            self.marks.drain(0..self.marks.len() - MAX_MARKS);
        }
        mark
    }

    fn close_active_mark_before(
        &mut self,
        boundary: TerminalCommandPosition,
        closed_by: TerminalCommandMarkClosedBy,
        exit_code: Option<i32>,
    ) -> Option<TerminalCommandMark> {
        let command_id = self.state.active_command_id.take()?;
        let fallback_start = self
            .state
            .active_start_line
            .or_else(|| {
                self.state
                    .prompt_start
                    .as_ref()
                    .map(|position| position.line)
            })
            .unwrap_or(boundary.line);
        let close_line = boundary
            .line
            .saturating_sub(usize::from(boundary.column == 0))
            .max(fallback_start);
        let now = now_millis();
        let mark = self
            .marks
            .iter_mut()
            .find(|mark| mark.command_id == command_id && !mark.is_closed)?;
        mark.is_closed = true;
        mark.closed_by = Some(closed_by);
        let valid_range = mark.output_start.is_some_and(|start| boundary >= start);
        mark.output_end = valid_range.then_some(boundary);
        mark.output_confidence =
            if valid_range && closed_by == TerminalCommandMarkClosedBy::ShellIntegration {
                TerminalCommandMarkConfidence::High
            } else {
                TerminalCommandMarkConfidence::Unknown
            };
        mark.end_line = Some(close_line);
        mark.exit_code = exit_code;
        mark.finished_at = Some(now);
        mark.duration_ms = Some(now.saturating_sub(mark.started_at));
        self.state.active_start_line = None;
        Some(mark.clone())
    }
}

fn is_absolute_remote_cwd(path: &str) -> bool {
    path.starts_with('/')
        || (path.len() >= 3
            && path.as_bytes()[0].is_ascii_alphabetic()
            && path.as_bytes()[1] == b':'
            && matches!(path.as_bytes()[2], b'/' | b'\\'))
}

fn parse_shell_integration_event(
    source: ShellIntegrationSource,
    data: &str,
    position: TerminalCommandPosition,
) -> Option<ShellIntegrationEvent> {
    let (sequence, args) = split_sequence(data);
    let kind = match (source, sequence.as_str()) {
        (_, "A") => ShellIntegrationEventKind::PromptStart,
        (_, "B") => ShellIntegrationEventKind::CommandStart,
        (ShellIntegrationSource::Osc133, "C") => ShellIntegrationEventKind::OutputStart,
        (ShellIntegrationSource::Osc133, "D") => ShellIntegrationEventKind::CommandEnd,
        (ShellIntegrationSource::Osc633, "C") => ShellIntegrationEventKind::OutputStart,
        (ShellIntegrationSource::Osc633, "D") => ShellIntegrationEventKind::CommandEnd,
        _ => return None,
    };
    let command = match (source, sequence.as_str()) {
        // Fish exposes the submitted command as a percent-encoded C property.
        (ShellIntegrationSource::Osc133, "C") => args
            .iter()
            .find_map(|arg| arg.strip_prefix("cmdline_url="))
            .and_then(percent_decode)
            .and_then(sanitize_shell_integration_command_text),
        _ => None,
    };
    let exit_code = (kind == ShellIntegrationEventKind::CommandEnd)
        .then(|| parse_exit_code(&args))
        .flatten();

    Some(ShellIntegrationEvent {
        kind,
        source,
        line: position.line,
        col: position.column,
        sequence,
        raw: data.to_string(),
        command,
        exit_code,
    })
}

fn parse_osc7_cwd(data: &str) -> Option<(String, Option<String>)> {
    parse_cwd_payload(data)
}

fn parse_osc633_cwd(data: &str) -> Option<(String, Option<String>)> {
    let (sequence, args) = split_sequence(data);
    if sequence != "P" {
        return None;
    }
    args.iter()
        .find_map(|arg| arg.strip_prefix("Cwd=").and_then(parse_cwd_payload))
}

fn parse_osc1337_cwd(data: &str) -> Option<(String, Option<String>)> {
    data.strip_prefix("CurrentDir=").and_then(parse_cwd_payload)
}

fn parse_cwd_payload(data: &str) -> Option<(String, Option<String>)> {
    if let Some(rest) = data.strip_prefix("file://") {
        let (encoded_host, path) = if rest.starts_with('/') {
            (None, rest)
        } else {
            let slash = rest.find('/')?;
            let host = &rest[..slash];
            ((!host.is_empty()).then(|| host.to_string()), &rest[slash..])
        };
        let mut cwd = percent_decode(path)?;
        // Windows file URIs conventionally carry an extra slash before the
        // drive letter; the remote path model stores the native drive form.
        if cwd.len() >= 4
            && cwd.as_bytes()[0] == b'/'
            && cwd.as_bytes()[1].is_ascii_alphabetic()
            && cwd.as_bytes()[2] == b':'
            && matches!(cwd.as_bytes()[3], b'/' | b'\\')
        {
            cwd.remove(0);
        }
        if !is_absolute_remote_cwd(&cwd) || cwd.chars().any(char::is_control) {
            return None;
        }
        let host = if let Some(encoded_host) = encoded_host.as_deref() {
            let host = percent_decode(encoded_host)?;
            if host.is_empty() || host.len() > 255 || host.chars().any(char::is_control) {
                return None;
            }
            Some(host)
        } else {
            None
        };
        return Some((cwd, host));
    }

    let cwd = percent_decode(data)?;
    // Preserve historical raw-path handling used by OSC 633/1337 producers;
    // strict URI validation above applies to the new remote OSC 7 package.
    (!cwd.is_empty()).then_some((cwd, None))
}

fn split_sequence(data: &str) -> (String, Vec<String>) {
    let mut parts = data.split(';');
    let sequence = parts.next().unwrap_or_default().to_string();
    let args = parts.map(ToOwned::to_owned).collect();
    (sequence, args)
}

fn parse_key_value_fields(data: &str) -> Vec<(&str, &str)> {
    data.split(';')
        .filter_map(|field| field.split_once('='))
        .collect()
}

fn parse_exit_code(args: &[String]) -> Option<i32> {
    args.first()?.trim().parse::<i32>().ok()
}

fn sanitize_shell_integration_command_text(value: String) -> Option<String> {
    let mut value = Zeroizing::new(value);
    value.retain(|ch| {
        let code = ch as u32;
        !(code <= 0x08
            || code == 0x0b
            || code == 0x0c
            || (0x0e..=0x1f).contains(&code)
            || code == 0x7f)
    });
    let value = value.trim().to_string();
    (!value.is_empty() && value.len() <= MAX_COMMAND_TEXT_LENGTH).then_some(value)
}

fn decode_osc633_text(raw: &str) -> Option<String> {
    if raw.len() > MAX_COMMAND_TEXT_LENGTH * 4 {
        return None;
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(raw.len()));
    let mut input = raw.bytes();
    while let Some(byte) = input.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match input.next()? {
            b'\\' => bytes.push(b'\\'),
            b'x' => {
                let hi = (input.next()? as char).to_digit(16)?;
                let lo = (input.next()? as char).to_digit(16)?;
                bytes.push(((hi << 4) | lo) as u8);
            }
            _ => return None,
        }
    }
    std::str::from_utf8(&bytes).ok().map(str::to_owned)
}

fn percent_decode(raw: &str) -> Option<String> {
    if !raw.as_bytes().contains(&b'%') {
        return Some(raw.to_string());
    }
    let mut bytes = Vec::with_capacity(raw.len());
    let mut iter = raw.as_bytes().iter().copied();
    while let Some(byte) = iter.next() {
        if byte == b'%' {
            let hi = iter.next()?;
            let lo = iter.next()?;
            let hi = (hi as char).to_digit(16)?;
            let lo = (lo as char).to_digit(16)?;
            bytes.push(((hi << 4) | lo) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

pub(crate) fn cursor_position<T: EventListener>(term: &Term<T>) -> TerminalCommandPosition {
    let content = term.renderable_content();
    let scrollback = term.total_lines().saturating_sub(term.screen_lines());
    let line = (content.cursor.point.line.0).max(0) as usize + scrollback;
    TerminalCommandPosition {
        line,
        // A pending wrap leaves the emulator cursor on the last occupied cell.
        // Semantic boundaries sit after that cell until the next write wraps.
        column: content.cursor.point.column.0 + usize::from(term.grid().cursor.input_needs_wrap),
    }
}

fn prompt_block_start_line<T: EventListener>(term: &Term<T>, command_line: usize) -> usize {
    if !is_likely_prompt_input_line(&line_text(term, command_line)) {
        return command_line;
    }

    let mut start_line = command_line;
    let min_line = command_line.saturating_sub(3);
    for line in (min_line..command_line).rev() {
        if !is_likely_prompt_preamble_line(&line_text(term, line)) {
            break;
        }
        start_line = line;
    }
    start_line
}

fn extract_command_from_visible_buffer<T: EventListener>(
    term: &Term<T>,
    command_start: Option<TerminalCommandPosition>,
    output_start: TerminalCommandPosition,
) -> Option<String> {
    let start = command_start?;
    sanitize_shell_integration_command_text(text_between_positions(
        term,
        start,
        output_start,
        MAX_COMMAND_TEXT_LENGTH,
        MAX_COMMAND_TEXT_LENGTH + 1,
    ))
}

pub(crate) fn text_between_positions<T: EventListener>(
    term: &Term<T>,
    start: TerminalCommandPosition,
    end: TerminalCommandPosition,
    max_lines: usize,
    max_bytes: usize,
) -> String {
    if end <= start {
        return String::new();
    }
    let scrollback = term.total_lines().saturating_sub(term.screen_lines());
    let last_line = end
        .line
        .saturating_sub(usize::from(end.column == 0))
        .min(term.total_lines().saturating_sub(1));
    let mut text = String::new();
    for line in start.line..=last_line {
        if line - start.line >= max_lines || text.len() >= max_bytes {
            break;
        }
        let row = &term.grid()[Line(line as i32 - scrollback as i32)];
        let first_col = if line == start.line { start.column } else { 0 };
        let last_col = if line == end.line {
            end.column
        } else {
            term.columns()
        };
        let mut segment = Zeroizing::new(String::new());
        for cell in row.iter().take(last_col).skip(first_col) {
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            segment.push(if cell.c == '\0' { ' ' } else { cell.c });
            for ch in cell.zerowidth().into_iter().flatten() {
                segment.push(*ch);
            }
        }
        let wrapped = row
            .cell(alacritty_terminal::index::Column(term.columns() - 1))
            .flags
            .contains(Flags::WRAPLINE);
        let segment = if wrapped {
            segment.as_str()
        } else {
            segment.trim_end()
        };
        for ch in segment.chars() {
            if text.len() + ch.len_utf8() > max_bytes {
                return text;
            }
            text.push(ch);
        }
        if line < last_line && !wrapped && text.len() < max_bytes {
            text.push('\n');
        }
    }
    text
}

pub(crate) fn line_text<T: EventListener>(term: &Term<T>, absolute_line: usize) -> String {
    let scrollback = term.total_lines().saturating_sub(term.screen_lines());
    let line = absolute_line as i32 - scrollback as i32;
    let top = -(scrollback as i32);
    let bottom = term.screen_lines() as i32;
    if line < top || line >= bottom {
        return String::new();
    }

    let grid = term.grid();
    let row = &grid[Line(line)];
    let mut text = String::new();
    for cell in row.iter().take(term.columns()) {
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        text.push(if cell.c == '\0' { ' ' } else { cell.c });
        for ch in cell.zerowidth().into_iter().flatten() {
            text.push(*ch);
        }
    }
    text.trim_end().to_string()
}

fn is_likely_prompt_input_line(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.is_empty()
        || trimmed.chars().next().is_some_and(|ch| {
            matches!(
                ch,
                '❯' | '➜' | 'λ' | '>' | '$' | '#' | '%' | '❮' | '›' | '»'
            )
        })
}

fn is_likely_prompt_preamble_line(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let has_private_use_glyph = trimmed
        .chars()
        .any(|ch| ('\u{e000}'..='\u{f8ff}').contains(&ch));
    let has_powerline_glyph = trimmed
        .chars()
        .any(|ch| matches!(ch, '' | '' | '' | ''));
    let has_ruler = trimmed.contains("......") || trimmed.contains("······");
    let has_clock = trimmed.split_whitespace().any(|part| {
        part.chars().filter(|ch| *ch == ':').count() >= 1
            && part.chars().any(|ch| ch.is_ascii_digit())
    });
    let has_prompt_context =
        trimmed.contains('@') || trimmed.contains('~') || trimmed.contains('/');
    has_powerline_glyph
        || (has_private_use_glyph && (has_clock || has_ruler || has_prompt_context))
        || (has_ruler && (has_clock || has_prompt_context))
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}
