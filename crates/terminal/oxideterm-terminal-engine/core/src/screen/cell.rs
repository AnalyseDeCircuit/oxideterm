// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bitflags::bitflags;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::grid::{self, GridCell};
use crate::index::Column;
use crate::ansi::{Color, Hyperlink as AnsiHyperlink, NamedColor};

pub(crate) use crate::history::CellCore;
pub use crate::history::{CellRef, PackedHistory};

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    #[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
    pub struct Flags: u16 {
        const MULTI_SPACER              = 1 << 15;
        const INVERSE                   = 0b0000_0000_0000_0001;
        const BOLD                      = 0b0000_0000_0000_0010;
        const ITALIC                    = 0b0000_0000_0000_0100;
        const BOLD_ITALIC               = 0b0000_0000_0000_0110;
        const UNDERLINE                 = 0b0000_0000_0000_1000;
        const WRAPLINE                  = 0b0000_0000_0001_0000;
        const WIDE_CHAR                 = 0b0000_0000_0010_0000;
        const WIDE_CHAR_SPACER          = 0b0000_0000_0100_0000;
        const DIM                       = 0b0000_0000_1000_0000;
        const DIM_BOLD                  = 0b0000_0000_1000_0010;
        const HIDDEN                    = 0b0000_0001_0000_0000;
        const STRIKEOUT                 = 0b0000_0010_0000_0000;
        const LEADING_WIDE_CHAR_SPACER  = 0b0000_0100_0000_0000;
        const DOUBLE_UNDERLINE          = 0b0000_1000_0000_0000;
        const UNDERCURL                 = 0b0001_0000_0000_0000;
        const DOTTED_UNDERLINE          = 0b0010_0000_0000_0000;
        const DASHED_UNDERLINE          = 0b0100_0000_0000_0000;
        const ALL_UNDERLINES            = Self::UNDERLINE.bits() | Self::DOUBLE_UNDERLINE.bits()
                                        | Self::UNDERCURL.bits() | Self::DOTTED_UNDERLINE.bits()
                                        | Self::DASHED_UNDERLINE.bits();
    }
}

/// Counter for hyperlinks without explicit ID.
static HYPERLINK_ID_SUFFIX: AtomicU32 = AtomicU32::new(0);

// Combining input does not advance the cursor, so neither screen size nor the
// scrollback limit bounds its allocation. Retain the first 1 KiB of scalars.
pub(crate) const MAX_ZEROWIDTH_CHARS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Hyperlink {
    inner: Arc<HyperlinkInner>,
}

impl Hyperlink {
    pub fn new<T: ToString>(id: Option<T>, uri: String) -> Self {
        let inner = Arc::new(HyperlinkInner::new(id, uri));
        Self { inner }
    }

    pub fn id(&self) -> &str {
        &self.inner.id
    }

    pub fn uri(&self) -> &str {
        &self.inner.uri
    }
}

impl From<AnsiHyperlink> for Hyperlink {
    fn from(value: AnsiHyperlink) -> Self {
        Self::new(value.id, value.uri)
    }
}

impl From<Hyperlink> for AnsiHyperlink {
    fn from(val: Hyperlink) -> Self {
        AnsiHyperlink { id: Some(val.id().to_owned()), uri: val.uri().to_owned() }
    }
}

#[derive(PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
struct HyperlinkInner {
    /// Identifier for the given hyperlink.
    id: String,

    /// Resource identifier of the hyperlink.
    uri: String,
}

impl std::fmt::Debug for HyperlinkInner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl HyperlinkInner {
    pub fn new<T: ToString>(id: Option<T>, uri: String) -> Self {
        let id = match id {
            Some(id) => id.to_string(),
            None => {
                let mut id = HYPERLINK_ID_SUFFIX.fetch_add(1, Ordering::Relaxed).to_string();
                id.push_str("_alacritty");
                id
            },
        };

        Self { id, uri }
    }
}

/// Trait for determining if a reset should be performed.
pub trait ResetDiscriminant<T> {
    /// Value based on which equality for the reset will be determined.
    fn discriminant(&self) -> T;
}

