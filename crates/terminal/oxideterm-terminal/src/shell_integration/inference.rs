use super::*;
use oxideterm_terminal_engine::screen::cell::LineLength;
use std::{
    collections::VecDeque,
    hash::{BuildHasher, DefaultHasher, Hasher, RandomState},
    sync::Arc,
};

// Bound outstanding submissions independently of the scrollback limit.
const MAX_TYPEAHEAD: usize = 16;

// Compare literal insertions across arbitrary input packet boundaries without
// retaining a second copy of the command. Whole words leave no byte tail in
// the hasher. Terminal rows omit trailing spaces, but not internal ones.
struct LiteralEcho {
    key: RandomState,
    state: DefaultHasher,
    spaces: usize,
    length: usize,
}

impl LiteralEcho {
    fn new() -> Self {
        let key = RandomState::new();
        let state = key.build_hasher();
        Self {
            key,
            state,
            spaces: 0,
            length: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        self.length = self.length.saturating_add(bytes.len());
        if self.length > MAX_COMMAND_TEXT_LENGTH {
            return;
        }
        for &byte in bytes {
            if byte == b' ' {
                self.spaces += 1;
            } else {
                for _ in 0..std::mem::take(&mut self.spaces) {
                    self.state.write_u64(u64::from(b' '));
                }
                self.state.write_u64(u64::from(byte));
            }
        }
    }

    fn matches(&self, text: &str) -> bool {
        if self.length > MAX_COMMAND_TEXT_LENGTH || text.len() != self.length - self.spaces {
            return false;
        }
        let mut actual = self.key.build_hasher();
        for byte in text.bytes() {
            actual.write_u64(u64::from(byte));
        }
        actual.finish() == self.state.finish()
    }
}

enum VerifiedEcho {
    Empty,
    Command(Option<Zeroizing<String>>),
}

struct PendingEcho {
    submitted: Option<u64>,
    literal: Option<LiteralEcho>,
}

impl PendingEcho {
    fn new() -> Self {
        Self {
            submitted: None,
            literal: Some(LiteralEcho::new()),
        }
    }
}

// Capture the empty editor, never the keystrokes. Only a later visible echo
// on this exact grid can become copyable text.
pub struct CommandSubmission {
    grid: CommandGrid,
    start: usize,
    line: usize,
    prompt: Zeroizing<String>,
    editor_column: usize,
    echo: PendingEcho,
    queued: VecDeque<PendingEcho>,
    seek_prompt: bool,
    possible_continuation: bool,
    right_prompt: Option<RightPrompt>,
}

struct RightPrompt {
    column: usize,
    key: RandomState,
    tag: u64,
}

#[derive(Clone)]
pub(super) struct InferredRange {
    pub(super) command: Option<Zeroizing<String>>,
    prompt: Zeroizing<String>,
    pub(super) anchors: reflow::CommandAnchors,
}

impl std::fmt::Debug for InferredRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InferredRange([redacted])")
    }
}

impl CommandSubmission {
    pub fn new(grid: CommandGrid, start: usize, line: usize, prompt: Zeroizing<String>) -> Self {
        Self {
            grid,
            start,
            line,
            prompt,
            editor_column: 0,
            echo: PendingEcho::new(),
            queued: VecDeque::new(),
            seek_prompt: false,
            possible_continuation: false,
            right_prompt: None,
        }
    }

    pub(crate) fn with_editor<T: EventListener>(mut self, term: &Term<T>) -> Option<Self> {
        let cursor = cursor_position(term);
        self.editor_column = cursor.column;
        let row = &term.grid()[term.grid().cursor.point.line];
        let end = row.line_length().0;
        if let Some(offset) = row
            .iter()
            .take(end)
            .skip(cursor.column)
            .position(|c| !c.c.is_whitespace() && c.c != '\0')
        {
            let column = cursor.column + offset;
            // A padded draft is not proof of a right prompt.
            if offset < 2 || end < term.columns().saturating_sub(1) {
                return None;
            }
            let right = Zeroizing::new(text_between_positions(
                term,
                TerminalCommandPosition { column, ..cursor },
                TerminalCommandPosition {
                    column: end,
                    ..cursor
                },
                None,
            ));
            let key = RandomState::new();
            self.right_prompt = Some(RightPrompt {
                column,
                tag: key.hash_one(right.as_str()),
                key,
            });
        }
        Some(self)
    }

