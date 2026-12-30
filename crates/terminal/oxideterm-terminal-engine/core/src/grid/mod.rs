// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
//! A specialized 2D grid implementation optimized for use in a terminal.

use std::cmp::{max, min};
use std::collections::VecDeque;
use std::ops::{Bound, Deref, Index, IndexMut, Range, RangeBounds};

#[cfg(feature = "serde")]
use serde::Deserialize;

use crate::index::{Column, Line, Point};
use crate::screen::cell::{Flags, ResetDiscriminant};
use crate::attributes::{CharsetIndex, StandardCharset};

pub mod resize;
mod archive;
mod row;
mod storage;
#[cfg(test)]
mod tests;

pub use self::row::Row;
pub(crate) use self::row::OutputBatch;
pub(crate) use self::row::StyledLine;
pub use crate::history::{CellView, HistoryCursor, HistoryStorage};
use self::storage::Storage;

pub trait GridCell: Sized + Clone + PartialEq + std::fmt::Debug {
    /// Only cell implementations which expose terminal wrap flags can seal history.
    const REFLOW_HISTORY: bool = false;
    type View<'a>: CellView<Self> where Self: 'a;
    type History: HistoryStorage<Self>;
    fn view(&self) -> Self::View<'_>;
    /// Check if the cell contains any content.
    fn is_empty(&self) -> bool;

    /// Perform an opinionated cell reset based on a template cell.
    fn reset(&mut self, template: &Self);

    fn flags(&self) -> &Flags;
    fn flags_mut(&mut self) -> &mut Flags;
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Cursor<T> {
    /// The location of this cursor.
    pub point: Point,

    /// Template cell when using this cursor.
    pub template: T,

    /// Currently configured graphic character sets.
    pub charsets: Charsets,

    /// Tracks if the next call to input will need to first handle wrapping.
    ///
    /// This is true after the last column is set with the input function. Any function that
    /// implicitly sets the line or column needs to set this to false to avoid wrapping twice.
    ///
    /// Tracking `input_needs_wrap` makes it possible to not store a cursor position that exceeds
    /// the number of columns, which would lead to index out of bounds when interacting with arrays
    /// without sanitization.
    pub input_needs_wrap: bool,
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub struct Charsets([StandardCharset; 4]);

impl Index<CharsetIndex> for Charsets {
    type Output = StandardCharset;

    fn index(&self, index: CharsetIndex) -> &StandardCharset {
        &self.0[index as usize]
    }
}

impl IndexMut<CharsetIndex> for Charsets {
    fn index_mut(&mut self, index: CharsetIndex) -> &mut StandardCharset {
        &mut self.0[index as usize]
    }
}

#[derive(Debug, Copy, Clone)]
pub enum Scroll {
    Delta(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
}

/// Grid based terminal content storage.
///
/// ```notrust
/// ┌─────────────────────────┐  <-- max_scroll_limit + lines
/// │                         │
/// │      UNINITIALIZED      │
/// │                         │
/// ├─────────────────────────┤  <-- self.raw.inner.len()
/// │                         │
/// │      RESIZE BUFFER      │
/// │                         │
/// ├─────────────────────────┤  <-- self.history_size() + lines
/// │                         │
/// │     SCROLLUP REGION     │
/// │                         │
/// ├─────────────────────────┤v lines
/// │                         │|
/// │     VISIBLE  REGION     │|
/// │                         │|
/// ├─────────────────────────┤^ <-- display_offset
/// │                         │
/// │    SCROLLDOWN REGION    │
/// │                         │
/// └─────────────────────────┘  <-- zero
///                           ^
///                        columns
/// ```
#[derive(Clone, Debug)]
pub struct Grid<T: GridCell> {
    /// Current cursor for writing data.
    pub cursor: Cursor<T>,

    /// Last saved cursor.
    pub saved_cursor: Cursor<T>,

    /// Lines in the grid. Each row holds a list of cells corresponding to the
    /// columns in that row.
    raw: Storage<T>,
    /// Complete logical lines above the writable ring. Small grids need no directory.
    archive: Option<Box<archive::Archive<T>>>,
    drafts: Option<Box<archive::Drafts>>,

    /// Number of columns.
    columns: usize,

    /// Number of visible lines.
    lines: usize,

    /// Offset of displayed area.
    ///
    /// If the displayed region isn't at the bottom of the screen, it stays
    /// stationary while more text is emitted. The scrolling implementation
    /// updates this offset accordingly.
    display_offset: usize,

    /// Maximum number of lines in history.
    max_scroll_limit: usize,

    /// Rows evicted by scrolling, independent of the bounded history size.
    scrolled_out_lines: usize,
    // Independent of viewport damage: read-only history observers never consume this state.
    history_revision: u64,
    // Appending screen rows preserves the historical prefix; direct edits do not.
    history_edits: u64,
    history_cleared: u64,
    // Each exclusive prefix survived every ED 0 since the associated clear stamp.
    // Positions include evicted rows, so scrolling does not require rebasing.
    preserved_prefixes: VecDeque<((usize, usize), u64)>,
}

#[cfg(feature = "serde")]
impl<'de, T: GridCell + Default + Deserialize<'de>> Deserialize<'de> for Grid<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Snapshot<T: GridCell> {
            raw: Storage<T>,
            columns: usize,
            lines: usize,
            display_offset: usize,
            max_scroll_limit: usize,
        }

        let Snapshot { mut raw, columns, lines, display_offset, max_scroll_limit } =
            Snapshot::<T>::deserialize(d)?;
        // Older recordings stored the last visible index rather than the height.
        // Normalize the ring origin before indexing either history or screen rows.
        if lines > raw.len() || !raw.restore_visible_lines(lines) {
            return Err(serde::de::Error::custom("inconsistent terminal grid height"));
        }
        Ok(Self {
            raw, columns, lines, display_offset, max_scroll_limit,
            cursor: Cursor::default(),
            saved_cursor: Cursor::default(),
            archive: None,
            drafts: None,
            scrolled_out_lines: 0,
            history_revision: 0,
            history_edits: 0,
            history_cleared: 0,
            preserved_prefixes: VecDeque::new(),
        })
    }
}

