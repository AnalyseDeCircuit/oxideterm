// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Paint-ready terminal row data shared by runtime and presentation crates.
//!
//! This crate deliberately contains no terminal transport or PTY behavior so
//! Unicode layout and other readers can consume snapshots without importing
//! the complete terminal runtime dependency graph.

use std::{
    hash::{BuildHasher, Hash, Hasher},
    sync::{Arc, LazyLock},
};

// Adjacent snapshots must agree on a seed; render cache signatures stay process-local.
static ROW_SIGNATURE_HASHER: LazyLock<foldhash::quality::RandomState> =
    LazyLock::new(foldhash::quality::RandomState::default);

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct TerminalCell(CellStorage);

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
enum CellStorage {
    Inline(TerminalPaint),
    Decorated(Box<(TerminalPaint, Arc<TerminalCellExtra>)>),
}

// The scalar's invalid values leave room for the enum tag without a tagged
// pointer. All snapshot consumers see the same paint fields in either case.
#[repr(C)]
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct TerminalPaint {
    pub ch: char,
    pub fg: TerminalColor,
    pub bg: TerminalColor,
    pub style_origin: TerminalStyleOrigin,
    pub attrs: TerminalAttrs,
    pub wide: bool,
}

const _: () = assert!(std::mem::size_of::<TerminalCell>() == 16);

impl std::ops::Deref for TerminalCell {
    type Target = TerminalPaint;

    fn deref(&self) -> &Self::Target {
        match &self.0 {
            CellStorage::Inline(paint) => paint,
            CellStorage::Decorated(cell) => &cell.0,
        }
    }
}

impl std::ops::DerefMut for TerminalCell {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match &mut self.0 {
            CellStorage::Inline(paint) => paint,
            CellStorage::Decorated(cell) => &mut cell.0,
        }
    }
}

/// Heap-backed metadata omitted from the common single-codepoint, non-hyperlink cell.
#[derive(Clone, Default, Hash, PartialEq, Eq)]
pub struct TerminalCellExtra {
    pub sized: Option<oxideterm_terminal_attributes::SizedCell>,
    zerowidth: String,
    hyperlink: Option<String>,
    hyperlink_id: Option<Box<str>>,
    underline_color: Option<TerminalColor>,
}

impl std::fmt::Debug for TerminalCellExtra {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalCellExtra")
            .field("hyperlink", &self.hyperlink.is_some())
            .field("underline_color", &self.underline_color)
            .finish_non_exhaustive()
    }
}

impl TerminalCell {
    pub fn new(
        ch: char,
        fg: TerminalColor,
        bg: TerminalColor,
        attrs: TerminalAttrs,
        style_origin: TerminalStyleOrigin,
    ) -> Self {
        Self(CellStorage::Inline(TerminalPaint {
            ch,
            fg,
            bg,
            attrs,
            style_origin,
            wide: false,
        }))
    }

    pub fn extra(&self) -> Option<&Arc<TerminalCellExtra>> {
        match &self.0 {
            CellStorage::Inline(_) => None,
            CellStorage::Decorated(cell) => Some(&cell.1),
        }
    }

    pub fn set_shared_extra(&mut self, extra: Arc<TerminalCellExtra>) {
        self.0 = CellStorage::Decorated(Box::new((**self, extra)));
    }

    pub fn zerowidth(&self) -> &str {
        self.extra().map_or("", |extra| extra.zerowidth.as_str())
    }

    #[inline]
    pub fn sized(&self) -> Option<&oxideterm_terminal_attributes::SizedCell> {
        self.extra()?.sized.as_ref()
    }

    /// The grid already resolved width, including variation selectors and OSC 66.
    #[inline]
    pub fn span(&self) -> usize {
        self.sized()
            .map_or(1 + usize::from(self.wide), |s| usize::from(s.cols).max(1))
    }

