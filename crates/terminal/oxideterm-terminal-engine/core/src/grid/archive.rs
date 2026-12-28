// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only
//! Width-independent directory above the writable ring. Pages end at hard
//! breaks, so an untouched page can skip any number of intermediate widths.

use std::collections::VecDeque;
use std::mem;
use std::sync::OnceLock;

use parking_lot::Mutex;

use super::{CellView, Dimensions, Grid, GridCell, HistoryStorage, Row};
use crate::index::{Column, Line, Point};
use crate::screen::cell::Flags;
use crate::unicode::MeasuredLine;

pub(super) const PAGE_ROWS: usize = 256;
const SEGMENT_CACHE_BYTES: usize = 256 * 1024;

fn wraps<T: GridCell>(row: &Row<T>) -> bool {
    row.last().is_some_and(|cell| cell.flags().contains(Flags::WRAPLINE))
}

/// Pairs of double-width columns with identical geometry share one entry,
/// including across adjacent logical lines with the same wide span.
#[derive(Debug)]
struct WideBand {
    first: u16,
    last: u16,
    start: u16,
    end: u16,
}

#[derive(Debug)]
struct Summary {
    heads: std::ops::RangeInclusive<usize>,
    longest: usize,
    groups: usize,
    // Uniform output (including fixed-width logs) needs no per-line table.
    widths: Vec<u16>,
    wide: Vec<WideBand>,
    // First band of the open logical line, including any wrapped prefix.
    band_start: u16,
    simple: bool,
    placeholders: bool,
}

impl Summary {
    fn empty() -> Self {
        Self {
            heads: 0..=0, longest: 0, groups: 0, widths: Vec::new(),
            simple: true, placeholders: false, wide: Vec::new(), band_start: 0,
        }
    }

    fn measure<T: GridCell>(rows: &[Row<T>]) -> Self {
        let mut summary = Self::empty();
        let mut prefix = 0;
        for row in rows.iter().rev() { prefix = summary.observe(row, prefix, None); }
        summary.finish(rows.len())
    }

    fn observe_utf8(&mut self, text: &str, mut column: usize) {
        const KITTY: char = '\u{10eeee}';
        let bytes = text.as_bytes();
        let mut start = 0;
        // Both markers start at scalar boundaries. No column count is
        // needed for an ordinary narrow record or for the final suffix.
        while self.simple {
            let Some(offset) = memchr::memchr2(0, 0xf4, &bytes[start..]) else { return };
            let at = start + offset;
            column += text[start..at].chars().count();
            if bytes[at] == 0xf4 {
                self.placeholders |= text[at..].starts_with(KITTY);
                start = at + 4;
                column += 1;
                continue;
            }
            // NUL is the second column of a wide cell in compact history.
            self.add_wide(column - 1);
            start = at + 1;
            column += 1;
            // A dense CJK band has one three-byte scalar and one spacer
            // per pair. Avoid restarting the byte search for every cell.
            while matches!(bytes.get(start), Some(0xe0..=0xef))
                && bytes.get(start + 3) == Some(&0) && self.simple
            {
                self.add_wide(column);
                start += 4;
                column += 2;
            }
        }
        // Complex rows use full reflow but still participate in graphics lookup.
        if !self.placeholders {
            self.placeholders = memchr::memchr_iter(0xf4, &bytes[start..])
                .any(|i| text[start + i..].starts_with(KITTY));
        }
    }

