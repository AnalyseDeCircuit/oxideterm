// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only
//! Lossless text runs, with eight-byte indexed cells for frequently alternating attributes.
use std::sync::Arc;

use crate::grid::GridCell;
use crate::screen::cell::{Cell, CellExtra, Flags, Hyperlink};
use crate::attributes::{Color, NamedColor};

pub(crate) mod storage;
pub use storage::{CellView, HistoryCursor, HistoryStorage};

mod text;
use text::{TextHistory, TextView};

// Bound table construction even when every terminal cell carries distinct metadata.
const MAX_ROW_ATTRIBUTES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Attributes {
    fg: Color,
    bg: Color,
    extra: Option<Arc<CellExtra>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
struct PackedCell {
    c: char,
    flags: Flags,
    attributes: u16,
}

const _: () = assert!(std::mem::size_of::<PackedCell>() == 8);

#[derive(Clone, Debug)]
struct IndexedHistory {
    cells: Vec<PackedCell>,
    attributes: Vec<Attributes>,
}

/// The slot belongs to one row only. Mutable owned-cell access decodes the row
/// first, so edits, reflow and cross-row moves never transport a bare slot.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellCore {
    pub(crate) c: char,
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) flags: Flags,
    extra_slot: u16,
}

const _: () = assert!(std::mem::size_of::<CellCore>() == 16);

impl CellCore {
    pub(crate) fn plain(cell: &Cell) -> Self {
        debug_assert!(cell.extra.is_none());
        Self { c: cell.c, fg: cell.fg, bg: cell.bg, flags: cell.flags, extra_slot: 0 }
    }

    #[inline]
    fn resolve(self, extras: &[Arc<CellExtra>]) -> CellRef<'_> {
        CellRef {
            c: self.c,
            fg: self.fg,
            bg: self.bg,
            flags: self.flags,
            extra: self.extra_slot.checked_sub(1).map(|slot| &extras[usize::from(slot)]),
        }
    }

}

// Only owned cells and unadorned writable cores enter the run encoders.
trait SourceCell {
    fn read(&self) -> CellRef<'_>;
}

impl SourceCell for Cell {
    #[inline]
    fn read(&self) -> CellRef<'_> { self.view() }
}

impl SourceCell for CellCore {
    #[inline]
    fn read(&self) -> CellRef<'_> {
        // Only History::Core is a source. Rich rows require their owning slot table.
        debug_assert_eq!(self.extra_slot, 0);
        CellRef { c: self.c, fg: self.fg, bg: self.bg, flags: self.flags, extra: None }
    }
}

#[derive(Clone, Debug)]
struct RichCores {
    cells: Box<[CellCore]>,
    extras: Box<[Arc<CellExtra>]>,
}

fn plain_flags(flags: Flags) -> bool {
    !flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
}

#[derive(Clone, Copy, Debug)]
struct AsciiRun {
    end: u16,
    fg: Color,
    flags: Flags,
}

#[derive(Clone, Debug)]
struct BandedAscii {
    text: Box<str>,
    runs: Box<[AsciiRun]>,
}

impl BandedAscii {
    fn cell(&self, index: usize) -> CellRef<'_> {
        let run = self.runs.partition_point(|run| usize::from(run.end) <= index);
        let style = self.runs[run];
        CellRef {
            c: char::from(self.text.as_bytes()[index]),
            fg: style.fg,
            bg: Color::Named(NamedColor::Background),
            flags: style.flags,
            extra: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ColorStride {
    Indexed = 2,
    Rgb = 4,
    RgbPair = 7,
}

impl ColorStride {
    fn layout(cell: CellRef<'_>) -> Option<Self> {
        match (cell.fg, cell.bg) {
            (Color::Indexed(_), Color::Named(NamedColor::Background)) => Some(Self::Indexed),
            (Color::Spec(_), Color::Named(NamedColor::Background)) => Some(Self::Rgb),
            (Color::Spec(_), Color::Spec(_)) => Some(Self::RgbPair),
            _ => None,
        }
    }

    fn cell(self, bytes: &[u8], index: usize, flags: Flags) -> CellRef<'static> {
        use crate::attributes::Rgb;
        let bytes = &bytes[index * self as usize..];
        let rgb = |i: usize| Color::Spec(Rgb { r: bytes[i], g: bytes[i + 1], b: bytes[i + 2] });
        CellRef {
            c: char::from(bytes[0]),
            fg: if matches!(self, Self::Indexed) { Color::Indexed(bytes[1]) } else { rgb(1) },
            bg: if matches!(self, Self::RgbPair) { rgb(4) } else { Color::Named(NamedColor::Background) },
            flags,
            extra: None,
        }
    }
}

// Compare retained payloads outside the common row header. Small rows need a
// proportional win; for long rows one saved cache line already pays for indirection.
fn storage_budget(columns: usize) -> usize {
    let dense = columns * std::mem::size_of::<CellCore>();
    dense - (dense / 4).min(64)
}

#[derive(Clone, Debug)]
pub struct PackedHistory(History);

impl PackedHistory {
    // Only these two representations have no per-cell attributes. The flag
    // distinguishes encoded wide spacers from plain ASCII data.
    pub(crate) fn default_text(&self) -> Option<(&str, bool)> {
        match &self.0 {
            History::Ascii { text, fg: Color::Named(NamedColor::Foreground), flags, .. }
                if flags.is_empty() => Some((text, false)),
            History::Utf8 { text, .. } => Some((text, true)),
            History::Page(row, _, utf8) => Some((row.text(), *utf8)),
            _ => None,
        }
    }

    // Editing a single archived row must not copy or mutate its neighbors.
    fn detach_page(&mut self) {
        if let History::Page(row, cols, utf8) = &self.0 {
            let text = Box::<str>::from(row.text());
            self.0 = if *utf8 { History::Utf8 { text, cols: *cols } } else {
                History::Ascii { text, fg: Color::Named(NamedColor::Foreground), flags: Flags::empty(), padded: false }
            };
        }
    }

    fn color_limit(first: CellRef<'_>, cols: usize) -> usize {
        ColorStride::layout(first).map_or(cols * 8, |s| cols * s as usize)
    }

    pub(crate) fn prefer_text(first: CellRef<'_>, cols: usize, padded: bool) -> bool {
        TextHistory::cheaper_than(cols, 1 + usize::from(padded), Self::color_limit(first, cols))
    }

    fn text_buffer(reuse: Option<Self>, len: usize) -> String {
        let mut text = match reuse {
            Some(Self(History::Ascii { text, .. } | History::Utf8 { text, .. })) => String::from(text),
            Some(Self(History::Text(mut row))) => return row.take_buffer(len),
            _ => String::new(),
        };
        text.clear();
        text.reserve_exact(len);
        text
    }

    #[cold]
    fn fill_blank(&mut self, columns: u32, blank: &Cell) {
        self.0 = History::Core {
            cells: vec![CellCore::plain(blank); columns as usize].into_boxed_slice(),
            plain_ascii: false,
        };
    }

    #[inline]
    pub(crate) fn cores_mut(&mut self) -> &mut [CellCore] {
        if let History::Blank(columns) = self.0 {
            self.fill_blank(columns, &Cell::default());
        }
        let History::Core { cells, plain_ascii } = &mut self.0 else { unreachable!("expected screen cells") };
        // Any subsequent edit, even a flag-only change, requires the general encoder.
        *plain_ascii = false;
        cells
    }

    // The caller has replaced the prefix of an empty row with default ASCII.
    // A previous erase can still have left a colored tail.
    #[inline]
    pub(crate) fn note_plain_ascii(&mut self, written: usize) {
        if let History::Core { cells, plain_ascii } = &mut self.0 {
            *plain_ascii = written == cells.len()
                || cells.last() == Some(&CellCore::plain(&Cell::default()));
        }
    }

    pub(crate) fn cores(&self) -> Option<&[CellCore]> {
        match &self.0 {
            History::Core { cells, .. } => Some(cells),
            _ => None,
        }
    }