    #[inline]
    pub fn is_padding(&self) -> bool {
        self.style_origin.leading_wide_spacer()
            || self.sized().is_some_and(|s| s.x != 0 || s.y != 0)
    }

    pub fn hyperlink(&self) -> Option<&str> {
        self.extra().and_then(|extra| extra.hyperlink.as_deref())
    }

    pub fn hyperlink_id(&self) -> Option<&str> {
        self.extra().and_then(|extra| extra.hyperlink_id.as_deref())
    }

    pub fn set_hyperlink_id(&mut self, id: &str) {
        self.update_extra(|extra| extra.hyperlink_id = Some(id.into()));
    }

    pub fn underline_color(&self) -> Option<TerminalColor> {
        self.extra().and_then(|extra| extra.underline_color)
    }

    pub fn set_extra(&mut self, zerowidth: String, hyperlink: Option<String>) {
        self.set_extra_with_underline_color(zerowidth, hyperlink, None);
    }

    pub fn set_extra_with_underline_color(
        &mut self,
        zerowidth: String,
        hyperlink: Option<String>,
        underline_color: Option<TerminalColor>,
    ) {
        if zerowidth.is_empty() && hyperlink.is_none() && underline_color.is_none() {
            self.0 = CellStorage::Inline(**self);
        } else {
            self.set_shared_extra(Arc::new(TerminalCellExtra {
                sized: None,
                zerowidth,
                hyperlink,
                hyperlink_id: None,
                underline_color,
            }));
        }
    }

    fn update_extra(&mut self, change: impl FnOnce(&mut TerminalCellExtra)) {
        match &mut self.0 {
            CellStorage::Inline(_) => {
                let mut extra = TerminalCellExtra::default();
                change(&mut extra);
                if extra != TerminalCellExtra::default() {
                    self.set_shared_extra(Arc::new(extra));
                }
            }
            CellStorage::Decorated(cell) => {
                change(Arc::make_mut(&mut cell.1));
                if *cell.1 == TerminalCellExtra::default() {
                    self.0 = CellStorage::Inline(cell.0);
                }
            }
        }
    }

    pub fn set_sized(&mut self, sized: oxideterm_terminal_attributes::SizedCell) {
        self.update_extra(|extra| extra.sized = Some(sized));
    }

    pub fn set_zerowidth(&mut self, zerowidth: String) {
        self.update_extra(|extra| extra.zerowidth = zerowidth);
    }

    pub fn set_hyperlink(&mut self, hyperlink: Option<String>) {
        self.update_extra(|extra| {
            extra.hyperlink = hyperlink;
            extra.hyperlink_id = None;
        });
    }

    pub fn set_underline_color(&mut self, underline_color: Option<TerminalColor>) {
        self.update_extra(|extra| extra.underline_color = underline_color);
    }
}

/// Tracks explicit terminal colors in one byte so every snapshot cell stays compact.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub struct TerminalStyleOrigin(u8);

impl TerminalStyleOrigin {
    const FOREGROUND_EXPLICIT: u8 = 1 << 0;
    const BACKGROUND_EXPLICIT: u8 = 1 << 1;
    const FOREGROUND_DEFAULT_BACKGROUND: u8 = 1 << 2;
    const LEADING_WIDE_SPACER: u8 = 1 << 3;

    /// The upper nibble holds slow/rapid blink, overline and frame, in that order.
    pub const fn with_effects(self, effects: u8) -> Self {
        Self((self.0 & 15) | (effects << 4))
    }

    pub const fn effects(self) -> u8 {
        self.0 >> 4
    }

    pub const fn new(foreground_explicit: bool, background_explicit: bool) -> Self {
        Self(
            (if foreground_explicit {
                Self::FOREGROUND_EXPLICIT
            } else {
                0
            }) | (if background_explicit {
                Self::BACKGROUND_EXPLICIT
            } else {
                0
            }),
        )
    }

    #[inline]
    pub const fn foreground_explicit(self) -> bool {
        self.0 & Self::FOREGROUND_EXPLICIT != 0
    }

