// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
//! Terminal rows with dense writable cells and lossless repeated-tail history storage.
// OxideTerm modification: read-only access never materializes compact history.

use std::cmp::{max, min};
use std::sync::atomic::{AtomicUsize, Ordering};
use chrono::Timelike;

use crate::history::{PageWriter, storage::CellIter};
use crate::grid::{CellView, GridCell, HistoryCursor, HistoryStorage};
use crate::index::Column;
use crate::screen::cell::ResetDiscriminant;
use crate::screen::cell::{Cell, CellCore, Flags, PackedHistory};

#[derive(Debug)]
pub struct Row<T: GridCell> {
    identity: usize,
    revision: u64,
    len: u32,
    /// Upper bound of cells modified since reset, independent of their physical representation.
    pub(crate) occ: u32,
    data: RowData<T>,
}

// Mutable references and cross-row edits need owned cells. Screen buffers can instead
// keep copyable cores while history stores only the prefix through the repeated tail.
#[derive(Clone, Debug)]
pub(super) enum RowData<T: GridCell> {
    Owned(Vec<T>),
    Rejected(Vec<T>),
    Screen(T::History),
    Packed(T::History),
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Row<Cell>>() == 56);

// The high two bits hold DEC line attributes. Local milliseconds plus one fit
// in 27 bits; the low 35 bits remain a generation with identity renewal on wrap.
const CLOCK_SHIFT: u32 = 35;
const GENERATION: u64 = (1 << CLOCK_SHIFT) - 1;
const CLOCK: u64 = ((1 << 27) - 1) << CLOCK_SHIFT;

// Parser calls are synchronous. Scope the clock to this call stack, not a
// worker or pane: an idle or control-only batch never needs a clock read.
thread_local! {
    static BATCH_CLOCK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) struct OutputBatch(u64);

impl OutputBatch {
    const PENDING: u64 = 1;

    #[inline]
    pub(crate) fn begin() -> Option<Self> {
        if BATCH_CLOCK.get() != 0 {
            return None;
        }
        BATCH_CLOCK.set(Self::PENDING);
        Some(Self(0))
    }

    // Lazy archive reflow can run inside an output batch.
    pub(super) fn pause() -> Self {
        Self(BATCH_CLOCK.replace(0))
    }

    #[inline]
    fn stamp() -> u64 {
        let stamp = BATCH_CLOCK.get();
        if stamp != Self::PENDING {
            return stamp;
        }
        let now = chrono::Local::now();
        let millis = now.num_seconds_from_midnight() * 1000 + now.timestamp_subsec_millis();
        let stamp = u64::from(millis + 1) << CLOCK_SHIFT;
        BATCH_CLOCK.set(stamp);
        stamp
    }
}

impl Drop for OutputBatch {
    fn drop(&mut self) {
        BATCH_CLOCK.set(self.0);
    }
}

#[inline]
fn columns32(columns: usize) -> u32 {
    u32::try_from(columns).expect("row width exceeds the grid's column range")
}

impl<T: GridCell> RowData<T> {
    fn stored(&self) -> Option<&T::History> {
        match self {
            Self::Screen(cells) | Self::Packed(cells) => Some(cells),
            _ => None,
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Screen(cells) | Self::Packed(cells) => cells.len(),
            Self::Owned(cells) | Self::Rejected(cells) => cells.len(),
        }
    }

    fn owned_mut(&mut self) -> &mut Vec<T> {
        match self {
            Self::Owned(cells) | Self::Rejected(cells) => cells,
            _ => unreachable!("row must be expanded before borrowing owned cells"),
        }
    }
}

fn next_row_identity() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    // Ranges stay process-unique even when one session migrates between
    // parser threads. Row IDs are opaque, not a chronological sequence.
    #[cfg(target_pointer_width = "64")]
    {
        thread_local! { static BLOCK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) }; }
        BLOCK.with(|block| {
            let (mut id, mut left) = block.get();
            if left == 0 {
                left = 256;
                id = NEXT.fetch_add(left, Ordering::Relaxed);
            }
            block.set((id + 1, left - 1));
            id
        })
    }
    #[cfg(not(target_pointer_width = "64"))]
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Complete ASCII record. Spans borrow the current input batch, never the grid.
#[derive(Clone, Copy)]
pub(crate) struct StyledLine<'a> {
    pub spans: &'a [(&'a str, Cell)],
    pub cols: usize,
}

impl Row<Cell> {
    pub(crate) fn write_styled(&mut self, line: StyledLine<'_>) {
        // The SGR cursor rejects rich templates before committing the record.
        // Borrow the destination once, even for a line with many style changes.
        if let Some(mut cells) = self.core_cells_mut(0..line.cols) {
            for (text, style) in line.spans {
                let (span, rest) = cells.split_at_mut(text.len());
                Self::write_ascii_cores(span, text.as_bytes(), CellCore::plain(style));
                cells = rest;
            }
        } else {
            let mut cells = self.cells_mut(0..line.cols);
            for (text, style) in line.spans {
                let (span, rest) = cells.split_at_mut(text.len());
                for (dst, byte) in span.iter_mut().zip(text.bytes()) {
                    *dst = Cell { c: char::from(byte), ..style.clone() };
                }
                cells = rest;
            }
        }
    }

    #[inline]
    fn write_ascii_cores(cells: &mut [CellCore], bytes: &[u8], mut core: CellCore) {
        for (dst, &byte) in cells.iter_mut().zip(bytes) {
            core.c = char::from(byte);
            *dst = core;
        }
    }

    #[inline]
    pub(crate) fn write_ascii(&mut self, start: usize, text: &str, style: &Cell) {
        debug_assert!(text.is_ascii());
        let fresh = start == 0 && self.occ == 0;
        let range = start..start + text.len();
        if style.extra.is_none() && let Some(cells) = self.core_cells_mut(range.clone()) {
            Self::write_ascii_cores(cells, text.as_bytes(), CellCore::plain(style));
            if fresh && style == &Cell::default() && !text.as_bytes().contains(&0)
                && let RowData::Screen(screen) = &mut self.data
            {
                screen.note_plain_ascii(text.len());
            }
        } else {
            for (dst, byte) in self.cells_mut(range).iter_mut().zip(text.bytes()) {
                *dst = Cell { c: char::from(byte), ..style.clone() };
            }
        }
    }

    pub(super) fn pack_styled(
        &mut self, line: StyledLine<'_>, blank: &Cell, mut reuse: Option<PackedHistory>, writer: &mut PageWriter,
    ) -> Option<(RowData<Cell>, usize)> {
        // The exposed row inherits the previous line's erase color, not the
        // background in effect when its printable span was emitted.
        if let [(text, style)] = line.spans
            && blank == &Cell::default()
            && (style.bg == blank.bg || PackedHistory::prefer_text(style.view(), line.cols, line.cols < self.len()))
        {
            return Some(self.pack_ascii_with_blank(text, style, blank, reuse, writer));
        }
        if line.spans.len() > 1 && blank == &Cell::default()
            && let Some(data) = PackedHistory::from_bands(line, self.len(), &mut reuse)
        {
            self.invalidate_content();
            self.occ = columns32(line.cols);
            return Some((std::mem::replace(&mut self.data, RowData::Packed(data)), 0));
        }
        // Preserve the regular storage budget for short or complex style runs.
        self.write_styled(line);
        self.compact_reusing(reuse)
    }