    fn encode_source(source: &[impl SourceCell], reuse: Option<Self>) -> Option<Self> {
        let first = source.first()?.read();
        let mut reuse = reuse;
        let mut prefix = String::new();
        if first.extra.is_none() && first.c.is_ascii() && first.c != '\0' && plain_flags(first.flags)
            && let Some(packed) = Self::encode_ascii(source, first, &mut reuse, &mut prefix)
        {
            return Some(packed);
        }
        // The ASCII probe leaves only a verified single-style prefix. Continue
        // directly in its buffer for unstyled text, not for a color transition.
        if first.fg == Color::Named(NamedColor::Foreground)
            && first.bg == Color::Named(NamedColor::Background)
            && first.extra.is_none() && (first.flags - Flags::WIDE_CHAR).is_empty()
            && source.get(prefix.len()).is_some_and(|cell| !cell.read().c.is_ascii())
            && let Ok(cols) = u32::try_from(source.len())
            // Reject combining marks and links before touching the recycled
            // allocation. This check folds away for the extra-free CellCore.
            && source[prefix.len()..].iter().all(|cell| cell.read().extra.is_none())
        {
            let copied = prefix.len();
            let capacity = prefix.capacity();
            if capacity == 0 {
                if matches!(reuse, Some(Self(History::Utf8 { .. } | History::Ascii { .. }))) {
                    prefix = Self::text_buffer(reuse.take(), source.len());
                } else {
                    prefix.reserve_exact(source.len());
                }
            }
            if Self::append_unstyled(&source[copied..], &mut prefix) {
                return Some(Self(History::Utf8 { text: prefix.into_boxed_str(), cols }));
            }
            prefix.truncate(copied);
            // A late style transition must not inflate the next run encoder's budget.
            if copied != 0 && prefix.capacity() > capacity { prefix.shrink_to(capacity); }
        }
        let (text_reuse, indexed_reuse) = match reuse {
            Some(Self(History::Text(text))) => (Some(text), None),
            Some(Self(History::Indexed(cells))) => (None, Some(cells)),
            _ => (None, None),
        };
        if let Some(text) = TextHistory::encode(source, text_reuse, prefix) {
            return Some(Self(History::Text(text)));
        }
        IndexedHistory::encode(source, indexed_reuse).map(|cells| Self(History::Indexed(cells)))
    }

    // Extras were excluded by the caller. Check both halves before accepting
    // a spacer: edited pairs, literal NULs and wraps need the full encoder.
    fn append_unstyled(source: &[impl SourceCell], out: &mut String) -> bool {
        let mut spacer = false;
        for cell in source {
            let cell = cell.read();
            if cell.fg != Color::Named(NamedColor::Foreground)
                || cell.bg != Color::Named(NamedColor::Background)
                || cell.c == '\0'
            {
                return false;
            }
            if spacer {
                if cell.flags != Flags::WIDE_CHAR_SPACER || cell.c != ' ' { return false; }
                out.push('\0');
                spacer = false;
            } else {
                if !(cell.flags - Flags::WIDE_CHAR).is_empty() { return false; }
                spacer = cell.flags.contains(Flags::WIDE_CHAR);
                out.push(cell.c);
            }
        }
        !spacer
    }

