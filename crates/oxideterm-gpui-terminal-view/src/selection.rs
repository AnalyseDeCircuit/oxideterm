use std::ops::Range;

use oxideterm_terminal_emulator::{TerminalCell, TerminalRow, TerminalSnapshot};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalPoint {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalGridPoint {
    pub line: i32,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalSelection {
    pub anchor: TerminalGridPoint,
    pub head: TerminalGridPoint,
    pub mode: TerminalSelectionMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalSelectionMode {
    Caret,
    Simple,
    Block,
    Semantic,
    Lines,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalSelectionSnapshotRequest {
    pub display_offset: usize,
    pub rows: usize,
}

impl TerminalSelection {
    pub fn is_empty(self) -> bool {
        self.mode == TerminalSelectionMode::Caret
    }

    pub fn with_drag_head(
        mut self,
        head: TerminalGridPoint,
        anchor_after: &mut bool,
        head_after: bool,
        cols: usize,
    ) -> Self {
        if !matches!(
            self.mode,
            TerminalSelectionMode::Caret | TerminalSelectionMode::Simple
        ) {
            self.head = head;
            return self;
        }

        // Use boundaries for mouse input, then hand inclusive cells to the emulator
        // so it can still rotate the selection with scrollback. Keep the fixed edge
        // on the correct side of the inclusive anchor when the drag reverses.
        let width = cols.max(1) as i64;
        let boundary = |p: TerminalGridPoint, after: bool| {
            i64::from(p.line) * width + p.col as i64 + i64::from(after)
        };
        let cell_at = |index: i64| TerminalGridPoint {
            line: index.div_euclid(width) as i32,
            col: index.rem_euclid(width) as usize,
        };
        let start = boundary(self.anchor, *anchor_after);
        let end = boundary(head, head_after);
        if start == end {
            self.mode = TerminalSelectionMode::Caret;
            self.head = self.anchor;
        } else {
            let backward = end < start;
            self.anchor = cell_at(start - i64::from(backward));
            self.head = cell_at(end - i64::from(!backward));
            self.mode = TerminalSelectionMode::Simple;
            *anchor_after = backward;
        }
        self
    }

    pub fn normalized(self) -> (TerminalGridPoint, TerminalGridPoint) {
        if (self.anchor.line, self.anchor.col) <= (self.head.line, self.head.col) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn contains_viewport_cell(self, row: usize, col: usize, display_offset: usize) -> bool {
        self.columns_on_line(grid_line_for_viewport_row(row, display_offset))
            .contains(&col)
    }

    fn columns_on_line(self, line: i32) -> Range<usize> {
        let (start, end) = self.normalized();
        if self.is_empty() || line < start.line || line > end.line {
            return 0..0;
        }
        if self.mode == TerminalSelectionMode::Block {
            return start.col.min(end.col)..start.col.max(end.col).saturating_add(1);
        }
        let first = if line == start.line { start.col } else { 0 };
        let last = if line == end.line {
            end.col.saturating_add(1)
        } else {
            usize::MAX
        };
        first..last
    }

    pub(crate) fn glyph_columns_on_line(
        self,
        line: i32,
        row: &TerminalRow,
        cols: usize,
    ) -> Range<usize> {
        let range = self.columns_on_line(line);
        // A wrap spacer holds no text. Both cells of a wide glyph belong to one selection.
        let limit = cols.min(
            row.cells
                .len()
                .saturating_sub(usize::from(row.wide_wrap_padding)),
        );
        let start = range.start.min(limit);
        let end = range.end.min(limit);
        if start == end {
            return start..end;
        }
        let starts_on_spacer = start > 0 && row.cells[start - 1].wide;
        let ends_on_head = end < limit && row.cells[end - 1].wide;
        start - usize::from(starts_on_spacer)..end + usize::from(ends_on_head)
    }
}

pub fn hit_test_column(
    x_in_cells: f32,
    cols: usize,
    visual_line: Option<&oxideterm_terminal_unicode::TerminalVisualLine>,
) -> (usize, bool) {
    let col = (x_in_cells as usize).min(cols.saturating_sub(1));
    let right_half = x_in_cells >= col as f32 + 0.5;
    let Some(line) = visual_line else {
        return (col, right_half);
    };
    let run = line
        .visual_runs
        .partition_point(|run| run.visual_col + run.cells <= col);
    let rtl = line
        .visual_runs
        .get(run)
        .is_some_and(|run| run.visual_col <= col && run.rtl);
    (line.logical_col_for_visual_col(col), right_half != rtl)
}

pub fn grid_point_for_viewport_point(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalGridPoint> {
    (point.row < snapshot.rows).then_some(TerminalGridPoint {
        line: grid_line_for_viewport_row(point.row, snapshot.display_offset),
        col: point.col.min(snapshot.cols.saturating_sub(1)),
    })
}

fn grid_line_for_viewport_row(row: usize, display_offset: usize) -> i32 {
    row as i32 - display_offset as i32
}

fn snapshot_row_for_grid_line(snapshot: &TerminalSnapshot, line: i32) -> Option<usize> {
    let row = i64::from(line) + i64::try_from(snapshot.display_offset).ok()?;
    usize::try_from(row)
        .ok()
        .filter(|row| *row < snapshot.lines.len())
}

pub fn snapshot_request_for_selection(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
) -> Option<TerminalSelectionSnapshotRequest> {
    if selection.is_empty() {
        return None;
    }

    let (start, end) = selection.normalized();
    if snapshot_row_for_grid_line(snapshot, start.line).is_some()
        && snapshot_row_for_grid_line(snapshot, end.line).is_some()
    {
        return None;
    }

    let start_line = i64::from(start.line);
    let end_line = i64::from(end.line);
    let earliest_line = -i64::try_from(snapshot.scrollback_lines).ok()?;
    let latest_line = i64::try_from(snapshot.rows.saturating_sub(1)).ok()?;
    if start_line < earliest_line || end_line > latest_line {
        return None;
    }

    let display_offset = if start_line < 0 {
        usize::try_from(-start_line).ok()?
    } else {
        0
    };
    let first_line = -i64::try_from(display_offset).ok()?;
    let rows = usize::try_from(end_line - first_line + 1).ok()?;

    // Request only the rows covered by the selection instead of expanding every render snapshot
    // to the complete scrollback buffer.
    Some(TerminalSelectionSnapshotRequest {
        display_offset,
        rows,
    })
}

pub fn word_selection_at_point(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalSelection> {
    let row = snapshot.lines.get(point.row)?;
    let col = point.col.min(row.cells.len().saturating_sub(1));
    let cell = row.cells.get(col)?;
    if is_url_selection_char(cell.ch)
        && let Some(selection) = url_selection_at_point(
            snapshot,
            TerminalPoint {
                row: point.row,
                col,
            },
        )
    {
        return Some(selection);
    }
    if !is_shell_token_selection_char(cell.ch) {
        return None;
    }

    let mut start = TerminalPoint {
        row: point.row,
        col,
    };
    while let Some(previous) = previous_logical_cell(snapshot, start)
        && is_shell_token_selection_char(snapshot.lines[previous.row].cells[previous.col].ch)
    {
        start = previous;
    }

    let mut end = TerminalPoint {
        row: point.row,
        col,
    };
    while let Some(next) = next_logical_cell(snapshot, end)
        && is_shell_token_selection_char(snapshot.lines[next.row].cells[next.col].ch)
    {
        end = next;
    }

    Some(TerminalSelection {
        anchor: grid_point_for_viewport_point(snapshot, start)?,
        head: grid_point_for_viewport_point(snapshot, end)?,
        mode: TerminalSelectionMode::Semantic,
    })
}

pub fn matching_pair_selection_at_point(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalSelection> {
    let logical_cells = logical_line_cells(snapshot, point)?;
    let click_index = logical_cells
        .iter()
        .position(|(candidate, _)| *candidate == point)?;
    let mut stack = Vec::new();
    let mut quoted_by = None;
    let mut escaped = false;
    let mut best_pair = None;

    for (index, (_, ch)) in logical_cells.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if *ch == '\\' && quoted_by != Some('\'') {
            escaped = true;
            continue;
        }
        if matches!(*ch, '\'' | '"') {
            if quoted_by == Some(*ch) {
                quoted_by = None;
            } else if quoted_by.is_none() {
                quoted_by = Some(*ch);
            }
            continue;
        }
        if quoted_by.is_some() {
            continue;
        }

        if is_opening_pair(*ch) {
            stack.push((*ch, index));
            continue;
        }
        let Some(expected_opening) = matching_opening_pair(*ch) else {
            continue;
        };
        let Some((opening, opening_index)) = stack.pop() else {
            continue;
        };
        if opening != expected_opening {
            // A mismatched close makes the current nesting ambiguous.
            stack.clear();
            continue;
        }
        if opening_index <= click_index && click_index <= index {
            let pair_width = index.saturating_sub(opening_index);
            if best_pair.is_none_or(|(best_opening, best_closing): (usize, usize)| {
                pair_width < best_closing.saturating_sub(best_opening)
            }) {
                best_pair = Some((opening_index, index));
            }
        }
    }

    let (opening_index, closing_index) = best_pair?;
    let content_start = opening_index.checked_add(1)?;
    let content_end = closing_index.checked_sub(1)?;
    if content_start > content_end {
        return None;
    }

    Some(TerminalSelection {
        anchor: grid_point_for_viewport_point(snapshot, logical_cells[content_start].0)?,
        head: grid_point_for_viewport_point(snapshot, logical_cells[content_end].0)?,
        mode: TerminalSelectionMode::Semantic,
    })
}

fn logical_line_cells(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<Vec<(TerminalPoint, char)>> {
    snapshot.lines.get(point.row)?.cells.get(point.col)?;
    let mut start_row = point.row;
    while start_row > 0
        && snapshot
            .lines
            .get(start_row - 1)
            .is_some_and(|row| row.wrapped)
    {
        start_row -= 1;
    }

    let mut cells = Vec::new();
    let mut row_index = start_row;
    loop {
        let row = snapshot.lines.get(row_index)?;
        for (col, cell) in row.cells.iter().take(snapshot.cols).enumerate() {
            cells.push((
                TerminalPoint {
                    row: row_index,
                    col,
                },
                cell.ch,
            ));
        }
        if !row.wrapped || row_index + 1 >= snapshot.rows {
            break;
        }
        row_index += 1;
    }
    Some(cells)
}

fn is_opening_pair(ch: char) -> bool {
    matches!(ch, '(' | '[' | '{')
}

fn matching_opening_pair(ch: char) -> Option<char> {
    match ch {
        ')' => Some('('),
        ']' => Some('['),
        '}' => Some('{'),
        _ => None,
    }
}

fn url_selection_at_point(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalSelection> {
    let mut start = point;
    while let Some(previous) = previous_logical_cell(snapshot, start)
        && is_url_selection_char(snapshot.lines[previous.row].cells[previous.col].ch)
    {
        start = previous;
    }

    let mut end = point;
    while let Some(next) = next_logical_cell(snapshot, end)
        && is_url_selection_char(snapshot.lines[next.row].cells[next.col].ch)
    {
        end = next;
    }

    let candidate = text_for_logical_range(snapshot, start, end)?;
    if !candidate.contains("://") {
        return None;
    }

    while end != start && is_trailing_url_punctuation(snapshot.lines[end.row].cells[end.col].ch) {
        end = previous_logical_cell(snapshot, end)?;
    }

    Some(TerminalSelection {
        anchor: grid_point_for_viewport_point(snapshot, start)?,
        head: grid_point_for_viewport_point(snapshot, end)?,
        mode: TerminalSelectionMode::Semantic,
    })
}

fn text_for_logical_range(
    snapshot: &TerminalSnapshot,
    start: TerminalPoint,
    end: TerminalPoint,
) -> Option<String> {
    let mut point = start;
    let mut text = String::new();
    loop {
        text.push(snapshot.lines.get(point.row)?.cells.get(point.col)?.ch);
        if point == end {
            break;
        }
        point = next_logical_cell(snapshot, point)?;
    }
    Some(text)
}

pub fn previous_logical_cell(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalPoint> {
    if point.col > 0 {
        return Some(TerminalPoint {
            row: point.row,
            col: point.col - 1,
        });
    }

    if point.row > 0
        && snapshot
            .lines
            .get(point.row - 1)
            .is_some_and(|row| row.wrapped)
    {
        Some(TerminalPoint {
            row: point.row - 1,
            col: snapshot.cols.saturating_sub(1),
        })
    } else {
        None
    }
}

pub fn next_logical_cell(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalPoint> {
    if point.col + 1 < snapshot.cols {
        return Some(TerminalPoint {
            row: point.row,
            col: point.col + 1,
        });
    }

    snapshot
        .lines
        .get(point.row)
        .is_some_and(|row| row.wrapped && point.row + 1 < snapshot.rows)
        .then_some(TerminalPoint {
            row: point.row + 1,
            col: 0,
        })
}

pub fn line_selection_at_point(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalSelection> {
    if point.row >= snapshot.rows {
        return None;
    }
    let mut start_row = point.row;
    while start_row > 0
        && snapshot
            .lines
            .get(start_row - 1)
            .is_some_and(|row| row.wrapped)
    {
        start_row -= 1;
    }

    let mut end_row = point.row;
    while end_row + 1 < snapshot.rows && snapshot.lines.get(end_row).is_some_and(|row| row.wrapped)
    {
        end_row += 1;
    }

    let row = snapshot.lines.get(end_row)?;
    let end = row
        .cells
        .iter()
        .rposition(|cell| cell.ch != ' ')
        .unwrap_or_else(|| snapshot.cols.saturating_sub(1));

    Some(TerminalSelection {
        anchor: grid_point_for_viewport_point(
            snapshot,
            TerminalPoint {
                row: start_row,
                col: 0,
            },
        )?,
        head: grid_point_for_viewport_point(
            snapshot,
            TerminalPoint {
                row: end_row,
                col: end.min(snapshot.cols.saturating_sub(1)),
            },
        )?,
        mode: TerminalSelectionMode::Lines,
    })
}

pub fn selected_text_for_selection(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
) -> Option<String> {
    if selection.is_empty() {
        return None;
    }

    let (start, end) = selection.normalized();
    let mut text = String::new();
    for line in start.line..=end.line {
        let row_index = snapshot_row_for_grid_line(snapshot, line)?;
        let row = snapshot.lines.get(row_index)?;
        let range = selection.glyph_columns_on_line(line, row, snapshot.cols);
        let selected = text_for_cell_range(&row.cells, range);
        let block = selection.mode == TerminalSelectionMode::Block;
        let continues_without_newline = row.wrapped && !block && line < end.line;

        if block
            || continues_without_newline
            || (selection.mode == TerminalSelectionMode::Simple && line == end.line)
        {
            text.push_str(&selected);
        } else {
            text.push_str(selected.trim_end());
        }
        if line < end.line && !continues_without_newline {
            text.push('\n');
        }
    }

    if selection.mode == TerminalSelectionMode::Lines {
        text.push('\n');
    }

    Some(text)
}

pub fn selected_text_for_block_selection(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
) -> Option<String> {
    selected_text_for_selection(
        snapshot,
        TerminalSelection {
            mode: TerminalSelectionMode::Block,
            ..selection
        },
    )
}

pub fn cell_text(cell: &TerminalCell) -> String {
    let mut text = String::new();
    text.push(cell.ch);
    text.push_str(cell.zerowidth());
    text
}

fn text_for_cell_range(cells: &[TerminalCell], range: Range<usize>) -> String {
    let mut text = String::new();
    for index in range {
        if index > 0 && cells[index - 1].wide {
            // The second grid cell of a wide glyph is layout state, not text.
            continue;
        }
        text.push_str(&cell_text(&cells[index]));
    }
    text
}

fn is_shell_token_selection_char(ch: char) -> bool {
    !ch.is_whitespace()
        && !matches!(
            ch,
            '"' | '\''
                | '`'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | ','
                | ';'
                | '|'
                | '&'
        )
}

fn is_url_selection_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || matches!(
            ch,
            ':' | '/'
                | '?'
                | '#'
                | '['
                | ']'
                | '@'
                | '!'
                | '$'
                | '&'
                | '\''
                | '('
                | ')'
                | '*'
                | '+'
                | ','
                | ';'
                | '='
                | '-'
                | '.'
                | '_'
                | '~'
                | '%'
        )
}

fn is_trailing_url_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '>'
    )
}
