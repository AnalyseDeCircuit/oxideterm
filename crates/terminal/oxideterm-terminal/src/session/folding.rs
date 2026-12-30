use super::*;
use std::ops::Range;

// Only the session facade can construct a visitor. Transports supply their
// own locking policy, never a reference that can escape the guard.
type Visit<'a> = dyn FnMut(&mut Term<LocalEventListener>, TerminalSize, &TerminalGraphicsState, &TerminalPalette)
    + 'a;
pub struct FoldAccess<'a>(&'a mut Visit<'a>);

impl FoldAccess<'_> {
    pub(crate) fn visit(
        self,
        term: &mut Term<LocalEventListener>,
        size: TerminalSize,
        graphics: &TerminalGraphicsState,
        palette: &TerminalPalette,
    ) {
        (self.0)(term, size, graphics, palette);
    }

    pub(super) fn stream(
        self,
        grid: &FairMutex<Term<LocalEventListener>>,
        resize: &TerminalResize,
        graphics: &TerminalGraphicsState,
        palette: &TerminalPalette,
    ) -> Option<()> {
        let mut term = grid.try_lock_unfair()?;
        self.visit(
            &mut term,
            TerminalSize {
                cols: resize.cols,
                rows: resize.rows,
                cell_width: resize.cell_width,
                cell_height: resize.cell_height,
            },
            graphics,
            palette,
        );
        Some(())
    }
}

impl TerminalSession {
    /// Observe only the submission row and nearby prompt, without consuming damage.
    pub fn try_command_boundary(
        &self,
        capture_prompt: bool,
    ) -> Option<(
        crate::CommandGrid,
        usize,
        usize,
        Option<zeroize::Zeroizing<String>>,
    )> {
        let mut result = None;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, _, _, _| {
                if term
                    .mode()
                    .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
                {
                    return;
                }
                let cursor = crate::shell_integration::cursor_position(term);
                let start = crate::shell_integration::prompt_block_start_line(term, cursor.line);
                let prompt = capture_prompt.then(|| {
                    use oxideterm_terminal_engine::screen::cell::Flags;
                    let grid = term.grid();
                    let row = &grid[grid.cursor.point.line];
                    let mut text = zeroize::Zeroizing::new(String::new());
                    for cell in row.iter().take(cursor.column) {
                        if cell.flags.intersects(
                            Flags::WIDE_CHAR_SPACER
                                | Flags::LEADING_WIDE_CHAR_SPACER
                                | Flags::MULTI_SPACER,
                        ) {
                            continue;
                        }
                        text.push(if cell.c == '\0' { ' ' } else { cell.c });
                        text.extend(cell.zerowidth().into_iter().flatten().copied());
                    }
                    if row
                        .iter()
                        .skip(cursor.column)
                        .take(2)
                        .any(|cell| !cell.c.is_whitespace() && cell.c != '\0')
                    {
                        text.clear();
                    }
                    text
                });
                result = Some((
                    crate::CommandGrid::capture(term),
                    start,
                    cursor.line,
                    prompt,
                ));
            }))?;
        result
    }

    /// A redraw can change the clear stamp without erasing the submission.
    pub fn submission_grid_covers(
        &self,
        submitted: &crate::CommandGrid,
        mark: &TerminalCommandMark,
    ) -> bool {
        let (Some(grid), Some(end)) = (&mark.grid, mark.output_start) else {
            return false;
        };
        let mut retained = false;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, _, _, _| {
                retained = grid.covers(term, end) && submitted.covers(term, end);
            }))
            .is_some()
            && retained
    }

    /// OSC 133 C without B has no command text. Verify the echo against the
    /// submitted command and return only the prompt preceding it.
    pub fn try_command_echo_prompt(
        &self,
        mark: &TerminalCommandMark,
        command: &str,
    ) -> Option<zeroize::Zeroizing<String>> {
        self.try_command_echo_with_right_prompt(mark, command, |_| false)
    }

    pub fn try_command_echo_with_right_prompt(
        &self,
        mark: &TerminalCommandMark,
        command: &str,
        is_right_prompt: impl Fn(&str) -> bool,
    ) -> Option<zeroize::Zeroizing<String>> {
        let end = mark.output_start?;
        let grid = mark.grid.as_ref()?;
        if grid.reported_command && mark.command.as_deref().map(str::trim) != Some(command) {
            return None;
        }
        let mut result = None;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, _, _, _| {
                if term
                    .mode()
                    .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
                    || end.line > term.total_lines()
                    || end.column > term.columns()
                    || !grid.covers(term, end)
                    || end.line.saturating_sub(mark.command_line) > command.len() + 1
                {
                    return;
                }
                let start = crate::TerminalCommandPosition {
                    line: mark.command_line,
                    column: 0,
                };
                let mut echo = zeroize::Zeroizing::new(
                    crate::shell_integration::text_between_positions(term, start, end, None),
                );
                let prefix_len = if let Some(prefix) = echo.trim_end().strip_suffix(command) {
                    Some(prefix.trim_end().len())
                } else {
                    strip_right_aligned_prompt_suffix(&echo, term, end, &is_right_prompt)
                        .and_then(|trimmed| trimmed.strip_suffix(command))
                        .map(|prefix| prefix.trim_end().len())
                };
                if let Some(len) = prefix_len {
                    echo.truncate(len);
                    result = Some(echo);
                }
            }))?;
        result
    }

    pub fn try_command_output(
        &self,
        mark: &TerminalCommandMark,
        prefix: Option<&str>,
    ) -> Option<String> {
        let mut result = None;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, _, _, _| {
                if mark.grid.is_some() {
                    result = super::command_output_from_grid(term, mark, prefix);
                }
            }))?;
        result
    }

    pub fn try_fold_gaps(
        &self,
        previous: &TerminalSnapshot,
        gaps: &[Range<usize>],
    ) -> Option<TerminalSnapshot> {
        let mut result = None;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, size, graphics, palette| {
                result = oxideterm_terminal_emulator::convert::snapshot_fold_gaps(
                    term, size, graphics, palette, previous, gaps,
                );
            }))?;
        result
    }

    /// Move the anchor and sample selection and mode without a second lock.
    pub fn try_fold_scroll(
        &self,
        previous: &TerminalSnapshot,
        offset: usize,
        clear: bool,
    ) -> Option<(
        TerminalSnapshot,
        Option<crate::TerminalSelectionRange>,
        TermMode,
    )> {
        let mut result = None;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, size, graphics, palette| {
                if term
                    .mode()
                    .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
                {
                    return;
                }
                if clear {
                    crate::selection::set_term_selection(term, None);
                }
                let delta = offset.min(term.grid().history_size()) as i32
                    - term.grid().display_offset() as i32;
                let snapshot = if delta == 0 {
                    incremental_snapshot_from_term(term, size, graphics, palette, previous)
                } else {
                    scroll_snapshot_from_term(term, size, graphics, palette, delta, previous)
                };
                result = Some((
                    snapshot,
                    crate::selection::term_selection(term),
                    *term.mode(),
                ));
            }))?;
        result
    }

    pub fn try_extract_visible_selection(
        &self,
        previous: &TerminalSnapshot,
        request: GridTextExtractRequest,
        hidden: &[Range<i32>],
    ) -> Option<GridTextExtractResult> {
        let mut result = None;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, _, _, _| {
                if oxideterm_terminal_emulator::convert::same_grid_history(term, previous) {
                    result = Some(oxideterm_terminal_emulator::extract_visible_grid_text(
                        term, request, hidden,
                    ));
                }
            }))?;
        result
    }
}