    fn observe<T: GridCell>(
        &mut self, row: &Row<T>, prefix: usize, measured: Option<&MeasuredLine<'_>>,
    ) -> usize {
        if prefix == 0 {
            self.heads = if *self.heads.end() == 0 { row.identity()..=row.identity() } else {
                (*self.heads.start()).min(row.identity())..=(*self.heads.end()).max(row.identity())
            };
        }
        let plain = row.archive_text();
        if let Some((text, utf8)) = plain {
            // Direct records exclude Kitty placeholders. Trimming or padding
            // trailing blanks cannot move the measured column intervals.
            if utf8 && !measured.is_some_and(|line| {
                !self.simple || line.visit_wide_bands(|a, b| self.add_band(prefix + a, prefix + b))
            }) {
                self.observe_utf8(text, prefix);
            }
        } else if row.ascii_prefix().is_none() {
            let mut wide = false;
            for (i, cell) in row.iter().take(row.stored_columns()).enumerate() {
                self.placeholders |= cell.is_graphics_placeholder();
                if !self.simple { continue; }
                let flags = *cell.flags();
                if flags.contains(Flags::WIDE_CHAR_SPACER) != wide {
                    self.simple = false;
                    continue;
                }
                wide = flags.contains(Flags::WIDE_CHAR);
                if wide {
                    self.add_wide(prefix + i);
                }
            }
            self.simple &= !wide;
        }
        if plain.is_none() && wraps(row) {
            let spacer = row.last().unwrap().flags().contains(Flags::LEADING_WIDE_CHAR_SPACER);
            return prefix + row.len() - usize::from(spacer);
        }
        let used = if let Some((text, _)) = plain {
            // Both tail markers are single-byte scalars, including on UTF-8 rows.
            let tail = text.as_bytes().iter().rev().take_while(|&&b| matches!(b, b' ' | b'\t')).count();
            if tail == 0 { row.len() } else { row.stored_columns() - tail }
        } else if row.last().is_some_and(|cell| !cell.is_empty()) {
            row.len()
        } else {
            let stored = row.stored_columns();
            (0..stored).rev().find(|&i| !row.cell(Column(i)).is_empty()).map_or(0, |i| i + 1)
        };
        // A completely blank continuation can disappear when widening.
        let width = (prefix + used).max(1);
        self.simple &= width <= u16::MAX as usize && (prefix == 0 || used != 0);
        if self.simple {
            if self.groups != 0 && self.longest != width && self.widths.is_empty() {
                self.widths.resize(self.groups, self.longest as u16);
            }
            if !self.widths.is_empty() {
                self.widths.push(width as u16);
            }
        }
        self.longest = self.longest.max(width);
        if self.simple && self.wide.len() > usize::from(self.band_start) {
            self.finish_bands();
        }
        self.groups += 1;
        0
    }

    fn finish_bands(&mut self) {
        let split = usize::from(self.band_start);
        let count = self.wide.len() - split;
        // Share complete layouts only. A matching suffix of a different
        // layout must not extend unrelated bands into the next group.
        if let Some(start) = split.checked_sub(count)
            && usize::from(self.wide[split - 1].last) + 1 == self.groups
            && (start == 0 || self.wide[start - 1].last != self.wide[split - 1].last)
            && self.wide[start..split].iter().zip(&self.wide[split..]).all(|(prev, next)| {
                prev.last + 1 == next.first && prev.start == next.start && prev.end == next.end
            })
        {
            for band in &mut self.wide[start..split] {
                band.last = self.groups as u16;
            }
            self.wide.truncate(split);
        }
        self.band_start = self.wide.len() as u16;
    }

    fn finish(mut self, count: usize) -> Self {
        if !self.simple {
            self.widths = Vec::new();
            self.wide = Vec::new();
            if self.groups != count {
                // A blank continuation on an exact margin can remain a separate
                // row. Resolve these uncommon layouts with the actual reflow.
                self.longest = usize::MAX;
            }
        } else if self.wide.is_empty() {
            // Without wide pairs only the distribution of lengths matters.
            self.widths.sort_unstable();
        }
        self
    }

    fn add_wide(&mut self, column: usize) {
        self.add_band(column, column + 2);
    }

    fn add_band(&mut self, column: usize, end: usize) {
        if self.groups > u16::MAX as usize || end > u16::MAX as usize {
            self.simple = false;
            return;
        }
        let group = self.groups as u16;
        let start = column as u16;
        let end = end as u16;
        if let Some(band) = self.wide.last_mut()
            && band.first == group && band.end == start
        {
            band.end = end;
        } else if self.wide.len() < PAGE_ROWS {
            self.wide.push(WideBand { first: group, last: group, start, end });
        } else {
            // Bound metadata on adversarial alternating narrow and wide text.
            self.simple = false;
        }
    }