    // Typeahead has no editor snapshot of its own. Only an exact echo
    // following another copy of the original prompt can establish its row.
    pub fn observe(&mut self, bytes: &[u8]) -> bool {
        if self.possible_continuation {
            return false;
        }
        if self.submitted() && self.queued.back().is_none_or(|e| e.submitted.is_some()) {
            if self.queued.len() >= MAX_TYPEAHEAD || bytes.first() == Some(&b' ') {
                return false;
            }
            self.queued.push_back(PendingEcho::new());
        }
        let echo = self.queued.back_mut().unwrap_or(&mut self.echo);
        let len = bytes
            .iter()
            .position(|c| matches!(c, b'\r' | b'\n'))
            .unwrap_or(bytes.len());
        if bytes[..len].iter().any(u8::is_ascii_control) {
            // Completion and history recall replace the visible editor text.
            echo.literal = None;
        } else if let Some(literal) = &mut echo.literal {
            literal.push(&bytes[..len]);
        }
        if len < bytes.len() {
            if !matches!(&bytes[len..], b"\r" | b"\n" | b"\r\n") {
                return false;
            }
            echo.submitted = Some(now_millis());
        }
        true
    }

    pub fn covered_by(&self, mark: &TerminalCommandMark) -> bool {
        self.submitted()
            && mark.grid.as_ref().is_some_and(|grid| {
                self.grid.identity == grid.identity
                    && self.grid.resize == grid.resize
                    && self
                        .line
                        .saturating_sub(grid.evicted.saturating_sub(self.grid.evicted))
                        <= mark.output_start.map_or(mark.command_line, |p| {
                            p.line.saturating_sub(usize::from(p.column == 0))
                        })
            })
    }

    pub fn submitted(&self) -> bool {
        self.echo.submitted.is_some()
    }

    fn verified_echo<T: EventListener>(
        &self,
        term: &Term<T>,
        expected: &PendingEcho,
        command_line: usize,
        last: usize,
    ) -> Option<VerifiedEcho> {
        let grid = term.primary_grid();
        // A queued literal needs only one scalar past its expected length
        // to reject longer output. A right prompt still needs its padding.
        let limit = self.prompt.len()
            + match &expected.literal {
                Some(literal) if self.seek_prompt && self.right_prompt.is_none() => {
                    literal.length.min(MAX_COMMAND_TEXT_LENGTH)
                }
                _ => MAX_COMMAND_TEXT_LENGTH,
            };
        // Exclude terminal padding before applying the byte limit.
        let row = &grid[Line(last as i32 - grid.history_size() as i32)];
        let mut end = row.line_length().0;
        let mut ambiguous_suffix = false;
        if let Some(suffix) = &self.right_prompt
            && last == command_line
            && end > suffix.column
        {
            let column = suffix.column;
            let right = Zeroizing::new(text_between_positions(
                term,
                TerminalCommandPosition { line: last, column },
                TerminalCommandPosition {
                    line: last,
                    column: end,
                },
                None,
            ));
            if row
                .iter()
                .skip(column.saturating_sub(2))
                .take(2)
                .all(|cell| cell.c.is_whitespace())
            {
                ambiguous_suffix = suffix.key.hash_one(right.as_str()) != suffix.tag;
                end = column;
            } else {
                ambiguous_suffix = expected.literal.is_none();
            }
        }
        let echo = Zeroizing::new(text_between_excluding(
            term,
            TerminalCommandPosition {
                line: command_line,
                column: 0,
            },
            TerminalCommandPosition {
                line: last,
                column: end,
            },
            MAX_COMMAND_TEXT_LENGTH,
            // Keep one complete UTF-8 scalar beyond the copy limit.
            limit + 4,
            &[],
            None,
        ));
        // Grid extraction removes the trailing spaces of a bare prompt.
        if self.seek_prompt
            && expected
                .literal
                .as_ref()
                .is_some_and(|literal| literal.length == 0)
        {
            return (!ambiguous_suffix && echo.as_str() == self.prompt.trim_end())
                .then_some(VerifiedEcho::Empty);
        }
        let text = echo.strip_prefix(self.prompt.as_str())?;
        if text.is_empty()
            || text.starts_with(char::is_whitespace)
            || text.chars().any(char::is_control)
            || text.ends_with('\\')
            || expected
                .literal
                .as_ref()
                .is_some_and(|literal| !literal.matches(text))
        {
            return None;
        }
        Some(VerifiedEcho::Command(
            (!ambiguous_suffix && text.len() <= MAX_COMMAND_TEXT_LENGTH)
                .then(|| Zeroizing::new(text.to_owned())),
        ))
    }