    fn encode_ascii(
        source: &[impl SourceCell], first: CellRef<'_>, reuse: &mut Option<Self>,
        text: &mut String,
    ) -> Option<Self> {
        let last = source.last()?.read();
        let padded = source.len() > 1 && last == Cell::default()
            && (first.fg != last.fg || first.bg != last.bg || first.flags != last.flags);
        let end = source.len() - usize::from(padded);
        let base = first.flags - Flags::WRAPLINE;
        let wrap = last.flags & Flags::WRAPLINE;
        let default_bg = Color::Named(NamedColor::Background);
        // Uniform spans need no per-cell color table. Preserve the copied
        // prefix when a style change or a wide glyph interrupts the scan.
        if end < 2 || (source[1].read().fg == first.fg && source[1].read().bg == first.bg) {
            // A non-ASCII cell rejects the layout, not the bytes already copied.
            // Reuse the evicted text buffer when a stream alternates formats.
            *text = if let Some(Self(History::Text(row))) = reuse {
                row.take_buffer(source.len())
            } else {
                let old = if matches!(reuse, Some(Self(History::Ascii { .. } | History::Utf8 { .. }))) {
                    reuse.take()
                } else { None };
                Self::text_buffer(old, source.len())
            };
            // Select the common named-color layout once, not twice per cell.
            // Matching the base flags also proves there are no wide spacers.
            let body = end - usize::from(!wrap.is_empty());
            #[inline]
            fn copy_prefix(
                cells: &[impl SourceCell], text: &mut String, base: Flags,
                same_colors: impl Fn(CellRef<'_>) -> bool,
            ) {
                for cell in cells {
                    let cell = cell.read();
                    if cell.flags != base || cell.extra.is_some() || !same_colors(cell)
                        || !cell.c.is_ascii() || cell.c == '\0'
                    {
                        break;
                    }
                    text.push(cell.c);
                }
            }
            if let (Color::Named(fg), Color::Named(bg)) = (first.fg, first.bg) {
                copy_prefix(&source[..body], text, base, |cell| {
                    cell.fg == Color::Named(fg) && cell.bg == Color::Named(bg)
                });
            } else {
                copy_prefix(&source[..body], text, base, |cell| cell.fg == first.fg && cell.bg == first.bg);
            }
            if body < end && text.len() == body && last.flags == (base | wrap)
                && last.extra.is_none() && last.fg == first.fg && last.bg == first.bg
                && last.c.is_ascii() && last.c != '\0'
            {
                text.push(last.c);
            }
            if text.len() == end {
                if first.bg != default_bg {
                    // Keep the inline header small. A non-default background
                    // uses the same run table as direct styled records.
                    if wrap.is_empty() && Self::prefer_text(first, end, padded) {
                        let mut row = match reuse.take() {
                            Some(Self(History::Text(row))) => row,
                            _ => Box::default(),
                        };
                        row.set_uniform(std::mem::take(text), &first.into_owned(), padded.then_some(&Cell::default()));
                        return Some(Self(History::Text(row)));
                    }
                    // A cheaper direct-color encoding may still fit below.
                } else {
                    if padded { text.push(' '); }
                    return Some(Self(History::Ascii {
                        text: std::mem::take(text).into_boxed_str(), fg: first.fg, flags: base | wrap, padded,
                    }));
                }
            }
        }

        // Continue at the first style change. The same transitions determine
        // whether bands fit and when direct colors beat a text run table.
        let stride = ColorStride::layout(first);
        let limit = stride.map_or(source.len() * 8, |s| end * s as usize);
        let mut bands = arrayvec::ArrayVec::<AsciiRun, 16>::new();
        let mut banded = first.bg == default_bg && u16::try_from(source.len()).is_ok();
        let mut colors = stride.is_some();
        let mut changes = 1;
        let mut previous = (first.fg, first.bg);
        let prefix = text.len();
        if banded && prefix != 0 {
            bands.push(AsciiRun { end: prefix as u16, fg: first.fg, flags: base });
        }
        for (i, cell) in source.iter().enumerate().skip(prefix) {
            let cell = cell.read();
            if !cell.c.is_ascii() || cell.c == '\0' || cell.extra.is_some() || !plain_flags(cell.flags) {
                return None;
            }
            if i < end {
                let expected = if i + 1 == source.len() { base | wrap } else { base };
                colors &= cell.flags == expected;
                changes += usize::from((cell.fg, cell.bg) != previous);
            }
            if banded {
                if cell.bg != default_bg {
                    banded = false;
                } else if let Some(run) = bands.last_mut()
                    && (run.fg, run.flags) == (cell.fg, cell.flags)
                {
                    run.end = (i + 1) as u16;
                } else if bands.is_full()
                    || source.len() + std::mem::size_of::<BandedAscii>()
                        + (bands.len() + 1) * std::mem::size_of::<AsciiRun>() >= limit
                {
                    banded = false;
                } else {
                    bands.push(AsciiRun { end: (i + 1) as u16, fg: cell.fg, flags: cell.flags });
                }
            }
            if !banded {
                if !colors { return None; }
                if !TextHistory::cheaper_than(end, changes, limit) { break; }
            }
            previous = (cell.fg, cell.bg);
        }
        if banded {
            // Highly fragmented colors were rejected before allocating a string.
            // Until bands win, the copied prefix is known to have one style.
            text.reserve_exact(source.len() - prefix);
            text.extend(source[prefix..].iter().map(|cell| cell.read().c));
            return Some(Self(History::Bands(Box::new(BandedAscii {
                text: std::mem::take(text).into_boxed_str(), runs: bands.as_slice().into(),
            }))));
        }
        if !colors || TextHistory::cheaper_than(end, changes, limit) { return None; }
        Self::encode_colors(&source[..end], stride?, base, padded, reuse)
    }

    fn encode_colors(
        source: &[impl SourceCell], stride: ColorStride, flags: Flags, padded: bool, reuse: &mut Option<Self>,
    ) -> Option<Self> {
        let payload = source.len() * stride as usize;
        let mut bytes = if matches!(reuse, Some(Self(History::Colors { .. }))) {
            let Some(Self(History::Colors { bytes, .. })) = reuse.take() else { unreachable!() };
            Vec::from(bytes)
        } else {
            Vec::new()
        };
        bytes.clear();
        bytes.reserve_exact(payload);
        let last_flags = source.last()?.read().flags & Flags::WRAPLINE;
        if padded && !last_flags.is_empty() { return None; }
        for (i, cell) in source.iter().enumerate() {
            let cell = cell.read();
            let expected = if i + 1 == source.len() { flags | last_flags } else { flags };
            if cell.flags != expected || cell.extra.is_some() || !cell.c.is_ascii() || cell.c == '\0' {
                return None;
            }
            bytes.push(cell.c as u8);
            match (stride, cell.fg, cell.bg) {
                (ColorStride::Indexed, Color::Indexed(fg), Color::Named(NamedColor::Background)) => bytes.push(fg),
                (ColorStride::Rgb, Color::Spec(fg), Color::Named(NamedColor::Background)) => bytes.extend([fg.r, fg.g, fg.b]),
                (ColorStride::RgbPair, Color::Spec(fg), Color::Spec(bg)) => bytes.extend([fg.r, fg.g, fg.b, bg.r, bg.g, bg.b]),
                _ => return None,
            }
        }
        Some(Self(History::Colors { bytes: bytes.into_boxed_slice(), stride, flags: flags | last_flags, padded }))
    }

    pub(crate) fn from_bands(
        line: crate::grid::StyledLine<'_>, columns: usize, reuse: &mut Option<Self>,
    ) -> Option<Self> {
        let padded = line.cols < columns;
        let len = line.cols + usize::from(padded);
        if len > u16::MAX as usize { return None; }
        let mut runs = arrayvec::ArrayVec::<AsciiRun, 16>::new();
        let mut end = 0;
        let blank = Cell::default();
        for (text, style) in line.spans.iter().map(|(s, c)| (*s, c))
            .chain(padded.then_some((" ", &blank)))
        {
            if style.bg != blank.bg { return None; }
            end += text.len() as u16;
            if let Some(run) = runs.last_mut()
                && (run.fg, run.flags) == (style.fg, style.flags)
            {
                run.end = end;
            } else {
                runs.try_push(AsciiRun { end, fg: style.fg, flags: style.flags }).ok()?;
            }
        }
        // Redundant SGRs can split a single style. The ordinary encoder can
        // store that style inline and trim repeated suffixes without a table.
        if usize::from(runs[0].end) >= line.cols {
            return None;
        }
        let limit = Self::color_limit(line.spans[0].1.view(), line.cols);
        if len + std::mem::size_of::<BandedAscii>() + std::mem::size_of_val(runs.as_slice()) >= limit {
            return None;
        }
        let mut band = match reuse.take() {
            Some(Self(History::Bands(band))) => band,
            _ => Box::new(BandedAscii { text: Box::default(), runs: Box::default() }),
        };
        let mut text = String::from(std::mem::take(&mut band.text));
        text.clear();
        text.reserve_exact(len);
        for (span, _) in line.spans { text.push_str(span); }
        if padded { text.push(' '); }
        band.text = text.into_boxed_str();
        if band.runs.len() == runs.len() {
            band.runs.copy_from_slice(&runs);
        } else {
            band.runs = runs.as_slice().into();
        }
        Some(Self(History::Bands(band)))
    }

    #[inline]
    pub(crate) fn page_ascii(writer: &mut PageWriter, text: &str, padded: bool) -> Option<Self> {
        writer.append(text.len() + usize::from(padded), false, |out| {
            out.push_str(text);
            if padded { out.push(' '); }
            true
        })
    }

    pub(crate) fn page_utf8(writer: &mut PageWriter, line: crate::unicode::MeasuredLine<'_>, padded: bool) -> Option<Self> {
        writer.append(line.cols + usize::from(padded), true, |out| {
            TextHistory::append_utf8(out, line, padded);
            true
        })
    }

    pub(crate) fn from_ascii(text: &str, style: &Cell, tail: Option<&Cell>, reuse: Option<Self>) -> Self {
        if style.extra.is_none() && plain_flags(style.flags) && !style.flags.contains(Flags::WRAPLINE)
            && style.bg == Color::Named(NamedColor::Background)
            && tail.is_none_or(|cell| cell == &Cell::default())
        {
            let mut buffer = Self::text_buffer(reuse, text.len() + usize::from(tail.is_some()));
            buffer.push_str(text);
            if tail.is_some() {
                buffer.push(' ');
            }
            return Self(History::Ascii {
                text: buffer.into_boxed_str(), fg: style.fg, flags: style.flags,
                padded: tail.is_some() && (style.fg != Cell::default().fg || !style.flags.is_empty()),
            });
        }
        let mut row = match reuse {
            Some(Self(History::Text(row))) => row,
            _ => Box::default(),
        };
        row.set_ascii(text, style, tail);
        Self(History::Text(row))
    }

    pub(crate) fn from_utf8(
        line: crate::unicode::MeasuredLine<'_>,
        style: &Cell,
        tail: Option<&Cell>,
        reuse: Option<Self>,
    ) -> Self {
        if style == &Cell::default() && tail.is_none_or(|cell| cell == &Cell::default())
            && let Ok(cols) = u32::try_from(line.cols + usize::from(tail.is_some()))
        {
            let mut text = Self::text_buffer(reuse, 0);
            TextHistory::write_utf8(&mut text, line, tail.is_some());
            return Self(History::Utf8 { text: text.into_boxed_str(), cols });
        }
        let mut row = match reuse {
            Some(Self(History::Text(row))) => row,
            _ => Box::default(),
        };
        row.set_utf8(line, style, tail);
        Self(History::Text(row))
    }
}

// All rows crossing into history in one scroll share a write segment.
// The exclusive grid borrow spans the entire batch; only the populated
// length is read by memory accounting before the segment is published.
type SharedText = Arc<std::sync::OnceLock<String>>;

#[derive(Default)]
pub struct PageWriter {
    page: Option<SharedText>,
    text: String,
    rows: usize,
}

impl PageWriter {
    pub(crate) fn begin(mut page: Option<SharedText>, rows: usize) -> Self {
        // A cloned archive may still own a reference to a recycled segment.
        let Some(text) = page.as_mut().and_then(Arc::get_mut).and_then(|v| v.take()) else {
            return Self { rows, ..Self::default() };
        };
        debug_assert!(text.is_empty());
        Self { page, text, rows }
    }