    /// Read plain history directly in display order without expanding the
    /// encoded text into styled cells. Nonblank repeated tails and clipped
    /// rows require the general iterator to preserve the final column.
    pub fn plain_history_cells(&self, limit: usize) -> Option<impl Iterator<Item = (char, bool)> + '_> {
        let RowData::Packed(stored) = &self.data else { return None };
        let (text, wide) = stored.default_text()?;
        if limit < self.len() || (stored.len() < self.len() && !text.ends_with(' ')) {
            return None;
        }
        let text = text.trim_end_matches(' ');
        Some(text.char_indices().map(move |(i, ch)| {
            let paired = wide && ch != '\0' && text.as_bytes().get(i + ch.len_utf8()) == Some(&0);
            (if ch == '\0' { ' ' } else { ch }, paired)
        }))
    }

    /// Keep the iterator that located the last painted cell. An implicit
    /// default tail can be discarded at once, but styled blanks and wrap
    /// spacers are real content even outside the last edited column.
    pub fn display_cells(&self, limit: usize) -> Option<impl Iterator<Item = crate::history::CellRef<'_>>> {
        let blank = Cell::default();
        let mut cells = self.iter();
        let mut limit = limit;
        if let Some(tail) = cells.tail {
            if tail == blank { cells.tail_len = 0; }
        } else if self.occupied_len() < limit && self.occ < self.len
            && self.last().is_some_and(|cell| cell == blank)
        {
            limit = self.occupied_len();
        }
        let mut cells = cells.take(limit);
        let last = cells.rfind(|cell| *cell != blank)?;
        Some(cells.chain(std::iter::once(last)))
    }

    #[inline]
    pub(crate) fn core_cells_mut(&mut self, range: std::ops::Range<usize>) -> Option<&mut [CellCore]> {
        if !matches!(self.data, RowData::Screen(_)) {
            return None;
        }
        self.invalidate_content();
        self.occ = self.occ.max(columns32(range.end));
        let RowData::Screen(screen) = &mut self.data else { unreachable!() };
        Some(&mut screen.cores_mut()[range])
    }

    pub(crate) fn write_core_prefix(
        &mut self, start: usize, write: impl FnOnce(&mut [CellCore]) -> usize,
    ) -> Option<usize> {
        let RowData::Screen(screen) = &mut self.data else { return None };
        let count = write(&mut screen.cores_mut()[start..]);
        if count != 0 {
            self.invalidate_content();
            self.occ = self.occ.max(columns32(start + count));
        }
        Some(count)
    }

    pub(crate) fn mark_wrapped(&mut self, col: Column) {
        if let Some(cell) = self.core_cells_mut(col.0..col.0 + 1) {
            cell[0].flags.insert(Flags::WRAPLINE);
        } else {
            self.cell_mut(col).flags.insert(Flags::WRAPLINE);
        }
    }

    pub(super) fn clear_cells(&mut self, range: std::ops::Range<usize>, bg: crate::attributes::Color) -> bool {
        let occupied = self.occupied_len();
        let full = range.start == 0 && range.end == self.len();
        let blank = Cell::from(bg);
        // Beyond occ the reset tail is uniform, but not necessarily the default color.
        let same_tail = range.end >= occupied && occupied < self.len()
            && self.cell(Column(self.len() - 1)) == blank;
        let end = if same_tail { occupied } else { range.end };
        if range.start >= end {
            return false;
        }
        if let Some(cells) = self.core_cells_mut(range.start..end) {
            cells.fill(CellCore::plain(&blank));
        } else {
            self.cells_mut(range.start..end).fill(blank);
            if full {
                self.prepare_screen();
            }
        }
        if same_tail || range.end == self.len() {
            self.occ = columns32(range.start);
        }
        true
    }

    pub(crate) fn shift_cells(&mut self, start: usize, count: usize, insert: bool, blank: Cell) {
        self.shift_range(start..self.len(), count, insert, blank);
    }

    pub(crate) fn shift_range(&mut self, range: std::ops::Range<usize>, count: usize, insert: bool, blank: Cell) {
        if count == 0 {
            return;
        }
        let len = range.len();
        if let Some(cells) = self.core_cells_mut(range.clone()) {
            let blank = CellCore::plain(&blank);
            if insert {
                cells.copy_within(..len - count, count);
                cells[..count].fill(blank);
            } else {
                cells.copy_within(count.., 0);
                cells[len - count..].fill(blank);
            }
        } else {
            // Rotation moves each owned extra with its cell, including overlapping edits.
            let cells = &mut self.as_mut_slice()[range];
            if insert {
                cells.rotate_right(count);
                cells[..count].fill(blank);
            } else {
                cells.rotate_left(count);
                cells[len - count..].fill(blank);
            }
        }
    }

    /// The row was exposed blank during this batch. Its dense allocation can go
    /// straight back to the screen without clearing the text stored in history.
    #[inline]
    pub(super) fn pack_ascii(
        &mut self, line: &str, style: &Cell, reuse: Option<PackedHistory>, writer: &mut PageWriter,
    ) -> (RowData<Cell>, usize) {
        self.pack_ascii_with_blank(line, style, &Cell::from(style.bg), reuse, writer)
    }

    #[inline]
    pub(super) fn pack_ascii_with_blank(
        &mut self, line: &str, style: &Cell, blank: &Cell, reuse: Option<PackedHistory>, writer: &mut PageWriter,
    ) -> (RowData<Cell>, usize) {
        debug_assert_eq!(self.occ, 0);
        let (prefix, tail) = if line.len() == self.len() {
            let last = char::from(line.as_bytes()[line.len() - 1]);
            (&line[..line.trim_end_matches(last).len() + 1], None)
        } else {
            let same_style = style.fg == blank.fg && style.bg == blank.bg
                && style.flags == blank.flags && style.extra == blank.extra;
            let trim = same_style && line.ends_with(' ');
            (if trim { line.trim_end_matches(' ') } else { line }, Some(blank))
        };
        self.invalidate_content();
        self.occ = columns32(line.len());
        let data = if prefix.len() + usize::from(tail.is_some()) <= 4
            && (style.bg != Cell::default().bg || style.fg != blank.fg
                || !style.flags.is_empty() || style.extra.is_some())
        {
            // A short styled prefix need not pay for a boxed run table.
            RowData::Owned(prefix.bytes().map(|c| Cell { c: char::from(c), ..style.clone() })
                .chain(tail.cloned()).collect())
        } else {
            let direct = style == &Cell::default() && blank == &Cell::default();
            RowData::Packed(if direct { PackedHistory::page_ascii(writer, prefix, tail.is_some()) } else { None }
                .unwrap_or_else(|| PackedHistory::from_ascii(prefix, style, tail, reuse)))
        };
        let buffer = std::mem::replace(&mut self.data, data);
        (buffer, 0)
    }

    /// Direct history packing for a single-row UTF-8 line (validated: no NUL, no
    /// combining marks, total display width `cols <= self.len`).
    pub(super) fn pack_utf8(
        &mut self,
        line: crate::unicode::MeasuredLine<'_>,
        style: &Cell,
        reuse: Option<PackedHistory>, writer: &mut PageWriter,
    ) -> (RowData<Cell>, usize) {
        // With zero wide or combining cells, only ASCII can have one byte per column.
        let cols = line.cols;
        if line.wide_count == 0 && line.text().len() == cols {
            return self.pack_ascii(line.text(), style, reuse, writer);
        }
        debug_assert_eq!(self.occ, 0);
        debug_assert!(cols <= self.len());
        let blank = Cell::from(style.bg);
        let (prefix, tail) = if cols == self.len() {
            (line, None)
        } else {
            let same_style =
                style.fg == blank.fg && style.flags == blank.flags && style.extra == blank.extra;
            let prefix = if same_style { line.trim_spaces() } else { line };
            (prefix, Some(&blank))
        };
        self.invalidate_content();
        self.occ = columns32(cols);
        let data = if prefix.cols + usize::from(tail.is_some()) <= 4 && style != &Cell::default() {
            let mut cells = Vec::with_capacity(prefix.cols + usize::from(tail.is_some()));
            prefix.glyphs(|c, width| {
                if width == 2 {
                    cells.push(Cell {
                        c,
                        flags: style.flags | crate::screen::cell::Flags::WIDE_CHAR,
                        ..style.clone()
                    });
                    cells.push(Cell {
                        c: ' ',
                        flags: style.flags | crate::screen::cell::Flags::WIDE_CHAR_SPACER,
                        ..style.clone()
                    });
                } else {
                    cells.push(Cell { c, ..style.clone() });
                }
            });
            if let Some(tail) = tail {
                cells.push(tail.clone());
            }
            RowData::Owned(cells)
        } else {
            let direct = style == &Cell::default();
            RowData::Packed(if direct { PackedHistory::page_utf8(writer, prefix, tail.is_some()) } else { None }
                .unwrap_or_else(|| PackedHistory::from_utf8(prefix, style, tail, reuse)))
        };
        let buffer = std::mem::replace(&mut self.data, data);
        (buffer, 0)
    }
}

