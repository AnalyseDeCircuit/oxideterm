// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use super::*;
use crate::unicode::{MeasuredLine, Run, WideRun, simple_wide_triple, uniform_prefix};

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

pub(super) fn repeat_glyph(row: &mut crate::grid::Row<Cell>, range: Range<usize>, glyph: &Cell) {
    fn fill<C: SpanCell>(cells: &mut [C], glyph: C) {
        if !glyph.flags().contains(Flags::WIDE_CHAR) {
            cells.fill(glyph);
            return;
        }
        let mut spacer = glyph.clone();
        spacer.set_glyph(' ', (glyph.flags() - Flags::WIDE_CHAR) | Flags::WIDE_CHAR_SPACER);
        for pair in cells.chunks_exact_mut(2) {
            pair[0].clone_from(&glyph);
            pair[1].clone_from(&spacer);
        }
    }
    if glyph.extra.is_none() && let Some(cells) = row.core_cells_mut(range.clone()) {
        fill(cells, CellCore::plain(glyph));
    } else {
        fill(row.cells_mut(range), glyph.clone());
    }
}

// The two stores specialize for inline cells and for cells owning extras.
// A wide run reuses its spacer template and the decoder's triple-byte proof.
#[inline]
fn narrow<C: SpanCell>(cells: &mut [C], template: &C, text: &str, ascii: bool) -> usize {
    let flags = template.flags();
    let mut count = 0;
    let mut store = |c| {
        let mut glyph = template.clone();
        glyph.set_glyph(c, flags);
        cells[count] = glyph;
        count += 1;
    };
    if ascii {
        text.bytes().map(char::from).for_each(&mut store);
    } else {
        text.chars().for_each(&mut store);
    }
    count
}

#[inline]
fn wide<C: SpanCell>(cells: &mut [C], template: &C, run: WideRun<'_>) -> usize {
    let flags = template.flags();
    let mut spacer = template.clone();
    spacer.set_glyph(' ', flags | Flags::WIDE_CHAR_SPACER);
    let mut count = 0;
    run.decode(|c| {
        let mut glyph = template.clone();
        glyph.set_glyph(c, flags | Flags::WIDE_CHAR);
        cells[count] = glyph;
        cells[count + 1] = spacer.clone();
        count += 2;
    });
    count
}

#[inline]
fn store_uniform<C: SpanCell>(cells: &mut [C], template: &C, run: Run<'_>) -> (usize, usize) {
    match run {
        Run::Narrow(text) => (narrow(cells, template, text, true), 1),
        Run::Wide(run) => (wide(cells, template, run), 2),
        Run::Fragmented(..) => unreachable!(),
    }
}

// A printable byte adjacent to an independent ideograph or Hangul syllable
// always consumes four bytes and three columns, in either order. No width
// table lookup, temporary UTF-32 buffer or cross-row lookahead is needed.
#[inline]
fn alternating_pair<C: SpanCell>(cells: &mut [C], template: &C, text: &str) -> Option<usize> {
    let &[a, b, c, d] = text.as_bytes().first_chunk::<4>()?;
    let dst = cells.first_chunk_mut::<3>()?;
    if (0x20..=0x7e).contains(&a) && simple_wide_triple(b, c) {
        write_glyph(dst, template, char::from(a), 1);
        write_glyph(&mut dst[1..], template, text[1..].chars().next().unwrap(), 2);
        Some(2)
    } else if (0x20..=0x7e).contains(&d) && simple_wide_triple(a, b) {
        write_glyph(dst, template, text.chars().next().unwrap(), 2);
        write_glyph(&mut dst[2..], template, char::from(d), 1);
        Some(1)
    } else {
        None
    }
}