    #[inline]
    pub const fn background_explicit(self) -> bool {
        self.0 & Self::BACKGROUND_EXPLICIT != 0
    }

    /// Preserve the default background's identity when reverse video moves it to the foreground.
    pub const fn with_foreground_default_background(mut self) -> Self {
        self.0 |= Self::FOREGROUND_DEFAULT_BACKGROUND;
        self
    }

    pub const fn foreground_is_default_background(self) -> bool {
        self.0 & Self::FOREGROUND_DEFAULT_BACKGROUND != 0
    }

    /// Marks the row-end padding cell inserted before a wrapped wide glyph so
    /// selection and copy skip layout padding without expanding `TerminalCell`.
    #[inline]
    pub const fn with_leading_wide_spacer(mut self) -> Self {
        self.0 |= Self::LEADING_WIDE_SPACER;
        self
    }

    #[inline]
    pub const fn leading_wide_spacer(self) -> bool {
        self.0 & Self::LEADING_WIDE_SPACER != 0
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct TerminalColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl TerminalColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// SGR 4:x underline style packed into the top 3 bits of [`TerminalAttrs`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum TerminalUnderlineStyle {
    #[default]
    None = 0,
    Single = 1,
    Double = 2,
    Curly = 3,
    Dotted = 4,
    Dashed = 5,
}

/// Stores independent terminal text attributes as bits in snapshot hot storage.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub struct TerminalAttrs(u8);

impl TerminalAttrs {
    const BOLD: u8 = 1 << 0;
    const DIM: u8 = 1 << 1;
    const ITALIC: u8 = 1 << 2;
    const STRIKEOUT: u8 = 1 << 3;
    const INVERSE: u8 = 1 << 4;
    const UNDERLINE_SHIFT: u8 = 5;
    const UNDERLINE_MASK: u8 = 0b111 << Self::UNDERLINE_SHIFT;

    pub const fn new(
        bold: bool,
        dim: bool,
        italic: bool,
        underline: bool,
        strikeout: bool,
        inverse: bool,
    ) -> Self {
        let style = if underline {
            TerminalUnderlineStyle::Single
        } else {
            TerminalUnderlineStyle::None
        };
        Self::with_underline(bold, dim, italic, style, strikeout, inverse)
    }

    pub const fn with_underline(
        bold: bool,
        dim: bool,
        italic: bool,
        underline_style: TerminalUnderlineStyle,
        strikeout: bool,
        inverse: bool,
    ) -> Self {
        Self(
            (if bold { Self::BOLD } else { 0 })
                | (if dim { Self::DIM } else { 0 })
                | (if italic { Self::ITALIC } else { 0 })
                | (if strikeout { Self::STRIKEOUT } else { 0 })
                | (if inverse { Self::INVERSE } else { 0 })
                | ((underline_style as u8) << Self::UNDERLINE_SHIFT),
        )
    }

    #[inline]
    pub const fn with_underline_style(self, underline_style: TerminalUnderlineStyle) -> Self {
        Self((self.0 & !Self::UNDERLINE_MASK) | ((underline_style as u8) << Self::UNDERLINE_SHIFT))
    }

    #[inline]
    pub const fn bold(self) -> bool {
        self.0 & Self::BOLD != 0
    }

    #[inline]
    pub const fn dim(self) -> bool {
        self.0 & Self::DIM != 0
    }

    #[inline]
    pub const fn italic(self) -> bool {
        self.0 & Self::ITALIC != 0
    }

    #[inline]
    pub const fn underline_style(self) -> TerminalUnderlineStyle {
        match (self.0 & Self::UNDERLINE_MASK) >> Self::UNDERLINE_SHIFT {
            1 => TerminalUnderlineStyle::Single,
            2 => TerminalUnderlineStyle::Double,
            3 => TerminalUnderlineStyle::Curly,
            4 => TerminalUnderlineStyle::Dotted,
            5 => TerminalUnderlineStyle::Dashed,
            _ => TerminalUnderlineStyle::None,
        }
    }

