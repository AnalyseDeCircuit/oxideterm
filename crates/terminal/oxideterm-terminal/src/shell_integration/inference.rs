use super::*;
use oxideterm_terminal_engine::screen::cell::LineLength;
use std::sync::Arc;

// Capture the empty editor, never the keystrokes. Only a later visible echo
// on this exact grid can become copyable text.
pub struct CommandSubmission {
    grid: CommandGrid,
    start: usize,
    line: usize,
    prompt: Zeroizing<String>,
    submitted: Option<u64>,
    typed_bytes: Option<usize>,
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
            submitted: None,
            typed_bytes: Some(0),
        }
    }

    // A plain insertion has a predictable echo length. After editing,
    // completion or history recall only the line editor knows the text.
    pub fn observe(&mut self, bytes: &[u8]) {
        if self.submitted() {
            return;
        }
        let len = bytes
            .iter()
            .position(|c| matches!(c, b'\r' | b'\n'))
            .unwrap_or(bytes.len());
        if bytes[..len].iter().any(u8::is_ascii_control) || bytes[..len].ends_with(b" ") {
            self.typed_bytes = None;
        } else if let Some(count) = &mut self.typed_bytes {
            *count = count.saturating_add(len);
        }
        if len < bytes.len() {
            self.submitted = Some(now_millis());
        }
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
        self.submitted.is_some()
    }

    pub(crate) fn resolve<T: EventListener>(
        pending: &mut Option<Self>,
        term: &Term<T>,
        id: impl FnOnce() -> String,
    ) -> Option<TerminalCommandMark> {
        let input = pending.as_ref()?;
        let started_at = input.submitted?;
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
        let start_line = input.start.saturating_sub(lost);
        let command_line = input.line - lost;
        let cursor = cursor_position(term);
        let grid = term.primary_grid();
        let mut next = command_line;
        // A delayed echo (including a recalled or tab-completed line) is
        // authoritative only after the line editor has advanced past it.
        loop {
            if next >= cursor.line {
                return None;
            }
            let row = Line(next as i32 - grid.history_size() as i32);
            next += 1;
            if !reflow::wraps(grid, row) {
                break;
            }
        }
        let input = pending.take()?;
        let next_row = &grid[Line(next as i32 - grid.history_size() as i32)];
        // A secondary prompt does not confirm execution of the first line.
        if next_row.cell(oxideterm_terminal_engine::index::Column(0)).c == '>'
            && next_row.iter().nth(1).is_some_and(|cell| cell.c == ' ')
        {
            return None;
        }
        let output = TerminalCommandPosition {
            line: next,
            column: 0,
        };
        let limit = MAX_COMMAND_TEXT_LENGTH + input.prompt.len();
        // Exclude terminal padding before applying the byte limit.
        let last = next - 1;
        let row = &grid[Line(last as i32 - grid.history_size() as i32)];
        let echo = Zeroizing::new(text_between_excluding(
            term,
            TerminalCommandPosition {
                line: command_line,
                column: 0,
            },
            TerminalCommandPosition {
                line: last,
                column: row.line_length().0,
            },
            MAX_COMMAND_TEXT_LENGTH,
            // Keep one complete UTF-8 scalar beyond the copy limit.
            limit + 4,
            &[],
            None,
        ));
        let text = echo.strip_prefix(input.prompt.as_str())?;
        if text.is_empty()
            || text.starts_with(char::is_whitespace)
            || text.chars().any(char::is_control)
            || text.ends_with('\\')
            || (text.len() <= MAX_COMMAND_TEXT_LENGTH
                && input.typed_bytes.is_some_and(|len| len != text.len()))
        {
            return None;
        }
        let command =
            (text.len() <= MAX_COMMAND_TEXT_LENGTH).then(|| Zeroizing::new(text.to_owned()));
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
        Some(mark)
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
        matches: fn(&str, &str) -> bool,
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
            if !grid
                .inferred
                .as_ref()
                .is_some_and(|range| matches(range.prompt.trim_end(), &prompt))
            {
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
                .try_observe_command(&mut Some(input), None, 0, || "recall".into(), |a, b| a == b)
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
