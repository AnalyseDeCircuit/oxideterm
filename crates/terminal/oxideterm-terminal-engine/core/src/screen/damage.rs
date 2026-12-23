// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use std::{cmp, slice};
use super::{graphics, Point};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineDamageBounds {
    /// Damaged line number.
    pub line: usize,

    /// Leftmost damaged column.
    pub left: usize,

    /// Rightmost damaged column.
    pub right: usize,
}

impl LineDamageBounds {
    #[inline]
    pub fn new(line: usize, left: usize, right: usize) -> Self {
        Self { line, left, right }
    }

    #[inline]
    pub fn undamaged(line: usize, num_cols: usize) -> Self {
        Self { line, left: num_cols, right: 0 }
    }

    #[inline]
    pub fn reset(&mut self, num_cols: usize) {
        *self = Self::undamaged(self.line, num_cols);
    }

    #[inline]
    pub fn expand(&mut self, left: usize, right: usize) {
        self.left = cmp::min(self.left, left);
        self.right = cmp::max(self.right, right);
    }

    #[inline]
    pub fn is_damaged(&self) -> bool {
        self.left <= self.right
    }
}

/// Terminal damage information collected since the last [`super::Term::reset_damage`] call.
#[derive(Clone, Debug)]
pub enum TermDamage<'a> {
    /// The entire terminal is damaged.
    Full,

    /// The full viewport scrolled upward, with additional row damage collected around it.
    ScrollUp {
        /// Number of rows shifted upward.
        lines: usize,
        /// Rows touched before or after the scroll operation.
        damage: TermDamageIterator<'a>,
    },

    /// Iterator over damaged lines in the terminal.
    Partial(TermDamageIterator<'a>),
}

/// Iterator over the terminal's viewport damaged lines.
#[derive(Clone, Debug)]
pub struct TermDamageIterator<'a> {
    line_damage: slice::Iter<'a, LineDamageBounds>,
    display_offset: usize,
}

impl<'a> TermDamageIterator<'a> {
    pub fn new(line_damage: &'a [LineDamageBounds], display_offset: usize) -> Self {
        // Live rows below the scrolled viewport stay reportable: overwrites
        // there must stay visible to damage consumers (selection pruning)
        // even while the rows themselves are off-screen. Consumers map the
        // entries to visible snapshot rows and filter out-of-range ones.
        Self { display_offset, line_damage: line_damage.iter() }
    }
}

impl Iterator for TermDamageIterator<'_> {
    type Item = LineDamageBounds;

    fn next(&mut self) -> Option<Self::Item> {
        self.line_damage.find_map(|line| {
            line.is_damaged().then_some(LineDamageBounds::new(
                line.line + self.display_offset,
                line.left,
                line.right,
            ))
        })
    }
}

/// State of the terminal damage.
pub(super) struct TermDamageState {
    pub(super) graphics: Option<graphics::GraphicsGridEvents>,
    /// Hint whether terminal should be damaged entirely regardless of the actual damage changes.
    pub(super) full: bool,

    /// Accumulated full-viewport upward scroll since the last damage reset.
    pub(super) scroll_up: usize,

    /// Information about damage on terminal lines.
    pub(super) lines: Vec<LineDamageBounds>,
    /// Only this interval can contain damage between two frame captures.
    touched: std::ops::Range<usize>,

    /// Old terminal cursor point.
    pub(super) last_cursor: Point,
}

impl TermDamageState {
    pub(super) fn new(num_cols: usize, num_lines: usize) -> Self {
        let lines =
            (0..num_lines).map(|line| LineDamageBounds::undamaged(line, num_cols)).collect();

        Self { full: true, scroll_up: 0, lines, touched: 0..0, last_cursor: Default::default(), graphics: None }
    }

    #[inline]
    pub(super) fn resize(&mut self, num_cols: usize, num_lines: usize) {
        // Reset point, so old cursor won't end up outside of the viewport.
        self.last_cursor = Default::default();
        self.full = true;
        self.scroll_up = 0;

        self.lines.clear();
        self.touched = 0..0;
        self.lines.reserve(num_lines);
        for line in 0..num_lines {
            self.lines.push(LineDamageBounds::undamaged(line, num_cols));
        }
    }

    /// Damage point inside of the viewport.
    #[inline]
    pub(super) fn damage_point(&mut self, point: Point<usize>) {
        self.damage_line(point.line, point.column.0, point.column.0);
    }

    /// Expand `line`'s damage to span at least `left` to `right` column.
    #[inline]
    pub(super) fn damage_line(&mut self, line: usize, left: usize, right: usize) {
        if let Some(events) = &self.graphics { events.dirty_row(line as i32); }
        let bounds = &mut self.lines[line];
        if !bounds.is_damaged() {
            self.touched.start = if self.touched.end == 0 { line } else { self.touched.start.min(line) };
            self.touched.end = self.touched.end.max(line + 1);
        }
        bounds.expand(left, right);
    }

    pub(super) fn touched_lines(&self) -> &[LineDamageBounds] {
        &self.lines[self.touched.clone()]
    }

    /// Reset information about terminal damage.
    pub(super) fn reset(&mut self, num_cols: usize) {
        self.full = false;
        self.scroll_up = 0;
        self.lines[std::mem::take(&mut self.touched)].iter_mut().for_each(|line| line.reset(num_cols));
    }

    /// Record a scroll without adding work to the per-cell damage path.
    #[inline]
    pub(super) fn scroll_up(&mut self, lines: usize) {
        // Compatibility and viewport-size checks are deferred until damage is consumed. Keeping
        // this to one branch-free accumulation avoids taxing terminal parsing for render policy.
        self.scroll_up = self.scroll_up.wrapping_add(lines);
    }
}
