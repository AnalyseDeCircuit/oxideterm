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
        self.command_boundary(capture_prompt, |grid, start, line, prompt, _| {
            Some((grid, start, line, prompt))
        })
    }

    pub fn try_command_submission(
        &self,
        is_prompt: fn(&str) -> bool,
    ) -> Option<crate::CommandSubmission> {
        self.command_boundary(true, |grid, start, line, prompt, term| {
            let prompt = prompt.filter(|text| is_prompt(text))?;
            crate::CommandSubmission::new(grid, start, line, prompt).with_editor(term)
        })
    }

    fn command_boundary<R>(
        &self,
        capture_prompt: bool,
        read: impl Fn(
            crate::CommandGrid,
            usize,
            usize,
            Option<zeroize::Zeroizing<String>>,
            &Term<LocalEventListener>,
        ) -> Option<R>,
    ) -> Option<R> {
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
                result = read(
                    crate::CommandGrid::capture(term),
                    start,
                    cursor.line,
                    prompt,
                    term,
                );
            }))?;
        result
    }

    /// OSC 133 C without B has no command text. Verify the echo against the
    /// submitted command and return only the prompt preceding it.
    pub fn try_command_echo_prompt(
        &self,
        mark: &TerminalCommandMark,
        command: &str,
    ) -> Option<zeroize::Zeroizing<String>> {
        let end = mark.output_start?;
        let grid = mark.grid.as_ref()?;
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
                if let Some(prefix) = echo.trim_end().strip_suffix(command) {
                    let len = prefix.trim_end().len();
                    echo.truncate(len);
                    result = Some(echo);
                }
            }))?;
        result
    }

    /// Read a submission and its following prompt under the same grid lock.
    /// Only user-originated input supplies a candidate.
    pub fn try_observe_command(
        &self,
        pending: &mut Option<crate::CommandSubmission>,
        open: Option<&mut TerminalCommandMark>,
        origin: usize,
        id: fn() -> String,
        matches: fn(&str, &str, Option<&str>) -> bool,
    ) -> Option<(bool, Option<TerminalCommandMark>)> {
        let mut update = (false, None);
        let mut open = open;
        self.backend
            .try_fold_access(FoldAccess(&mut |term, _, _, _| {
                if term.mode().intersects(
                    TermMode::ALT_SCREEN | TermMode::MOUSE_MODE | TermMode::FOCUS_IN_OUT,
                ) {
                    *pending = None;
                    return;
                }
                if pending
                    .as_ref()
                    .is_some_and(crate::CommandSubmission::submitted)
                {
                    update.1 = crate::CommandSubmission::resolve(pending, term, id);
                    // A rejected echo cannot prove where the preceding output ended.
                    if pending.is_none() && update.1.is_none() {
                        if let Some(mark) = open.as_deref_mut() {
                            mark.retire_inferred();
                            update.0 = true;
                        }
                        return;
                    }
                }
                // While typeahead is unresolved, the cursor may already be
                // at a later prompt. Only a verified next echo can split it.
                if pending.is_some() && update.1.is_none() {
                    return;
                }
                if let Some(mark) = open.as_deref_mut() {
                    update.0 = mark.finish_inferred(
                        term,
                        origin,
                        update.1.as_ref().map(|m| m.start_line),
                        matches,
                    );
                }
                if pending.is_none()
                    && let Some(mark) = &mut update.1
                {
                    mark.finish_inferred(term, 0, None, matches);
                }
            }))?;
        Some(update)
    }

    pub fn try_reflow_inferred_commands(&self, marks: &mut Vec<TerminalCommandMark>) -> Option<()> {
        self.backend
            .try_fold_access(FoldAccess(&mut |term, _, _, _| {
                crate::shell_integration::reflow::reflow_inferred(term, marks);
            }))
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