    #[inline]
    pub const fn underline(self) -> bool {
        !matches!(self.underline_style(), TerminalUnderlineStyle::None)
    }

    #[inline]
    pub const fn strikeout(self) -> bool {
        self.0 & Self::STRIKEOUT != 0
    }

    #[inline]
    pub const fn inverse(self) -> bool {
        self.0 & Self::INVERSE != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowContentSignature {
    pub digest: u64,
    // Match the grid's u32 column bounds. The niche keeps the optional
    // digest, right edge and output time together in sixteen bytes.
    end: std::num::NonZeroU32,
    output_millis_plus_one: Option<std::num::NonZeroU32>,
}

/// Negative results are authoritative only for the current cell buffer.
/// An untracked edit must fall back to the original full inspection.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowHints(u8);

impl RowHints {
    pub fn rendition(self) -> u8 {
        self.0 >> 6
    }
    pub fn with_rendition(self, kind: u8) -> Self {
        Self((self.0 & 63) | (kind << 6))
    }
    pub fn column_scale(self) -> usize {
        1 + usize::from(self.rendition() != 0)
    }
    const KNOWN: u8 = 1;
    const BIDI: u8 = 2;
    const COLON: u8 = 4;
    const LINK: u8 = 8;
    const MIXED_TAIL: u8 = 16;
    const HTTP_START: u8 = 32;

    pub fn may_have_bidi(self) -> bool {
        self.0 & (Self::KNOWN | Self::BIDI) != Self::KNOWN
    }
    pub fn may_have_colon(self) -> bool {
        self.0 & (Self::KNOWN | Self::COLON) != Self::KNOWN
    }
    pub fn may_have_links(self) -> bool {
        self.0 & (Self::KNOWN | Self::LINK) != Self::KNOWN
    }
    pub fn may_start_http(self) -> bool {
        self.0 & (Self::KNOWN | Self::HTTP_START) != Self::KNOWN
    }

    fn observe(&mut self, cell: &TerminalCell) {
        // Only rule out known LTR ranges. Extra scalars may themselves be RTL
        // or contain part of a URL, even when the base character is ASCII.
        if !matches!(cell.ch as u32, 0..=127 | 0x3040..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7a3)
        {
            self.0 |= Self::BIDI;
        }
        if cell.ch == ':' {
            self.0 |= Self::COLON;
        }
        if cell.ch == 'h' {
            self.0 |= Self::HTTP_START;
        }
        if let Some(extra) = cell.extra() {
            if !extra.zerowidth.is_empty() {
                self.0 |= Self::BIDI | Self::COLON | Self::HTTP_START;
            }
            if extra.hyperlink.is_some() {
                self.0 |= Self::LINK;
            }
        }
    }
}

fn has_content(cell: &TerminalCell) -> bool {
    !cell.ch.is_whitespace()
        || !cell.zerowidth().is_empty()
        || cell.style_origin.foreground_explicit()
        || cell.style_origin.background_explicit()
        || cell.style_origin.effects() != 0
        || cell.extra().is_some_and(|e| e.sized.is_some())
        || cell.attrs != Default::default()
        || cell.hyperlink().is_some()
}

/// Accumulate facts while converting the grid. Repeated viewport padding
/// needs only one observation; its actual paint is still part of the key.
#[derive(Default)]
pub struct RowScan {
    hints: RowHints,
    end: usize,
    tail: Option<TerminalPaint>,
}

impl RowScan {
    #[inline]
    pub fn observe(&mut self, col: usize, cell: &TerminalCell) {
        self.hints.observe(cell);
        if has_content(cell) {
            self.end = col + 1;
            self.tail = None;
            self.hints.0 &= !RowHints::MIXED_TAIL;
        } else if cell.extra().is_some() || *self.tail.get_or_insert(**cell) != **cell {
            self.hints.0 |= RowHints::MIXED_TAIL;
        }
    }

    fn inspect(cells: &[TerminalCell]) -> Self {
        let mut scan = Self::default();
        for (col, cell) in cells.iter().enumerate() {
            scan.observe(col, cell);
        }
        scan
    }
}

#[derive(Clone, Debug)]
pub struct TerminalRow {
    /// Stable presentation identity assigned by the pane. Zero means unassigned.
    pub line_id: u64,
    /// Opaque identity of the backing emulator row used for adjacent-snapshot reuse.
    pub source_id: usize,
    pub absolute_line: i64,
    pub cells: Arc<Vec<TerminalCell>>,
    pub wrapped: bool,
    pub active_input: bool,
    pub hints: RowHints,
    pub signature: u64,
    /// Output identity excludes input focus and unstyled trailing grid padding.
    pub timestamp_signature: Option<RowContentSignature>,
}

impl TerminalRow {
    pub fn output_millis(&self) -> Option<u32> {
        Some(self.timestamp_signature?.output_millis_plus_one?.get() - 1)
    }

    pub fn set_output_millis(&mut self, millis: Option<u32>) {
        if let Some(stamp) = &mut self.timestamp_signature {
            stamp.output_millis_plus_one =
                millis.and_then(|ms| std::num::NonZeroU32::new(ms.saturating_add(1)));
        }
    }

    /// Count the owned paint storage once per shared row. Hyperlink and combining
    /// metadata can be shared across rows and are not exclusive to this buffer.
    pub fn cell_storage_bytes(&self) -> usize {
        let decorated = self
            .cells
            .iter()
            .filter(|cell| cell.extra().is_some())
            .count();
        self.cells.capacity() * std::mem::size_of::<TerminalCell>()
            + decorated * std::mem::size_of::<(TerminalPaint, Arc<TerminalCellExtra>)>()
    }

    /// Keep the physical index for callers mapping text back to the screen.
    pub fn text_cells(&self) -> impl DoubleEndedIterator<Item = (usize, &TerminalCell)> {
        self.cells
            .iter()
            .enumerate()
            .filter(|(col, cell)| !cell.is_padding() && (*col == 0 || !self.cells[*col - 1].wide))
    }

    /// Physical text retains padding for consumers that count grid columns.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for cell in self.cells.iter() {
            text.push(cell.ch);
            text.push_str(cell.zerowidth());
        }
        text
    }