    // An empty echo has no literal to distinguish it from printed output.
    // Follow adjacent empty prompts to a verified queued command or the
    // live editor. An incomplete frame must leave the candidate pending.
    fn confirms_empty_boundary<T: EventListener>(
        &self,
        term: &Term<T>,
        mut line: usize,
        cursor: TerminalCommandPosition,
        search_end: usize,
    ) -> Option<bool> {
        let grid = term.primary_grid();
        for following in &self.queued {
            following.submitted?;
            if following.literal.is_none() {
                return Some(false);
            }
            let mut last = line;
            loop {
                if last >= cursor.line {
                    return None;
                }
                if last >= search_end {
                    return Some(false);
                }
                if !reflow::wraps(grid, Line(last as i32 - grid.history_size() as i32)) {
                    break;
                }
                last += 1;
            }
            match self.verified_echo(term, following, line, last) {
                Some(VerifiedEcho::Empty) => line = last + 1,
                Some(VerifiedEcho::Command(Some(_))) => return Some(true),
                _ => return Some(false),
            }
        }
        if line != cursor.line {
            return Some(false);
        }
        if cursor.column == 0
            || cursor.column != self.editor_column
            || !term.mode().contains(TermMode::SHOW_CURSOR)
            || !matches!(
                self.verified_echo(term, &self.echo, line, line),
                Some(VerifiedEcho::Empty)
            )
        {
            return None;
        }
        Some(true)
    }

    /// A verified boundary may be an empty Enter, which has no command of its own.
    pub(crate) fn resolve<T: EventListener>(
        pending: &mut Option<Self>,
        term: &Term<T>,
        id: impl FnOnce() -> String,
    ) -> Option<(usize, Option<TerminalCommandMark>)> {
        let input = pending.as_mut()?;
        let started_at = input.echo.submitted?;
        let current = CommandGrid::capture(term);
        let lost = current.evicted.saturating_sub(input.grid.evicted);
        if input.grid.identity != current.identity
            || input.grid.resize != current.resize
            || input.grid.cleared != current.cleared
            || input.line < lost
        {
            *pending = None;
            return None;
        }
        let cursor = cursor_position(term);
        let grid = term.primary_grid();
        if input.seek_prompt && input.echo.literal.is_none() {
            *pending = None;
            return None;
        }
        let search_end = input
            .start
            .saturating_add(term.screen_lines())
            .saturating_sub(lost);
        let (command_line, next, verified) = loop {
            let line = input.line - lost;
            if line >= cursor.line {
                return None;
            }
            if input.seek_prompt && line >= search_end {
                *pending = None;
                return None;
            }
            let row = Line(line as i32 - grid.history_size() as i32);
            if input.seek_prompt && (row == grid.topmost_line() || reflow::wraps(grid, row - 1)) {
                input.line += 1;
                continue;
            }
            // A partial wrapped echo must wait for the line editor to advance.
            let mut next = line + 1;
            while reflow::wraps(grid, Line((next - 1) as i32 - grid.history_size() as i32)) {
                if input.seek_prompt && next >= search_end {
                    *pending = None;
                    return None;
                }
                if next >= cursor.line {
                    return None;
                }
                next += 1;
            }
            if let Some(verified) = input.verified_echo(term, &input.echo, line, next - 1)
                && (!matches!(verified, VerifiedEcho::Empty)
                    || input.confirms_empty_boundary(term, next, cursor, search_end)?)
            {
                break (line, next, verified);
            }
            if !input.seek_prompt {
                *pending = None;
                return None;
            }
            // Output can begin with the very same prompt. Only consume the
            // queued submission after its complete literal echo matches.
            input.line = next + lost;
        };
        let start_line = if input.seek_prompt {
            prompt_block_start_line(term, command_line)
        } else {
            input.start.saturating_sub(lost)
        };
        let next_row = &grid[Line(next as i32 - grid.history_size() as i32)];
        if matches!(verified, VerifiedEcho::Command(_))
            && next == cursor.line
            && cursor.column <= 2
            && next_row.line_length().0 <= 2
            && next_row.cell(oxideterm_terminal_engine::index::Column(0)).c == '>'
            && next_row.iter().nth(1).is_some_and(|cell| cell.c == ' ')
        {
            // A split "> ready" is indistinguishable from PS2 until more
            // output arrives or the user continues the line.
            input.possible_continuation = true;
            return None;
        }
        let mut input = pending.take()?;
        if let Some(following) = input.queued.pop_front() {
            let mut queued = Self::new(current.clone(), next, next, input.prompt.clone());
            queued.editor_column = input.editor_column;
            queued.echo = following;
            queued.queued = input.queued;
            queued.seek_prompt = true;
            queued.right_prompt = input.right_prompt;
            *pending = Some(queued);
        }
        let VerifiedEcho::Command(command) = verified else {
            return Some((start_line, None));
        };
        let output = TerminalCommandPosition {
            line: next,
            column: 0,
        };
        let mut mark = TerminalCommandMark {
            command_id: id(),
            command: None,
            grid: None,
            start_line,
            command_line,
            command_line_clipped: false,
            output_start: Some(output),
            output_end: None,
            end_line: None,
            is_closed: false,
            closed_by: None,
            exit_code: None,
            duration_ms: None,
            detection_source: TerminalCommandMarkDetectionSource::Heuristic,
            submitted_by: None,
            confidence: if command.is_some() {
                TerminalCommandMarkConfidence::High
            } else {
                TerminalCommandMarkConfidence::Unknown
            },
            output_confidence: TerminalCommandMarkConfidence::Unknown,
            stale: false,
            started_at,
            finished_at: None,
        };
        let mut stamp = current;
        stamp.inferred = Some(Arc::new(InferredRange {
            command,
            prompt: input.prompt,
            anchors: reflow::CommandAnchors::capture(grid, &mark),
        }));
        mark.grid = Some(stamp);
        Some((start_line, Some(mark)))
    }
}