impl<T: GridCell + Default> Grid<T> {
    pub fn new(lines: usize, columns: usize, max_scroll_limit: usize) -> Grid<T> {
        Grid {
            raw: Storage::with_capacity(lines, columns),
            archive: None,
            drafts: None,
            max_scroll_limit,
            scrolled_out_lines: 0,
            history_revision: 0,
            history_edits: 0,
            history_cleared: 0,
            preserved_prefixes: VecDeque::new(),
            display_offset: 0,
            saved_cursor: Cursor::default(),
            cursor: Cursor::default(),
            lines,
            columns,
        }
    }

    /// Update the size of the scrollback history.
    pub fn update_history(&mut self, history_size: usize) {
        self.history_revision = self.history_revision.wrapping_add(1);
        let current_history_size = self.history_size();
        if current_history_size > history_size {
            self.scrolled_out_lines = self.scrolled_out_lines
                .wrapping_add(current_history_size - history_size);
            self.discard_oldest(current_history_size - history_size);
        }
        if history_size < self.max_scroll_limit || current_history_size > history_size {
            self.raw.shrink_capacity();
            if let Some(archive) = &mut self.archive {
                archive.shrink_capacity();
            }
        }
        self.display_offset = min(self.display_offset, history_size);
        self.max_scroll_limit = history_size;
    }

    /// Approximate total bytes allocated for visible and scrollback rows in this grid.
    pub fn memory_bytes(&self) -> usize {
        self.raw.memory_bytes() + self.archive.as_ref().map_or(0, |pages| pages.bytes())
            + self.drafts.as_deref().map_or(0, archive::Drafts::bytes)
    }

    pub fn scroll_display(&mut self, scroll: Scroll) {
        self.display_offset = match scroll {
            Scroll::Delta(count) => {
                min(max((self.display_offset as i32) + count, 0) as usize, self.history_size())
            },
            Scroll::PageUp => min(self.display_offset + self.lines, self.history_size()),
            Scroll::PageDown => self.display_offset.saturating_sub(self.lines),
            Scroll::Top => self.history_size(),
            Scroll::Bottom => 0,
        };
    }