    pub fn cells_mut(&mut self) -> &mut Vec<TerminalCell> {
        // Snapshot rows can share unchanged cell buffers across frames. Writers
        // use copy-on-write so older snapshots remain stable.
        self.hints = RowHints::default().with_rendition(self.hints.rendition());
        Arc::make_mut(&mut self.cells)
    }

    pub fn refresh_signature(&mut self) {
        self.finish_scan(RowScan::inspect(&self.cells));
    }

    pub fn finish_scan(&mut self, scan: RowScan) {
        self.hints =
            RowHints(scan.hints.0 | RowHints::KNOWN).with_rendition(self.hints.rendition());
        (self.signature, self.timestamp_signature) = self.signatures(&scan);
    }

    pub fn compute_signature(&self) -> u64 {
        self.signatures(&RowScan::inspect(&self.cells)).0
    }

    fn signatures(&self, scan: &RowScan) -> (u64, Option<RowContentSignature>) {
        let end = scan.end;
        let uniform = scan.hints.0 & RowHints::MIXED_TAIL == 0;
        let (paint, content) = self.cell_digest(0..self.cells.len(), end, uniform);
        let mut header = ROW_SIGNATURE_HASHER.build_hasher();
        self.wrapped.hash(&mut header);
        if self.hints.rendition() != 0 {
            self.hints.rendition().hash(&mut header);
        }
        let timestamp = std::num::NonZeroU32::new(end as u32).map(|end| RowContentSignature {
            digest: content ^ header.finish(),
            end,
            output_millis_plus_one: self
                .timestamp_signature
                .and_then(|s| s.output_millis_plus_one),
        });
        self.cells.len().hash(&mut header);
        if uniform && end < self.cells.len() {
            self.cells[end].hash(&mut header);
        }
        (
            header.finish() ^ u64::from(self.active_input) ^ paint,
            timestamp,
        )
    }