    fn count(&self, columns: usize) -> Option<usize> {
        if columns >= self.longest {
            Some(self.groups)
        } else if !self.simple || columns < 2 {
            None
        } else if !self.wide.is_empty() {
            let mut count = 0;
            let mut bands = self.wide.as_slice();
            let uniform = self.widths.is_empty()
                && bands.iter().all(|b| b.first == 0 && usize::from(b.last) + 1 == self.groups);
            for group in 0..if uniform { 1 } else { self.groups } {
                while bands.first().is_some_and(|b| (b.last as usize) < group) {
                    bands = &bands[1..];
                }
                let width = self.widths.get(group).map_or(self.longest, |w| *w as usize);
                let mut end = columns;
                count += 1;
                while end < width {
                    let split = bands.iter().take_while(|b| b.first as usize <= group).any(|b| {
                        (b.start as usize..b.end as usize).contains(&(end - 1))
                            && (end - 1 - b.start as usize).is_multiple_of(2)
                    });
                    end += columns - usize::from(split);
                    count += 1;
                }
            }
            Some(if uniform { count * self.groups } else { count })
        } else if self.widths.is_empty() {
            Some(self.groups * self.longest.div_ceil(columns))
        } else if self.longest / columns < self.groups {
            // Every line contributes one extra row at each threshold it crosses.
            let mut count = self.groups;
            for end in (columns..self.longest).step_by(columns) {
                count += self.groups - self.widths.partition_point(|&w| w as usize <= end);
            }
            Some(count)
        } else {
            Some(self.widths.iter().map(|&width| (width as usize).div_ceil(columns)).sum())
        }
    }
}

// Preparation is bounded to the small writable ring. A long unterminated
// line can outgrow that ring; it uses the normal hard-break fallback.
#[derive(Debug, Default)]
pub(super) struct Drafts {
    pages: VecDeque<Draft>,
    spare: Vec<(usize, u64)>,
    rows: usize,
}

impl Clone for Drafts {
    fn clone(&self) -> Self { Self::default() }
}

#[derive(Debug)]
struct Draft {
    summary: Summary,
    prefix: usize,
    versions: Vec<(usize, u64)>,
}

impl Drafts {
    fn push<T: GridCell>(&mut self, row: &Row<T>, measured: Option<&MeasuredLine<'_>>) {
        if self.pages.back().is_none_or(|d| d.versions.len() >= PAGE_ROWS && d.prefix == 0) {
            let mut versions = mem::take(&mut self.spare);
            versions.reserve_exact(PAGE_ROWS);
            self.pages.push_back(Draft { summary: Summary::empty(), prefix: 0, versions });
        }
        let draft = self.pages.back_mut().unwrap();
        draft.prefix = draft.summary.observe(row, draft.prefix, measured);
        draft.versions.push((row.identity(), row.revision()));
        self.rows += 1;
    }

    fn take<T: GridCell>(&mut self, rows: &[Row<T>], columns: usize) -> Option<Summary> {
        let draft = self.pages.pop_front()?;
        self.rows -= draft.versions.len();
        let valid = draft.prefix == 0 && draft.versions.len() == rows.len()
            && rows.iter().rev().zip(&draft.versions).all(|(r, v)| {
                r.len() == columns && (r.identity(), r.revision()) == *v
            });
        self.spare = draft.versions;
        self.spare.clear();
        valid.then(|| draft.summary.finish(rows.len()))
    }

    pub(super) fn bytes(&self) -> usize {
        mem::size_of::<Self>() + self.pages.capacity() * mem::size_of::<Draft>()
            + self.spare.capacity() * mem::size_of::<(usize, u64)>()
            + self.pages.iter().map(|p| p.versions.capacity() * mem::size_of::<(usize, u64)>()
                + p.summary.widths.capacity() * mem::size_of::<u16>()
                + p.summary.wide.capacity() * mem::size_of::<WideBand>()).sum::<usize>()
    }
}

type Reflow<T> = fn(Vec<Row<T>>, usize) -> Vec<Row<T>>;

#[derive(Debug)]
struct Page<T: GridCell> {
    start: usize,
    count: usize,
    columns: usize,
    summary: Option<Summary>,
    // Exclusive resize moves the old allocation here. The first reader takes
    // it once; readers then borrow the result without locking or cloning.
    source: Mutex<Vec<Row<T>>>,
    current: OnceLock<Vec<Row<T>>>,
    heap: OnceLock<usize>,
    source_bytes: usize,
    reflow: Reflow<T>,
}