    fn increase_scroll_limit(&mut self, count: usize) {
        let available = min(count, self.max_scroll_limit.saturating_sub(self.history_size()));
        // An eviction in the directory frees a logical slot, not a slot in the ring.
        let count = available + self.evict_archive(count - available);
        if count != 0 {
            self.raw.initialize(count, self.columns);
        }
    }

    fn decrease_scroll_limit(&mut self, count: usize) {
        let count = min(count, self.history_size());
        if count != 0 {
            self.discard_oldest(count);
            self.display_offset = min(self.display_offset, self.history_size());
        }
    }

    #[inline]
    pub fn scroll_down<D>(&mut self, region: &Range<Line>, positions: usize)
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        self.history_revision = self.history_revision.wrapping_add(1);
        if positions != 0 {
            // Downward rotation discards the region's bottom rows instead of retaining them.
            self.invalidate_history_prefixes();
        }
        // When rotating the entire region, just reset everything.
        if region.end - region.start <= positions {
            for i in (region.start.0..region.end.0).map(Line::from) {
                self.raw[i].reset(&self.cursor.template);
            }

            return;
        }

        // Which implementation we can use depends on the existence of a scrollback history.
        //
        // Since a scrollback history prevents us from rotating the entire buffer downwards, we
        // instead have to rely on a slower, swap-based implementation.
        if self.max_scroll_limit == 0 {
            // Swap the lines fixed at the bottom to their target positions after rotation.
            //
            // Since we've made sure that the rotation will never rotate away the entire region, we
            // know that the position of the fixed lines before the rotation must already be
            // visible.
            //
            // We need to start from the top, to make sure the fixed lines aren't swapped with each
            // other.
            let screen_lines = self.screen_lines() as i32;
            for i in (region.end.0..screen_lines).map(Line::from) {
                self.raw.swap(i, i - positions as i32);
            }

            // Rotate the entire line buffer downward.
            self.raw.rotate_down(positions);

            // Ensure all new lines are fully cleared.
            for i in (0..positions).map(Line::from) {
                self.raw[i].reset(&self.cursor.template);
            }

            // Swap the fixed lines at the top back into position.
            for i in (0..region.start.0).map(Line::from) {
                self.raw.swap(i, i + positions);
            }
        } else {
            // Subregion rotation.
            let range = (region.start + positions).0..region.end.0;
            for line in range.rev().map(Line::from) {
                self.raw.swap(line, line - positions);
            }

            let range = region.start.0..(region.start + positions).0;
            for line in range.rev().map(Line::from) {
                self.raw[line].reset(&self.cursor.template);
            }
        }
    }

    /// Move lines at the bottom toward the top.
    ///
    /// This is the performance-sensitive part of scrolling.
    pub fn scroll_up<D>(&mut self, region: &Range<Line>, positions: usize)
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        self.prepare_scroll_up(region, positions);
        self.scroll_up_region(region, positions);
    }

    fn prepare_scroll_up(&mut self, region: &Range<Line>, positions: usize) {
        self.history_revision = self.history_revision.wrapping_add(1);
        // Reflow may temporarily exceed the row limit. Reclaim excess rows when scrolling
        // moves content into history, counting every eviction for command anchors.
        if region.start == 0 && positions != 0 {
            let excess = self.history_size().saturating_sub(self.max_scroll_limit);
            self.decrease_scroll_limit(excess);
            self.scrolled_out_lines = self.scrolled_out_lines.wrapping_add(excess);
            // Only regular output seals rows here. A height change rotates
            // temporary slots through history before removing them again.
            self.archive_history();
        }
    }

    // Resize rotates rows without ending the temporary reflow allowance.
    fn scroll_up_region<D>(&mut self, region: &Range<Line>, positions: usize)
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        self.scroll_up_packing(region, positions, &[], |row, reuse, _, writer| row.compact_into(reuse, Some(writer)));
    }

    fn scroll_up_packing<D>(
        &mut self, region: &Range<Line>, positions: usize,
        measured: &[crate::unicode::MeasuredLine<'_>],
        mut pack: impl FnMut(&mut Row<T>, Option<T::History>, usize, &mut crate::history::PageWriter) -> Option<(row::RowData<T>, usize)>,
    )
    where T: ResetDiscriminant<D>, D: PartialEq {
        if positions != 0 && region.start != 0 {
            // A partial region cannot move its discarded top rows into scrollback.
            self.invalidate_history_prefixes();
        }
        // When rotating the entire region with fixed lines at the top, just reset everything.
        if region.end - region.start <= positions && region.start != 0 {
            for i in (region.start.0..region.end.0).map(Line::from) {
                self.raw[i].reset(&self.cursor.template);
            }

            return;
        }

        // Update display offset when not pinned to active area. Reflow can leave history above
        // the configured limit, so never clamp the viewport below the lines that exist.
        if self.display_offset != 0 {
            let limit = max(self.max_scroll_limit, self.history_size());
            self.display_offset = min(self.display_offset + positions, limit);
        }

        // Only rotate the entire history if the active region starts at the top.
        if region.start == 0 {
            // Wide-character repair may have expanded the immediately preceding history row.
            // Recompact it before it moves deeper into history, without scanning older rows.
            if self.hot_top() < 0 {
                drop(self.raw[Line(-1)].compact());
            }
            // Create scrollback for the new lines.
            let history_available = self.max_scroll_limit.saturating_sub(self.history_size());
            self.scrolled_out_lines = self
                .scrolled_out_lines
                .wrapping_add(positions.saturating_sub(history_available));
            self.increase_scroll_limit(positions);

            // Swap the lines fixed at the top to their target positions after rotation.
            //
            // Since we've made sure that the rotation will never rotate away the entire region, we
            // know that the position of the fixed lines before the rotation must already be
            // visible.
            //
            // We need to start from the bottom, to make sure the fixed lines aren't swapped with
            // each other.
            for i in (0..region.start.0).rev().map(Line::from) {
                self.raw.swap(i, i + positions);
            }

            // Rotate the entire line buffer upward.
            self.raw.rotate(-(positions as isize));

            // Swap the fixed lines at the bottom back into position.
            let screen_lines = self.screen_lines() as i32;
            for i in (region.end.0..screen_lines).rev().map(Line::from) {
                self.raw.swap(i, i - positions);
            }
        } else {
            // Rotate lines without moving anything into history.
            for i in (region.start.0..region.end.0 - positions as i32).map(Line::from) {
                self.raw.swap(i, i + positions);
            }
        }

        // Publish once per scroll. No immutable row view escapes until
        // the shared segment has its final bytes.
        let retiring = region.start == 0 && positions != 0 && self.raw.len() > self.lines;
        let segment = if retiring && positions > 1 {
            self.archive.as_mut().and_then(|a| a.take_segment())
        } else {
            None
        };
        let mut writer = crate::history::PageWriter::begin(segment, positions);
        for i in (region.end.0 - positions as i32..region.end.0).map(Line::from) {
            // Compact only rows crossing into retained history. Hand their dense allocations
            // directly to the exposed screen rows instead of reallocating full rows per scroll.
            let history_line = i - region.end.0;
            if region.start == 0 && history_line >= self.topmost_line() {
                let offset = (history_line.0 + positions as i32) as usize;
                self.raw.compact_history(history_line, i, &self.cursor.template,
                    |row, reuse| pack(row, reuse, offset, &mut writer));
                continue;
            }
            self.raw[i].reset(&self.cursor.template);
        }
        writer.publish();
        if retiring { self.observe_history(positions, measured); }
    }

    pub fn clear_viewport<D>(&mut self) -> usize
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        // Preserve cleared screen rows in scrollback; scroll_up reports any actual eviction.
        // Inspect each uniform tail once. An empty viewport need not touch history.
        let positions = (0..self.lines)
            .rfind(|&i| !self.raw[Line(i as i32)].is_clear())
            .map_or(0, |i| i + 1);
        let region = Line(0)..Line(self.lines as i32);

        if positions != 0 {
            self.scroll_up(&region, positions);
        }
        self.erase_rows(Line(0)..Line((self.lines - positions) as i32));
        positions
    }

    pub(crate) fn erase_rows<D>(&mut self, lines: Range<Line>) -> bool
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        let mut changed = false;
        for line in (lines.start.0..lines.end.0).map(Line) {
            changed |= self.raw[line].erase_in_place(&self.cursor.template);
        }
        if changed {
            self.history_revision = self.history_revision.wrapping_add(1);
        }
        changed
    }

    /// Completely reset the grid state.
    pub fn reset<D>(&mut self)
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        self.history_revision = self.history_revision.wrapping_add(1);
        self.clear_history();

        self.saved_cursor = Cursor::default();
        self.cursor = Cursor::default();
        self.display_offset = 0;

        // Reset all visible lines.
        let range = self.topmost_line().0..(self.screen_lines() as i32);
        for line in range.map(Line::from) {
            self.raw[line].reset(&self.cursor.template);
        }
    }
}

