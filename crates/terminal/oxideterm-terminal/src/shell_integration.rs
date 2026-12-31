use std::time::{SystemTime, UNIX_EPOCH};

use oxideterm_terminal_engine::{
    OXIDETERM_REMOTE_METADATA_OSC, ShellEvent, ShellInput, TerminalParser,
};
use oxideterm_terminal_engine::{
    event::EventListener,
    grid::Dimensions,
    index::Line,
    screen::{Term, TermMode, cell::Flags},
};
use zeroize::Zeroizing;

mod inference;
pub(crate) mod reflow;
pub use inference::CommandSubmission;

const MAX_COMMAND_TEXT_LENGTH: usize = 4096;
const MAX_MARKS: usize = 2000;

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

/// Coordinates belong to the primary screen, not to the currently displayed page.
#[derive(Clone, Debug)]
pub struct CommandGrid {
    identity: u64,
    resize: u64,
    cleared: u64,
    evicted: usize,
    // Visual-only evidence never enters the protocol parser or the execution ledger.
    inferred: Option<std::sync::Arc<inference::InferredRange>>,
    // Only the parser owns a running ID. Once it closes, a queued UI
    // "running" copy must not read through to the next prompt.
    running: Option<std::sync::Weak<str>>,
    prefix_since: u64,
    // Only the Created event carries this evidence, never the history ring.
    echo: Option<std::sync::Arc<CommandEcho>>,
}

struct CommandEcho {
    text: Zeroizing<String>,
    at_right_edge: bool,
}

impl std::fmt::Debug for CommandEcho {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CommandEcho(<redacted>)")
    }
}

impl PartialEq for CommandGrid {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
            && self.resize == other.resize
            && self.cleared == other.cleared
            && self.evicted == other.evicted
    }
}

impl Eq for CommandGrid {}

impl CommandGrid {
    /// Check at the OSC C boundary, not against a later (possibly busy) grid.
    pub fn covers_submission(&self, submitted: &Self) -> bool {
        self.identity == submitted.identity
            && self.resize == submitted.resize
            && self.evicted == submitted.evicted
            && (self.prefix_since..=self.cleared).contains(&submitted.cleared)
    }

    pub fn echo_prompt(
        &self,
        command: &str,
        is_right_prompt: impl Fn(&str) -> bool,
    ) -> Option<&str> {
        let echo = self.echo.as_ref()?;
        let text = echo.text.trim_end();
        if let Some(prefix) = text.strip_suffix(command) {
            return Some(prefix.trim_end());
        }
        if !echo.at_right_edge {
            return None;
        }
        // A bracketed clock can itself contain two spaces between date and time.
        // Check each padding run once and require the complete clock and echo.
        text.rmatch_indices("  ").find_map(|(at, gap)| {
            let right = &text[at + gap.len()..];
            if right.starts_with(' ') || !is_right_prompt(right) {
                return None;
            }
            text[..at]
                .trim_end()
                .strip_suffix(command)
                .map(str::trim_end)
        })
    }

    pub fn discard_echo(&mut self) {
        self.echo = None;
    }

    pub(crate) fn echo_bytes(&self) -> usize {
        self.echo.as_ref().map_or(0, |echo| echo.text.capacity())
    }