impl<T: GridCell> Clone for Page<T> {
    fn clone(&self) -> Self {
        // A cloned row gets a new identity, so its head bounds must be rebuilt.
        Self::new(self.start, self.rows().to_vec(), self.reflow)
    }
}

impl<T: GridCell> Page<T> {
    fn new(start: usize, rows: Vec<Row<T>>, reflow: Reflow<T>) -> Self {
        let summary = Summary::measure(&rows);
        Self::with_summary(start, rows, reflow, summary)
    }

    fn with_summary(start: usize, rows: Vec<Row<T>>, reflow: Reflow<T>, summary: Summary) -> Self {
        Self {
            start, count: rows.len(), columns: rows[0].len(), summary: Some(summary),
            heap: OnceLock::from(Self::row_bytes(&rows)), current: OnceLock::from(rows),
            source: Mutex::default(), source_bytes: 0, reflow,
        }
    }

    fn row_bytes(rows: &Vec<Row<T>>) -> usize {
        rows.capacity() * mem::size_of::<Row<T>>() + rows.iter().map(Row::heap_bytes).sum::<usize>()
    }

    fn rows(&self) -> &Vec<Row<T>> {
        self.current.get_or_init(|| {
            let source = mem::take(&mut *self.source.lock());
            let rows = (self.reflow)(source, self.columns);
            debug_assert_eq!(rows.len(), self.count);
            let _ = self.heap.set(Self::row_bytes(&rows));
            rows
        })
    }

    fn into_rows(self) -> Vec<Row<T>> {
        self.current.into_inner().unwrap_or_else(|| (self.reflow)(self.source.into_inner(), self.columns))
    }

    fn resize(&mut self, columns: usize, skip: usize) {
        if skip != 0 || self.summary.is_none() {
            self.rows();
            let rows = self.current.get_mut().unwrap();
            rows.truncate(self.count - skip);
            self.count = rows.len();
            self.summary = Some(Summary::measure(rows));
            self.heap.take();
        }
        if let Some(rows) = self.current.take() {
            self.source_bytes = self.heap.take().unwrap_or_else(|| Self::row_bytes(&rows));
            *self.source.get_mut() = rows;
        }
        self.columns = columns;
        if let Some(count) = self.summary.as_ref().unwrap().count(columns) {
            self.count = count;
            return;
        }
        let source = mem::take(self.source.get_mut());
        let rows = (self.reflow)(source, columns);
        self.count = rows.len();
        self.summary = Some(Summary::measure(&rows));
        self.heap = OnceLock::from(Self::row_bytes(&rows));
        self.current = OnceLock::from(rows);
    }
}

#[derive(Clone, Debug)]
pub(super) struct Archive<T: GridCell> {
    pages: VecDeque<Page<T>>,
    // At most one retired page and one page of writer buffers per grid.
    spare_rows: Vec<Row<T>>,
    segments: Vec<std::sync::Arc<OnceLock<String>>>,
    segment_bytes: usize,
    first: usize,
    end: usize,
}

impl<T: GridCell> Archive<T> {
    pub(super) fn len(&self) -> usize { self.end - self.first }

    pub(super) fn take_segment(&mut self) -> Option<std::sync::Arc<OnceLock<String>>> {
        let segment = self.segments.pop()?;
        self.segment_bytes -= segment.get().map_or(0, String::capacity);
        Some(segment)
    }

    pub(super) fn shrink_capacity(&mut self) {
        self.segments = Vec::new();
        self.segment_bytes = 0;
        self.spare_rows = Vec::new();
        self.pages.shrink_to_fit();
    }

    fn locate(&self, distance: usize) -> (usize, usize) {
        assert!(distance <= self.len());
        let index = self.end - distance;
        let page = self.pages.partition_point(|page| page.start <= index) - 1;
        let entry = &self.pages[page];
        (page, entry.count - 1 - (index - entry.start))
    }