impl Grid<crate::screen::cell::Cell> {
    pub(crate) fn erase_below(&mut self, line: Line, start: usize) {
        // Zsh writes padding spaces and erases the blank tail before each prompt.
        // Only discarded content should invalidate previously captured command ranges.
        let row = &self.raw[line];
        let first = row
            .iter()
            .take(row.occupied_len())
            .skip(start)
            .position(|cell| !cell.is_empty());
        self.erase_cells(line, start..self.columns);
        let erased_rows = self.erase_rows((line + 1)..Line(self.lines as i32));
        let absolute = self.scrolled_out_lines + self.history_size() + line.0 as usize;
        let prefix = match first {
            Some(offset) => (absolute, start + offset),
            None if erased_rows => (absolute + 1, 0),
            None => return,
        };

        // A shorter surviving prefix subsumes all longer ones from earlier clears.
        let mut since = self.history_cleared;
        while self.preserved_prefixes.back().is_some_and(|&(end, _)| end >= prefix) {
            since = self.preserved_prefixes.pop_back().unwrap().1;
        }
        while self.preserved_prefixes.front().is_some_and(|&((row, _), _)| row < self.scrolled_out_lines) {
            self.preserved_prefixes.pop_front();
        }
        self.preserved_prefixes.push_back((prefix, since));
        self.history_cleared = self.history_cleared.wrapping_add(1);
    }

