use crate::{
    ansi::{self, Handler},
    event::EventListener,
    grid::{Dimensions, Row},
    index::{Column, Line, Point},
    screen::{Term, TermMode, cell::Flags},
};
struct KeptCursorLine {
    rows: Vec<Row<crate::screen::cell::Cell>>,
    cursor_row: i32,
    cursor_column: usize,
    input_needs_wrap: bool,
}

/// Copy the logical line under the cursor, which is the shell prompt when the shell is idle.
/// Full-screen programs repaint their own screen, so nothing is kept on the alternate screen.
fn kept_cursor_line<T: EventListener>(term: &mut Term<T>) -> Option<KeptCursorLine> {
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return None;
    }
    let grid = term.grid();
    let cursor = grid.cursor.point;
    let last_column = Column(grid.columns() - 1);
    let wraps = |line: i32| {
        grid[Line(line)]
            .cell(last_column)
            .flags
            .contains(Flags::WRAPLINE)
    };
    let mut start = cursor.line.0;
    while start > grid.topmost_line().0 && wraps(start - 1) {
        start -= 1;
    }
    let mut end = cursor.line.0;
    while end + 1 < grid.screen_lines() as i32 && wraps(end) {
        end += 1;
    }
    let mut rows: Vec<_> = (start..=end).map(|line| grid[Line(line)].clone()).collect();
    if rows
        .iter()
        .all(|row| row.into_iter().all(|cell| cell.c == ' '))
    {
        return None;
    }
    // Shell anchors follow the identity of the logical head. Leave the copy
    // for ED to erase, unless the visible and writable DEC pages differ.
    let head = grid[Line(start)].identity();
    let input_needs_wrap = grid.cursor.input_needs_wrap;
    let writable = term.grid_mut();
    if Line(start) >= writable.topmost_line() && writable[Line(start)].identity() == head {
        std::mem::swap(&mut rows[0], &mut writable[Line(start)]);
    }
    Some(KeptCursorLine {
        rows,
        cursor_row: cursor.line.0 - start,
        cursor_column: cursor.column.0,
        input_needs_wrap,
    })
}

pub fn clear_terminal_buffer<T: EventListener>(term: &mut Term<T>) {
    // Clear host-owned emulator state without sending control bytes to the process or device.
    // New output must continue from the kept prompt, or from the cleared origin without one.
    let kept = kept_cursor_line(term);
    term.host_clear_generation = term.host_clear_generation.wrapping_add(1);
    let peer_clears = term.saved_history_clears;
    Handler::clear_screen(term, ansi::ClearMode::All);
    Handler::clear_screen(term, ansi::ClearMode::Saved);
    term.saved_history_clears = peer_clears;
    // Host clear also releases the display's pixel store, unlike peer ED.
    term.discard_graphics();
    let grid = term.grid_mut();
    // Host-side placement uses absolute coordinates even when the process enabled DECOM.
    grid.cursor.point = Point::default();
    grid.cursor.input_needs_wrap = false;
    let Some(kept) = kept else {
        return;
    };

    // Only the retained input may occupy history when it cannot fit in the viewport.
    let screen_lines = grid.screen_lines();
    let history_rows = kept.rows.len().saturating_sub(screen_lines);
    if history_rows > 0 {
        grid.scroll_up(&(Line(0)..Line(screen_lines as i32)), history_rows);
    }
    for (line, row) in kept.rows.into_iter().enumerate() {
        grid[Line(line as i32 - history_rows as i32)] = row;
    }
    grid.cursor.point = Point::new(
        Line(kept.cursor_row - history_rows as i32),
        Column(kept.cursor_column),
    );
    grid.cursor.input_needs_wrap = kept.input_needs_wrap;
}
