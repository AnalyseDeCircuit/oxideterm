use oxideterm_terminal_engine::{
    index::{Column, Line, Point, Side},
    screen::{LineDamageBounds, Term, TermDamage, cell::Flags},
    selection::{Selection, SelectionRange, SelectionType},
};

use crate::TerminalSnapshot;

/// Inclusive grid coordinates shared by selection painting and clipboard reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSelectionRange {
    pub start_line: i32,
    pub start_col: usize,
    pub end_line: i32,
    pub end_col: usize,
    pub is_block: bool,
}

pub fn set_term_selection<T>(term: &mut Term<T>, range: Option<TerminalSelectionRange>) {
    term.selection = range.map(|range| {
        // The UI already expands word and line selections. Keep those exact
        // cells while delegating scroll, erase, and resize tracking to the grid.
        let kind = if range.is_block {
            SelectionType::Block
        } else {
            SelectionType::Simple
        };
        let mut selection = Selection::new(
            kind,
            Point::new(Line(range.start_line), Column(range.start_col)),
            Side::Left,
        );
        selection.update(
            Point::new(Line(range.end_line), Column(range.end_col)),
            Side::Right,
        );
        selection
    });
}

pub fn term_selection<T>(term: &Term<T>) -> Option<TerminalSelectionRange> {
    let range = term.selection.as_ref()?.to_range(term)?;
    Some(TerminalSelectionRange {
        start_line: range.start.line.0,
        start_col: range.start.column.0,
        end_line: range.end.line.0,
        end_col: range.end.column.0,
        is_block: range.is_block,
    })
}

/// Drops the selection when processed output overwrote the text inside it.
///
/// Contract: the highlight lives on text identity against the last published
/// frame. Style-only rewrites and redraws of identical text keep the
/// selection; only a real text change, or damage a published frame cannot
/// verify, clears it. This diverges from VTE, whose baseline is the PRIMARY
/// copy taken at mouse-up rather than each published frame, so VTE can drop
/// a selection whose change was already shown through a frame published here
/// without consuming damage.
///
/// Damage is only a candidate gate: repaint marks that rewrite no text are
/// routine (`damage()` cursor bookkeeping, the upstream backspace cursor
/// move, identical redraws), and full-snapshot UI paths can leave damage
/// pending across a published frame, so entries may even predate the
/// selection. Candidates landing on rows the published frame shows are
/// verified cell-by-cell before the selection is dropped.
///
/// `Partial` batches are verified per candidate entry. `ScrollUp` batches
/// (only full-screen scrolls accumulate there; region scrolls report
/// `Full`) shift every grid row up by `lines` while `Selection::rotate`
/// keeps the selection glued to its text, so the selection survives iff
/// each of its rows still matches the published frame shifted by `lines`.
/// `Full` batches cannot distinguish overwrite from scroll or repaint and
/// stay with the existing grid-side lifetime rules; insert mode reports
/// `Full` on every batch, so overwrites under IRM keep the highlight.
///
/// The comparison is bounded by the damaged cells inside the selection's
/// columns (or by the viewport for scroll batches) and never by the
/// selection size, so a whole-scrollback selection costs no more than a
/// one-word one.
pub fn prune_term_selection_on_damage<T>(term: &mut Term<T>, previous: &TerminalSnapshot) {
    if term.selection.is_some()
        && term.inspect_damage(|term, damage| selection_overwritten(term, previous, damage))
    {
        term.selection = None;
    }
}

pub(crate) fn selection_overwritten<T>(
    term: &Term<T>,
    previous: &TerminalSnapshot,
    damage: TermDamage<'_>,
) -> bool {
    let Some(range) = term
        .selection
        .as_ref()
        .and_then(|selection| selection.to_range(term))
    else {
        return false;
    };
    let display_offset = term.grid().display_offset();
    let cursor = term.grid().cursor.point;
    let previous_cursor = previous_cursor_point(previous);

    match damage {
        TermDamage::Partial(mut entries) => {
            for entry in &mut entries {
                // Damage rows are snapshot rows at the current display
                // offset; live rows below a scrolled viewport stay
                // reportable. Map them back to the grid lines the
                // selection lives in.
                let line = entry.line as i32 - display_offset as i32;
                let Some((col_start, col_end)) = selection_columns_on_line(&range, line) else {
                    continue;
                };
                let left = entry.left.max(col_start);
                let right = entry.right.min(col_end);
                if left > right {
                    continue;
                }
                match previous_row_for_line(previous, line) {
                    Some(previous_row) => {
                        if DamagedRow::new(&range, line, left, right, previous_row)
                            .text_changed_from(term, previous)
                        {
                            return true;
                        }
                    }
                    None if !is_cursor_repaint(entry, line, cursor, previous_cursor) => {
                        // The published frame never showed this row, so text
                        // identity cannot be checked; trust the write, but
                        // keep pure cursor repaints from erasing selections
                        // near an off-screen prompt.
                        return true;
                    }
                    None => {}
                }
            }
        }
        TermDamage::ScrollUp {
            lines: scrolled, ..
        } => {
            // Content moved up by `scrolled` rows, so the text now at line L
            // was published at line L + scrolled; rows that frame never
            // showed stay outside the scan bounds.
            let frame_rows = previous.lines.len() as i32;
            let scrolled = i32::try_from(scrolled).unwrap_or(frame_rows);
            let offset = previous.display_offset as i32;
            let low = range.start.line.0.max(-scrolled - offset);
            let high = range.end.line.0.min(frame_rows - scrolled - offset - 1);
            for line in low..=high {
                let Some(previous_row) = previous_row_for_line(previous, line + scrolled) else {
                    continue;
                };
                let (left, right) =
                    selection_columns_on_line(&range, line).unwrap_or((0, usize::MAX));
                if DamagedRow::new(&range, line, left, right, previous_row)
                    .text_changed_from(term, previous)
                {
                    return true;
                }
            }
        }
        // Full damage cannot tell overwrites from scrolls, repaints, or mode
        // switches; the grid-side lifetime rules stay authoritative there.
        TermDamage::Full => {}
    }

    false
}