    /// Avoid invalidating history captures for an erase on an already blank tail.
    pub(crate) fn erase_cells(&mut self, line: Line, columns: Range<usize>) {
        debug_assert!(line.0 >= 0);
        if self.raw[line].clear_cells(columns, self.cursor.template.bg) {
            self.history_revision = self.history_revision.wrapping_add(1);
        }
    }

    pub(crate) fn scroll_up_styled<'a>(
        &mut self, region: &Range<Line>, positions: usize,
        line_at: impl Fn(usize) -> Option<StyledLine<'a>>,
    ) {
        let blank = crate::screen::cell::Cell::from(self.cursor.template.bg);
        self.prepare_scroll_up(region, positions);
        self.scroll_up_packing(region, positions, &[], |row, reuse, index, writer| match line_at(index) {
            Some(line) => row.pack_styled(line, &blank, reuse, writer),
            None => row.compact_into(reuse, Some(writer)),
        });
    }

    pub(crate) fn scroll_up_ascii<'a>(
        &mut self, region: &Range<Line>, positions: usize, style: &crate::screen::cell::Cell,
        text_at: impl Fn(usize) -> Option<&'a str>,
    ) {
        self.prepare_scroll_up(region, positions);
        let blank = crate::screen::cell::Cell::from(style.bg);
        self.scroll_up_packing(region, positions, &[], |row, reuse, index, writer| match text_at(index) {
            Some(line) => Some(row.pack_ascii_with_blank(line, style, &blank, reuse, writer)),
            None => row.compact_into(reuse, Some(writer)),
        });
    }

    pub(crate) fn scroll_up_utf8(
        &mut self,
        region: &Range<Line>,
        positions: usize,
        style: &crate::screen::cell::Cell,
        measured: &[crate::unicode::MeasuredLine<'_>],
    ) {
        self.prepare_scroll_up(region, positions);
        // Only the newest suffix bypassed the screen; keep the same alignment
        // for packing and for the draft built after publication.
        let original = positions - measured.len();
        self.scroll_up_packing(region, positions, measured, |row, reuse, index, writer| {
            if index < original {
                row.compact_into(reuse, Some(writer))
            } else {
                Some(row.pack_utf8(measured[index - original], style, reuse, writer))
            }
        });
    }
}