    pub(crate) fn expired(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|id| id.strong_count() == 0)
    }

    pub(crate) fn covers<T: EventListener>(
        &self,
        term: &Term<T>,
        end: TerminalCommandPosition,
    ) -> bool {
        self.covers_after_trim(term, end, 0)
    }

    fn covers_after_trim<T: EventListener>(
        &self,
        term: &Term<T>,
        end: TerminalCommandPosition,
        origin: usize,
    ) -> bool {
        self.identity == term.history_identity()
            && self.resize == term.resize_generation()
            && self.evicted.wrapping_add(origin) == term.primary_scrolled_out_lines()
            && term
                .primary_grid()
                .history_prefix_preserved(self.cleared, end.line, end.column)
    }

    pub(crate) fn capture<T: EventListener>(term: &Term<T>) -> Self {
        Self {
            identity: term.history_identity(),
            resize: term.resize_generation(),
            cleared: term.primary_grid().history_cleared(),
            evicted: term.primary_scrolled_out_lines(),
            inferred: None,
            running: None,
            prefix_since: term.primary_grid().history_cleared(),
            echo: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalCommandMark {
    pub command_id: String,
    pub command: Option<std::sync::Arc<str>>,
    pub grid: Option<CommandGrid>,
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
    /// Navigation only: a remote bookmark is not an executed command.
    Bookmark(TerminalCommandMark),
    Created(TerminalCommandMark),
    Closed(TerminalCommandMark),
    HistoryTrimmed {
        lines: usize,
    },
    /// Ordered after all events from the discarded grid, before any new output.
    HostCleared {
        count: u64,
        cols: usize,
        rows: usize,
        prompt_start: Option<TerminalCommandPosition>,
        input_start: Option<TerminalCommandPosition>,
    },
    Reflowed {
        cols: usize,
        rows: usize,
        prompt_start: Option<TerminalCommandPosition>,
        input_start: Option<TerminalCommandPosition>,
        marks: Vec<TerminalCommandMark>,
    },
    /// The terminal cleared saved history, so existing visual line coordinates are invalid.
    Reset,
}

impl TerminalCommandMark {
    /// A host clear can retire the grid while a shell execution is still running.
    pub fn detached_from_grid(&self) -> bool {
        self.stale
            && self.grid.is_none()
            && self.detection_source == TerminalCommandMarkDetectionSource::ShellIntegration
    }

    pub fn is_bookmark(&self) -> bool {
        self.closed_by == Some(TerminalCommandMarkClosedBy::Manual) && self.command.is_none()
    }

    pub fn inferred(&self) -> bool {
        self.grid
            .as_ref()
            .is_some_and(|grid| grid.inferred.is_some())
    }

    pub fn can_copy_output(&self) -> bool {
        if self.inferred()
            || (self.is_closed
                && self.detection_source == TerminalCommandMarkDetectionSource::ShellIntegration)
        {
            return self.output_confidence == TerminalCommandMarkConfidence::High
                && self.output_end.is_some();
        }
        true
    }

    pub fn copyable_command(&self) -> Option<&str> {
        if self.stale || self.confidence != TerminalCommandMarkConfidence::High {
            return None;
        }
        self.command
            .as_deref()
            .or_else(|| {
                self.grid
                    .as_ref()?
                    .inferred
                    .as_ref()?
                    .command
                    .as_deref()
                    .map(String::as_str)
            })
            .filter(|text| !text.trim().is_empty())
    }

    // Keep stored positions in one increasing coordinate space until a reflow.
    fn store_at_origin(&mut self, origin: usize) {
        if origin == 0 {
            return;
        }
        self.start_line += origin;
        self.command_line += origin;
        if let Some(end) = &mut self.end_line {
            *end += origin;
        }
        for point in [&mut self.output_start, &mut self.output_end]
            .into_iter()
            .flatten()
        {
            point.line += origin;
        }
        if let Some(grid) = &mut self.grid {
            grid.evicted = grid.evicted.wrapping_sub(origin);
        }
    }

    /// Rebase retained visual ranges without discarding the running command's identity.
    pub fn trim_history(&mut self, lines: usize) -> bool {
        if self.end_line.is_some_and(|end| end < lines)
            || (self.command_line < lines && self.inferred())
        {
            return false;
        }
        if let Some(grid) = &mut self.grid {
            grid.evicted = grid.evicted.wrapping_add(lines);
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
    aid: Option<Box<str>>,
    unverified_nonce: bool,
    secondary_prompt: bool,
    prompt_fragment: Option<TerminalCommandPosition>,
    excluded: Vec<(TerminalCommandPosition, TerminalCommandPosition)>,
    reported_host: Option<String>,
    last_seen_at: Option<u64>,
    prompt_start: Option<TerminalCommandPosition>,
    command_start: Option<TerminalCommandPosition>,
    pending_command_text: Option<String>,
    pending_command_text_from_protocol: bool,
    active_command_id: Option<std::sync::Arc<str>>,
    active_start_line: Option<usize>,
    started_at: Option<u64>,
}

impl Default for ShellIntegrationState {
    fn default() -> Self {
        Self {
            lifecycle: ShellIntegrationLifecycleState::Idle,
            integration_source: None,
            aid: None,
            unverified_nonce: false,
            secondary_prompt: false,
            prompt_fragment: None,
            excluded: Vec::new(),
            reported_host: None,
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
pub(crate) struct TerminalShellIntegration {
    capture_buffer: Vec<u8>,
    state: ShellIntegrationState,
    marks: std::collections::VecDeque<TerminalCommandMark>,
    mark_origin: usize,
    reflow: reflow::ShellReflow,
}

impl TerminalShellIntegration {
    pub(crate) fn capture_capacity(&self) -> usize {
        self.capture_buffer.capacity()
    }

    pub(crate) fn release_idle_capture(&mut self) {
        debug_assert!(self.capture_buffer.is_empty());
        self.capture_buffer = Vec::new();
    }

    pub(crate) fn recycle_capture(&mut self, bytes: Vec<u8>) {
        // Only the cleared scratch allocation is returned by the live recorder.
        if bytes.is_empty() && bytes.capacity() <= 64 * 1024 {
            self.capture_buffer = bytes;
        }
    }

    fn take_capture(&mut self, len: usize) -> Vec<u8> {
        let mut bytes = std::mem::take(&mut self.capture_buffer);
        bytes.reserve(len);
        bytes
    }

    pub(crate) fn advance<T: EventListener>(
        &mut self,
        parser: &mut TerminalParser,
        term: &mut Term<T>,
        bytes: &[u8],
        mut emit: impl FnMut(crate::TerminalEvent),
    ) -> bool {
        self.advance_inner(
            parser,
            term,
            ShellInput::new(bytes, None, None),
            None,
            &mut (),
            &mut emit,
        )
    }

    /// Advance terminal state and return bytes that are safe to persist in a recording.
    pub(crate) fn advance_with_recording<T: EventListener>(
        &mut self,
        parser: &mut TerminalParser,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        mut emit: impl FnMut(crate::TerminalEvent),
    ) -> (bool, Vec<u8>) {
        // Recording retains ordinary terminal protocols but excludes private
        // OSC 7719, whose clipboard payload can contain invisible user text.
        let mut recordable = self.take_capture(input.bytes().len());
        let changed = self.advance_inner(
            parser,
            term,
            input,
            Some(&mut recordable),
            &mut (),
            &mut emit,
        );
        (changed, recordable)
    }

    pub(crate) fn advance_observed<T: EventListener>(
        &mut self,
        parser: &mut TerminalParser,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        capture: bool,
        mut emit: impl FnMut(crate::TerminalEvent),
    ) -> Vec<u8> {
        if capture {
            self.advance_with_recording(parser, term, input, emit).1
        } else {
            self.advance_inner(parser, term, input, None, &mut (), &mut emit);
            Vec::new()
        }
    }

    pub(crate) fn advance_display<T: EventListener>(
        &mut self,
        parser: &mut TerminalParser,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        capture: bool,
        prompts: Option<&mut crate::privilege_prompt::TerminalPrivilegePromptStream>,
        printable: bool,
        delivery: &mut crate::output::Delivery<'_>,
    ) -> Vec<u8> {
        let prompts = prompts.filter(|p| !p.idle() || !parser.independent_log_lines(input));
        let mut observers = crate::output::Observers::new(delivery, prompts, printable);
        let mut emit = |event| delivery.emit(event);
        if !oxideterm_terminal_engine::stream::TextObserver::enabled(&observers) {
            return self.advance_observed(parser, term, input, capture, emit);
        }
        let mut wire = capture.then(|| self.take_capture(input.bytes().len()));
        self.advance_inner(
            parser,
            term,
            input,
            wire.as_mut(),
            &mut observers,
            &mut emit,
        );
        observers.finish(delivery);
        wire.unwrap_or_default()
    }

    fn advance_inner<T: EventListener>(
        &mut self,
        parser: &mut TerminalParser,
        term: &mut Term<T>,
        bytes: ShellInput<'_>,
        recordable: Option<&mut Vec<u8>>,
        observer: &mut dyn oxideterm_terminal_engine::stream::TextObserver,
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) -> bool {
        self.reflow_command_marks(term, &mut *emit);
        let mut anchors_changed = false;
        let changed =
            parser.advance_shell_observed(term, bytes, recordable, observer, &mut |term, event| {
                match event {
                    ShellEvent::Osc { payload, handled } => {
                        *handled = self.handle_osc_payload(term, payload, emit);
                        anchors_changed |= *handled;
                    }
                    ShellEvent::HistoryTrimmed(trimmed) => {
                        anchors_changed = true;
                        self.mark_origin += trimmed;
                        // A running command can precede bookmarks inside its output.
                        // Each expired entry is removed once, without rebasing survivors.
                        while let Some(first) = self.marks.front() {
                            let at = usize::from(!first.is_closed);
                            if !self
                                .marks
                                .get(at)
                                .and_then(|m| m.end_line)
                                .is_some_and(|end| end < self.mark_origin)
                            {
                                break;
                            }
                            if let Some(old) = self.marks.remove(at) {
                                self.reflow.forget(&old.command_id);
                            }
                        }
                        self.state.excluded.retain_mut(|(start, end)| {
                            if start.line < trimmed {
                                return false;
                            }
                            start.line -= trimmed;
                            end.line -= trimmed;
                            true
                        });
                        for position in [
                            &mut self.state.prompt_start,
                            &mut self.state.command_start,
                            &mut self.state.prompt_fragment,
                        ] {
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
                    ShellEvent::HistoryCleared => {
                        self.reset_command_marks_for_saved_history_clear(emit)
                    }
                }
            });
        if anchors_changed {
            self.capture_prompt_anchors(term);
        }
        changed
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
                    .rev()
                    .find(|mark| mark.command_id == command_id.as_ref() && !mark.is_closed)
            })
            .map(|mark| {
                mark.trim_history(self.mark_origin);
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
        self.mark_origin = 0;
        self.reflow.clear_anchors();
        self.state.lifecycle = ShellIntegrationLifecycleState::Closed;
        self.state.secondary_prompt = false;
        self.state.prompt_fragment = None;
        self.state.excluded.clear();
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

    pub(crate) fn command_marks(&self) -> Vec<TerminalCommandMark> {
        self.marks
            .iter()
            .filter(|mark| !mark.detached_from_grid())
            .filter_map(|stored| {
                let mut mark = stored.clone();
                mark.trim_history(self.mark_origin).then_some(mark)
            })
            .collect()
    }

    fn handle_osc_payload<T: EventListener>(
        &mut self,
        term: &Term<T>,
        payload: &[u8],
        emit: &mut impl FnMut(crate::TerminalEvent),
    ) -> bool {
        let Ok(text) = std::str::from_utf8(payload) else {
            // Invalid private payloads remain consumed without allocating a
            // lossy copy that could duplicate clipboard-derived bytes.
            return false;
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
        if code == "9"
            && let Some(raw) = data.strip_prefix("9;")
        {
            let path = raw
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(raw);
            if (is_absolute_remote_cwd(path) || path.starts_with(r"\\"))
                && !path.chars().any(char::is_control)
            {
                emit(crate::TerminalEvent::CwdChanged {
                    cwd: path.to_owned(),
                    host: None,
                });
            }
            return true;
        }
        if code == "633" && data.starts_with("P;") {
            if let Some((cwd, host)) = parse_osc633_cwd(data) {
                emit(crate::TerminalEvent::CwdChanged { cwd, host });
            }
            for field in data.split(';').skip(1) {
                if let Some((name, value)) = field.split_once('=')
                    && matches!(
                        name,
                        "IsWindows"
                            | "HasRichCommandDetection"
                            | "PromptType"
                            | "ContinuationPrompt"
                            | "Prompt"
                    )
                    && value.len() <= 1024
                    && let Some(value) = decode_osc633_text(value)
                    && !value.chars().any(char::is_control)
                {
                    emit(crate::TerminalEvent::ShellProperty(
                        format!("633.{name}"),
                        Zeroizing::new(value),
                    ));
                }
            }
            return true;
        }
        if code == "1337" {
            if let Some(raw) = data.strip_prefix("SetUserVar=") {
                use base64::Engine as _;
                if let Some((name, value)) = raw.split_once('=')
                    && (1..=64).contains(&name.len())
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                    && value.len() <= 8192
                    && let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(value)
                {
                    let bytes = Zeroizing::new(decoded);
                    if let Ok(text) = std::str::from_utf8(&bytes) {
                        emit(crate::TerminalEvent::ShellProperty(
                            format!("user.{name}"),
                            Zeroizing::new(text.to_owned()),
                        ));
                    }
                }
                return true;
            }
            if let Some(version) = data.strip_prefix("ShellIntegrationVersion=") {
                if version.len() <= 128 && !version.chars().any(char::is_control) {
                    emit(crate::TerminalEvent::ShellProperty(
                        "1337.version".into(),
                        Zeroizing::new(version.into()),
                    ));
                }
                return true;
            }
            if let Some(value) = data.strip_prefix("RemoteHost=") {
                self.state.reported_host = value
                    .rsplit('@')
                    .next()
                    .filter(|h| {
                        (1..=255).contains(&h.len())
                            && !h.contains(['/', '\\'])
                            && !h.chars().any(char::is_control)
                    })
                    .map(str::to_owned);
                return true;
            }
            if let Some((cwd, host)) = parse_osc1337_cwd(data) {
                emit(crate::TerminalEvent::CwdChanged {
                    cwd,
                    host: host.or_else(|| self.state.reported_host.clone()),
                });
                return true;
            }
            if data == "SetMark" && !term.mode().contains(TermMode::ALT_SCREEN) {
                let position = cursor_position(term);
                let mut mark = self.create_shell_integrated_mark(
                    CommandGrid::capture(term),
                    None,
                    false,
                    position.line,
                    position.line,
                    position,
                );
                mark.is_closed = true;
                mark.end_line = Some(position.line);
                mark.output_end = Some(position);
                mark.closed_by = Some(TerminalCommandMarkClosedBy::Manual);
                self.store_mark(&mark);
                let event = TerminalCommandMarkEvent::Bookmark(mark);
                self.capture_command_anchors(term, std::slice::from_ref(&event));
                emit(crate::TerminalEvent::CommandMark(event));
                return true;
            }
        }
        let source = match code {
            "133" => ShellIntegrationSource::Osc133,
            "633" => ShellIntegrationSource::Osc633,
            _ => return false,
        };
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return true;
        }
        let (tag, args) = data.split_once(';').unwrap_or((data, ""));
        let sequence = match (code, tag) {
            ("133", "L") => return false,
            ("133", "N" | "P") => "A",
            _ => tag,
        };
        let mut aid = None;
        let mut command = None;
        let mut secondary = false;
        if source == ShellIntegrationSource::Osc133 {
            let mut rest = args;
            while !rest.is_empty() {
                if sequence == "C"
                    && let Some(word) = rest.strip_prefix("cmdline=")
                {
                    let Some((text, tail)) = decode_shell_quoted(word) else {
                        break;
                    };
                    command = sanitize_shell_integration_command_text(text);
                    rest = tail;
                    continue;
                }
                let (field, tail) = rest.split_once(';').unwrap_or((rest, ""));
                rest = tail;
                if let Some(id) = field.strip_prefix("aid=") {
                    if aid.is_some() || id.len() > 256 || id.chars().any(char::is_control) {
                        return true;
                    }
                    aid = Some(id);
                } else if sequence == "C"
                    && let Some(raw) = field.strip_prefix("cmdline_url=")
                {
                    command = percent_decode(raw).and_then(sanitize_shell_integration_command_text);
                } else if matches!(field, "k=s" | "k=c" | "k=r") {
                    secondary = true;
                }
            }
        }
        let same_producer =
            self.state.integration_source == Some(source) && self.state.aid.as_deref() == aid;
        let position = cursor_position(term);
        // Duplicate execution/end marks and prompt repaints cannot mutate a
        // running command. A new prompt below its output can be a nested shell.
        if sequence == "D" && self.state.active_command_id.is_none() {
            // A cancelled edit has no output or exit status to publish.
            if same_producer {
                self.state.command_start = None;
                self.state.pending_command_text = None;
                self.state.pending_command_text_from_protocol = false;
                self.state.excluded.clear();
                self.state.prompt_fragment = None;
                self.state.secondary_prompt = false;
            }
            return true;
        }
        if sequence == "C" && self.state.active_command_id.is_some() {
            return true;
        }
        if matches!(sequence, "A" | "B")
            && self.state.active_command_id.is_some()
            && self
                .marks
                .iter()
                .rev()
                .find(|mark| {
                    Some(mark.command_id.as_str()) == self.state.active_command_id.as_deref()
                })
                .is_some_and(|mark| {
                    mark.output_start.is_some_and(|start| {
                        (position.line + self.mark_origin, position.column)
                            < (start.line, start.column)
                    })
                })
        {
            return true;
        }
        if (sequence == "A" && secondary) || (code == "633" && matches!(sequence, "F" | "H")) {
            if same_producer {
                self.state.secondary_prompt = true;
                self.state.prompt_fragment = Some(position);
            }
            return true;
        }
        if (sequence == "B" || (code == "633" && matches!(sequence, "G" | "I")))
            && same_producer
            && self.state.secondary_prompt
        {
            if let Some(start) = self.state.prompt_fragment.take()
                && start < position
                && self.state.excluded.len() < 64
            {
                self.state.excluded.push((start, position));
            }
            self.state.secondary_prompt = false;
            return true;
        }
        // Native producers take precedence while the prompt is being drawn.
        // The aid tag distinguishes our hooks even when both emit OSC 133.
        let native_takeover = self.state.aid.as_deref() == Some("oxideterm")
            && aid != Some("oxideterm")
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
                let (text, nonce) = arguments.split_once(';').unwrap_or((arguments, ""));
                self.state.unverified_nonce = !nonce.is_empty();
                self.state.pending_command_text =
                    decode_osc633_text(text).and_then(sanitize_shell_integration_command_text);
                self.state.pending_command_text_from_protocol = true;
            }
            return true;
        }
        let Some(event) = parse_shell_integration_event(source, data, tag, args, command, position)
        else {
            return true;
        };
        if native_takeover {
            self.state.lifecycle = ShellIntegrationLifecycleState::Idle;
            self.state.prompt_start = None;
            self.state.command_start = None;
        }
        if !same_producer {
            self.state.aid = aid.map(Into::into);
            self.state.excluded.clear();
            self.state.secondary_prompt = false;
            self.state.prompt_fragment = None;
        }
        if matches!(sequence, "A" | "C" | "D") {
            self.state.secondary_prompt = false;
            self.state.prompt_fragment = None;
            if sequence != "C" {
                self.state.excluded.clear();
            }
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
                let unverified =
                    self.state.pending_command_text_from_protocol && self.state.unverified_nonce;
                let command = if event.command.is_some() {
                    event.command.clone()
                } else if self.state.pending_command_text_from_protocol {
                    self.state.pending_command_text.take()
                } else {
                    extract_command_from_visible_buffer(
                        term,
                        self.state.command_start,
                        &self.state.excluded,
                        TerminalCommandPosition {
                            line: event.line,
                            column: event.col,
                        },
                    )
                };
                let mut mark = self.create_shell_integrated_mark(
                    CommandGrid::capture(term),
                    command,
                    unverified,
                    start_line,
                    command_line,
                    TerminalCommandPosition {
                        line: event.line,
                        column: event.col,
                    },
                );
                let active = std::sync::Arc::from(mark.command_id.as_str());
                if let Some(grid) = &mut mark.grid {
                    grid.running = Some(std::sync::Arc::downgrade(&active));
                }
                self.store_mark(&mark);
                // The parser owns both the echo and erase history at this instant.
                // A delayed UI read must not mistake lock contention for a mismatch.
                if let (Some(grid), Some(end)) = (&mut mark.grid, mark.output_start) {
                    grid.prefix_since = term
                        .primary_grid()
                        .history_prefix_since(end.line, end.column);
                    if event.command.is_none()
                        && !self.state.pending_command_text_from_protocol
                        && mark
                            .command
                            .as_deref()
                            .is_none_or(|text| text.contains("  "))
                    {
                        grid.echo = capture_command_echo(term, mark.command_line, end)
                            .map(std::sync::Arc::new);
                    }
                }
                self.state.active_command_id = Some(active);
                self.state.active_start_line = Some(start_line);
                self.state.prompt_start = None;
                self.state.command_start = None;
                self.state.excluded.clear();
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
        grid: CommandGrid,
        command: Option<String>,
        unverified: bool,
        start_line: usize,
        command_line: usize,
        output_start: TerminalCommandPosition,
    ) -> TerminalCommandMark {
        // Several panes may start commands in the same millisecond.
        static NEXT_COMMAND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let sequence = NEXT_COMMAND.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let now = now_millis();
        TerminalCommandMark {
            command_id: format!("term-cmd-{now}-{sequence}"),
            command: command.map(Into::into),
            grid: Some(grid),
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
            confidence: if unverified {
                TerminalCommandMarkConfidence::Medium
            } else {
                TerminalCommandMarkConfidence::High
            },
            output_confidence: TerminalCommandMarkConfidence::Unknown,
            stale: false,
            started_at: self.state.started_at.unwrap_or(now),
            finished_at: None,
        }
    }

    fn store_mark(&mut self, mark: &TerminalCommandMark) {
        if self.marks.len() == MAX_MARKS {
            // Bookmarks may outnumber the ring while a long command is running.
            let running = self.marks.front().is_some_and(|old| {
                self.state.active_command_id.as_deref() == Some(old.command_id.as_str())
            });
            if let Some(old) = self.marks.remove(usize::from(running)) {
                self.reflow.forget(&old.command_id);
            }
        }
        let mut stored = mark.clone();
        stored.store_at_origin(self.mark_origin);
        self.marks.push_back(stored);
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
            .rev()
            .find(|mark| mark.command_id == command_id.as_ref() && !mark.is_closed)?;
        if let Some(grid) = &mut mark.grid {
            grid.running = None;
        }
        mark.trim_history(self.mark_origin);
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
        let closed = mark.clone();
        mark.store_at_origin(self.mark_origin);
        Some(closed)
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
    sequence: &str,
    args: &str,
    command: Option<String>,
    position: TerminalCommandPosition,
) -> Option<ShellIntegrationEvent> {
    let kind = match (source, sequence) {
        (_, "A") | (ShellIntegrationSource::Osc133, "N" | "P") => {
            ShellIntegrationEventKind::PromptStart
        }
        (_, "B") => ShellIntegrationEventKind::CommandStart,
        (ShellIntegrationSource::Osc133, "C") => ShellIntegrationEventKind::OutputStart,
        (ShellIntegrationSource::Osc133, "D") => ShellIntegrationEventKind::CommandEnd,
        (ShellIntegrationSource::Osc633, "C") => ShellIntegrationEventKind::OutputStart,
        (ShellIntegrationSource::Osc633, "D") => ShellIntegrationEventKind::CommandEnd,
        _ => return None,
    };
    let exit_code = if kind == ShellIntegrationEventKind::CommandEnd {
        args.split(';').next()?.trim().parse::<i32>().ok()
    } else {
        None
    };

    Some(ShellIntegrationEvent {
        kind,
        source,
        line: position.line,
        col: position.column,
        sequence: sequence.to_owned(),
        raw: data.to_string(),
        command,
        exit_code,
    })
}

fn parse_osc7_cwd(data: &str) -> Option<(String, Option<String>)> {
    if let Some(raw) = data.strip_prefix("kitty-shell-cwd://") {
        // Kitty writes the literal PWD, including literal percent sequences.
        let (host, path) = raw.split_at(raw.find('/')?);
        if host.len() > 255 || raw.chars().any(char::is_control) {
            return None;
        }
        return Some((path.to_owned(), (!host.is_empty()).then(|| host.to_owned())));
    }
    if !data.starts_with("file://") && !is_absolute_remote_cwd(data) {
        return None;
    }
    parse_cwd_payload(data)
}

fn parse_osc633_cwd(data: &str) -> Option<(String, Option<String>)> {
    let raw = data
        .strip_prefix("P;")?
        .split(';')
        .find_map(|arg| arg.strip_prefix("Cwd="))?;
    if raw.contains("\\x") || raw.contains("\\\\") {
        let cwd = decode_osc633_text(raw)?;
        return (!cwd.is_empty() && !cwd.chars().any(char::is_control)).then_some((cwd, None));
    }
    parse_cwd_payload(raw)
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
    (!cwd.is_empty() && !cwd.chars().any(char::is_control)).then_some((cwd, None))
}

fn parse_key_value_fields(data: &str) -> Vec<(&str, &str)> {
    data.split(';')
        .filter_map(|field| field.split_once('='))
        .collect()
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
    let len = value.trim().len();
    if !(1..=MAX_COMMAND_TEXT_LENGTH).contains(&len) {
        return None;
    }
    let start = value.len() - value.trim_start().len();
    value.truncate(start + len);
    value.drain(..start);
    Some(std::mem::take(&mut *value))
}

// Decode the single %q word used by Kitty, without expansion or execution.
fn decode_shell_quoted(raw: &str) -> Option<(String, &str)> {
    let mut bytes = raw.bytes().peekable();
    let mut out = Zeroizing::new(Vec::with_capacity(raw.len().min(MAX_COMMAND_TEXT_LENGTH)));
    let mut quote = None;
    let mut ansi = false;
    while let Some(b) = bytes.next() {
        if b == b';' && quote.is_none() {
            break;
        }
        if raw.len() - bytes.len() > MAX_COMMAND_TEXT_LENGTH * 4 {
            return None;
        }
        match b {
            b'$' if quote.is_none() && bytes.peek() == Some(&b'\'') => {
                quote = bytes.next();
                ansi = true;
            }
            b'\'' | b'"' if quote.is_none() => quote = Some(b),
            _ if quote == Some(b) => {
                quote = None;
                ansi = false;
            }
            b'\\' if ansi => match bytes.next()? {
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'r' => out.push(b'\r'),
                escaped @ (b'\\' | b'\'' | b'"' | b'?') => out.push(escaped),
                b'a' | b'b' | b'e' | b'E' | b'f' | b'v' => (),
                kind @ (b'x' | b'u' | b'U' | b'0'..=b'7') => {
                    let (base, width) = match kind {
                        b'x' => (16, 2),
                        b'u' => (16, 4),
                        b'U' => (16, 8),
                        _ => (8, 3),
                    };
                    let mut n = (kind as char).to_digit(base);
                    for _ in usize::from(n.is_some())..width {
                        let Some(digit) = bytes.peek().and_then(|b| (*b as char).to_digit(base))
                        else {
                            break;
                        };
                        bytes.next();
                        n = Some(n.unwrap_or(0) * base + digit);
                    }
                    if matches!(kind, b'u' | b'U') {
                        out.extend_from_slice(
                            char::from_u32(n?)?.encode_utf8(&mut [0; 4]).as_bytes(),
                        );
                    } else {
                        out.push(u8::try_from(n?).ok()?);
                    }
                }
                _ => return None,
            },
            b'\\' if quote != Some(b'\'') => {
                let next = bytes.next()?;
                if quote == Some(b'"') && !matches!(next, b'\\' | b'"' | b'$' | 96) {
                    out.push(b'\\');
                }
                out.push(next);
            }
            _ => out.push(b),
        }
    }
    if quote.is_some() {
        return None;
    }
    Some((decoded_string(out)?, &raw[raw.len() - bytes.len()..]))
}

fn decoded_string(mut bytes: Zeroizing<Vec<u8>>) -> Option<String> {
    String::from_utf8(std::mem::take(&mut *bytes))
        .map_err(|err| {
            drop(Zeroizing::new(err.into_bytes()));
        })
        .ok()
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
    decoded_string(bytes)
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

/// Resolve against the live grid even when the cursor is outside the viewport.
pub(crate) fn provisional_output_end<T: EventListener>(
    term: &Term<T>,
    mark: &TerminalCommandMark,
) -> usize {
    let history = term.grid().history_size() as i32;
    mark.provisional_end(
        cursor_position(term).line,
        None,
        |line| {
            term.grid()[Line(line as i32 - history)]
                .cell(oxideterm_terminal_engine::index::Column(term.columns() - 1))
                .flags
                .contains(Flags::WRAPLINE)
        },
        |line| Some(line_text(term, line)),
    )
}

impl TerminalCommandMark {
    /// Exclusive end for highlighting a provisional mark. Use the same evidence
    /// as copy, without locking the live terminal on the render path.
    pub fn provisional_snapshot_end(
        &self,
        snapshot: &crate::TerminalSnapshot,
        origin: usize,
        submitted_prompt: Option<&str>,
    ) -> usize {
        let top = snapshot
            .scrollback_lines
            .saturating_sub(snapshot.display_offset)
            + origin;
        let row = |line: usize| snapshot.lines.get(line.checked_sub(top)?);
        self.provisional_end(
            top + snapshot.cursor_row,
            submitted_prompt,
            |line| row(line).is_some_and(|row| row.wrapped),
            |line| {
                let mut text = String::new();
                for (_, cell) in row(line)?.text_cells() {
                    text.push(if cell.ch == '\0' { ' ' } else { cell.ch });
                    text.push_str(cell.zerowidth());
                }
                text.truncate(text.trim_end().len());
                Some(text)
            },
        )
        .saturating_sub(origin)
    }

    fn provisional_end(
        &self,
        cursor: usize,
        submitted_prompt: Option<&str>,
        wrapped: impl Fn(usize) -> bool,
        text_at: impl Fn(usize) -> Option<String>,
    ) -> usize {
        let start = self.output_start_line();
        if cursor < start {
            return start;
        }
        let mut first = cursor;
        while first > start && wrapped(first - 1) {
            first -= 1;
        }
        // A logical line can begin with entire rows of spaces. Keep its original
        // boundary, but check the first visible text before classifying it.
        let Some(text) = (first..=cursor)
            .filter_map(&text_at)
            .find(|line| !line.is_empty())
            .map(Zeroizing::new)
        else {
            return first;
        };
        if self.command_line_clipped {
            return cursor + 1;
        }
        let echo = text_at(self.command_line).map(Zeroizing::new);
        let prefix = match echo.as_deref() {
            Some(echo) => self.echo_prompt_prefix(echo),
            // The grid can still retain the input row after it leaves the viewport.
            None => submitted_prompt,
        };
        if !prefix.is_some_and(|prefix| {
            !prefix.trim().is_empty()
                && (text.starts_with(prefix) || text.as_str() == prefix.trim_end())
        }) {
            return cursor + 1;
        }

        // Never infer a preamble from command output. Only remove an intact
        // repeat of the header captured above this command's input row.
        let height = self.command_line.saturating_sub(self.start_line);
        if height == 0 || height > first - start {
            return first;
        }
        let header = first - height;
        for offset in 0..height {
            let Some(saved) = text_at(self.start_line + offset) else {
                return first;
            };
            if saved.is_empty() || text_at(header + offset).as_ref() != Some(&saved) {
                return first;
            }
        }
        header
    }

    // Without a reliable command suffix, require a prompt token with its
    // original separator so "$42" is not mistaken for "$ " plus input.
    pub fn echo_prompt_prefix<'a>(&self, echo: &'a str) -> Option<&'a str> {
        self.command
            .as_deref()
            .and_then(|command| echo.trim_end().strip_suffix(command))
            .or_else(|| {
                echo.split_inclusive(' ')
                    .next()
                    .filter(|token| token.ends_with(' ') && is_likely_prompt_input_line(token))
            })
    }
}

pub(crate) fn prompt_block_start_line<T: EventListener>(
    term: &Term<T>,
    command_line: usize,
) -> usize {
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

fn capture_command_echo<T: EventListener>(
    term: &Term<T>,
    line: usize,
    end: TerminalCommandPosition,
) -> Option<CommandEcho> {
    use oxideterm_terminal_engine::index::Column;
    if term
        .mode()
        .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
        || line >= term.total_lines()
        || end.line >= term.total_lines()
        || end.column > term.columns()
        || end.line.checked_sub(line)? > MAX_COMMAND_TEXT_LENGTH
    {
        return None;
    }
    // Leave room for the prompt plus one complete UTF-8 scalar so a
    // truncated echo can never match a shorter submitted command.
    const LIMIT: usize = MAX_COMMAND_TEXT_LENGTH + 512;
    let text = Zeroizing::new(text_between_excluding(
        term,
        TerminalCommandPosition { line, column: 0 },
        end,
        MAX_COMMAND_TEXT_LENGTH + 1,
        LIMIT + 4,
        &[],
        None,
    ));
    if text.is_empty() || text.len() > LIMIT {
        return None;
    }
    let last = end.line.checked_sub(usize::from(end.column == 0))?;
    let row = &term.grid()[Line(last as i32 - term.grid().history_size() as i32)];
    let visible_end = if end.column == 0 {
        term.columns()
    } else {
        end.column
    };
    let at_right_edge = term.columns() >= 4
        && (term.columns() - 2..visible_end).any(|col| {
            let ch = row.cell(Column(col)).c;
            ch != '\0' && !ch.is_whitespace()
        });
    Some(CommandEcho {
        text,
        at_right_edge,
    })
}

fn extract_command_from_visible_buffer<T: EventListener>(
    term: &Term<T>,
    command_start: Option<TerminalCommandPosition>,
    excluded: &[(TerminalCommandPosition, TerminalCommandPosition)],
    output_start: TerminalCommandPosition,
) -> Option<String> {
    let start = command_start?;
    sanitize_shell_integration_command_text(text_between_excluding(
        term,
        start,
        output_start,
        MAX_COMMAND_TEXT_LENGTH,
        MAX_COMMAND_TEXT_LENGTH + 1,
        excluded,
        None,
    ))
}

pub(crate) fn text_between_positions<T: EventListener>(
    term: &Term<T>,
    start: TerminalCommandPosition,
    end: TerminalCommandPosition,
    prefix: Option<&str>,
) -> String {
    text_between_excluding(term, start, end, usize::MAX, usize::MAX, &[], prefix)
}

fn text_between_excluding<T: EventListener>(
    term: &Term<T>,
    start: TerminalCommandPosition,
    end: TerminalCommandPosition,
    max_lines: usize,
    max_bytes: usize,
    excluded: &[(TerminalCommandPosition, TerminalCommandPosition)],
    prefix: Option<&str>,
) -> String {
    let mut text = String::new();
    if let Some(command) = prefix {
        text.push_str(command);
    }
    if end <= start {
        return text;
    }
    let scrollback = term.total_lines().saturating_sub(term.screen_lines());
    let last_line = end
        .line
        .saturating_sub(usize::from(end.column == 0))
        .min(term.total_lines().saturating_sub(1));
    let prefix_len = text.len();
    if prefix_len > 0 && !text.ends_with('\n') {
        text.push('\n');
    }
    let output_start = text.len();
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
        let segment = text.len();
        for (column, cell) in row.iter().enumerate().take(last_col).skip(first_col) {
            let at = TerminalCommandPosition { line, column };
            if excluded.iter().any(|(from, to)| *from <= at && at < *to) {
                continue;
            }
            if cell.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER,
            ) {
                continue;
            }
            let base = if cell.c == '\0' { ' ' } else { cell.c };
            for ch in std::iter::once(base).chain(cell.zerowidth().into_iter().flatten().copied()) {
                if text.len() + ch.len_utf8() > max_bytes {
                    return text;
                }
                text.push(ch);
            }
        }
        let wrapped = row
            .cell(oxideterm_terminal_engine::index::Column(term.columns() - 1))
            .flags
            .contains(Flags::WRAPLINE);
        if !wrapped {
            text.truncate(segment + text[segment..].trim_end().len());
        }
        if line < last_line && !wrapped && text.len() < max_bytes {
            text.push('\n');
        }
    }
    if text.len() == output_start {
        text.truncate(prefix_len);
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
        if cell.flags.intersects(
            Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER,
        ) {
            continue;
        }
        text.push(if cell.c == '\0' { ' ' } else { cell.c });
        for ch in cell.zerowidth().into_iter().flatten() {
            text.push(*ch);
        }
    }
    text.truncate(text.trim_end().len());
    text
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