impl<T: Copy> ResetDiscriminant<T> for T {
    fn discriminant(&self) -> T {
        *self
    }
}

impl ResetDiscriminant<Color> for Cell {
    fn discriminant(&self) -> Color {
        self.bg
    }
}

/// Dynamically allocated cell content.
///
/// This storage is reserved for cell attributes which are rarely set. This allows reducing the
/// allocation required ahead of time for every cell, with some additional overhead when the extra
/// storage is actually required.
#[derive(Default, Debug, Clone, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct CellExtra {
    #[cfg_attr(feature = "serde", serde(default))]
    pub(crate) raster: Option<Arc<crate::attributes::SoftGlyph>>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub(crate) sized: Option<crate::attributes::SizedCell>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub(crate) effects: u8,
    pub(crate) zerowidth: Vec<char>,
    pub(crate) underline_color: Option<Color>,
    pub(crate) hyperlink: Option<Hyperlink>,
}

/// Content and attributes of a single cell in the terminal grid.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Cell {
    pub c: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: Flags,
    pub extra: Option<Arc<CellExtra>>,
}

impl Default for Cell {
    #[inline]
    fn default() -> Cell {
        Cell {
            c: ' ',
            bg: Color::Named(NamedColor::Background),
            fg: Color::Named(NamedColor::Foreground),
            flags: Flags::empty(),
            extra: None,
        }
    }
}

impl Cell {
    /// Zerowidth characters stored in this cell.
    #[inline]
    pub fn zerowidth(&self) -> Option<&[char]> {
        self.extra.as_ref().map(|extra| extra.zerowidth.as_slice())
    }

    /// Write a new zerowidth character to this cell.
    #[inline]
    pub fn push_zerowidth(&mut self, character: char) {
        if self
            .extra
            .as_ref()
            .is_some_and(|extra| extra.zerowidth.len() >= MAX_ZEROWIDTH_CHARS)
        {
            return;
        }
        let extra = self.extra.get_or_insert(Default::default());
        Arc::make_mut(extra).zerowidth.push(character);
    }

    /// Remove all wide char data from a cell.
    #[inline(never)]
    pub fn clear_wide(&mut self) {
        self.flags.remove(Flags::WIDE_CHAR);
        if let Some(extra) = self.extra.as_mut() {
            Arc::make_mut(extra).zerowidth = Vec::new();
        }
        self.c = ' ';
    }

    /// Set underline color on the cell.
    pub fn set_underline_color(&mut self, color: Option<Color>) {
        // Repeated SGR resets must not detach a shared OSC 8 hyperlink.
        // If we reset color and we don't have zerowidth we should drop extra storage.
        if color.is_none()
            && self
                .extra
                .as_ref()
                .is_none_or(|extra| extra.effects == 0 && extra.zerowidth.is_empty() && extra.hyperlink.is_none())
        {
            self.extra = None;
        } else if self.underline_color() != color {
            let extra = self.extra.get_or_insert(Default::default());
            Arc::make_mut(extra).underline_color = color;
        }
    }

    /// Underline color stored in this cell.
    #[inline]
    pub fn underline_color(&self) -> Option<Color> {
        self.extra.as_ref()?.underline_color
    }

    /// Set hyperlink.
    pub fn set_hyperlink(&mut self, hyperlink: Option<Hyperlink>) {
        let should_drop = hyperlink.is_none()
            && self
                .extra
                .as_ref()
                .is_none_or(|extra| extra.effects == 0 && extra.zerowidth.is_empty() && extra.underline_color.is_none());

        if should_drop {
            self.extra = None;
        } else if self.extra.as_ref().and_then(|extra| extra.hyperlink.as_ref()) != hyperlink.as_ref() {
            let extra = self.extra.get_or_insert(Default::default());
            Arc::make_mut(extra).hyperlink = hyperlink;
        }
    }

    /// Hyperlink stored in this cell.
    #[inline]
    pub fn hyperlink(&self) -> Option<Hyperlink> {
        self.extra.as_ref()?.hyperlink.clone()
    }

    pub fn effects(&self) -> u8 {
        self.extra.as_ref().map_or(0, |e| e.effects)
    }