    const SIGNATURE_BLOCK: usize = 16;

    // Hash the common payload once. The paint key also covers origin flags,
    // underline colors and padding. Position disambiguates swapped blocks.
    fn cell_digest(
        &self,
        columns: std::ops::Range<usize>,
        content_end: usize,
        uniform: bool,
    ) -> (u64, u64) {
        const BLOCK: usize = TerminalRow::SIGNATURE_BLOCK;
        let first = columns.start / BLOCK;
        let limit = if uniform {
            content_end
        } else {
            self.cells.len()
        };
        if first * BLOCK >= limit {
            return (0, 0);
        }
        let end = (columns.end.div_ceil(BLOCK) * BLOCK).min(limit);
        let mut paint = 0;
        let mut content = 0;
        for (offset, block) in self.cells[first * BLOCK..end].chunks(BLOCK).enumerate() {
            let index = first + offset;
            let n = content_end.saturating_sub(index * BLOCK).min(block.len());
            let mut hash = ROW_SIGNATURE_HASHER.build_hasher();
            index.hash(&mut hash);
            n.hash(&mut hash);
            let mut details = ROW_SIGNATURE_HASHER.build_hasher();
            index.hash(&mut details);
            let mut origins = 0u128;
            for (i, cell) in block[..n].iter().enumerate() {
                cell.ch.hash(&mut hash);
                cell.fg.hash(&mut hash);
                cell.bg.hash(&mut hash);
                cell.attrs.hash(&mut hash);
                cell.wide.hash(&mut hash);
                if let Some(extra) = cell.extra() {
                    i.hash(&mut details);
                    extra.underline_color.hash(&mut details);
                    if !extra.zerowidth.is_empty() || extra.hyperlink.is_some() {
                        i.hash(&mut hash);
                        extra.zerowidth.hash(&mut hash);
                        extra.hyperlink.hash(&mut hash);
                        extra.hyperlink_id.hash(&mut hash);
                    }
                }
                origins = (origins << 8) | u128::from(cell.style_origin.0);
            }
            let common = hash.finish();
            if n != 0 {
                content ^= common;
            }
            origins.hash(&mut details);
            block[n..].hash(&mut details);
            paint ^= common.rotate_left(17) ^ details.finish();
        }
        (paint, content)
    }

