use alacritty_terminal::{
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Term, TermDamage, cell::Flags},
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
/// selection; only a real text change, or a damaged row the published frame
/// cannot verify, clears it. This diverges from VTE, whose baseline is the
/// PRIMARY copy taken at mouse-up rather than each published frame, so VTE
/// can drop a selection whose change was already shown through a frame
/// published here without consuming damage.
///
/// Damage is only a candidate gate: repaint marks that rewrite no text are
/// routine (`damage()` cursor bookkeeping, the upstream backspace cursor
/// move, identical redraws), and full-snapshot UI paths can leave damage
/// pending across a published frame, so entries may even predate the
/// selection. Every candidate is therefore verified against the last
/// published snapshot before the selection is dropped.
///
/// Only `TermDamage::Partial` is inspected. In batches that scrolled, a
/// write's destination is ambiguous (the grid may have rotated rows before
/// and after the write), while `Selection::rotate` already kept the
/// selection glued to its text; `ScrollUp` and `Full` are therefore left to
/// the existing grid-side lifetime rules.
///
/// The comparison is bounded by the damaged cells inside the selection's
/// columns and never by the selection size, so a whole-scrollback selection
/// costs no more than a one-word one.
pub fn prune_term_selection_on_damage<T>(term: &mut Term<T>, previous: &TerminalSnapshot) {
    let Some(range) = term.selection.as_ref().and_then(|selection| selection.to_range(term))
    else {
        return;
    };
    let display_offset = term.grid().display_offset();

    // Collect entries that land inside the selection while the damage state
    // holds its borrow; the grid is read for verification afterwards.
    let mut candidates = Vec::new();
    if let TermDamage::Partial(mut entries) = term.damage() {
        for entry in &mut entries {
            // Damage rows are snapshot rows at the current display offset; map
            // them back to the grid lines the selection lives in.
            let line = entry.line as i32 - display_offset as i32;
            let start_line = range.start.line.0;
            let end_line = range.end.line.0;
            if line < start_line || line > end_line {
                continue;
            }
            let (col_start, col_end) = if range.is_block {
                (range.start.column.0, range.end.column.0)
            } else if line == start_line && line == end_line {
                (range.start.column.0, range.end.column.0)
            } else if line == start_line {
                (range.start.column.0, usize::MAX)
            } else if line == end_line {
                (0, range.end.column.0)
            } else {
                (0, usize::MAX)
            };
            let left = entry.left.max(col_start);
            let right = entry.right.min(col_end);
            if left <= right {
                candidates.push((line, left, right));
            }
        }
    }
    let overwritten = candidates
        .into_iter()
        .any(|(line, left, right)| {
            damaged_selection_text_changed(term, previous, line, left, right)
        });
    if overwritten {
        term.selection = None;
    }
}

/// Compares the text of the damaged cells that fall inside the selection with
/// the last published snapshot. Unverifiable rows count as changed so pruning
/// stays total.
fn damaged_selection_text_changed<T>(
    term: &Term<T>,
    previous: &TerminalSnapshot,
    line: i32,
    left: usize,
    right: usize,
) -> bool {
    let row = i64::from(line) + i64::try_from(previous.display_offset).unwrap_or(i64::MAX);
    let Some(row) = usize::try_from(row).ok().filter(|row| *row < previous.lines.len()) else {
        return true;
    };
    let previous_cells = &previous.lines[row].cells;
    let grid_row = &term.grid()[Line(line)];
    for col in left..=right {
        let Some(current) = grid_row.iter().nth(col) else {
            return true;
        };
        // A wide glyph's trailing spacer is layout state on both sides; the
        // leading cell carries the text and reports changes on its own.
        if current.flags().contains(Flags::WIDE_CHAR_SPACER)
            || (col > 0 && previous_cells.get(col - 1).is_some_and(|cell| cell.wide))
        {
            continue;
        }
        let previous_cell = previous_cells.get(col);
        let previous_ch = previous_cell.map_or(' ', |cell| cell.ch);
        let previous_zerowidth = previous_cell.map_or("", |cell| cell.zerowidth());
        if current.c != previous_ch
            || !previous_zerowidth
                .chars()
                .eq(current.zerowidth().unwrap_or(&[]).iter().copied())
        {
            return true;
        }
    }
    false
}