    // Keep rare decorations out of the compact grid and share them like OSC 8.
    pub(super) fn update_effects(&mut self, mask: u8, value: u8) {
        let next = (self.effects() & !mask) | value;
        if next == self.effects() { return; }
        if next == 0 && self.extra.as_ref().is_some_and(|e|
            e.zerowidth.is_empty() && e.underline_color.is_none() && e.hyperlink.is_none()) {
            self.extra = None;
        } else {
            Arc::make_mut(self.extra.get_or_insert_with(Default::default)).effects = next;
        }
    }
}

impl GridCell for Cell {
    const REFLOW_HISTORY: bool = true;
    type View<'a> = CellRef<'a>;
    type History = PackedHistory;
    #[inline]
    fn view(&self) -> CellRef<'_> {
        CellRef { c: self.c, fg: self.fg, bg: self.bg, flags: self.flags, extra: self.extra.as_ref() }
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
            && self.extra.as_ref().is_none_or(|extra| {
                extra.raster.is_none() && extra.sized.is_none() && extra.effects == 0 && extra.zerowidth.is_empty()
            })
    }

    #[inline]
    fn flags(&self) -> &Flags {
        &self.flags
    }

    #[inline]
    fn flags_mut(&mut self) -> &mut Flags {
        &mut self.flags
    }

    #[inline]
    fn reset(&mut self, template: &Self) {
        self.c = ' ';
        self.fg = Color::Named(NamedColor::Foreground);
        self.bg = template.bg;
        self.flags = Flags::empty();
        if self.extra.is_some() {
            self.extra = None;
        }
    }
}

impl From<Color> for Cell {
    #[inline]
    fn from(color: Color) -> Self {
        Self { bg: color, ..Cell::default() }
    }
}

/// Get the length of occupied cells in a line.
pub trait LineLength {
    /// Calculate the occupied line length.
    fn line_length(&self) -> Column;
}

impl LineLength for grid::Row<Cell> {
    fn line_length(&self) -> Column {
        let mut length = Column(0);

        if self.cell(Column(self.len() - 1)).flags.contains(Flags::WRAPLINE) {
            return Column(self.len());
        }

        for (index, cell) in self.iter().rev().enumerate() {
            if cell.c != ' '
                || cell.extra.as_ref().is_some_and(|extra| {
                    extra.raster.is_some() || extra.sized.is_some() || extra.effects != 0 || !extra.zerowidth.is_empty()
                })
            {
                length = Column(self.len() - index);
                break;
            }
        }

        length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::mem;

    use crate::grid::Row;
    use crate::index::Column;

    #[test]
    fn cell_size_is_below_cap() {
        // Expected cell size on 64-bit architectures.
        const EXPECTED_CELL_SIZE: usize = 24;

        // Ensure that cell size isn't growing by accident.
        assert!(mem::size_of::<Cell>() <= EXPECTED_CELL_SIZE);
    }

    #[test]
    fn combining_input_is_bounded_without_changing_shared_cells() {
        let mut cell = Cell { c: 'e', ..Cell::default() };
        cell.push_zerowidth('\u{301}');
        let previous = cell.clone();
        for _ in 0..4096 {
            cell.push_zerowidth('\u{308}');
        }
        let expected: Vec<_> = std::iter::once('\u{301}')
            .chain(std::iter::repeat_n('\u{308}', 255))
            .collect();
        assert_eq!(cell.zerowidth(), Some(expected.as_slice()));
        assert_eq!(previous.zerowidth(), Some(&['\u{301}'][..]));
        assert_eq!(cell.c, 'e');
    }

    #[test]
    fn line_length_works() {
        let mut row = Row::<Cell>::new(10);
        row.cell_mut(Column(5)).c = 'a';

        assert_eq!(row.line_length(), Column(6));
    }

    #[test]
    fn line_length_works_with_wrapline() {
        let mut row = Row::<Cell>::new(10);
        row.cell_mut(Column(9)).flags.insert(super::Flags::WRAPLINE);

        assert_eq!(row.line_length(), Column(10));
    }
}
