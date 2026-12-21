// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use super::*;
use crate::unicode::MeasuredLine;

// Specialize once per span, not once per character. Owned cells still handle
// hyperlinks, combining marks and independent underline colors.
pub(super) trait SpanCell: Clone {
    fn flags(&self) -> Flags;
    fn set_glyph(&mut self, c: char, flags: Flags);
}

impl SpanCell for CellCore {
    #[inline]
    fn flags(&self) -> Flags { self.flags }
    #[inline]
    fn set_glyph(&mut self, c: char, flags: Flags) {
        self.c = c;
        self.flags = flags;
    }
}

impl SpanCell for Cell {
    #[inline]
    fn flags(&self) -> Flags { self.flags }
    #[inline]
    fn set_glyph(&mut self, c: char, flags: Flags) {
        self.c = c;
        self.flags = flags;
    }
}

#[inline]
pub(super) fn write_glyph<C: SpanCell>(cells: &mut [C], template: &C, c: char, width: usize) {
    let flags = template.flags();
    let mut glyph = template.clone();
    if width == 2 {
        glyph.set_glyph(c, flags | Flags::WIDE_CHAR);
        let mut spacer = template.clone();
        spacer.set_glyph(' ', flags | Flags::WIDE_CHAR_SPACER);
        cells[1] = spacer;
    } else {
        glyph.set_glyph(c, flags);
    }
    cells[0] = glyph;
}

pub(super) fn write_fresh_line(
    row: &mut crate::grid::Row<Cell>, line: MeasuredLine<'_>, template: &Cell,
) {
    fn fill<C: SpanCell>(cells: &mut [C], line: MeasuredLine<'_>, template: &C) {
        if line.wide_count == 0 && line.text().len() == cells.len() {
            for (dst, byte) in cells.iter_mut().zip(line.text().bytes()) {
                let mut cell = template.clone();
                cell.set_glyph(char::from(byte), template.flags());
                *dst = cell;
            }
            return;
        }
        let mut col = 0;
        line.glyphs(|c, width| {
            write_glyph(&mut cells[col..], template, c, width);
            col += width;
        });
        debug_assert_eq!(col, cells.len());
    }

    if template.extra.is_none() && let Some(cells) = row.core_cells_mut(0..line.cols) {
        fill(cells, line, &CellCore::plain(template));
    } else {
        fill(row.cells_mut(0..line.cols), line, template);
    }
}

pub(super) fn write_mixed_prefix<const GRAPHEME: bool>(
    row: &mut crate::grid::Row<Cell>, start: usize, template: &Cell,
    chars: &mut str::Chars<'_>, slow: &mut Option<char>, last_width: &mut usize,
) -> usize {
    fn fill<const GRAPHEME: bool, C: SpanCell>(
        cells: &mut [C], occupied: usize, template: &C, chars: &mut str::Chars<'_>,
        slow: &mut Option<char>, last_width: &mut usize,
    ) -> usize {
        let wide = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        let mut used = 0;
        let text = chars.as_str();
        let mut boundaries = GRAPHEME.then(|| grapheme::SpanBoundaries::new(text));
        while let Some(c) = chars.next() {
            let width = match char_width_fast(c) {
                Some(w @ (1 | 2)) if c != '\u{10eeee}' => w,
                _ => {
                    *slow = Some(c);
                    break;
                },
            };
            // At the start of a fragment the previous base may be in the grid,
            // outside the string available to the boundary cursor.
            if let Some(boundaries) = &mut boundaries
                && !grapheme::is_grapheme_fast_path_safe(c)
                && (used == 0 || !boundaries.independent(c, text.len() - chars.as_str().len()))
            {
                *slow = Some(c);
                break;
            }
            // The unoccupied tail cannot contain an old wide pair. Only
            // overlapping writes need to read cells before replacing them.
            if used + width > cells.len()
                || (used < occupied && (cells[used].flags().intersects(wide)
                    || (width == 2 && cells[used + 1].flags().intersects(wide))))
            {
                *slow = Some(c);
                break;
            }
            write_glyph(&mut cells[used..], template, c, width);
            used += width;
            if GRAPHEME {
                *last_width = width;
            }
        }
        used
    }

    let occupied = row.occupied_len().saturating_sub(start);
    if template.extra.is_none()
        && let Some(count) = row.write_core_prefix(start, |cells| {
            fill::<GRAPHEME, _>(cells, occupied, &CellCore::plain(template), chars, slow, last_width)
        })
    {
        return count;
    }
    row.write_prefix(start, |cells| fill::<GRAPHEME, _>(cells, occupied, template, chars, slow, last_width))
}

/// Both the scrolling writer and direct history use the original CRLF indexes.
#[derive(Clone, Copy)]
pub(super) struct Lines<'a> {
    pub text: &'a str,
    pub ends: &'a [usize],
}

impl<'a> Lines<'a> {
    #[inline]
    pub fn get(self, index: usize) -> &'a str {
        let start = if index == 0 { 0 } else { self.ends[index - 1] };
        &self.text[start..self.ends[index] - 2]
    }
}