impl<T: GridCell> Grid<T> {
    pub fn history_revision(&self) -> u64 {
        self.history_revision
    }

    pub fn history_prefix_stamp(&self) -> (u64, u64, usize) {
        (self.history_edits, self.history_cleared, self.scrolled_out_lines)
    }

    pub fn history_cleared(&self) -> u64 {
        self.history_cleared
    }

    fn invalidate_history_prefixes(&mut self) {
        self.preserved_prefixes.clear();
        self.history_cleared = self.history_cleared.wrapping_add(1);
    }

    /// Whether an exclusive end in retained grid coordinates precedes every erase since capture.
    pub fn history_prefix_preserved(&self, since: u64, line: usize, column: usize) -> bool {
        since == self.history_cleared
            || (since < self.history_cleared && since >= self.history_prefix_since(line, column))
    }

    /// Oldest clear stamp from which this exclusive prefix is still intact.
    pub fn history_prefix_since(&self, line: usize, column: usize) -> u64 {
        let end = (self.scrolled_out_lines + line, column);
        let index = self.preserved_prefixes.partition_point(|&(prefix, _)| prefix < end);
        self.preserved_prefixes.get(index).map_or(self.history_cleared, |&(_, oldest)| oldest)
    }

    pub fn scrolled_out_lines(&self) -> usize {
        self.scrolled_out_lines
    }

    /// Reset a visible region within the grid.
    pub fn reset_region<D, R: RangeBounds<Line>>(&mut self, bounds: R)
    where
        T: ResetDiscriminant<D> + GridCell + Default,
        D: PartialEq,
    {
        self.invalidate_history_prefixes();
        let start = match bounds.start_bound() {
            Bound::Included(line) => *line,
            Bound::Excluded(line) => *line + 1,
            Bound::Unbounded => Line(0),
        };

        let end = match bounds.end_bound() {
            Bound::Included(line) => *line + 1,
            Bound::Excluded(line) => *line,
            Bound::Unbounded => Line(self.screen_lines() as i32),
        };

        debug_assert!(start < self.screen_lines() as i32);
        debug_assert!(end <= self.screen_lines() as i32);

        self.erase_rows(start..end);
    }

    #[inline]
    pub fn clear_history(&mut self) {
        self.history_revision = self.history_revision.wrapping_add(1);
        self.invalidate_history_prefixes();
        // Explicitly purge all lines from history.
        self.archive = None;
        self.drafts = None;
        self.raw.shrink_lines(self.history_size());
        self.raw.shrink_capacity();

        // Reset display offset.
        self.display_offset = 0;
    }

    /// This is used only for initializing after loading ref-tests.
    #[inline]
    pub fn initialize_all(&mut self)
    where
        T: GridCell + Default,
    {
        // Remove all cached lines to clear them of any content.
        self.truncate();
        self.restore_history(self.history_size());

        // Initialize everything with empty new lines.
        self.raw.initialize(self.max_scroll_limit.saturating_sub(self.history_size()), self.columns);
    }

    /// This is used only for truncating before saving ref-tests.
    #[inline]
    pub fn truncate(&mut self) {
        self.raw.truncate();
    }