    /// Patch a fixed-width row without hashing or copying unaffected cells
    /// when the previous frame has already been released by its readers.
    pub fn replace_columns(
        &mut self,
        columns: std::ops::Range<usize>,
        replace: impl FnOnce(&mut [TerminalCell]),
    ) {
        // Cursor travel can span a full row even for a short edit. When
        // touching most blocks, one complete hash costs less than two deltas.
        let old_end = self.timestamp_signature.map_or(0, |s| s.end.get() as usize);
        let uniform = self.hints.0 & RowHints::MIXED_TAIL == 0;
        if self.hints.0 & RowHints::KNOWN == 0
            || (columns.end >= old_end && (!uniform || columns.end == self.cells.len()))
            || (columns.end.div_ceil(Self::SIGNATURE_BLOCK) - columns.start / Self::SIGNATURE_BLOCK)
                * 2
                >= self.cells.len().div_ceil(Self::SIGNATURE_BLOCK)
        {
            replace(&mut Arc::make_mut(&mut self.cells)[columns]);
            self.refresh_signature();
        } else {
            let (paint, content) = self.cell_digest(columns.clone(), old_end, uniform);
            replace(&mut Arc::make_mut(&mut self.cells)[columns.clone()]);
            // Retaining a positive hint can only trigger extra inspection.
            // New RTL cells, colons and hyperlinks must be visible immediately.
            for cell in &self.cells[columns.clone()] {
                self.hints.observe(cell);
            }
            let end = if old_end > columns.end {
                old_end
            } else {
                let end = self.cells[..columns.end]
                    .iter()
                    .rposition(has_content)
                    .map_or(0, |i| i + 1);
                if self.cells[end..columns.end]
                    .iter()
                    .any(|cell| cell != &self.cells[columns.end])
                {
                    self.refresh_signature();
                    return;
                }
                end
            };
            // When an edit spans a gap, untouched blocks can switch between
            // padding and interior spaces. Rebuild only on that boundary case.
            if old_end != end
                && (old_end.min(end)
                    < columns.start / Self::SIGNATURE_BLOCK * Self::SIGNATURE_BLOCK
                    || old_end == 0
                    || end == 0)
            {
                self.refresh_signature();
                return;
            }
            let (new_paint, new_content) = self.cell_digest(columns, end, uniform);
            self.signature ^= paint ^ new_paint;
            if let (Some(timestamp), Some(end)) = (
                &mut self.timestamp_signature,
                std::num::NonZeroU32::new(end as u32),
            ) {
                timestamp.digest ^= content ^ new_content;
                timestamp.end = end;
            }
        }
    }

    /// Active-input semantics can change with no change to the cell buffer.
    pub fn set_active_input(&mut self, active: bool) {
        if self.active_input != active {
            self.active_input = active;
            self.signature ^= 1;
        }
    }