    pub(super) fn row(&self, distance: usize) -> &Row<T> {
        let (page, row) = self.locate(distance);
        &self.pages[page].rows()[row]
    }

    pub(super) fn row_mut(&mut self, distance: usize) -> &mut Row<T> {
        let (page, row) = self.locate(distance);
        let entry = &mut self.pages[page];
        entry.rows();
        entry.summary = None;
        entry.heap.take();
        &mut entry.current.get_mut().unwrap()[row]
    }

    pub(super) fn bytes(&self) -> usize {
        mem::size_of::<Self>() + self.segments.capacity() * mem::size_of::<std::sync::Arc<OnceLock<String>>>()
            + self.segments.iter().map(|p| mem::size_of::<OnceLock<String>>() + p.get().map_or(0, String::capacity)).sum::<usize>()
            + self.spare_rows.capacity() * mem::size_of::<Row<T>>()
            + self.pages.capacity() * mem::size_of::<Page<T>>()
            + self.pages.iter().map(|page| {
                let metadata = page.summary.as_ref().map_or(0, |s| {
                    s.widths.capacity() * mem::size_of::<u16>()
                        + s.wide.capacity() * mem::size_of::<WideBand>()
                });
                let rows = if let Some(rows) = page.current.get() {
                    *page.heap.get_or_init(|| Page::row_bytes(rows))
                } else {
                    page.source_bytes
                };
                metadata + rows
            }).sum::<usize>()
    }
}