    #[inline]
    fn append(&mut self, cols: usize, utf8: bool, write: impl FnOnce(&mut String) -> bool) -> Option<PackedHistory> {
        let start = self.text.len();
        if start == 0 {
            // Reserve once before writing the first prefix and its padding. A failed
            // style probe must not preallocate a page for a run of non-text rows.
            let rows = if utf8 { 1 } else { self.rows };
            self.text.reserve_exact(cols.saturating_mul(rows).min(256 * 1024));
        }
        if !write(&mut self.text) || self.text.len() > u32::MAX as usize {
            self.text.truncate(start);
            return None;
        }
        // A one-row scroll has no second reader to amortize an Arc and a OnceLock.
        if self.rows == 1 {
            let text = std::mem::take(&mut self.text).into_boxed_str();
            return Some(PackedHistory(if utf8 && text.len() != cols {
                History::Utf8 { text, cols: cols.try_into().ok()? }
            } else {
                History::Ascii {
                    text, fg: Color::Named(NamedColor::Foreground),
                    flags: Flags::empty(), padded: false,
                }
            }));
        }
        if utf8 && start == 0 {
            self.text.reserve_exact(self.text.len().saturating_mul(self.rows - 1).min(256 * 1024));
        }
        let bytes = self.page.get_or_insert_with(Default::default).clone();
        let utf8 = utf8 && self.text.len() - start != cols;
        Some(PackedHistory(History::Page(PageText {
            bytes, start: start as u32, end: self.text.len() as u32,
        }, cols as u32, utf8)))
    }

    pub(crate) fn publish(mut self) {
        if let Some(page) = self.page.take() {
            // Do not retain a previous workload's oversized allocation.
            if self.text.capacity() > self.text.len() + self.text.len() / 4 { self.text.shrink_to_fit(); }
            assert!(page.set(self.text).is_ok());
        }
    }
}

#[derive(Clone, Debug)]
struct PageText {
    bytes: SharedText,
    start: u32,
    end: u32,
}

impl PageText {
    fn text(&self) -> &str { &self.bytes.get().expect("published history segment")[self.start as usize..self.end as usize] }
}

#[derive(Clone, Debug)]
enum History {
    // Screen blanks carry the writable width; packed history only needs one repeated cell.
    Blank(u32),
    // Keep the column count and UTF-8 tag beside the discriminant to avoid padding the row.
    Page(PageText, u32, bool),
    Ascii { text: Box<str>, fg: Color, flags: Flags, padded: bool },
    // Default attributes only. One UTF-8 scalar per column, including NUL spacers.
    Utf8 { text: Box<str>, cols: u32 },
    Colors { bytes: Box<[u8]>, stride: ColorStride, flags: Flags, padded: bool },
    Bands(Box<BandedAscii>),
    Core { cells: Box<[CellCore]>, plain_ascii: bool },
    Rich(Box<RichCores>),
    Text(Box<TextHistory>),
    Indexed(Box<IndexedHistory>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRef<'a> {
    pub c: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: Flags,
    pub extra: Option<&'a Arc<CellExtra>>,
}

impl<'a> CellRef<'a> {
    pub fn raster(&self) -> Option<&'a std::sync::Arc<crate::attributes::SoftGlyph>> {
        self.extra.and_then(|extra| extra.raster.as_ref())
    }

    pub fn sized(&self) -> Option<&'a crate::attributes::SizedCell> {
        self.extra.and_then(|extra| extra.sized.as_ref())
    }
    pub fn effects(&self) -> u8 {
        self.extra.map_or(0, |extra| extra.effects)
    }

    #[inline]
    pub fn zerowidth(&self) -> Option<&'a [char]> {
        self.extra.map(|extra| extra.zerowidth.as_slice())
    }
    #[inline]
    pub fn hyperlink(&self) -> Option<Hyperlink> {
        self.extra.and_then(|extra| extra.hyperlink.clone())
    }
    #[inline]
    pub fn underline_color(&self) -> Option<Color> {
        self.extra.and_then(|extra| extra.underline_color)
    }
    #[inline]
    pub fn flags(&self) -> &Flags {
        &self.flags
    }
}

impl PartialEq<Cell> for CellRef<'_> {
    fn eq(&self, cell: &Cell) -> bool {
        *self == cell.view()
    }
}
impl PartialEq<&Cell> for CellRef<'_> {
    fn eq(&self, cell: &&Cell) -> bool {
        *self == cell.view()
    }
}

fn attribute_run_len<const FLAGS_MASK: u16>(source: &[impl SourceCell]) -> usize {
    let first = source[0].read();
    let first_flags = first.flags.bits() & FLAGS_MASK;
    // Choose the color representation outside the scan. Comparing two Color enums inside every
    // iteration otherwise repeats both discriminant dispatches for ordinary terminal output.
    if first.extra.is_none() {
        match (first.fg, first.bg) {
            (Color::Named(fg), Color::Named(bg)) => return source[1..].iter().position(|cell| {
                let cell = cell.read();
                !matches!((cell.fg, cell.bg), (Color::Named(f), Color::Named(b)) if f == fg && b == bg)
                    || cell.extra.is_some()
                    || (FLAGS_MASK != 0 && (cell.flags.bits() & FLAGS_MASK) != first_flags)
            }).map_or(source.len(), |i| i + 1),
            (Color::Indexed(fg), Color::Named(bg)) => return source[1..].iter().position(|cell| {
                let cell = cell.read();
                !matches!((cell.fg, cell.bg), (Color::Indexed(f), Color::Named(b)) if f == fg && b == bg)
                    || cell.extra.is_some()
                    || (FLAGS_MASK != 0 && (cell.flags.bits() & FLAGS_MASK) != first_flags)
            }).map_or(source.len(), |i| i + 1),
            (Color::Spec(fg), Color::Spec(bg)) => return source[1..].iter().position(|cell| {
                let cell = cell.read();
                !matches!((cell.fg, cell.bg), (Color::Spec(f), Color::Spec(b)) if f == fg && b == bg)
                    || cell.extra.is_some()
                    || (FLAGS_MASK != 0 && (cell.flags.bits() & FLAGS_MASK) != first_flags)
            }).map_or(source.len(), |i| i + 1),
            (Color::Spec(fg), Color::Named(bg)) => return source[1..].iter().position(|cell| {
                let cell = cell.read();
                !matches!((cell.fg, cell.bg), (Color::Spec(f), Color::Named(b)) if f == fg && b == bg)
                    || cell.extra.is_some()
                    || (FLAGS_MASK != 0 && (cell.flags.bits() & FLAGS_MASK) != first_flags)
            }).map_or(source.len(), |i| i + 1),
            _ => {},
        }
    }
    source[1..]
        .iter()
        .position(|cell| {
                let cell = cell.read();
            cell.fg != first.fg
                || cell.bg != first.bg
                || cell.extra != first.extra
                || (FLAGS_MASK != 0 && (cell.flags.bits() & FLAGS_MASK) != first_flags)
        })
        .map_or(source.len(), |i| i + 1)
}

impl CellView<Cell> for CellRef<'_> {
    #[inline]
    fn is_graphics_placeholder(&self) -> bool {
        self.c == '\u{10eeee}'
    }
    #[inline]
    fn flags(&self) -> &Flags {
        &self.flags
    }
    #[inline]
    fn is_empty(&self) -> bool {
        (self.c == ' ' || self.c == '\t')
            && self.bg == Color::Named(NamedColor::Background)
            && self.fg == Color::Named(NamedColor::Foreground)
            && !self.flags.intersects(
                Flags::INVERSE
                    | Flags::ALL_UNDERLINES
                    | Flags::STRIKEOUT
                    | Flags::WRAPLINE
                    | Flags::WIDE_CHAR_SPACER
                    | Flags::LEADING_WIDE_CHAR_SPACER,
            )
            && self.extra.is_none_or(|extra| {
                extra.sized.is_none() && extra.effects == 0 && extra.zerowidth.is_empty()
            })
    }
    #[inline]
    fn into_owned(self) -> Cell {
        Cell {
            c: self.c,
            fg: self.fg,
            bg: self.bg,
            flags: self.flags,
            extra: self.extra.cloned(),
        }
    }
}

