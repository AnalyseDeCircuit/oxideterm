//! A single consumer plans updates under the same lock as the grid read.
//! Read-only history views never acknowledge another reader's pending damage.

use crate::{
    TerminalSize,
    event::EventListener,
    grid::{Dimensions, Scroll},
    screen::{LineDamageBounds, Term, TermDamage},
};

/// Geometry of the actual published frame, not the last requested resize.
#[derive(Clone, Copy)]
pub struct FrameBasis {
    pub cols: usize,
    pub rows: usize,
    pub line_count: usize,
    pub display_offset: usize,
    pub scrollback_lines: usize,
}

pub enum Request {
    Output,
    Scroll(i32),
}

pub enum FrameUpdate {
    Full,
    Rows(Vec<LineDamageBounds>),
    ScrollUp { lines: usize, rebuild: Vec<bool> },
    Viewport(ViewportShift),
}

/// Damage is relative to the old viewport, so map a destination back before
/// checking whether its cells can be shared.
pub struct ViewportShift {
    previous_offset: usize,
    current_offset: usize,
    dirty: Vec<bool>,
}

impl ViewportShift {
    pub fn reusable_source(&self, row: usize) -> Option<usize> {
        let distance = self.previous_offset.abs_diff(self.current_offset);
        let source = if self.current_offset >= self.previous_offset {
            row.checked_sub(distance)?
        } else {
            row.checked_add(distance)?
        };
        self.dirty
            .get(source)
            .filter(|dirty| !**dirty)
            .map(|_| source)
    }
}

/// Establish a new baseline only after the full frame has been captured.
pub fn capture_full<T, R>(term: &mut Term<T>, capture: impl FnOnce(&Term<T>) -> R) -> R {
    let result = capture(term);
    term.reset_damage();
    result
}

/// The host compares selected text with its published cells before scrolling
/// or consuming damage. It must not retain borrowed grid rows.
#[must_use]
pub fn take_update<T: EventListener>(
    term: &mut Term<T>,
    size: TerminalSize,
    previous: FrameBasis,
    request: Request,
    row_changed: impl Fn(&Term<T>, usize) -> bool,
    selection_overwritten: impl FnOnce(&Term<T>, TermDamage<'_>) -> bool,
) -> FrameUpdate {
    let offset = term.grid().display_offset();
    let compatible = previous.cols == size.cols
        && previous.rows == size.rows
        && previous.line_count == size.rows
        && previous.display_offset == offset;
    let history = term.grid().history_size();
    let (clear, mut update) = term.inspect_damage(|term, damage| {
        let clear = term.selection.is_some() && selection_overwritten(term, damage.clone());
        let update = match damage {
            TermDamage::Partial(entries) if compatible && previous.scrollback_lines == history => {
                let rows = entries
                    // The core also tracks cursor travel for legacy consumers and
                    // selection checks. Only changed source rows need cell conversion.
                    .filter(|entry| entry.line < size.rows && row_changed(term, entry.line));
                match request {
                    Request::Output => FrameUpdate::Rows(rows.collect()),
                    Request::Scroll(_) => {
                        let mut dirty = vec![false; size.rows];
                        for row in rows {
                            dirty[row.line] = true;
                        }
                        FrameUpdate::Viewport(ViewportShift {
                            previous_offset: offset,
                            current_offset: offset,
                            dirty,
                        })
                    }
                }
            }
            TermDamage::ScrollUp { lines, damage }
                if matches!(request, Request::Output)
                    && compatible
                    && offset == 0
                    && lines < size.rows =>
            {
                let mut rebuild = vec![false; size.rows];
                rebuild[size.rows - lines..].fill(true);
                let mut covered = 0;
                for entry in damage.filter(|entry| entry.line < size.rows) {
                    // Writes can precede or follow any of the accumulated scrolls.
                    // Entries arrive in row order; overlapping spans only need one fill.
                    let start = entry.line.saturating_sub(lines).max(covered);
                    covered = entry.line + 1;
                    rebuild[start..covered].fill(true);
                }
                FrameUpdate::ScrollUp { lines, rebuild }
            }
            _ => FrameUpdate::Full,
        };
        (clear, update)
    });
    if clear {
        term.selection = None;
    }
    if let Request::Scroll(delta) = request {
        if delta != 0 {
            term.scroll_display(Scroll::Delta(delta));
        }
        if let FrameUpdate::Viewport(shift) = &mut update {
            shift.current_offset = term.grid().display_offset();
            if shift.current_offset.abs_diff(offset) >= size.rows
                || term.grid().history_size() != history
            {
                update = FrameUpdate::Full;
            }
        }
    }
    term.reset_damage();
    update
}