impl<T: GridCell> Default for Row<T> {
    fn default() -> Self {
        Self {
            identity: next_row_identity(),
            revision: 0,
            data: RowData::Owned(Vec::new()),
            len: 0,
            occ: 0,
        }
    }
}

impl<T: GridCell> Clone for Row<T> {
    fn clone(&self) -> Self {
        Self {
            identity: next_row_identity(),
            revision: self.revision & !GENERATION,
            data: self.data.clone(),
            len: self.len,
            occ: self.occ,
        }
    }
}

impl<T: GridCell> PartialEq for Row<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<T: GridCell + Default> Row<T> {
    pub fn new(columns: usize) -> Self {
        assert!(columns > 0);
        let len = columns32(columns);
        let data = match T::History::screen(columns) {
            Some(screen) => RowData::Screen(screen),
            None => RowData::Owned(std::iter::repeat_with(T::default).take(columns).collect()),
        };
        Self { data, len, ..Self::default() }
    }

    /// Unused ring slots need a logical blank row, not a full cell allocation.
    pub(super) fn spare(columns: usize) -> Self {
        assert!(columns > 0);
        Self {
            identity: next_row_identity(),
            revision: 0,
            data: T::History::spare().map_or_else(
                || RowData::Owned(vec![T::default()]),
                RowData::Packed,
            ),
            len: columns32(columns),
            occ: 0,
        }
    }
}