    pub fn reuse_cells_from_if_equal(&mut self, previous: &Self) -> bool {
        let same_line = if self.line_id != 0 && previous.line_id != 0 {
            self.line_id == previous.line_id
        } else {
            self.absolute_line == previous.absolute_line
        };
        if self.signature != previous.signature
            || !same_line
            || self.wrapped != previous.wrapped
            || self.active_input != previous.active_input
            || self.cells.as_ref() != previous.cells.as_ref()
        {
            return false;
        }

        self.cells = previous.cells.clone();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cell(ch: char) -> TerminalCell {
        TerminalCell::new(
            ch,
            TerminalColor::rgb(0xe6, 0xe8, 0xeb),
            TerminalColor::rgb(0x0d, 0x0f, 0x12),
            TerminalAttrs::default(),
            TerminalStyleOrigin::default(),
        )
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn terminal_cell_keeps_common_case_compact() {
        assert_eq!(std::mem::size_of::<TerminalAttrs>(), 1);
        assert_eq!(std::mem::size_of::<TerminalStyleOrigin>(), 1);
        assert_eq!(std::mem::size_of::<TerminalCell>(), 16);
    }

    #[test]
    fn packed_style_fields_preserve_each_flag() {
        let alternating = TerminalAttrs::new(true, false, true, false, true, false);
        let complementary = TerminalAttrs::new(false, true, false, true, false, true);
        let foreground_origin = TerminalStyleOrigin::new(true, false);
        let background_origin = TerminalStyleOrigin::new(false, true);

        assert!(alternating.bold());
        assert!(!alternating.dim());
        assert!(alternating.italic());
        assert!(!alternating.underline());
        assert!(alternating.strikeout());
        assert!(!alternating.inverse());
        assert!(!complementary.bold());
        assert!(complementary.dim());
        assert!(!complementary.italic());
        assert!(complementary.underline());
        assert!(!complementary.strikeout());
        assert!(complementary.inverse());
        assert!(foreground_origin.foreground_explicit());
        assert!(!foreground_origin.background_explicit());
        assert!(!background_origin.foreground_explicit());
        assert!(background_origin.background_explicit());

        for style in [
            TerminalUnderlineStyle::None,
            TerminalUnderlineStyle::Single,
            TerminalUnderlineStyle::Double,
            TerminalUnderlineStyle::Curly,
            TerminalUnderlineStyle::Dotted,
            TerminalUnderlineStyle::Dashed,
        ] {
            let styled = alternating.with_underline_style(style);
            assert_eq!(styled.underline_style(), style);
            assert_eq!(styled.underline(), style != TerminalUnderlineStyle::None);
            assert!(styled.bold());
            assert!(!styled.dim());
            assert!(styled.italic());
            assert!(styled.strikeout());
            assert!(!styled.inverse());
        }
    }

    #[test]
    fn terminal_cell_extra_uses_copy_on_write_and_clears_empty_state() {
        let mut original = test_cell('e');
        let red = TerminalColor::rgb(0xff, 0x55, 0x55);
        original.set_extra_with_underline_color(
            "\u{301}".to_string(),
            Some("https://example.com".to_string()),
            Some(red),
        );
        let mut changed = original.clone();

        changed.wide = true;
        changed.ch = 'f';
        changed.set_zerowidth(String::new());
        changed.set_hyperlink(None);
        assert_eq!(changed.underline_color(), Some(red));
        assert!(changed.extra().is_some());

        changed.set_underline_color(None);

        assert_eq!(original.zerowidth(), "\u{301}");
        assert_eq!(original.hyperlink(), Some("https://example.com"));
        assert_eq!(original.underline_color(), Some(red));
        assert!(changed.extra().is_none());
        assert_eq!((original.ch, original.wide), ('e', false));
        assert_eq!((changed.ch, changed.wide), ('f', true));
    }

    #[test]
    fn row_signature_tracks_paint_relevant_content() {
        let mut row = TerminalRow {
            line_id: 0,
            source_id: 0,
            absolute_line: 0,
            cells: Arc::new(vec![test_cell('a')]),
            wrapped: false,
            active_input: false,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        row.refresh_signature();
        let first = row.signature;

        row.cells_mut()[0].ch = 'b';
        row.refresh_signature();

        assert_ne!(first, row.signature);

        // A wide viewport uses the delta path even when the edit straddles
        // a block boundary. Swapping distinct cells must not cancel out.
        row.cells_mut().resize(120, test_cell('a'));
        row.cells_mut()[15].ch = 'b';
        row.refresh_signature();
        let before = row.clone();
        row.replace_columns(15..17, |pair| pair.swap(0, 1));
        assert_eq!((row.cells[15].ch, row.cells[16].ch), ('a', 'b'));
        assert_eq!((before.cells[15].ch, before.cells[16].ch), ('b', 'a'));
        assert_ne!(row.signature, before.signature);
        assert_eq!(row.signature, row.compute_signature());
        assert_ne!(row.timestamp_signature, before.timestamp_signature);
        let content = row.timestamp_signature;
        row.cells_mut().resize(186, test_cell(' '));
        row.refresh_signature();
        assert_eq!(row.timestamp_signature, content);
        row.replace_columns(155..156, |cells| cells[0].ch = 'x');
        assert_ne!(row.timestamp_signature, content);
        row.replace_columns(155..156, |cells| cells[0].ch = ' ');
        assert_eq!(row.timestamp_signature, content);
        let plain = row.signature;
        row.replace_columns(120..121, |cells| cells[0].ch = 'x');
        assert_eq!(row.signature, row.compute_signature());
        row.replace_columns(120..121, |cells| cells[0].ch = ' ');
        assert_eq!(row.signature, plain);
        // A blank carrying a distinct paint must invalidate the row even
        // though it is outside the timestamp's meaningful content.
        row.replace_columns(166..167, |cells| {
            cells[0].bg = TerminalColor::rgb(12, 34, 56)
        });
        assert_ne!(row.signature, plain);
        assert_eq!(row.signature, row.compute_signature());
        assert_eq!(row.timestamp_signature, content);
    }
}