impl<T: GridCell> Grid<T> {
    pub(super) fn observe_history(&mut self, added: usize, measured: &[MeasuredLine<'_>]) {
        let hot = self.raw.len() - self.lines;
        if !T::REFLOW_HISTORY || self.max_scroll_limit < PAGE_ROWS * 2 || hot > PAGE_ROWS * 4 {
            self.drafts = None;
            return;
        }
        let drafts = self.drafts.get_or_insert_with(Default::default);
        if drafts.rows + added != hot {
            **drafts = Drafts::default();
        }
        for distance in (1..=hot - drafts.rows).rev() {
            // A rebuilt draft may also contain older rows, and a clipped
            // scroll may have retained only the end of the measured slice.
            let line = measured.len().checked_sub(distance).map(|i| &measured[i]);
            drafts.push(&self.raw[Line(-(distance as i32))], line);
        }
    }

    #[inline]
    pub(super) fn hot_top(&self) -> i32 {
        self.lines as i32 - self.raw.len() as i32
    }

    pub(super) fn evict_archive(&mut self, count: usize) -> usize {
        if count == 0 { return 0; }
        let Some(archive) = &mut self.archive else { return 0 };
        let removed = count.min(archive.len());
        archive.first += removed;
        while archive.pages.front().is_some_and(|p| p.start + p.count <= archive.first) {
            let page = archive.pages.pop_front().unwrap();
            // Never materialize a deferred reflow just to recycle its storage.
            if let Some(mut rows) = page.current.into_inner()
                && rows.capacity() <= PAGE_ROWS
            {
                // Rows can span two directory pages. Only the final owner may
                // recycle the backing segment, never a clone or pinned reader.
                for row in &mut rows {
                    if let Some(mut page) = row.take_history().and_then(HistoryStorage::into_page)
                        && archive.segments.len() < PAGE_ROWS
                        && let Some(bytes) = std::sync::Arc::get_mut(&mut page).and_then(OnceLock::get_mut)
                        && bytes.capacity() <= SEGMENT_CACHE_BYTES - archive.segment_bytes
                    {
                        archive.segment_bytes += bytes.capacity();
                        bytes.clear();
                        archive.segments.push(page);
                    }
                }
                rows.clear();
                archive.spare_rows = rows;
            }
        }
        if archive.pages.is_empty() { self.archive = None; }
        removed
    }

    pub(super) fn discard_oldest(&mut self, count: usize) {
        let remaining = count - self.evict_archive(count);
        if remaining != 0 { self.raw.shrink_lines(remaining); }
    }

    pub(super) fn restore_history(&mut self, needed: usize) {
        while self.raw.len() - self.lines < needed {
            let Some(archive) = &mut self.archive else { break };
            let page = archive.pages.pop_back().unwrap();
            let keep = archive.end - page.start.max(archive.first);
            archive.end = page.start;
            let mut rows = page.into_rows();
            rows.truncate(keep);
            self.raw.restore_oldest(rows);
            if archive.pages.is_empty() { self.archive = None; }
        }
    }

    fn row_span(&self, line: Line) -> (usize, bool) {
        let last = self[line].cell(self.last_column());
        let width = self.columns - usize::from(last.flags().contains(Flags::LEADING_WIDE_CHAR_SPACER));
        (width, last.flags().contains(Flags::WRAPLINE))
    }

    /// Anchors survive a width change even when the physical continuation is removed.
    pub(crate) fn logical_position(&self, point: Point) -> Option<(usize, usize)> {
        let mut line = point.line;
        if line < self.topmost_line() || line > self.bottommost_line() { return None; }
        let mut offset = point.column.0.min(self.row_span(line).0.saturating_sub(1));
        while line > self.topmost_line() {
            let (width, wrapped) = self.row_span(line - 1);
            if !wrapped { break; }
            offset += width;
            line -= 1;
        }
        Some((self[line].identity(), offset))
    }

    pub(crate) fn physical_position(&self, mut line: Line, mut offset: usize) -> Option<Point> {
        while line <= self.bottommost_line() {
            let (width, wrapped) = self.row_span(line);
            if offset < width || !wrapped {
                return Some(Point::new(line, Column(offset.min(width.saturating_sub(1)))));
            }
            offset -= width;
            line += 1;
        }
        None
    }

    /// Visit only pages whose range can contain a requested logical head.
    /// Row numbers are relative to the writable screen, just like grid indexing.
    pub fn visit_logical_heads(&self, wanted: &mut [usize], mut visit: impl FnMut(usize, Line)) {
        if wanted.is_empty() { return; }
        wanted.sort_unstable();
        let mut scan = |top: i32, rows: &[Row<T>]| {
            let mut head = true;
            for (offset, row) in rows.iter().rev().enumerate() {
                if head && wanted.binary_search(&row.identity()).is_ok() {
                    visit(row.identity(), Line(top + offset as i32));
                }
                head = !wraps(row);
            }
        };
        if let Some(archive) = &self.archive {
            for page in &archive.pages {
                let skip = archive.first.saturating_sub(page.start);
                if skip == 0 && let Some(summary) = &page.summary {
                    let first = wanted.partition_point(|id| id < summary.heads.start());
                    if wanted.get(first).is_none_or(|id| !summary.heads.contains(id)) { continue; }
                }
                let top = self.hot_top() - (archive.end - page.start - skip) as i32;
                scan(top, &page.rows()[..page.count - skip]);
            }
        }
        let mut head = true;
        for line in self.hot_top()..self.lines as i32 {
            let row = &self.raw[Line(line)];
            if head && wanted.binary_search(&row.identity()).is_ok() {
                visit(row.identity(), Line(line));
            }
            head = !wraps(row);
        }
    }

    pub(crate) fn visit_placeholder_rows(&self, mut visit: impl FnMut(i32)) {
        if let Some(archive) = &self.archive {
            for page in &archive.pages {
                if page.summary.as_ref().is_some_and(|s| !s.placeholders) { continue; }
                let start = self.hot_top() - (archive.end - page.start.max(archive.first)) as i32;
                let end = self.hot_top() - (archive.end - page.start - page.count) as i32;
                for line in start..end { visit(line); }
            }
        }
        for line in self.hot_top()..self.lines as i32 { visit(line); }
    }
}

impl<T: GridCell + Default> Grid<T> {
    pub(super) fn archive_history(&mut self) {
        if !T::REFLOW_HISTORY { return; }
        while self.raw.len() - self.lines >= PAGE_ROWS * 2 {
            let history = self.raw.len() - self.lines;
            // Never strand part of a logical line on the other side of a page.
            // Check the nominal cut first. Bound the retry window on a long
            // unterminated line so every incoming byte cannot rescan its prefix.
            let tail = (PAGE_ROWS + 1).max(history.saturating_sub(2 * PAGE_ROWS));
            let Some(count) = std::iter::once(PAGE_ROWS).chain(tail..=history - PAGE_ROWS)
                .find(|&n| !wraps(&self.raw[Line(-((history - n + 1) as i32))]))
            else { break };
            let archive = self.archive.get_or_insert_with(|| Box::new(Archive {
                pages: VecDeque::new(), first: 0, end: 0, spare_rows: Vec::new(),
                segments: Vec::new(), segment_bytes: 0,
            }));
            let rows = self.raw.detach_oldest(count, self.columns, mem::take(&mut archive.spare_rows));
            // A resize, restore, row edit or delayed hard break may invalidate
            // the draft. Only this exceptional case re-reads the page text.
            let summary = self.drafts.as_deref_mut().and_then(|d| d.take(&rows, self.columns))
                .unwrap_or_else(|| Summary::measure(&rows));
            archive.pages.push_back(Page::with_summary(archive.end, rows, Self::reflow_page, summary));
            archive.end += count;
        }
    }