#[allow(clippy::len_without_is_empty)]
impl<T: GridCell> Row<T> {
    #[inline]
    pub fn identity(&self) -> usize {
        self.identity
    }
    /// Writable access conservatively invalidates text snapshots without changing row identity.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision & !CLOCK
    }

    #[inline]
    pub fn output_millis(&self) -> Option<u32> {
        (((self.revision & CLOCK) >> CLOCK_SHIFT) as u32).checked_sub(1)
    }

    pub(super) fn clock_bits(&self) -> u64 {
        self.revision & CLOCK
    }

    #[inline]
    pub(super) fn inherit_clock(&mut self, clock: u64) {
        self.revision = (self.revision & !CLOCK) | (clock & CLOCK);
    }

    // Keep the two line attributes in the revision so packed history and
    // the 56-byte hot row retain their layout and cache identity.
    const RENDITION: u64 = 3 << 62;
    pub fn rendition(&self) -> u8 {
        (self.revision >> 62) as u8
    }
    pub(crate) fn set_rendition(&mut self, kind: u8) {
        self.revision = (self.revision & !Self::RENDITION) | ((kind as u64) << 62);
        self.invalidate_content();
    }

    #[inline]
    fn invalidate_content(&mut self) {
        if self.revision & GENERATION != GENERATION {
            self.revision += 1;
        } else {
            // Reusing a version after wraparound must not alias an old snapshot.
            self.identity = next_row_identity();
            self.revision &= !GENERATION;
        }
        let stamp = OutputBatch::stamp();
        if stamp != 0 {
            self.inherit_clock(stamp);
        }
    }

    #[inline]
    pub fn occupied_len(&self) -> usize {
        self.occ as usize
    }
    #[inline]
    pub fn from_vec(inner: Vec<T>, occ: usize) -> Self {
        Self {
            len: columns32(inner.len()),
            occ: columns32(occ),
            data: RowData::Owned(inner),
            ..Self::default()
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.len as usize
    }
    #[inline]
    pub fn last(&self) -> Option<T::View<'_>> {
        self.len()
            .checked_sub(1)
            .map(|column| self.cell(Column(column)))
    }
    #[inline]
    pub fn iter(&self) -> RowIter<'_, T> {
        let stored = match &self.data {
            RowData::Screen(row) | RowData::Packed(row) => StoredIter::Packed(row.iter_cells()),
            RowData::Owned(cells) | RowData::Rejected(cells) => StoredIter::Dense(CellIter(cells.iter())),
        };
        let tail_len = self.len() - stored.len();
        RowIter {
            stored,
            tail: if tail_len > 0 { self.last() } else { None },
            tail_len,
        }
    }
    /// Columns after this prefix repeat the final stored cell.
    pub fn stored_columns(&self) -> usize {
        self.data.len()
    }

    /// Exact ASCII columns when available; the last byte repeats through the logical tail.
    pub fn ascii_prefix(&self) -> Option<&str> {
        self.data.stored()?.ascii_prefix()
    }

    pub(super) fn archive_text(&self) -> Option<(&str, bool)> {
        self.data.stored()?.archive_text()
    }

    pub(super) fn heap_bytes(&self) -> usize {
        match &self.data {
            RowData::Owned(cells) | RowData::Rejected(cells) => cells.capacity() * std::mem::size_of::<T>(),
            RowData::Screen(row) | RowData::Packed(row) => row.bytes() - std::mem::size_of::<T::History>(),
        }
    }

    pub fn is_clear(&self) -> bool
    where
        T: GridCell,
    {
        if self.occ < self.len {
            return self.last().is_none_or(|cell| cell.is_empty())
                && (self.occ == 0 || self.iter().take(self.occupied_len().min(self.data.len()))
                    .all(|cell| cell.is_empty()));
        }
        // An implicit tail repeats the final stored cell, so inspecting it again adds no data.
        match &self.data {
            RowData::Screen(row) | RowData::Packed(row) => row.iter_cells().all(|cell| cell.is_empty()),
            RowData::Owned(cells) | RowData::Rejected(cells) => cells.iter().all(GridCell::is_empty),
        }
    }

    #[inline]
    pub(super) fn make_dense(&mut self) {
        if !matches!(&self.data, RowData::Owned(cells) if cells.len() == self.len()) {
            self.expand();
        }
    }

    // Reflow edits owned cells, but should not permanently enlarge the active grid.
    pub(super) fn prepare_screen(&mut self) {
        if matches!(self.data, RowData::Screen(_)) {
            return;
        }
        self.make_dense();
        if let RowData::Owned(cells) = &self.data
            && let Some(screen) = T::History::screen_from_cells(cells)
        {
            self.data = RowData::Screen(screen);
        }
    }

    #[cold]
    #[inline(never)]
    fn expand(&mut self) {
        let mut cells = match &mut self.data {
            RowData::Packed(row) | RowData::Screen(row) => row.decode(0..row.len()),
            RowData::Owned(cells) | RowData::Rejected(cells) => std::mem::take(cells),
        };
        if cells.len() < self.len() {
            cells.resize(self.len(), cells.last().unwrap().clone());
        }
        self.data = RowData::Owned(cells);
    }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        self.invalidate_content();
        self.make_dense();
        self.occ = self.len;
        self.data.owned_mut()
    }

    /// Bounded writes preserve the dirty-cell bound used by reset and compaction.
    #[inline]
    pub fn cells_mut(&mut self, range: std::ops::Range<usize>) -> &mut [T] {
        self.invalidate_content();
        self.make_dense();
        self.occ = max(self.occ, columns32(range.end));
        &mut self.data.owned_mut()[range]
    }

    /// A UTF-8 span's cell count is known only after writing its printable prefix.
    pub(crate) fn write_prefix(&mut self, start: usize, write: impl FnOnce(&mut [T]) -> usize) -> usize {
        self.make_dense();
        let count = write(&mut self.data.owned_mut()[start..]);
        if count != 0 {
            self.invalidate_content();
            self.occ = max(self.occ, columns32(start + count));
        }
        count
    }

    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.invalidate_content();
        self.make_dense();
        self.occ = self.len;
        self.data.owned_mut().last_mut()
    }

    pub fn append(&mut self, vec: &mut Vec<T>)
    where
        T: GridCell,
    {
        self.invalidate_content();
        self.make_dense();
        self.data.owned_mut().append(vec);
        self.len = columns32(self.data.len());
        self.occ = self.len;
    }

    pub fn append_front(&mut self, mut vec: Vec<T>) {
        self.invalidate_content();
        self.make_dense();
        self.occ = columns32(self.occupied_len() + vec.len());
        vec.append(self.data.owned_mut());
        self.data = RowData::Owned(vec);
        self.len = columns32(self.data.len());
    }

    pub fn front_split_off(&mut self, at: usize) -> Vec<T> {
        self.invalidate_content();
        self.make_dense();
        self.occ = self.occ.saturating_sub(columns32(at));
        let mut split = self.data.owned_mut().split_off(at);
        std::mem::swap(&mut split, self.data.owned_mut());
        self.len = columns32(self.data.len());
        split
    }

    /// Return the previous writable allocation for the newly exposed screen row.
    pub(super) fn compact(&mut self) -> Option<(RowData<T>, usize)> {
        self.compact_reusing(None)
    }

    pub(super) fn compact_reusing(&mut self, reuse: Option<T::History>) -> Option<(RowData<T>, usize)> {
        self.compact_into(reuse, None)
    }

    pub(super) fn compact_into(&mut self, reuse: Option<T::History>, mut writer: Option<&mut PageWriter>) -> Option<(RowData<T>, usize)> {
        let len = self.len();
        let occ = self.occupied_len();
        if len == 0 {
            return None;
        }
        if let RowData::Screen(screen) = &self.data {
            if let Some(history) = writer.as_mut().and_then(|out| screen.pack_page(occ, out))
                .or_else(|| screen.pack_screen(occ, reuse)) {
                return Some((std::mem::replace(&mut self.data, RowData::Packed(history)), occ));
            }
            // High-entropy screen data is already in its most compact representation.
            let RowData::Screen(screen) = self.take_data() else { unreachable!() };
            self.data = RowData::Packed(screen);
            return None;
        }
        // Narrowing can leave a boxed run table larger than the literal prefix.
        if let RowData::Packed(packed) = &self.data
            && !packed.is_dense_fallback()
            && self.heap_bytes() >= packed.len() * std::mem::size_of::<T>()
        {
            self.data = RowData::Owned(packed.decode(0..packed.len()));
        }
        let RowData::Owned(cells) = &self.data else { return None };
        if cells.len() < len {
            return None;
        }
        let tail = cells.last().unwrap();
        let keep = cells[..occ.min(len - 1)].iter().rposition(|cell| cell != tail).map_or(1, |i| i + 2);
        let prefix = &cells[..keep];
        let data = if let Some(packed) = writer.and_then(|out| T::History::pack_cells(prefix, out))
            .or_else(|| T::History::encode(prefix, reuse))
            .or_else(|| T::History::dense_fallback(prefix))
        {
            RowData::Packed(packed)
        } else if len - keep >= (len / 4).max(4) {
            RowData::Owned(prefix.to_vec())
        } else {
            let RowData::Owned(cells) = self.take_data() else { unreachable!() };
            self.data = RowData::Rejected(cells);
            return None;
        };
        Some((std::mem::replace(&mut self.data, data), occ))
    }

    fn take_data(&mut self) -> RowData<T> {
        std::mem::replace(&mut self.data, RowData::Owned(Vec::new()))
    }

    pub fn shrink(&mut self, columns: usize) -> Option<Vec<T>>
    where
        T: GridCell,
    {
        if self.len() <= columns {
            return None;
        }
        self.invalidate_content();
        // Removed columns may contain all the attributes that made packing unprofitable.
        if matches!(&self.data, RowData::Rejected(_) | RowData::Screen(_))
            || self.data.stored().is_some_and(HistoryStorage::is_dense_fallback)
        {
            self.make_dense();
        }
        let old_len = self.len();
        if let RowData::Packed(packed) = &mut self.data {
            let stored = packed.len();
            let end = if packed.cell(stored - 1).is_empty() {
                stored
            } else {
                old_len
            };
            let tail = packed.cell(stored - 1);
            let mut removed: Vec<T> = if columns >= stored - 1 && tail.is_empty() {
                Vec::new()
            } else {
                let mut removed = packed.decode(columns.min(stored)..stored);
                if end > stored {
                    removed.resize(end - columns, tail.into_owned());
                }
                removed
            };
            let kept = removed
                .iter()
                .rposition(|cell| !cell.is_empty())
                .map_or(0, |i| i + 1);
            removed.truncate(kept);
            packed.truncate(columns);
            self.len = columns32(columns);
            self.occ = min(self.occ, columns32(columns));
            return (!removed.is_empty()).then_some(removed);
        }
        let cells = self.data.owned_mut();
        let compact = cells.len() < old_len;
        let mut new_row = if compact && columns >= cells.len() {
            let tail = cells.last().unwrap();
            if tail.is_empty() {
                Vec::new()
            } else {
                vec![tail.clone(); old_len - columns]
            }
        } else {
            let mut removed = cells.split_off(columns);
            // Default implicit columns disappear without ever becoming allocated cells.
            // Nonempty tails still participate in upstream's reflow semantics in full.
            if compact
                && let Some(tail) = removed.last()
                && !tail.is_empty()
            {
                removed.resize(old_len - columns, tail.clone());
            }
            removed
        };
        let index = new_row
            .iter()
            .rposition(|c| !c.is_empty())
            .map_or(0, |i| i + 1);
        new_row.truncate(index);
        self.len = columns32(columns);
        self.occ = min(self.occ, columns32(columns));
        if new_row.is_empty() {
            None
        } else {
            Some(new_row)
        }
    }
}