fn strip_right_aligned_prompt_suffix<'a>(
    echo: &'a str,
    term: &Term<LocalEventListener>,
    end: crate::TerminalCommandPosition,
    is_right_prompt: &impl Fn(&str) -> bool,
) -> Option<&'a str> {
    use oxideterm_terminal_engine::grid::Dimensions;
    use oxideterm_terminal_engine::index::Line;
    let trimmed = echo.trim_end();
    if trimmed.is_empty() || term.columns() < 4 {
        return None;
    }
    let scrollback = term.total_lines().saturating_sub(term.screen_lines());
    let last_line = end
        .line
        .saturating_sub(usize::from(end.column == 0))
        .min(term.total_lines().saturating_sub(1));
    let row = &term.grid()[Line(last_line as i32 - scrollback as i32)];
    // Right prompts (fish_right_prompt / RPROMPT) sit flush against the right edge
    // (or one column shy to avoid auto-wrap), separated from command text by >= 2 spaces.
    let last_occupied_col = row
        .iter()
        .enumerate()
        .take(term.columns())
        .rev()
        .find(|(_, cell)| cell.c != '\0' && !cell.c.is_whitespace())
        .map(|(col, _)| col)?;
    if last_occupied_col + 1 < term.columns().saturating_sub(1) {
        return None;
    }
    let line_start = trimmed.rfind('\n').map_or(0, |idx| idx + 1);
    let bytes = &trimmed.as_bytes()[line_start..];
    let mut i = bytes.len();
    while i > 0 {
        if bytes[i - 1] == b' ' {
            let gap_end = i;
            while i > 0 && bytes[i - 1] == b' ' {
                i -= 1;
            }
            if gap_end - i >= 2 && is_right_prompt(&trimmed[line_start + gap_end..]) {
                return Some(trimmed[..line_start + i].trim_end());
            }
        } else {
            i -= 1;
        }
    }
    None
}
