use oxideterm_terminal_emulator::{TerminalCell, TerminalSnapshot};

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
        self.anchor == self.head && self.mode == TerminalSelectionMode::Simple
    }

    pub fn normalized(self) -> (TerminalGridPoint, TerminalGridPoint) {
        if (self.anchor.line, self.anchor.col) <= (self.head.line, self.head.col) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn contains_viewport_cell(self, row: usize, col: usize, display_offset: usize) -> bool {
        let line = grid_line_for_viewport_row(row, display_offset);
        if self.mode == TerminalSelectionMode::Block {
            let row_start = self.anchor.line.min(self.head.line);
            let row_end = self.anchor.line.max(self.head.line);
            let col_start = self.anchor.col.min(self.head.col);
            let col_end = self.anchor.col.max(self.head.col);
            return line >= row_start && line <= row_end && col >= col_start && col <= col_end;
        }

        let (start, end) = self.normalized();
        (line, col) >= (start.line, start.col) && (line, col) <= (end.line, end.col)
    }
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
    let col = normalize_wide_spacer_col(row, point.col.min(row.cells.len().saturating_sub(1)));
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
    end.col = include_trailing_wide_spacer(&snapshot.lines[end.row], end.col);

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
        for (col, cell) in row.text_cells().take_while(|(col, _)| *col < snapshot.cols) {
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
    let mut offset = 0;
    while let Some(previous) = previous_logical_cell(snapshot, start)
        && is_url_selection_char(snapshot.lines[previous.row].cells[previous.col].ch)
    {
        start = previous;
        // The URL selection alphabet is ASCII, so each logical cell adds one byte.
        offset += 1;
    }

    let mut end = point;
    while let Some(next) = next_logical_cell(snapshot, end)
        && is_url_selection_char(snapshot.lines[next.row].cells[next.col].ch)
    {
        end = next;
    }

    let candidate = text_for_logical_range(snapshot, start, end)?;
    let (prefix, _) = candidate.split_once("://")?;
    // Map clicks on trailing prose back to the preceding URL. Only the hit
    // position moves; the scanner still decides which balanced delimiters belong.
    let offset = crate::links::trim_target(&candidate[..=offset])
        .len()
        .saturating_sub(1);
    // An assignment such as URL=https://... is part of the shell token, not the URL.
    let range = if prefix.ends_with("http") || prefix.ends_with("https") {
        crate::links::http_url_ranges(&candidate).find(|range| range.contains(&offset))?
    } else {
        let skip = prefix.rfind(['(', '[']).map_or(0, |i| i + 1);
        let url = crate::links::trim_url_end(&candidate[skip..]);
        let range = skip..skip + url.len();
        if !range.contains(&offset) {
            return None;
        }
        range
    };
    for _ in 0..range.start {
        start = next_logical_cell(snapshot, start)?;
    }
    for _ in range.end..candidate.len() {
        end = previous_logical_cell(snapshot, end)?;
    }
    end.col = include_trailing_wide_spacer(&snapshot.lines[end.row], end.col);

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

fn is_trailing_wide_spacer(row: &oxideterm_terminal_emulator::TerminalRow, col: usize) -> bool {
    col > 0 && row.cells.get(col - 1).is_some_and(|cell| cell.wide)
}

fn normalize_wide_spacer_col(row: &oxideterm_terminal_emulator::TerminalRow, col: usize) -> usize {
    if is_trailing_wide_spacer(row, col) {
        col - 1
    } else if let Some(block) = row.cells.get(col).and_then(TerminalCell::sized) {
        col.saturating_sub(usize::from(block.x))
    } else {
        col
    }
}

fn include_trailing_wide_spacer(
    row: &oxideterm_terminal_emulator::TerminalRow,
    col: usize,
) -> usize {
    let Some(cell) = row.cells.get(col) else {
        return col;
    };
    (col + cell.span() - 1).min(row.cells.len() - 1)
}

pub fn previous_logical_cell(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalPoint> {
    let mut current = point;
    loop {
        let candidate = if current.col > 0 {
            TerminalPoint {
                row: current.row,
                col: current.col - 1,
            }
        } else if current.row > 0
            && let Some(prev_row) = snapshot.lines.get(current.row - 1)
            && prev_row.wrapped
            && !prev_row.cells.is_empty()
        {
            TerminalPoint {
                row: current.row - 1,
                col: prev_row.cells.len().min(snapshot.cols).saturating_sub(1),
            }
        } else {
            return None;
        };

        let row = snapshot.lines.get(candidate.row)?;
        let col = normalize_wide_spacer_col(row, candidate.col);
        let cell = row.cells.get(col)?;
        if cell.is_padding() {
            current = TerminalPoint {
                row: candidate.row,
                col,
            };
            continue;
        }
        return Some(TerminalPoint {
            row: candidate.row,
            col,
        });
    }
}

pub fn next_logical_cell(
    snapshot: &TerminalSnapshot,
    point: TerminalPoint,
) -> Option<TerminalPoint> {
    let mut current = point;
    loop {
        let row = snapshot.lines.get(current.row)?;
        let row_cols = row.cells.len().min(snapshot.cols);
        let col = include_trailing_wide_spacer(row, normalize_wide_spacer_col(row, current.col));
        let next = if col + 1 < row_cols {
            TerminalPoint {
                row: current.row,
                col: col + 1,
            }
        } else if row.wrapped
            && current.row + 1 < snapshot.rows
            && snapshot
                .lines
                .get(current.row + 1)
                .is_some_and(|next_row| !next_row.cells.is_empty())
        {
            TerminalPoint {
                row: current.row + 1,
                col: 0,
            }
        } else {
            return None;
        };

        if snapshot
            .lines
            .get(next.row)
            .and_then(|next_row| next_row.cells.get(next.col))
            .is_some_and(TerminalCell::is_padding)
        {
            current = next;
            continue;
        }
        return Some(next);
    }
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
        .map(|col| include_trailing_wide_spacer(row, col))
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

    if selection.mode == TerminalSelectionMode::Block {
        return selected_text_for_block_selection(snapshot, selection);
    }

    let (start, end) = selection.normalized();
    let mut text = String::new();
    for line in start.line..=end.line {
        let row_index = snapshot_row_for_grid_line(snapshot, line)?;
        let row = snapshot.lines.get(row_index)?;
        let line_start = if line == start.line { start.col } else { 0 };
        let line_end = if line == end.line {
            (end.col + 1).min(snapshot.cols)
        } else {
            snapshot.cols
        };
        let selected = text_for_cell_range(&row.cells, line_start, line_end);
        let continues_without_newline = row.wrapped && line < end.line && line_end >= snapshot.cols;

        if continues_without_newline {
            text.push_str(&selected);
        } else {
            text.push_str(selected.trim_end());
            if line < end.line {
                text.push('\n');
            }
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
    let row_start = selection.anchor.line.min(selection.head.line);
    let row_end = selection.anchor.line.max(selection.head.line);
    let col_start = selection.anchor.col.min(selection.head.col);
    let col_end = (selection.anchor.col.max(selection.head.col) + 1).min(snapshot.cols);
    let mut text = String::new();

    for line in row_start..=row_end {
        let row_index = snapshot_row_for_grid_line(snapshot, line)?;
        let row = snapshot.lines.get(row_index)?;
        let selected = text_for_cell_range(&row.cells, col_start, col_end);
        text.push_str(selected.trim_end());
        if line < row_end {
            text.push('\n');
        }
    }

    Some(text)
}

pub fn cell_text(cell: &TerminalCell) -> String {
    let mut text = String::new();
    text.push(cell.ch);
    text.push_str(cell.zerowidth());
    text
}

fn text_for_cell_range(cells: &[TerminalCell], start: usize, end: usize) -> String {
    let mut text = String::new();
    for index in start..end.min(cells.len()) {
        if (index > 0 && cells[index - 1].wide) || cells[index].is_padding() {
            // Trailing and row-end leading wide spacers are layout state, not text.
            continue;
        }
        text.push(cells[index].ch);
        text.push_str(cells[index].zerowidth());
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