impl IndexedHistory {
    fn encode(source: &[impl SourceCell], reuse: Option<Box<Self>>) -> Option<Box<Self>> {
        let budget = storage_budget(source.len());
        let payload = source.len() * std::mem::size_of::<PackedCell>();
        if payload + std::mem::size_of::<Attributes>() + std::mem::size_of::<Self>() > budget {
            return None;
        }
        let mut storage = reuse.unwrap_or_else(|| Box::new(Self {
            cells: Vec::with_capacity(source.len()),
            attributes: Vec::with_capacity(1),
        }));
        let Self { cells, attributes } = &mut *storage;
        cells.clear();
        attributes.clear();
        cells.reserve_exact(source.len());
        if cells.capacity() > source.len() * 4 / 3 {
            cells.shrink_to(source.len());
        }
        let mut start = 0;
        while start < source.len() {
            let first = source[start].read();
            let end = start + attribute_run_len::<0>(&source[start..]);
            let matches =
                |a: &Attributes| a.fg == first.fg && a.bg == first.bg && a.extra.as_ref() == first.extra;
            let attribute = if let Some(found) = attributes.iter().position(matches) {
                found as u16
            } else {
                // Bound conversion work on high-entropy streams; original cells remain lossless.
                if attributes.len() == MAX_ROW_ATTRIBUTES {
                    return None;
                }
                let next = attributes.len() as u16;
                attributes.push(Attributes {
                    fg: first.fg,
                    bg: first.bg,
                    extra: first.extra.cloned(),
                });
                if payload
                    + attributes.len() * std::mem::size_of::<Attributes>()
                    + std::mem::size_of::<Self>()
                    > budget
                {
                    return None;
                }
                next
            };
            // Copy only character and flags through this loop, with no per-cell table lookup
            // or reference-count change. Attribute ownership is per distinct row attribute.
            cells.extend(source[start..end].iter().map(|cell| PackedCell {
                c: cell.read().c,
                flags: cell.read().flags,
                attributes: attribute,
            }));
            start = end;
        }
        attributes.shrink_to_fit();
        (storage.bytes() <= budget).then_some(storage)
    }
    fn len(&self) -> usize {
        self.cells.len()
    }
    fn bytes(&self) -> usize {
        self.cells.capacity() * std::mem::size_of::<PackedCell>()
            + self.attributes.capacity() * std::mem::size_of::<Attributes>()
            + std::mem::size_of::<Self>()
    }
    #[inline]
    fn cell(&self, index: usize) -> CellRef<'_> {
        let cell = self.cells[index];
        let a = &self.attributes[usize::from(cell.attributes)];
        CellRef {
            c: cell.c,
            flags: cell.flags,
            fg: a.fg,
            bg: a.bg,
            extra: a.extra.as_ref(),
        }
    }
    fn truncate(&mut self, len: usize) {
        self.cells.truncate(len);
        if let Some(tail) = self.cells.last() {
            let keep = self
                .cells
                .iter()
                .rposition(|cell| cell != tail)
                .map_or(1, |i| i + 2);
            if self.cells.len() - keep >= (self.cells.len() / 4).max(4) {
                self.cells.truncate(keep);
            }
        }
        if self.cells.len() <= self.cells.capacity() * 3 / 4 {
            self.cells.shrink_to_fit();
        }
    }
    fn extend_tail(&mut self, len: usize) {
        self.cells.resize(len, *self.cells.last().unwrap());
    }
    fn push(&mut self, value: Cell) -> bool {
        let key = Attributes {
            fg: value.fg,
            bg: value.bg,
            extra: value.extra,
        };
        let index = match self.attributes.iter().position(|entry| entry == &key) {
            Some(index) => index,
            None => {
                if self.attributes.len() > usize::from(u16::MAX) {
                    return false;
                }
                self.attributes.reserve_exact(1);
                self.attributes.push(key);
                self.attributes.len() - 1
            }
        };
        self.cells.reserve_exact(1);
        self.cells.push(PackedCell {
            c: value.c,
            flags: value.flags,
            attributes: index as u16,
        });
        true
    }
}