// The inline run table was exhausted. For ASCII mixed with wide triples
// the measured byte and column totals still prove every scalar's width.
fn fragmented<C: SpanCell>(
    cells: &mut [C], template: &C, mut text: &str, mut remaining: usize,
    mut widths: crate::unicode::TailWidths, simple: bool,
) {
    let mut col = 0;
    while !text.is_empty() {
        if remaining == 0 {
            col += narrow(&mut cells[col..], template, text, simple);
            break;
        }
        if alternating_pair(&mut cells[col..], template, text).is_some() {
            remaining -= 1;
            col += 3;
            text = &text[4..];
            continue;
        }
        if let Some((run, len)) = uniform_prefix(text, cells.len() - col) {
            let (written, width) = store_uniform(&mut cells[col..], template, run);
            if width == 2 { remaining -= written / 2; }
            col += written;
            text = &text[len..];
            continue;
        }
        let c = text.chars().next().unwrap();
        let width = if simple { 1 + usize::from(!c.is_ascii()) }
            else { widths.next_width(text.as_bytes()) };
        write_glyph(&mut cells[col..], template, c, width);
        remaining -= width - 1;
        col += width;
        text = &text[c.len_utf8()..];
    }
    debug_assert_eq!((col, remaining), (cells.len(), 0));
}

pub(super) fn write_measured_line(
    row: &mut crate::grid::Row<Cell>, start: usize, line: MeasuredLine<'_>, template: &Cell,
) {
    if line.wide_count == 0 && line.text().len() == line.cols && row.occupied_len() == start {
        return row.write_fresh_ascii(start, line.text(), template);
    }
    fn fill<C: SpanCell>(cells: &mut [C], line: MeasuredLine<'_>, template: &C) {
        let mut col = 0;
        let simple = line.ascii_and_triples();
        line.runs(|run| {
            let dst = &mut cells[col..];
            col += match run {
                Run::Narrow(text) => narrow(dst, template, text, simple),
                Run::Wide(run) => wide(dst, template, run),
                Run::Fragmented(text, remaining, widths) => {
                    fragmented(dst, template, text, remaining, widths, simple);
                    dst.len()
                },
            };
        });
        debug_assert_eq!(col, cells.len());
    }

    let range = start..start + line.cols;
    if template.extra.is_none() && let Some(cells) = row.core_cells_mut(range.clone()) {
        fill(cells, line, &CellCore::plain(template));
    } else {
        fill(row.cells_mut(range), line, template);
    }
}

pub(super) fn write_mixed_prefix<const GRAPHEME: bool>(
    row: &mut crate::grid::Row<Cell>, start: usize, template: &Cell,
    chars: &mut str::Chars<'_>, slow: &mut Option<char>, last_width: &mut usize,
) -> usize {
    fn fill<const GRAPHEME: bool, C: SpanCell>(
        cells: &mut [C], template: &C, chars: &mut str::Chars<'_>,
        slow: &mut Option<char>, last_width: &mut usize,
    ) -> usize {
        let mut used = 0;
        let text = chars.as_str();
        let mut boundaries = GRAPHEME.then(|| grapheme::SpanBoundaries::new(text));
        while !chars.as_str().is_empty() {
            let rest = chars.as_str();
            if let Some(last) = alternating_pair(&mut cells[used..], template, rest) {
                if GRAPHEME { *last_width = last; }
                used += 3;
                *chars = rest[4..].chars();
                continue;
            }
            if let Some((run, len)) = uniform_prefix(rest, cells.len() - used) {
                let (written, width) = store_uniform(&mut cells[used..], template, run);
                if GRAPHEME { *last_width = width; }
                used += written;
                *chars = rest[len..].chars();
                continue;
            }
            // Validated two-byte spacing letters cannot extend a cluster.
            // Keep marks, controls and split glyphs on the normal boundary path.
            let bytes = rest.as_bytes();
            if bytes.len() >= 4 && (0xc3..=0xd9).contains(&bytes[0])
                && (0xc3..=0xd9).contains(&bytes[2])
                && let Some(count) = crate::unicode::narrow_pairs(bytes, cells.len() - used)
            {
                used += narrow(&mut cells[used..], template, &rest[..count * 2], false);
                if GRAPHEME { *last_width = 1; }
                *chars = rest[count * 2..].chars();
                continue;
            }
            let c = chars.next().unwrap();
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
            if used + width > cells.len() {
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

    debug_assert!(start >= row.occupied_len());
    if template.extra.is_none()
        && let Some(count) = row.write_core_prefix(start, |cells| {
            fill::<GRAPHEME, _>(cells, &CellCore::plain(template), chars, slow, last_width)
        })
    {
        return count;
    }
    row.write_prefix(start, |cells| fill::<GRAPHEME, _>(cells, template, chars, slow, last_width))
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