    fn reflow_page(mut rows: Vec<Row<T>>, columns: usize) -> Vec<Row<T>> {
        let old = rows[0].len();
        if columns == old { return rows; }
        // The sentinel isolates cursor semantics from a page of complete history.
        let mut grid = Self::new(1, old, rows.len());
        rows.insert(0, Row::spare(old));
        grid.raw.replace_inner(rows);
        if columns > old {
            grid.grow_columns(true, columns);
        } else {
            grid.shrink_columns(true, columns);
        }
        let mut rows = grid.raw.take_all();
        rows.remove(0);
        if rows.capacity() > rows.len().saturating_mul(2) {
            rows.shrink_to_fit();
        }
        rows
    }

    pub(super) fn prepare_archived_resize(&mut self, columns: usize, reflow: bool) {
        if !reflow {
            self.restore_history(self.history_size());
            return;
        }
        // A caller editing the final cell of a page may have joined it to the next.
        // Re-establish a hard boundary before treating the pages independently.
        if let Some(a) = &self.archive
            && let Some(page) = a.pages.iter().find(|p| p.summary.is_none() && wraps(&p.rows()[0]))
        {
            self.restore_history(self.history_size() - page.start.saturating_sub(a.first));
        }
        if columns > self.columns {
            let mut breaks = 0;
            let mut end = self.lines as i32;
            while self.archive.is_some() && breaks < self.lines {
                let start = self.hot_top();
                breaks += (start..end).filter(|&i| !wraps(&self.raw[Line(i)])).count();
                if breaks >= self.lines { break; }
                end = start;
                self.restore_history(self.raw.len() - self.lines + 1);
            }
        }
        let Some(a) = &mut self.archive else { return };
        let mut end = 0;
        for page in &mut a.pages {
            let skip = a.first.saturating_sub(page.start);
            page.start = end;
            page.resize(columns, skip);
            end += page.count;
        }
        a.first = 0;
        a.end = end;
    }
}

// Reference recordings use the original bottom-first ring format even when
// some rows live in the directory. Stream them rather than cloning the grid.
#[cfg(feature = "serde")]
impl<T: GridCell + serde::Serialize> serde::Serialize for Grid<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        struct Rows<'a, T: GridCell>(&'a Grid<T>);
        impl<T: GridCell + serde::Serialize> serde::Serialize for Rows<'_, T> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                let grid = self.0;
                s.collect_seq((grid.topmost_line().0..grid.lines as i32).rev().map(|i| &grid[Line(i)]))
            }
        }
        #[derive(serde::Serialize)]
        struct Raw<R> { inner: R, zero: usize, visible_lines: usize, len: usize }
        let mut state = serializer.serialize_struct("Grid", 5)?;
        if self.archive.is_some() {
            state.serialize_field("raw", &Raw {
                inner: Rows(self), zero: 0, visible_lines: self.lines, len: self.total_lines(),
            })?;
        } else {
            state.serialize_field("raw", &self.raw)?;
        }
        state.serialize_field("columns", &self.columns)?;
        state.serialize_field("lines", &self.lines)?;
        state.serialize_field("display_offset", &self.display_offset)?;
        state.serialize_field("max_scroll_limit", &self.max_scroll_limit)?;
        state.end()
    }
}