impl HistoryStorage<Cell> for PackedHistory {
    type Iter<'a> = HistoryIter<'a>;
    fn archive_text(&self) -> Option<(&str, bool)> { self.default_text() }
    fn into_page(self) -> Option<SharedText> {
        if let History::Page(row, ..) = self.0 { Some(row.bytes) } else { None }
    }
    fn iter_cells(&self) -> Self::Iter<'_> {
        HistoryIter(match &self.0 {
            History::Text(text) => HistoryIterInner::Text(text.view().iter()),
            History::Page(row, cols, true) => HistoryIterInner::Text(TextView::unstyled(row.text(), *cols).iter()),
            History::Utf8 { text, cols } => HistoryIterInner::Text(TextView::unstyled(text, *cols).iter()),
            _ => HistoryIterInner::Indexed(IndexedIter { stored: self, range: 0..self.len() }),
        })
    }

    fn spare() -> Option<Self> { Some(Self(History::Blank(1))) }

    fn screen(columns: usize) -> Option<Self> {
        Some(Self(History::Blank(u32::try_from(columns).ok()?)))
    }

    fn screen_from_cells(cells: &[Cell]) -> Option<Self> {
        if cells.iter().all(|cell| *cell == Cell::default()) {
            return Self::screen(cells.len());
        }
        cells.iter().all(|cell| cell.extra.is_none()).then(|| {
            Self(History::Core { cells: cells.iter().map(CellCore::plain).collect(), plain_ascii: false })
        })
    }

    #[inline]
    fn reset_screen(&mut self, occ: usize, template: &Cell) {
        if let History::Blank(width) = self.0 {
            if template.bg != Cell::default().bg {
                self.fill_blank(width, &Cell::from(template.bg));
            }
            return;
        }
        let cells = self.cores_mut();
        let dirty = if cells.last().is_some_and(|cell| cell.bg != template.bg) { cells.len() } else { occ };
        if dirty != 0 {
            cells[..dirty].fill(CellCore::plain(&Cell::from(template.bg)));
        }
    }

    fn pack_screen(&self, occ: usize, reuse: Option<Self>) -> Option<Self> {
        if matches!(self.0, History::Blank(_)) {
            return Self::spare();
        }
        let cells = self.cores()?;
        let tail = cells.last()?;
        let keep = cells[..occ.min(cells.len() - 1)].iter()
            .rposition(|cell| cell != tail).map_or(1, |i| i + 2);
        Self::encode_source(&cells[..keep], reuse).or_else(|| {
            (keep < cells.len()).then(|| Self(History::Core { cells: cells[..keep].into(), plain_ascii: false }))
        })
    }

    fn pack_cells(cells: &[Cell], out: &mut PageWriter) -> Option<Self> {
        if cells.iter().any(|c| c.extra.is_some()) { return None; }
        out.append(cells.len(), true, |buf| Self::append_unstyled(cells, buf))
    }

    fn pack_page(&self, occ: usize, out: &mut PageWriter) -> Option<Self> {
        let cells = self.cores()?;
        let tail = cells.last()?;
        let keep = cells[..occ.min(cells.len() - 1)].iter()
            .rposition(|cell| cell != tail).map_or(1, |i| i + 2);
        // Gather just the character lane of untouched plain rows. The fixed-size
        // buffer keeps wide terminals off the heap and bounds stack usage.
        if matches!(self.0, History::Core { plain_ascii: true, .. }) {
            return out.append(keep, false, |buf| {
                let mut bytes = [0; 128];
                for chunk in cells[..keep].chunks(bytes.len()) {
                    let dst = &mut bytes[..chunk.len()];
                    for (byte, cell) in dst.iter_mut().zip(chunk) {
                        *byte = cell.c as u8;
                    }
                    let Ok(text) = std::str::from_utf8(dst) else { return false };
                    buf.push_str(text);
                }
                true
            });
        }
        out.append(keep, true, |buf| Self::append_unstyled(&cells[..keep], buf))
    }

    fn dense_fallback(source: &[Cell]) -> Option<Self> {
        // A slot table is worthwhile only while its box and references cost
        // less than keeping the original pointer in every cell.
        let savings = source.len() * (std::mem::size_of::<Cell>() - std::mem::size_of::<CellCore>());
        if savings <= std::mem::size_of::<RichCores>() && source.iter().any(|cell| cell.extra.is_some()) {
            return None;
        }
        let mut extras: Vec<Arc<CellExtra>> = Vec::new();
        let mut cells = Vec::with_capacity(source.len());
        for cell in source {
            let extra_slot = if let Some(extra) = &cell.extra {
                if extras.last() != Some(extra) {
                    if extras.len() == usize::from(u16::MAX)
                        || std::mem::size_of::<RichCores>()
                            + (extras.len() + 1) * std::mem::size_of::<Arc<CellExtra>>() >= savings
                    {
                        return None;
                    }
                    extras.push(extra.clone());
                }
                u16::try_from(extras.len()).ok()?
            } else {
                0
            };
            cells.push(CellCore { c: cell.c, fg: cell.fg, bg: cell.bg, flags: cell.flags, extra_slot });
        }
        let cells = cells.into_boxed_slice();
        Some(if extras.is_empty() {
            Self(History::Core { cells, plain_ascii: false })
        } else {
            Self(History::Rich(Box::new(RichCores { cells, extras: extras.into_boxed_slice() })))
        })
    }

    fn is_dense_fallback(&self) -> bool {
        matches!(self.0, History::Core { .. } | History::Rich(_) | History::Colors { .. } | History::Bands(_))
    }

    fn encode(source: &[Cell], reuse: Option<Self>) -> Option<Self> {
        Self::encode_source(source, reuse)
    }
    fn len(&self) -> usize {
        match &self.0 {
            History::Blank(width) => *width as usize,
            History::Page(_, cols, _) => *cols as usize,
            History::Utf8 { cols, .. } => *cols as usize,
            History::Ascii { text, .. } => text.len(),
            History::Bands(line) => line.text.len(),
            History::Colors { bytes, stride, padded, .. } => bytes.len() / *stride as usize + usize::from(*padded),
            History::Core { cells, .. } => cells.len(),
            History::Rich(row) => row.cells.len(),
            History::Text(text) => text.len(),
            History::Indexed(cells) => cells.len(),
        }
    }
    fn bytes(&self) -> usize {
        (match &self.0 {
            History::Ascii { text, .. } | History::Utf8 { text, .. } => text.len(),
            History::Blank(_) => 0,
            History::Page(row, ..) => {
                // Charge the segment header once, even when the rows span two archive pages.
                let header = if row.start == 0 {
                    std::mem::size_of::<std::sync::OnceLock<String>>() + 2 * std::mem::size_of::<usize>()
                } else { 0 };
                (row.end - row.start) as usize + header
            },
            History::Bands(line) => std::mem::size_of::<BandedAscii>() + line.text.len()
                + std::mem::size_of_val(&*line.runs),
            History::Colors { bytes, .. } => bytes.len(),
            History::Core { cells, .. } => std::mem::size_of_val(&**cells),
            History::Rich(row) => std::mem::size_of::<RichCores>()
                + std::mem::size_of_val(&*row.cells) + std::mem::size_of_val(&*row.extras),
            History::Text(text) => text.bytes(),
            History::Indexed(cells) => cells.bytes(),
        }) + std::mem::size_of::<Self>()
    }
    #[inline]
    fn cell(&self, index: usize) -> CellRef<'_> {
        self.cell_with_cursor(index, &mut HistoryCursor::default())
    }
    #[inline(always)]
    fn cell_with_cursor(&self, index: usize, cursor: &mut HistoryCursor) -> CellRef<'_> {
        match &self.0 {
            History::Page(row, cols, true) => TextView::unstyled(row.text(), *cols).cell(index, cursor),
            History::Page(row, ..) => CellRef {
                c: char::from(row.text().as_bytes()[index]), fg: Color::Named(NamedColor::Foreground),
                bg: Color::Named(NamedColor::Background), flags: Flags::empty(), extra: None,
            },
            History::Blank(_) => CellRef {
                c: ' ', fg: Color::Named(NamedColor::Foreground),
                bg: Color::Named(NamedColor::Background), flags: Flags::empty(), extra: None,
            },
            History::Ascii { text, fg, flags, padded } => {
                let last = index + 1 == text.len();
                let blank = last && *padded;
                CellRef {
                    c: char::from(text.as_bytes()[index]),
                    fg: if blank { Color::Named(NamedColor::Foreground) } else { *fg },
                    bg: Color::Named(NamedColor::Background),
                    flags: if blank { Flags::empty() } else if last { *flags } else { *flags - Flags::WRAPLINE },
                    extra: None,
                }
            },
            History::Bands(line) => line.cell(index),
            History::Colors { bytes, stride, flags, padded } => {
                if *padded && index * *stride as usize == bytes.len() {
                    return CellRef {
                        c: ' ', fg: Color::Named(NamedColor::Foreground),
                        bg: Color::Named(NamedColor::Background), flags: Flags::empty(), extra: None,
                    };
                }
                let last = (index + 1) * *stride as usize == bytes.len();
                stride.cell(bytes, index, if last { *flags } else { *flags - Flags::WRAPLINE })
            },
            History::Core { cells, .. } => cells[index].read(),
            History::Rich(row) => row.cells[index].resolve(&row.extras),
            History::Text(text) => text.view().cell(index, cursor),
            History::Utf8 { text, cols } => TextView::unstyled(text, *cols).cell(index, cursor),
            History::Indexed(cells) => cells.cell(index),
        }
    }
    fn ascii_prefix(&self) -> Option<&str> {
        match &self.0 {
            History::Page(row, _, false) => Some(row.text()),
            History::Ascii { text, .. } => Some(text),
            History::Bands(line) => Some(&line.text),
            History::Text(text) => text.ascii_prefix(),
            _ => None,
        }
    }
    fn decode(&self, range: std::ops::Range<usize>) -> Vec<Cell> {
        match &self.0 {
            History::Page(row, cols, true) => TextView::unstyled(row.text(), *cols).decode(range),
            History::Text(text) => text.view().decode(range),
            History::Utf8 { text, cols } => TextView::unstyled(text, *cols).decode(range),
            _ => range.map(|i| self.cell(i).into_owned()).collect(),
        }
    }
    fn truncate(&mut self, len: usize) {
        self.detach_page();
        match &mut self.0 {
            History::Page(..) => unreachable!(),
            History::Blank(width) => *width = (*width).min(len as u32),
            History::Utf8 { text, cols } => {
                if len >= *cols as usize { return; }
                let byte = TextView::unstyled(text, *cols).byte_at(len, &mut HistoryCursor::default());
                if text.as_bytes().get(byte) == Some(&0) {
                    // A split pair needs an explicit final WIDE_CHAR flag.
                    let mut row = TextHistory::from_unstyled(std::mem::take(text), *cols);
                    row.truncate(len);
                    self.0 = History::Text(Box::new(row));
                } else {
                    let mut value = String::from(std::mem::take(text));
                    value.truncate(byte);
                    *cols = TextHistory::trim_repeated(&mut value, len, 0) as u32;
                    *text = value.into_boxed_str();
                }
            },
            History::Bands(line) => {
                if len < line.text.len() {
                    line.text = line.text[..len].into();
                    let mut runs = Vec::from(std::mem::take(&mut line.runs));
                    let keep = runs.partition_point(|r| usize::from(r.end) < len) + 1;
                    runs.truncate(keep);
                    runs[keep - 1].end = u16::try_from(len).unwrap();
                    line.runs = runs.into_boxed_slice();
                }
            },
            History::Colors { bytes, stride, flags, padded } => {
                if len <= bytes.len() / *stride as usize { *padded = false; }
                if len < bytes.len() / *stride as usize {
                    let mut value = Vec::from(std::mem::take(bytes));
                    value.truncate(len * *stride as usize);
                    *bytes = value.into_boxed_slice();
                    flags.remove(Flags::WRAPLINE);
                }
            },
            History::Ascii { text, flags, padded, .. } => {
                if len >= text.len() { return; }
                flags.remove(Flags::WRAPLINE);
                *padded = false;
                let mut value = String::from(std::mem::take(text));
                value.truncate(len);
                *text = value.into_boxed_str();
            },
            History::Core { cells, .. } => {
                let mut owned = Vec::from(std::mem::take(cells));
                owned.truncate(len);
                *cells = owned.into_boxed_slice();
            },
            History::Rich(row) => {
                let mut cells = Vec::from(std::mem::take(&mut row.cells));
                cells.truncate(len);
                let slots = cells.iter().map(|cell| cell.extra_slot).max().unwrap_or(0);
                let mut extras = Vec::from(std::mem::take(&mut row.extras));
                extras.truncate(usize::from(slots));
                row.cells = cells.into_boxed_slice();
                row.extras = extras.into_boxed_slice();
            },
            History::Text(text) => text.truncate(len),
            History::Indexed(cells) => cells.truncate(len),
        }
    }
    fn extend_tail(&mut self, len: usize) {
        fn extend_cores(cells: &mut Box<[CellCore]>, len: usize) {
            if len > cells.len() && let Some(tail) = cells.last().copied() {
                let mut owned = Vec::from(std::mem::take(cells));
                owned.resize(len, tail);
                *cells = owned.into_boxed_slice();
            }
        }
        self.detach_page();
        match &mut self.0 {
            History::Page(..) => unreachable!(),
            History::Utf8 { text, cols } => {
                if len <= *cols as usize { return; }
                let mut value = String::from(std::mem::take(text));
                let tail = value.chars().next_back().unwrap();
                value.extend(std::iter::repeat_n(tail, len - *cols as usize));
                *text = value.into_boxed_str();
                *cols = u32::try_from(len).expect("grid width exceeds row capacity");
            },
            History::Ascii { text, .. } if len > text.len() => {
                let mut value = String::from(std::mem::take(text));
                let tail = char::from(*value.as_bytes().last().unwrap());
                value.extend(std::iter::repeat_n(tail, len - value.len()));
                *text = value.into_boxed_str();
            },
            History::Blank(_) | History::Bands(_) | History::Ascii { .. } | History::Colors { .. } => {},
            History::Core { cells, .. } => extend_cores(cells, len),
            History::Rich(row) => extend_cores(&mut row.cells, len),
            History::Text(text) => text.extend_tail(len),
            History::Indexed(cells) => cells.extend_tail(len),
        }
    }
    fn push(&mut self, value: Cell) -> bool {
        self.detach_page();
        match &mut self.0 {
            History::Page(..) => unreachable!(),
            History::Utf8 { text, cols } => {
                if value != Cell::default() { return false; }
                let Some(next) = cols.checked_add(1) else { return false };
                let mut string = String::from(std::mem::take(text));
                string.push(' ');
                *text = string.into_boxed_str();
                *cols = next;
                true
            },
            History::Ascii { text, fg, flags, padded } if value == Cell::default() && !flags.contains(Flags::WRAPLINE) => {
                let mut string = String::from(std::mem::take(text));
                *padded = *fg != value.fg || !flags.is_empty();
                string.push(value.c);
                *text = string.into_boxed_str();
                true
            },
            History::Blank(_) | History::Bands(_) | History::Ascii { .. } | History::Colors { .. } | History::Core { .. } | History::Rich(_) => false,
            History::Text(text) => text.push(value),
            History::Indexed(cells) => cells.push(value),
        }
    }
}