impl<T: GridCell + Default> Row<T> {
    pub fn grow(&mut self, columns: usize) {
        if self.len() >= columns {
            return;
        }
        self.invalidate_content();
        // A colored tail becomes interior content when new default columns follow it.
        let nondefault_tail = self.last().is_some_and(|cell| cell.into_owned() != T::default());
        if nondefault_tail {
            self.occ = self.len;
        }
        if let RowData::Packed(packed) = &mut self.data {
            if !nondefault_tail {
                self.len = columns32(columns);
                return;
            }
            if !packed.is_dense_fallback() {
                packed.extend_tail(self.len as usize);
            }
            if packed.push(T::default()) {
                self.len = columns32(columns);
                return;
            }
        }
        // New columns are default cells, not necessarily the existing tail's background.
        if self.data.len() == self.len() || nondefault_tail {
            self.make_dense();
            self.data.owned_mut().resize_with(columns, T::default);
        }
        self.len = columns32(columns);
    }
}

impl<T: GridCell> Row<T> {
    /// In-place erasure can preserve a blank row's identity. Recycling a
    /// buffer for a different logical line must still go through reset.
    pub(super) fn erase_in_place<D>(&mut self, template: &T) -> bool
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        if self.occ == 0
            && self.last().is_none_or(|c| c.into_owned().discriminant() == template.discriminant())
        {
            return false;
        }
        self.reset(template);
        true
    }

    #[inline]
    pub fn reset<D>(&mut self, template: &T)
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        self.identity = next_row_identity();
        self.revision = OutputBatch::stamp();
        let len = self.len();
        let occ = self.occupied_len();
        if len == 0 {
            self.occ = 0;
            return;
        }
        if let RowData::Screen(screen) = &mut self.data {
            screen.reset_screen(occ, template);
        } else if self.data.len() != len || matches!(self.data, RowData::Packed(_)) {
            // Discard evicted content without decoding or filling from the previous tail.
            if let Some(mut screen) = T::History::screen(len) {
                screen.reset_screen(0, template);
                self.data = RowData::Screen(screen);
            } else {
                let mut blank = template.clone();
                blank.reset(template);
                self.data = RowData::Owned(vec![blank; len]);
            }
        } else {
            self.make_dense();
            let cells = self.data.owned_mut();
            let dirty = if cells[len - 1].discriminant() != template.discriminant() { len } else { occ };
            for item in &mut cells[..dirty] {
                item.reset(template);
            }
        }
        self.occ = 0;
    }

    #[inline]
    pub(super) fn recycle<D>(&mut self, buffer: RowData<T>, occ: usize, template: &T)
    where
        T: ResetDiscriminant<D>,
        D: PartialEq,
    {
        self.len = columns32(buffer.len());
        self.data = buffer;
        self.occ = columns32(occ);
        self.reset(template);
    }

    pub(super) fn take_history(&mut self) -> Option<T::History> {
        if !matches!(self.data, RowData::Packed(_)) {
            return None;
        }
        let RowData::Packed(packed) = self.take_data() else { unreachable!() };
        Some(packed)
    }

    #[inline(always)]
    pub(super) fn cell_with_cursor(&self, index: Column, cursor: &mut HistoryCursor) -> T::View<'_> {
        assert!(index.0 < self.len());
        match &self.data {
            RowData::Screen(row) | RowData::Packed(row) => row.cell_with_cursor(index.0.min(row.len() - 1), cursor),
            RowData::Owned(cells) | RowData::Rejected(cells) => cells[index.0.min(cells.len() - 1)].view(),
        }
    }

    #[inline]
    pub fn cell(&self, index: Column) -> T::View<'_> {
        self.cell_with_cursor(index, &mut HistoryCursor::default())
    }

    #[inline]
    pub fn cell_mut(&mut self, index: Column) -> &mut T {
        self.invalidate_content();
        self.make_dense();
        self.occ = max(self.occ, columns32(index.0 + 1));
        &mut self.data.owned_mut()[index.0]
    }
}

pub struct RowIter<'a, T: GridCell> {
    stored: StoredIter<'a, T>,
    tail: Option<T::View<'a>>,
    tail_len: usize,
}

enum StoredIter<'a, T: GridCell> {
    Dense(CellIter<'a, T>),
    Packed(<T::History as HistoryStorage<T>>::Iter<'a>),
}

impl<'a, T: GridCell> Iterator for StoredIter<'a, T> {
    type Item = T::View<'a>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Dense(iter) => iter.next(),
            Self::Packed(iter) => iter.next(),
        }
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        match self {
            Self::Dense(iter) => iter.nth(n),
            Self::Packed(iter) => iter.nth(n),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Dense(iter) => iter.size_hint(),
            Self::Packed(iter) => iter.size_hint(),
        }
    }
}
impl<T: GridCell> DoubleEndedIterator for StoredIter<'_, T> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Dense(iter) => iter.next_back(),
            Self::Packed(iter) => iter.next_back(),
        }
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        match self {
            Self::Dense(iter) => iter.nth_back(n),
            Self::Packed(iter) => iter.nth_back(n),
        }
    }
}
impl<T: GridCell> ExactSizeIterator for StoredIter<'_, T> {}

impl<'a, T: GridCell> Iterator for RowIter<'a, T> {
    type Item = T::View<'a>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(cell) = self.stored.next() {
            return Some(cell);
        }
        self.tail_len = self.tail_len.checked_sub(1)?;
        self.tail
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        let stored = self.stored.len();
        let cell = self.stored.nth(n);
        if n < stored {
            return cell;
        }
        let skip = n - stored;
        if skip < self.tail_len {
            self.tail_len -= skip + 1;
            self.tail
        } else {
            self.tail_len = 0;
            None
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.stored.len() + self.tail_len;
        (len, Some(len))
    }
    fn fold<B, F>(self, value: B, mut f: F) -> B
    where
        F: FnMut(B, Self::Item) -> B,
    {
        let value = match self.stored {
            StoredIter::Dense(iter) => iter.fold(value, &mut f),
            StoredIter::Packed(iter) => iter.fold(value, &mut f),
        };
        match self.tail {
            Some(tail) => std::iter::repeat_n(tail, self.tail_len).fold(value, f),
            None => value,
        }
    }
}
impl<T: GridCell> DoubleEndedIterator for RowIter<'_, T> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.tail_len != 0 {
            self.tail_len -= 1;
            self.tail
        } else {
            self.stored.next_back()
        }
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        if n < self.tail_len {
            self.tail_len -= n + 1;
            self.tail
        } else {
            let skip = n - self.tail_len;
            self.tail_len = 0;
            self.stored.nth_back(skip)
        }
    }
}
impl<T: GridCell> ExactSizeIterator for RowIter<'_, T> {}

impl<'a, T: GridCell> IntoIterator for &'a Row<T> {
    type IntoIter = RowIter<'a, T>;
    type Item = T::View<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a, T: GridCell> IntoIterator for &'a mut Row<T> {
    type IntoIter = std::slice::IterMut<'a, T>;
    type Item = &'a mut T;
    fn into_iter(self) -> Self::IntoIter {
        self.as_mut_slice().iter_mut()
    }
}