    /// Iterate over all cells in the grid starting at a specific point.
    #[inline]
    pub fn iter_from(&self, point: Point) -> GridIterator<'_, T> {
        let end = Point::new(self.bottommost_line(), self.last_column());
        GridIterator { grid: self, point, end, cursor: HistoryCursor::default(), cached: None, row: None }
    }

    /// Iterate over all visible cells.
    ///
    /// This is slightly more optimized than calling `Grid::iter_from` in combination with
    /// `Iterator::take_while`.
    #[inline]
    pub fn display_iter(&self) -> GridIterator<'_, T> {
        let last_column = self.last_column();
        let start = Point::new(Line(-(self.display_offset() as i32) - 1), last_column);
        let end_line = min(start.line + self.screen_lines(), self.bottommost_line());
        let end = Point::new(end_line, last_column);

        GridIterator { grid: self, point: start, end, cursor: HistoryCursor::default(), cached: None, row: None }
    }

    #[inline]
    pub fn display_offset(&self) -> usize {
        self.display_offset
    }

    #[inline]
    pub fn cursor_cell(&mut self) -> &mut T where T: Clone {
        let point = self.cursor.point;
        self[point.line].cell_mut(point.column)
    }
}

impl<T: GridCell> PartialEq for Grid<T> {
    fn eq(&self, other: &Self) -> bool {
        // Compare struct fields and check result of grid comparison.
        self.total_lines() == other.total_lines()
            && self.columns.eq(&other.columns)
            && self.lines.eq(&other.lines)
            && self.display_offset.eq(&other.display_offset)
            && (self.topmost_line().0..self.lines as i32).all(|i| self[Line(i)] == other[Line(i)])
    }
}

impl<T: GridCell> Index<Line> for Grid<T> {
    type Output = Row<T>;

    #[inline]
    fn index(&self, index: Line) -> &Row<T> {
        if index.0 < self.hot_top() {
            return self.archive.as_ref().unwrap().row((self.hot_top() - index.0) as usize);
        }
        &self.raw[index]
    }
}

impl<T: GridCell> IndexMut<Line> for Grid<T> {
    #[inline]
    fn index_mut(&mut self, index: Line) -> &mut Row<T> {
        self.history_revision = self.history_revision.wrapping_add(1);
        if index.0 < 0 {
            self.history_edits = self.history_edits.wrapping_add(1);
        }
        if index.0 < self.hot_top() {
            let distance = (self.hot_top() - index.0) as usize;
            return self.archive.as_mut().unwrap().row_mut(distance);
        }
        &mut self.raw[index]
    }
}

impl<T: GridCell> Grid<T> {
    #[inline]
    pub(crate) fn swap_visible_row(&mut self, line: Line, row: &mut Row<T>) {
        std::mem::swap(&mut self.raw[line], row);
    }

    #[inline]
    pub fn cell(&self, point: Point) -> T::View<'_> {
        self[point.line].cell(point.column)
    }
    #[inline]
    pub fn cell_mut(&mut self, point: Point) -> &mut T {
        self[point.line].cell_mut(point.column)
    }
}

/// Grid dimensions.
pub trait Dimensions {
    /// Hosts without a pixel grid report unknown dimensions.
    fn cell_pixels(&self) -> (u16, u16) {
        (0, 0)
    }

    /// Total number of lines in the buffer, this includes scrollback and visible lines.
    fn total_lines(&self) -> usize;

    /// Height of the viewport in lines.
    fn screen_lines(&self) -> usize;

    /// Width of the terminal in columns.
    fn columns(&self) -> usize;

    /// Index for the last column.
    #[inline]
    fn last_column(&self) -> Column {
        Column(self.columns() - 1)
    }

    /// Line farthest up in the grid history.
    #[inline]
    fn topmost_line(&self) -> Line {
        Line(-(self.history_size() as i32))
    }

    /// Line farthest down in the grid history.
    #[inline]
    fn bottommost_line(&self) -> Line {
        Line(self.screen_lines() as i32 - 1)
    }

    /// Number of invisible lines part of the scrollback history.
    #[inline]
    fn history_size(&self) -> usize {
        self.total_lines().saturating_sub(self.screen_lines())
    }
}