struct IndexedIter<'a> {
    stored: &'a PackedHistory,
    range: std::ops::Range<usize>,
}
impl<'a> Iterator for IndexedIter<'a> {
    type Item = CellRef<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        self.range.next().map(|i| self.stored.cell(i))
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.range.nth(n).map(|i| self.stored.cell(i))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.range.size_hint()
    }
    fn fold<B, F>(self, value: B, mut f: F) -> B
    where
        F: FnMut(B, Self::Item) -> B,
    {
        self.range
            .fold(value, |value, i| f(value, self.stored.cell(i)))
    }
}
impl DoubleEndedIterator for IndexedIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.range.next_back().map(|i| self.stored.cell(i))
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.range.nth_back(n).map(|i| self.stored.cell(i))
    }
}
impl ExactSizeIterator for IndexedIter<'_> {}

pub struct HistoryIter<'a>(HistoryIterInner<'a>);
enum HistoryIterInner<'a> {
    Text(text::TextIter<'a>),
    Indexed(IndexedIter<'a>),
}
impl<'a> Iterator for HistoryIter<'a> {
    type Item = CellRef<'a>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            HistoryIterInner::Text(iter) => iter.next(),
            HistoryIterInner::Indexed(iter) => iter.next(),
        }
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        match &mut self.0 {
            HistoryIterInner::Text(iter) => iter.nth(n),
            HistoryIterInner::Indexed(iter) => iter.nth(n),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            HistoryIterInner::Text(iter) => iter.size_hint(),
            HistoryIterInner::Indexed(iter) => iter.size_hint(),
        }
    }
    fn fold<B, F>(self, value: B, f: F) -> B
    where
        F: FnMut(B, Self::Item) -> B,
    {
        match self.0 {
            HistoryIterInner::Text(iter) => iter.fold(value, f),
            HistoryIterInner::Indexed(iter) => iter.fold(value, f),
        }
    }
}
impl DoubleEndedIterator for HistoryIter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            HistoryIterInner::Text(iter) => iter.next_back(),
            HistoryIterInner::Indexed(iter) => iter.next_back(),
        }
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        match &mut self.0 {
            HistoryIterInner::Text(iter) => iter.nth_back(n),
            HistoryIterInner::Indexed(iter) => iter.nth_back(n),
        }
    }
}
impl ExactSizeIterator for HistoryIter<'_> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::Rgb;

    #[test]
    fn packed_full_line_preserves_character_flags_and_sparse_metadata() {
        let mut source: Vec<Cell> = (0..400)
            .map(|i| Cell {
                c: char::from(b'a' + (i % 23) as u8),
                flags: Flags::from_bits_retain(i as u16),
                fg: if i < 200 {
                    Color::Named(NamedColor::Red)
                } else {
                    Color::Spec(Rgb { r: 1, g: 2, b: 3 })
                },
                ..Cell::default()
            })
            .collect();
        for cell in &mut source[20..40] {
            cell.set_hyperlink(Some(Hyperlink::new(
                Some("one"),
                "https://example.test/a".into(),
            )));
        }
        source[45].push_zerowidth('\u{301}');
        source[46].set_underline_color(Some(Color::Indexed(9)));
        let mut packed = PackedHistory::encode(&source, None).unwrap();
        assert!(packed.bytes() < 400 * 12);
        for i in 0..400 {
            let cell = packed.cell(i);
            assert_eq!(cell.c, char::from(b'a' + (i % 23) as u8));
            assert_eq!(cell.flags.bits(), i as u16);
            assert_eq!(
                cell.fg,
                if i < 200 {
                    Color::Named(NamedColor::Red)
                } else {
                    Color::Spec(Rgb { r: 1, g: 2, b: 3 })
                }
            );
        }
        assert_eq!(
            packed.cell(20).hyperlink().unwrap().uri(),
            "https://example.test/a"
        );
        assert!(packed.cell(40).hyperlink().is_none());
        assert_eq!(packed.cell(45).zerowidth(), Some(&['\u{301}'][..]));
        assert_eq!(packed.cell(46).underline_color(), Some(Color::Indexed(9)));
        let mut edited = packed.cell(45).into_owned();
        edited.push_zerowidth('\u{302}');
        assert_eq!(packed.cell(45).zerowidth(), Some(&['\u{301}'][..]));
        packed.truncate(200);
        assert!(
            packed.bytes() < 200 * 12,
            "narrowing releases obsolete cell capacity"
        );
        assert_eq!(packed.cell(199).c, char::from(b'a' + (199 % 23) as u8));
    }

    #[test]
    fn reused_history_switches_between_text_and_palette_cells() {
        let mut reuse = None;
        for kind in [0, 1, 2, 3, 0] {
            let source: Vec<Cell> = (0..400)
                .map(|i| Cell {
                    c: if kind == 2 {
                        ['é', 'λ'][i % 2]
                    } else {
                        char::from(b'a' + (i % 23) as u8)
                    },
                    fg: Color::Indexed(match kind { 1 => (i % 2) as u8, 3 => (i / 100) as u8, _ => 7 }),
                    ..Cell::default()
                })
                .collect();
            let packed = PackedHistory::encode(&source, reuse).unwrap();
            assert!(packed.bytes() < 400 * 9);
            if kind == 1 {
                assert_eq!(packed.bytes() - std::mem::size_of::<PackedHistory>(), 400 * 2);
            }
            if kind == 3 {
                assert!(packed.bytes() - std::mem::size_of::<PackedHistory>() <= 400 + 64);
            }
            assert_eq!(packed.ascii_prefix().is_some(), matches!(kind, 0 | 3));
            let mut cursor = HistoryCursor::default();
            for i in (0..400).rev() {
                let cell = packed.cell_with_cursor(i, &mut cursor);
                assert_eq!(
                    cell.c,
                    if kind == 2 {
                        ['é', 'λ'][i % 2]
                    } else {
                        char::from(b'a' + (i % 23) as u8)
                    }
                );
                assert_eq!(
                    cell.fg,
                    Color::Indexed(match kind { 1 => (i % 2) as u8, 3 => (i / 100) as u8, _ => 7 })
                );
            }
            reuse = Some(packed);
        }
    }

    #[test]
    fn high_entropy_attributes_skip_shared_tables() {
        let source: Vec<Cell> = (0..400)
            .map(|i| Cell {
                c: char::from(b'a' + (i % 23) as u8),
                fg: Color::Spec(Rgb {
                    r: (i / 256) as u8,
                    g: i as u8,
                    b: 5,
                }),
                ..Cell::default()
            })
            .collect();
        let packed = PackedHistory::encode(&source, None).unwrap();
        assert_eq!(packed.bytes() - std::mem::size_of::<PackedHistory>(), 400 * 4);
        assert!(packed.iter_cells().eq(source.iter().map(GridCell::view)));
        let mut padded = source.clone();
        padded.push(Cell::default());
        let padded = PackedHistory::encode(&padded, None).unwrap();
        assert_eq!(padded.cell(399), source[399]);
        assert_eq!(padded.cell(400), Cell::default());
        let mut paired = source;
        for cell in &mut paired {
            cell.bg = Color::Spec(Rgb { r: 90, g: 91, b: 92 });
        }
        let paired_history = PackedHistory::encode(&paired, Some(packed)).unwrap();
        assert_eq!(paired_history.bytes() - std::mem::size_of::<PackedHistory>(), 400 * 7);
        assert!(paired_history.iter_cells().eq(paired.iter().map(GridCell::view)));
    }

    #[test]
    fn wide_char_rows_pack_into_text_history_losslessly() {
        let mut source = Vec::new();
        for ch in "OxideTerm: 中文日本語한국어🚀测试文本".chars() {
            let w = crate::unicode::char_width_fast(ch).unwrap();
            if w == 2 {
                source.push(Cell {
                    c: ch,
                    flags: Flags::WIDE_CHAR | Flags::BOLD,
                    fg: Color::Indexed(3),
                    ..Cell::default()
                });
                source.push(Cell {
                    c: ' ',
                    flags: Flags::WIDE_CHAR_SPACER | Flags::BOLD,
                    fg: Color::Indexed(3),
                    ..Cell::default()
                });
            } else {
                source.push(Cell {
                    c: ch,
                    flags: Flags::BOLD,
                    fg: Color::Indexed(3),
                    ..Cell::default()
                });
            }
        }
        source.push(Cell::default());

        let mut packed = PackedHistory::encode(&source, None).unwrap();
        assert!(
            matches!(packed.0, History::Text(_)),
            "CJK wide row should stay in TextHistory rather than falling back to IndexedHistory"
        );
        // Verify forward iter, reverse iter, random cursor access, and decode.
        let forward: Vec<Cell> = packed.iter_cells().map(|c| c.into_owned()).collect();
        assert_eq!(forward, source);
        let backward: Vec<Cell> = packed.iter_cells().rev().map(|c| c.into_owned()).collect();
        let expected_rev: Vec<Cell> = source.iter().rev().cloned().collect();
        assert_eq!(backward, expected_rev);
        assert_eq!(packed.decode(0..source.len()), source);
        let mut cursor = HistoryCursor::default();
        for (i, expected) in source.iter().enumerate() {
            assert_eq!(packed.cell_with_cursor(i, &mut cursor).into_owned(), *expected);
        }

        // Truncating right between a wide char and its spacer must preserve WIDE_CHAR.
        let mid_wide = source
            .iter()
            .position(|c| c.flags.contains(Flags::WIDE_CHAR))
            .unwrap()
            + 1;
        packed.truncate(mid_wide);
        assert_eq!(packed.decode(0..mid_wide), source[..mid_wide]);

        // A recycled UTF-8 buffer can be reused by the ASCII probe. A style
        // boundary before the first wide pair must not duplicate its prefix.
        source[3].flags.insert(Flags::ITALIC);
        source[4].c = 'X';
        let reused = PackedHistory::encode(&source, Some(packed)).unwrap();
        assert_eq!(reused.decode(0..source.len()), source);

        // The unstyled path stores exactly one NUL per spacer, not the
        // original UTF-8 plus a separately allocated single-run table.
        let text = "α界é🚀Ж";
        let plain = |c, flags| Cell { c, flags, ..Cell::default() };
        let glyphs = [
            plain('α', Flags::empty()), plain('界', Flags::WIDE_CHAR),
            plain(' ', Flags::WIDE_CHAR_SPACER), plain('é', Flags::empty()),
            plain('🚀', Flags::WIDE_CHAR), plain(' ', Flags::WIDE_CHAR_SPACER),
            plain('Ж', Flags::empty()), Cell::default(),
        ];
        let blank = Cell::default();
        let measured = crate::unicode::measure_utf8_prefix(text, 7, false);
        let direct = PackedHistory::from_utf8(measured, &blank, Some(&blank), Some(reused));
        for mut row in [direct, PackedHistory::encode(&glyphs, None).unwrap()] {
            assert_eq!(row.bytes() - std::mem::size_of::<PackedHistory>(), text.len() + 3);
            assert!(row.iter_cells().rev().map(|c| c.into_owned()).eq(glyphs.iter().rev().cloned()));
            assert_eq!(row.decode(1..7), glyphs[1..7]);
            let mut cursor = HistoryCursor::default();
            for col in [5, 0, 6, 3, 2, 4, 7] {
                assert_eq!(row.cell_with_cursor(col, &mut cursor), glyphs[col]);
            }
            row.truncate(7);
            row.extend_tail(9);
            assert!(row.push(Cell::default()));
            assert_eq!(row.decode(6..10), [
                glyphs[6].clone(), glyphs[6].clone(), glyphs[6].clone(), blank.clone(),
            ]);
            row.truncate(5);
            assert_eq!(row.decode(0..5), glyphs[..5]);
        }
        let mut annotated = glyphs;
        annotated[6].push_zerowidth('\u{301}');
        let row = PackedHistory::encode(&annotated, None)
            .or_else(|| PackedHistory::dense_fallback(&annotated)).unwrap();
        assert_eq!(row.decode(0..8), annotated);
    }
}