impl TerminalCommandMark {
    pub fn retire_inferred(&mut self) {
        if let Some(range) = self.grid.as_mut().and_then(|grid| grid.inferred.as_mut()) {
            Arc::make_mut(range).prompt = Zeroizing::default();
            self.is_closed = true;
            self.end_line = Some(self.command_line);
            self.output_confidence = TerminalCommandMarkConfidence::Unknown;
        }
    }

    pub(crate) fn finish_inferred<T: EventListener>(
        &mut self,
        term: &Term<T>,
        origin: usize,
        boundary: Option<usize>,
        matches: fn(&str, &str, Option<&str>) -> bool,
    ) -> bool {
        let Some(grid) = &mut self.grid else {
            return false;
        };
        let end = if let Some(line) = boundary {
            TerminalCommandPosition { line, column: 0 }
        } else {
            let cursor = cursor_position(term);
            if cursor.column == 0
                || cursor.column > 512
                || !term.mode().contains(TermMode::SHOW_CURSOR)
            {
                return false;
            }
            let row = &term.grid()[term.grid().cursor.point.line];
            if row
                .iter()
                .skip(cursor.column)
                .take(2)
                .any(|cell| !cell.c.is_whitespace())
            {
                return false;
            }
            let point = TerminalCommandPosition {
                line: cursor.line,
                column: 0,
            };
            let prompt = Zeroizing::new(text_between_positions(term, point, cursor, None));
            // A prompt character alone can be the first byte of ordinary output.
            if cursor.column == 1 && matches!(prompt.as_str(), "$" | "#") {
                return false;
            }
            if !grid.inferred.as_ref().is_some_and(|range| {
                matches(
                    range.prompt.trim_end(),
                    &prompt,
                    range.command.as_ref().map(|c| c.as_str()),
                )
            }) {
                return false;
            }
            // A multi-line editor restores its header before the input row.
            // Never take more rows than the original prompt occupied.
            let height = self.command_line.saturating_sub(self.start_line);
            if height == 0 {
                point
            } else {
                TerminalCommandPosition {
                    line: prompt_block_start_line(term, cursor.line)
                        .max(cursor.line.saturating_sub(height)),
                    column: 0,
                }
            }
        };
        let stored_end = TerminalCommandPosition {
            line: end.line + origin,
            ..end
        };
        if !grid.covers_after_trim(term, end, origin)
            || self.output_start.is_none_or(|p| p > stored_end)
        {
            return false;
        }
        let Some(range) = &mut grid.inferred else {
            return false;
        };
        let range = Arc::make_mut(range);
        range.anchors.output_end = reflow::anchor(term.primary_grid(), end, true);
        range.prompt = Zeroizing::default();
        self.is_closed = true;
        self.closed_by = Some(TerminalCommandMarkClosedBy::NextCommand);
        self.output_end = Some(stored_end);
        self.end_line = Some(stored_end.line.saturating_sub(1).max(self.command_line));
        self.output_confidence = TerminalCommandMarkConfidence::High;
        let finished = now_millis();
        self.finished_at = Some(finished);
        self.duration_ms = Some(finished.saturating_sub(self.started_at));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recalled_command_never_copies_a_prefix_at_the_utf8_limit() {
        for (bytes, copyable) in [(4096, true), (4099, false)] {
            let mut session = crate::TerminalSession::recording_playback(
                80,
                8,
                crate::GraphicsOptions::default(),
                100,
            );
            session.feed_recording_output(b"$ ");
            let (grid, start, line, prompt) = session.try_command_boundary(true).unwrap();
            let mut input = CommandSubmission::new(grid, start, line, prompt.unwrap());
            input.observe(b"\x1b[A\r");
            let command = format!("echo {}中", "a".repeat(bytes - "echo 中".len()));
            session.feed_recording_output(format!("{command}\r\nok\r\n$ ").as_bytes());
            let (_, mark) = session
                .try_observe_command(
                    &mut Some(input),
                    None,
                    0,
                    || "recall".into(),
                    |a, b, _| a == b,
                )
                .unwrap();
            let mark = mark.unwrap();
            assert_eq!(
                mark.copyable_command(),
                copyable.then_some(command.as_str())
            );
            assert_eq!(
                session.try_command_output(&mark, None).as_deref(),
                Some("ok")
            );
        }
    }
}