impl<G: GridCell> Dimensions for Grid<G> {
    #[inline]
    fn total_lines(&self) -> usize {
        self.raw.len() + self.archive.as_ref().map_or(0, |pages| pages.len())
    }

    #[inline]
    fn screen_lines(&self) -> usize {
        self.lines
    }

    #[inline]
    fn columns(&self) -> usize {
        self.columns
    }
}

#[cfg(test)]
impl Dimensions for (usize, usize) {
    fn total_lines(&self) -> usize {
        self.0
    }

    fn screen_lines(&self) -> usize {
        self.0
    }

    fn columns(&self) -> usize {
        self.1
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Indexed<T> {
    pub point: Point,
    pub cell: T,
}

impl<T> Deref for Indexed<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.cell
    }
}

/// Grid cell iterator.
pub struct GridIterator<'a, T: GridCell> {
    /// Immutable grid reference.
    grid: &'a Grid<T>,

    /// Current position of the iterator within the grid.
    point: Point,

    /// Last cell included in the iterator.
    end: Point,
    cursor: HistoryCursor,
    cached: Option<T::View<'a>>,
    // A sequential search should resolve the directory once per row, not per cell.
    row: Option<&'a Row<T>>,
}

impl<'a, T: GridCell> GridIterator<'a, T> {
    /// Current iterator position.
    pub fn point(&self) -> Point {
        self.point
    }

    /// Cell at the current iterator position.
    #[inline]
    pub fn cell(&self) -> T::View<'a> {
        if let Some(cell) = self.cached { return cell; }
        let mut cursor = self.cursor;
        self.grid[self.point.line].cell_with_cursor(self.point.column, &mut cursor)
    }
}

impl<'a, T: GridCell> Iterator for GridIterator<'a, T> {
    type Item = Indexed<T::View<'a>>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        // Stop once we've reached the end of the grid.
        if self.point >= self.end {
            return None;
        }

        match self.point {
            Point { column, .. } if column >= self.grid.last_column() => {
                self.point.column = Column(0);
                self.point.line += 1;
                self.cursor = HistoryCursor::default();
                self.row = None;
            },
            _ => self.point.column += Column(1),
        }

        let row = *self.row.get_or_insert_with(|| &self.grid[self.point.line]);
        let cell = row.cell_with_cursor(self.point.column, &mut self.cursor);
        self.cached = Some(cell);
        Some(Indexed { cell, point: self.point })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.point >= self.end {
            return (0, Some(0));
        }

        let size = if self.point.line == self.end.line {
            (self.end.column - self.point.column).0
        } else {
            let cols_on_first_line = self.grid.columns.saturating_sub(self.point.column.0 + 1);
            let middle_lines = (self.end.line - self.point.line).0 as usize - 1;
            let cols_on_last_line = self.end.column + 1;

            cols_on_first_line + middle_lines * self.grid.columns + cols_on_last_line.0
        };

        (size, Some(size))
    }
}

/// Bidirectional iterator.
pub trait BidirectionalIterator: Iterator {
    fn prev(&mut self) -> Option<Self::Item>;
}

impl<T: GridCell> BidirectionalIterator for GridIterator<'_, T> {
    #[inline]
    fn prev(&mut self) -> Option<Self::Item> {
        let topmost_line = self.grid.topmost_line();
        let last_column = self.grid.last_column();

        // Stop once we've reached the end of the grid.
        if self.point <= Point::new(topmost_line, Column(0)) {
            return None;
        }

        match self.point {
            Point { column: Column(0), .. } => {
                self.point.column = last_column;
                self.point.line -= 1;
                self.cursor = HistoryCursor::default();
                self.row = None;
            },
            _ => self.point.column -= Column(1),
        }

        let row = *self.row.get_or_insert_with(|| &self.grid[self.point.line]);
        let cell = row.cell_with_cursor(self.point.column, &mut self.cursor);
        self.cached = Some(cell);
        Some(Indexed { cell, point: self.point })
    }
}