/// A damaged row inside the selection, resolved against the published frame.
struct DamagedRow {
    line: i32,
    left: usize,
    right: usize,
    previous_row: usize,
    /// Interior lines of a non-block selection span the full width, so their
    /// wrap flag is part of the copied-text identity.
    compare_wrap: bool,
}

impl DamagedRow {
    fn new(
        range: &SelectionRange,
        line: i32,
        left: usize,
        right: usize,
        previous_row: usize,
    ) -> Self {
        Self {
            line,
            left,
            right,
            previous_row,
            compare_wrap: !range.is_block && line < range.end.line.0,
        }
    }

    /// Text identity of the damaged span against the published row.
    /// Comparison is text-only (character plus zero-width marks): style
    /// writes repaint without invalidating identity.
    fn text_changed_from<T>(&self, term: &Term<T>, previous: &TerminalSnapshot) -> bool {
        let cells = &term.grid()[Line(self.line)];
        // Damage bounds are inclusive and erase helpers report one past the
        // last column; everything beyond the row reads as blank.
        let right = self.right.min(cells.len().saturating_sub(1));
        let previous_row = &previous.lines[self.previous_row];
        if self.compare_wrap
            && cells
                .iter()
                .any(|cell| cell.flags().contains(Flags::WRAPLINE))
                != previous_row.wrapped
        {
            return true;
        }
        for (col, cell) in cells.iter().enumerate().take(right + 1).skip(self.left) {
            let previous_cell = previous_row.cells.get(col);
            let old_block = previous_cell.and_then(|c| c.sized());
            if let Some(block) = cell.sized() {
                if !old_block.is_some_and(|old| {
                    (old.x, old.y, old.cols, old.scale)
                        == (block.x, block.y, block.cols, block.scale)
                        && (std::sync::Arc::ptr_eq(&old.text, &block.text)
                            || old.text == block.text)
                }) {
                    return true;
                }
                continue;
            }
            if old_block.is_some_and(|old| old.raster.is_none()) {
                return true;
            }
            // Wide-glyph spacers are layout state; only treat them as unchanged when the
            // previous snapshot cell at this column was already a layout spacer.
            if cell.flags().intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER,
            ) {
                let was_trailing_spacer = col > 0
                    && previous_row
                        .cells
                        .get(col - 1)
                        .is_some_and(|cell| cell.wide);
                let was_leading_spacer =
                    previous_cell.is_some_and(|cell| cell.style_origin.leading_wide_spacer());
                if !was_trailing_spacer && !was_leading_spacer {
                    return true;
                }
                continue;
            }
            let previous_ch = previous_cell.map_or(' ', |cell| cell.ch);
            let previous_zerowidth = previous_cell.map_or("", |cell| cell.zerowidth());
            if cell.c != previous_ch
                || !previous_zerowidth
                    .chars()
                    .eq(cell.zerowidth().unwrap_or(&[]).iter().copied())
            {
                return true;
            }
        }
        false
    }
}

/// Selection column bounds on a grid line: `None` outside the span. Interior
/// lines of non-block selections are selected across all columns; block
/// selections keep their column bounds on every line.
fn selection_columns_on_line(range: &SelectionRange, line: i32) -> Option<(usize, usize)> {
    if line < range.start.line.0 || line > range.end.line.0 {
        return None;
    }
    Some(if range.is_block {
        (range.start.column.0, range.end.column.0)
    } else {
        // First and last lines keep their endpoint columns; everything
        // between is selected in full.
        let left = (line == range.start.line.0)
            .then_some(range.start.column.0)
            .unwrap_or(0);
        let right = (line == range.end.line.0)
            .then_some(range.end.column.0)
            .unwrap_or(usize::MAX);
        (left, right)
    })
}

/// The published frame's row for a grid line, if that frame showed it.
fn previous_row_for_line(previous: &TerminalSnapshot, line: i32) -> Option<usize> {
    let row = i64::from(line) + i64::try_from(previous.display_offset).ok()?;
    usize::try_from(row)
        .ok()
        .filter(|row| *row < previous.lines.len())
}

/// Reconstructs the cursor position the published frame was built with;
/// `cursor_row` encodes the live line plus the frame's display offset.
fn previous_cursor_point(previous: &TerminalSnapshot) -> Option<Point> {
    if previous.cursor_row >= previous.lines.len() + previous.display_offset {
        return None;
    }
    let line = previous.cursor_row.checked_sub(previous.display_offset)?;
    Some(Point::new(
        Line(i32::try_from(line).ok()?),
        Column(previous.cursor_col),
    ))
}

/// Whether a damage entry on a row the published frame cannot verify is only
/// the repaint mark a cursor move leaves behind: the single cell it left, the
/// single cell it arrived at, or both merged into one two-column bound.
fn is_cursor_repaint(
    entry: LineDamageBounds,
    line: i32,
    cursor: Point,
    previous_cursor: Option<Point>,
) -> bool {
    let current = (cursor.line.0, cursor.column.0);
    let previous = previous_cursor.map(|point| (point.line.0, point.column.0));
    if entry.left == entry.right {
        return (line, entry.left) == current || Some((line, entry.left)) == previous;
    }
    previous.is_some_and(|previous| {
        previous.0 == current.0
            && current.0 == line
            && (entry.left, entry.right) == (previous.1.min(current.1), previous.1.max(current.1))
    })
}