// Reference recordings retain the existing logical-cell format, irrespective of storage shape.
#[cfg(feature = "serde")]
impl<T: GridCell + serde::Serialize> serde::Serialize for Row<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        struct Cells<'a, T: GridCell>(&'a Row<T>);
        impl<T: GridCell + serde::Serialize> serde::Serialize for Cells<'_, T> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_seq(self.0.iter().map(CellView::into_owned))
            }
        }
        let mut state = serializer.serialize_struct("Row", 2)?;
        state.serialize_field("inner", &Cells(self))?;
        state.serialize_field("occ", &self.occ)?;
        state.end()
    }
}

#[cfg(feature = "serde")]
impl<'de, T: GridCell + serde::Deserialize<'de>> serde::Deserialize<'de> for Row<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Cells<T> {
            inner: Vec<T>,
            occ: usize,
        }
        let row = Cells::deserialize(d)?;
        if row.occ > row.inner.len() || u32::try_from(row.inner.len()).is_err() {
            return Err(serde::de::Error::custom("invalid terminal row bounds"));
        }
        Ok(Self::from_vec(row.inner, row.occ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{Dimensions, Grid};
    use crate::index::Line;
    use crate::screen::cell::{Cell, Flags, Hyperlink};
    use crate::attributes::{Color, NamedColor};

    #[test]
    fn writable_access_and_reflow_invalidate_row_content_stamps() {
        let cell = |c| Cell { c, ..Cell::default() };
        let cases: &[(&str, fn(&mut Row<Cell>), &str)] = &[
            ("cell", |row| row.cell_mut(Column(1)).c = 'X', "aXc"),
            ("slice", |row| row.as_mut_slice()[0].c = 'X', "Xbc"),
            ("range", |row| row.cells_mut(1..2)[0].c = 'X', "aXc"),
            ("last", |row| row.last_mut().unwrap().c = 'X', "abX"),
            ("append", |row| row.append(&mut vec![Cell { c: 'X', ..Cell::default() }]), "abcX"),
            ("prepend", |row| row.append_front(vec![Cell { c: 'X', ..Cell::default() }]), "Xabc"),
            ("split", |row| { row.front_split_off(1); }, "bc"),
            ("shrink", |row| { row.shrink(2); }, "ab"),
            ("grow", |row| row.grow(4), "abc "),
            ("reset", |row| row.reset(&Cell::default()), "   "),
            ("recycle", |row| row.recycle(RowData::Owned(vec![Cell::default(); 4]), 0, &Cell::default()), "    "),
        ];
        for &(name, mutate, expected) in cases {
            let mut row = Row::from_vec("abc".chars().map(cell).collect(), 3);
            let before = (row.identity(), row.revision());
            mutate(&mut row);
            assert_eq!(row.iter().map(|cell| cell.c).collect::<String>(), expected, "{name}");
            assert_ne!((row.identity(), row.revision()), before, "{name}");
        }
    }

    #[test]
    fn version_wrap_cannot_alias_an_old_content_stamp() {
        let mut row = Row::<Cell>::new(2);
        let original = (row.identity(), row.revision());
        row.revision = u64::MAX;
        row.cell_mut(Column(0)).c = 'X';
        assert_ne!((row.identity(), row.revision()), original);
        assert_eq!(row.cell(Column(0)).c, 'X');
    }

    #[test]
    fn compact_reads_and_mutation_preserve_styles_width_and_identity() {
        let mut tail = Cell {
            bg: Color::Named(NamedColor::Red),
            ..Cell::default()
        };
        tail.set_hyperlink(Some(Hyperlink::new(
            Some("tail"),
            "https://example.test".into(),
        )));
        let mut row = Row::from_vec(vec![tail.clone(); 120], 120);
        row.cell_mut(Column(0)).c = '界';
        row.cell_mut(Column(0)).flags = Flags::WIDE_CHAR;
        row.cell_mut(Column(1)).flags = Flags::WIDE_CHAR_SPACER;
        row.cell_mut(Column(2)).c = 'e';
        row.cell_mut(Column(2)).push_zerowidth('\u{301}');
        let identity = row.identity();
        let revision = row.revision();
        let buffer = row.compact().unwrap().0;
        assert_eq!(row.stored_columns(), 4);
        assert_eq!(row.heap_bytes(), 4 * std::mem::size_of::<Cell>());
        assert_eq!(buffer.len(), 120);
        assert_eq!(row.len(), 120);
        assert_eq!(row.cell(Column(0)).c, '界');
        assert_eq!(row.cell(Column(1)).flags, Flags::WIDE_CHAR_SPACER);
        assert_eq!(row.cell(Column(2)).zerowidth(), Some(&['\u{301}'][..]));
        assert!(row.iter().skip(3).all(|cell| cell == &tail));
        assert!(row.iter().rev().take(117).all(|cell| cell == &tail));
        assert_eq!(row.stored_columns(), 4, "reading must not expand history");
        row.make_dense();
        assert_eq!(row.revision(), revision);
        row.cell_mut(Column(118)).flags.insert(Flags::UNDERLINE);
        assert_ne!(row.revision(), revision);
        assert_eq!(row.cell(Column(117)), tail);
        assert!(row.cell(Column(118)).flags.contains(Flags::UNDERLINE));
        assert_eq!(row.cell(Column(119)), tail);
        assert_eq!(row.identity(), identity);
    }

    #[test]
    fn resize_keeps_old_colored_tail_but_adds_default_columns() {
        for colored in [false, true] {
            let tail = Cell {
                bg: if colored {
                    Color::Named(NamedColor::Blue)
                } else {
                    Color::Named(NamedColor::Background)
                },
                ..Cell::default()
            };
            let mut row = Row::from_vec(vec![tail.clone(); 120], 120);
            row.cell_mut(Column(0)).c = 'x';
            drop(row.compact());
            assert_eq!(row.shrink(80), colored.then(|| vec![tail.clone(); 40]));
            row.grow(240);
            assert_eq!(row.cell(Column(0)).c, 'x');
            assert!(row.iter().skip(1).take(79).all(|cell| cell == &tail));
            assert!(row.iter().skip(80).all(|cell| cell == &Cell::default()));
            drop(row.compact());
            assert_eq!(row.shrink(80), None);
            drop(row.compact());
            assert_eq!(row.stored_columns(), 2);
            assert!(row.iter().skip(1).all(|cell| cell == &tail));

            // A reset row can have zero occupied columns and a colored tail.
            let mut live = Row::<Cell>::new(4);
            live.reset(&tail);
            live.grow(8);
            assert!(live.iter().take(4).all(|cell| cell == tail));
            assert!(live.iter().skip(4).all(|cell| cell == Cell::default()));
            live.clear_cells(0..8, Cell::default().bg);
            assert!(live.iter().all(|cell| cell == Cell::default()));
        }
    }

    #[test]
    fn scrolling_recycles_dense_screen_allocation_and_bounds_history_memory() {
        let buffer_ptr = |row: &Row<Cell>| match &row.data {
            RowData::Owned(cells) => cells.as_ptr().cast::<()>(),
            RowData::Screen(screen) => screen.cores().unwrap().as_ptr().cast::<()>(),
            _ => panic!("expected a writable screen buffer"),
        };
        let mut grid = Grid::<Cell>::new(3, 400, 20);
        for line in [Line(0), Line(1)] {
            assert_eq!(grid[line].heap_bytes(), 0);
            grid[line].write_ascii(0, "seed", &Cell::default());
            assert_eq!(grid[line].heap_bytes(), 400 * 16);
        }
        for line in 0..80 {
            // Distinct batch times without sleeping or requiring a visible viewport.
            let _batch = OutputBatch::begin();
            BATCH_CLOCK.set((line as u64 + 1) << CLOCK_SHIFT);
            grid[Line(2)].cell_mut(Column(0)).c = char::from(b'A' + (line % 26) as u8);
            let leaving_identity = grid[Line(0)].identity();
            let buffer = buffer_ptr(&grid[Line(0)]);
            grid.scroll_up::<Color>(&(Line(0)..Line(3)), 1);
            assert_eq!(grid[Line(-1)].identity(), leaving_identity);
            assert_eq!(buffer_ptr(&grid[Line(2)]), buffer);
            assert_eq!(grid[Line(2)].cell(Column(0)), Cell::default());
        }
        assert_eq!(grid.history_size(), 20);
        assert_eq!(grid[Line(-1)].cell(Column(0)).c, 'Z');
        assert_eq!(grid[Line(-1)].output_millis(), Some(77));
        assert_eq!(grid[Line(0)].output_millis(), Some(78));
        assert_eq!(grid[Line(1)].output_millis(), Some(79));
        let stored: usize = (-20..0).map(|line| grid[Line(line)].heap_bytes()).sum();
        assert!(
            stored <= 40 * std::mem::size_of::<Cell>(),
            "short history must not retain full-width allocations: {stored}"
        );
        grid.resize(true, 5, 400);
        assert_eq!(grid[Line(0)].cell(Column(0)).c, 'Y');
        assert_eq!(grid[Line(1)].cell(Column(0)).c, 'Z');
        assert_eq!(grid[Line(0)].output_millis(), Some(76));
        assert_eq!(grid[Line(1)].output_millis(), Some(77));
        assert_eq!(grid[Line(0)].stored_columns(), 400);
        grid[Line(0)].cell_mut(Column(399)).c = '!';
        assert_eq!(grid[Line(0)].cell(Column(399)).c, '!');
    }

    #[cfg(feature = "serde")]
    #[test]
    fn compact_row_serializes_logical_cells_without_expanding_storage() {
        let mut row = Row::from_vec(vec![1_usize, 0, 0, 0, 0, 0, 0, 0], 1);
        drop(row.compact());
        assert_eq!(
            serde_json::to_string(&row).unwrap(),
            "{\"inner\":[1,0,0,0,0,0,0,0],\"occ\":1}"
        );
        assert_eq!(row.stored_columns(), 2);
        let loaded: Row<usize> =
            serde_json::from_str("{\"inner\":[1,0,0,0,0,0,0,0],\"occ\":1}").unwrap();
        assert_eq!(loaded, row);
    }

    #[test]
    fn text_history_cursors_preserve_columns_in_both_directions_and_on_mutation() {
        let mut cells: Vec<Cell> = (0..400)
            .map(|i| Cell {
                c: ['a', 'é', 'λ', 'z'][i % 4],
                fg: if i < 200 {
                    Color::Indexed(2)
                } else {
                    Color::Indexed(3)
                },
                ..Cell::default()
            })
            .collect();
        cells[10].c = '界';
        cells[10].flags = Flags::WIDE_CHAR;
        cells[11].c = ' ';
        cells[11].flags = Flags::WIDE_CHAR_SPACER;
        cells[12].push_zerowidth('\u{301}');
        cells[20].set_hyperlink(Some(Hyperlink::new(
            Some("text"),
            "https://example.test/text".into(),
        )));
        cells[21].set_underline_color(Some(Color::Indexed(9)));
        cells[399].flags = Flags::WRAPLINE;
        let mut row = Row::from_vec(cells, 400);
        drop(row.compact());
        assert!(row.data.stored().unwrap().bytes() < 2000);
        assert_eq!(
            row.iter().map(|cell| cell.c).collect::<String>(),
            format!("aéλzaéλzaé界 {}", "aéλz".repeat(97))
        );
        assert_eq!(
            row.cell(Column(20)).hyperlink().unwrap().uri(),
            "https://example.test/text"
        );
        assert_eq!(
            row.cell(Column(21)).underline_color(),
            Some(Color::Indexed(9))
        );
        let mut grid = Grid::<Cell>::new(2, 400, 0);
        grid[Line(0)] = row.clone();
        grid[Line(1)] = row.clone();
        let mut walk = grid.iter_from(crate::index::Point::new(Line(0), Column(399)));
        assert_eq!(walk.next().unwrap().c, 'a');
        use crate::grid::BidirectionalIterator;
        assert_eq!(walk.prev().unwrap().flags, Flags::WRAPLINE);
        assert_eq!(walk.prev().unwrap().c, 'λ');
        assert_eq!(walk.next().unwrap().c, 'z');
        assert_eq!(walk.next().unwrap().fg, Color::Indexed(2));
        let mut iter = row.iter();
        assert_eq!(iter.next().unwrap().c, 'a');
        assert_eq!(iter.next_back().unwrap().flags, Flags::WRAPLINE);
        assert_eq!(iter.nth(9).unwrap().c, '界');
        assert_eq!(iter.next().unwrap().flags, Flags::WIDE_CHAR_SPACER);
        assert_eq!(iter.next().unwrap().zerowidth(), Some(&['\u{301}'][..]));
        assert_eq!(iter.nth_back(198).unwrap().fg, Color::Indexed(3));
        assert_eq!(iter.next_back().unwrap().fg, Color::Indexed(2));
        for (i, cell) in row.iter().enumerate().skip(13).take(386) {
            assert_eq!(cell.c, ['a', 'é', 'λ', 'z'][i % 4]);
        }
        for (i, cell) in row.iter().enumerate().rev().skip(1).take(386) {
            assert_eq!(cell.c, ['a', 'é', 'λ', 'z'][i % 4]);
        }
        row.cell_mut(Column(200)).c = '!';
        row.cell_mut(Column(12)).push_zerowidth('\u{302}');
        assert_eq!(
            row.cell(Column(12)).zerowidth(),
            Some(&['\u{301}', '\u{302}'][..])
        );
        assert_eq!(
            grid[Line(0)].cell(Column(12)).zerowidth(),
            Some(&['\u{301}'][..])
        );
        assert_eq!(row.cell(Column(199)).c, 'z');
        assert_eq!(row.cell(Column(200)).c, '!');
        assert_eq!(row.cell(Column(201)).c, 'é');
        drop(row.compact());
        let removed = row.shrink(200).unwrap();
        assert_eq!(removed[0].c, '!');
        assert_eq!(removed[199].flags, Flags::WRAPLINE);
        row.grow(400);
        assert_eq!(row.cell(Column(199)).fg, Color::Indexed(2));
        assert!(row.iter().skip(200).all(|cell| cell == Cell::default()));
    }

    #[test]
    fn default_ascii_retains_only_text_across_ring_growth_and_recycling() {
        let mut grid = Grid::<Cell>::new(3, 120, 3_011);
        let style = Cell::default();
        let line = |n: usize| format!("{n:0119}x");
        for n in 0..3_150 {
            let text = line(n);
            grid.scroll_up_ascii(&(Line(0)..Line(3)), 1, &style, |_| Some(&text));
        }
        assert_eq!(grid.history_size(), 3_011);
        for i in 0..3_011 {
            let row = &grid[Line(i - 3_011)];
            let expected = line(i as usize + 139);
            assert_eq!(row.ascii_prefix(), Some(expected.as_str()));
            assert_eq!(row.heap_bytes(), 120);
            assert_eq!(row.occupied_len(), 120);
        }
        let row = &mut grid[Line(0)];
        assert_eq!(row.heap_bytes(), 0, "direct history writes need no visible cell buffer");
        row.write_ascii(0, "x", &style);
        assert_eq!(row.heap_bytes(), 120 * 16);
        for (dst, byte) in row.cells_mut(0..120).iter_mut().zip(line(3_150).bytes()) {
            dst.c = char::from(byte);
        }
        grid.scroll_up::<Color>(&(Line(0)..Line(3)), 1);
        let last = &grid[Line(-1)];
        assert_eq!(last.ascii_prefix(), Some(line(3_150).as_str()));
        assert_eq!(last.heap_bytes(), 120);
        assert_eq!(grid[Line(-3_011)].ascii_prefix(), Some(line(140).as_str()));
        // A cloned viewport pins the old page while the live grid evicts it.
        let pinned = grid.clone();
        for n in 3_151..4_175 {
            let text = line(n);
            grid.scroll_up_ascii(&(Line(0)..Line(3)), 1, &style, |_| Some(&text));
        }
        assert_eq!(pinned[Line(-3_011)].ascii_prefix(), Some(line(140).as_str()));
        assert_eq!(grid[Line(-3_011)].ascii_prefix(), Some(line(1164).as_str()));
        assert_eq!(grid[Line(-1)].ascii_prefix(), Some(line(4174).as_str()));
    }

    #[test]
    fn plain_ascii_history_respects_later_edits_and_nondefault_tails() {
        let mut grid = Grid::<Cell>::new(5, 260, 16);
        let text = format!("{}XY{}Z", "a".repeat(127), "b".repeat(128));
        let style = Cell::default();
        for line in 0..4 {
            grid[Line(line)].write_ascii(0, &text, &style);
        }
        // A changed attribute alone must invalidate the plain-text path.
        grid[Line(1)].mark_wrapped(Column(259));
        grid[Line(2)].write_core_prefix(127, |cells| {
            cells[0].c = '界';
            cells[0].flags = Flags::WIDE_CHAR;
            cells[1].c = ' ';
            cells[1].flags = Flags::WIDE_CHAR_SPACER;
            2
        });
        grid[Line(3)].clear_cells(0..260, Color::Indexed(5));
        grid[Line(3)].write_ascii(0, "ok", &style);

        grid.scroll_up::<Color>(&(Line(0)..Line(5)), 4);
        assert_eq!(grid[Line(-4)].ascii_prefix().unwrap(), format!("{text} "));
        assert!(grid[Line(-3)].last().unwrap().flags.contains(Flags::WRAPLINE));
        assert_eq!(grid[Line(-2)].cell(Column(127)).c, '界');
        assert_eq!(grid[Line(-2)].cell(Column(128)).flags, Flags::WIDE_CHAR_SPACER);
        assert_eq!(grid[Line(-2)].cell(Column(129)).c, 'b');
        assert_eq!(grid[Line(-1)].cell(Column(1)).c, 'k');
        assert_eq!(grid[Line(-1)].last().unwrap().bg, Color::Indexed(5));
    }

    #[test]
    fn styled_ascii_keeps_wrap_and_blank_tail_out_of_the_run_table() {
        let mut row = Row::<Cell>::new(120);
        let style = Cell { fg: Color::Indexed(42), flags: Flags::BOLD, ..Cell::default() };
        let mut writer = crate::history::PageWriter::default();
        drop(row.pack_ascii("build passed", &style, None, &mut writer));
        writer.publish();
        assert_eq!(row.heap_bytes(), 13);
        assert_eq!(row.cell(Column(11)).fg, style.fg);
        assert_eq!(row.cell(Column(12)), Cell::default());
        assert_eq!(row.cell(Column(119)), Cell::default());
        row.shrink(10);
        row.grow(120);
        assert_eq!(row.cell(Column(9)).flags, Flags::BOLD);
        assert_eq!(row.cell(Column(10)), Cell::default());

        let mut wrapped = Row::from_vec(vec![Cell { c: 'x', ..style }; 120], 120);
        wrapped.mark_wrapped(Column(119));
        drop(wrapped.compact());
        assert_eq!(wrapped.heap_bytes(), 120);
        assert_eq!(wrapped.cell(Column(118)).flags, Flags::BOLD);
        assert_eq!(wrapped.cell(Column(119)).flags, Flags::BOLD | Flags::WRAPLINE);
        wrapped.shrink(80);
        assert_eq!(wrapped.last().unwrap().flags, Flags::BOLD);
        wrapped.clear_cells(0..80, Color::Indexed(5));
        assert_eq!(wrapped.heap_bytes(), 80 * 16);
        assert!(wrapped.iter().all(|cell| cell == Cell::from(Color::Indexed(5))));
    }

    #[test]
    fn high_color_edits_resolve_row_local_extras_before_crossing_rows() {
        let packed = |uri: &str| {
            let mut cells: Vec<_> = (0..120).map(|i| Cell {
                c: 'x', fg: Color::Indexed(i), ..Cell::default()
            }).collect();
            cells[5].set_hyperlink(Some(Hyperlink::new(Some("shared"), uri.to_owned())));
            cells[5].set_underline_color(Some(Color::Indexed(42)));
            cells[5].push_zerowidth('\u{301}');
            cells[6].extra = cells[5].extra.clone();
            let mut row = Row::from_vec(cells, 120);
            drop(row.compact());
            assert!(row.heap_bytes() < 120 * 17);
            row
        };
        let mut left = packed("https://example.test/a");
        let mut right = packed("https://example.test/b");
        let copy = right.clone();
        let mut prefix = right.front_split_off(8);
        left.append(&mut prefix);
        left.shift_cells(120, 2, true, Cell::default());
        left.cell_mut(Column(127)).push_zerowidth('\u{302}');
        assert_eq!(left.cell(Column(5)).hyperlink().unwrap().uri(), "https://example.test/a");
        assert_eq!(left.cell(Column(127)).hyperlink().unwrap().uri(), "https://example.test/b");
        assert_eq!(left.cell(Column(127)).underline_color(), Some(Color::Indexed(42)));
        assert_eq!(left.cell(Column(127)).zerowidth(), Some(&['\u{301}', '\u{302}'][..]));
        assert_eq!(copy.cell(Column(5)).zerowidth(), Some(&['\u{301}'][..]));
        assert_eq!(right.cell(Column(0)).fg, Color::Indexed(8));
    }

    #[test]
    fn narrowing_reconsiders_a_previously_high_entropy_row() {
        let cells = (0..400)
            .map(|i| Cell {
                c: char::from(b'a' + (i % 23) as u8),
                fg: if i < 200 {
                    Color::Named(NamedColor::Foreground)
                } else {
                    Color::Indexed((i - 200) as u8)
                },
                ..Cell::default()
            })
            .collect();
        let mut row = Row::from_vec(cells, 400);
        drop(row.compact());
        assert_eq!(row.heap_bytes(), 400 * 16);
        row.shrink(200);
        drop(row.compact());
        assert_eq!(row.len(), 200);
        let bytes = row.heap_bytes();
        assert!(
            bytes < 200 * 12,
            "the retained uniform prefix should be packed: {bytes}"
        );
        for (i, cell) in row.iter().enumerate() {
            assert_eq!(cell.c, char::from(b'a' + (i % 23) as u8));
            assert_eq!(cell.fg, Color::Named(NamedColor::Foreground));
        }
    }
}
