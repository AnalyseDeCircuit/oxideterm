//! VT420 operations are bounded by the active page, not by scrollback.
use super::*;

fn value(p: &[u16], i: usize, default: usize) -> usize {
    p.get(i)
        .copied()
        .filter(|&v| v != 0)
        .map(usize::from)
        .unwrap_or(default)
}

impl<T: EventListener> Term<T> {
    fn dirty_area(&mut self, y: Line, left: usize, right: usize) {
        self.damage.damage_line(
            y.0 as usize,
            left.saturating_sub(1),
            right.min(self.columns() - 1),
        );
        self.selection = self.selection.take().filter(|s| !s.intersects_range(y..=y));
    }
    pub(in crate::screen) fn shift_columns(
        &mut self,
        from_cursor: bool,
        insert: bool,
        count: usize,
    ) {
        self.flush_pending_grapheme_prepend();
        let cursor = self.grid.cursor.point;
        if from_cursor
            && (!self.scroll_region.contains(&cursor.line)
                || !self.horizontal.contains(&cursor.column.0))
        {
            return;
        }
        self.clear_grapheme_state();
        let start = if from_cursor {
            cursor.column.0
        } else {
            self.horizontal.start
        };
        let blank = Cell::from(self.grid.cursor.template.bg);
        for n in self.scroll_region.start.0..self.scroll_region.end.0 {
            let y = Line(n);
            let end = self.horizontal.end.min(self.line_columns(y));
            if start >= end {
                continue;
            }
            let count = count.min(end - start);
            self.split_wide_at(y, start);
            self.split_wide_at(y, end);
            self.split_wide_at(y, if insert { end - count } else { start + count });
            self.erase_sized(y, start, end);
            self.grid[y].shift_range(start..end, count, insert, blank.clone());
            self.dirty_area(y, start, end);
        }
    }

    pub(in crate::screen) fn selective_erase(&mut self, line_only: bool, mode: u16) {
        self.flush_pending_grapheme_prepend();
        let p = self.grid.cursor.point;
        self.clear_grapheme_state();
        let start = if self.dec.writing_status || line_only || mode == 0 {
            p.line.0
        } else {
            0
        };
        let end = if self.dec.writing_status || line_only || mode == 1 {
            p.line.0 + 1
        } else {
            self.page_lines() as i32
        };
        for row in start..end {
            let l = if row == p.line.0 && mode == 0 {
                p.column.0
            } else {
                0
            };
            let r = if row == p.line.0 && mode == 1 {
                p.column.0 + 1
            } else {
                self.columns()
            };
            self.erase_rect_line(Line(row), l, r, true);
        }
    }
    fn erase_rect_line(&mut self, y: Line, l: usize, r: usize, selective: bool) {
        let (l, r) = self.wide_bounds(y, l, r);
        let mut start = l;
        while start < r {
            if selective && self.grid[y].cell(Column(start)).effects() & PROTECTED != 0 {
                start += 1;
                continue;
            }
            let mut end = start + 1;
            while end < r
                && (!selective || self.grid[y].cell(Column(end)).effects() & PROTECTED == 0)
            {
                end += 1;
            }
            self.erase_sized(y, start, end);
            self.erase_sixel(y.0, y.0 + 1, start, end);
            self.grid.erase_cells(y, start..end);
            self.dirty_area(y, start, end);
            start = end;
        }
    }

    pub(in crate::screen) fn area_control(&mut self, action: char, params: &[u16]) {
        let origin = self.mode.contains(TermMode::ORIGIN);
        let (y0, x0, y1, x1) = if origin {
            (
                self.scroll_region.start.0 as usize,
                self.horizontal.start,
                self.scroll_region.end.0 as usize,
                self.horizontal.end,
            )
        } else {
            (0, 0, self.page_lines(), self.columns())
        };
        let (fill, p) = if action == 'x' {
            let code = value(params, 0, 32);
            if !matches!(code,32..=126|160..=255) {
                return;
            }
            let glyph = if code >= 160 {
                self.dec
                    .gr
                    .map_or(StandardCharset::Latin1, |g| self.grid.cursor.charsets[g])
                    .map(char::from(code as u8 - 128))
            } else {
                self.grid.cursor.charsets[self.active_charset].map(char::from(code as u8))
            };
            (glyph, params.get(1..).unwrap_or_default())
        } else {
            (' ', params)
        };
        let top = (y0 + value(p, 0, 1) - 1).min(y1 - 1);
        let left = (x0 + value(p, 1, 1) - 1).min(x1 - 1);
        let bottom = (y0 + value(p, 2, y1 - y0)).min(y1);
        let right = (x0 + value(p, 3, x1 - x0)).min(x1);
        let stream = matches!(action, 'r' | 't') && !self.dec.rectangular;
        if top >= bottom || left >= x1 || (left >= right && (!stream || top + 1 == bottom)) {
            return;
        }
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        if action == 'v' {
            let from = self.page_number(value(p, 4, 1));
            let to = self.page_number(value(p, 7, 1));
            let initial = self.dec.pages.active;
            let dy = y0 + value(p, 5, 1) - 1;
            let dx = x0 + value(p, 6, 1) - 1;
            if dy >= y1 || dx >= x1 {
                return;
            }
            let width = (right - left).min(x1 - dx);
            let height = (bottom - top).min(y1 - dy);
            // Reverse vertically for overlap; one row of scratch handles horizontal overlap.
            let mut scratch = Vec::with_capacity(width);
            for n in 0..height {
                let offset = if dy > top { height - n - 1 } else { n };
                let src = Line((top + offset) as i32);
                let dest = Line((dy + offset) as i32);
                self.exchange_page(to);
                let columns = if self.grid[dest].rendition() == 0 {
                    self.columns()
                } else {
                    (self.columns() / 2).max(1)
                };
                let len = width.min(columns.saturating_sub(dx));
                if len == 0 {
                    continue;
                }
                self.exchange_page(from);
                scratch.clear();
                for i in 0..len {
                    let v = self.grid[src].cell(Column(left + i));
                    let mut cell = Cell {
                        c: v.c,
                        fg: v.fg,
                        bg: v.bg,
                        flags: v.flags,
                        extra: v.extra.cloned(),
                    };
                    cell.flags.remove(Flags::WRAPLINE);
                    if v.sized().is_some()
                        || v.flags
                            .intersects(Flags::MULTI_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                        || i == 0 && v.flags.contains(Flags::WIDE_CHAR_SPACER)
                        || i + 1 == len && v.flags.contains(Flags::WIDE_CHAR)
                    {
                        cell = Cell::from(v.bg);
                    }
                    scratch.push(cell);
                }
                self.exchange_page(to);
                if to == initial {
                    self.erase_sixel(dest.0, dest.0 + 1, dx, dx + len);
                }
                self.erase_sized(dest, dx, dx + len);
                self.split_wide_at(dest, dx);
                self.split_wide_at(dest, dx + len);
                self.grid[dest]
                    .cells_mut(dx..dx + len)
                    .clone_from_slice(&scratch);
                self.dirty_area(dest, dx, dx + len);
            }
            self.exchange_page(initial);
            return;
        }
        for n in top..bottom {
            let y = Line(n as i32);
            let l = if stream && n > top { x0 } else { left };
            let r = if stream && n + 1 < bottom { x1 } else { right }.min(self.line_columns(y));
            if l >= r {
                continue;
            }
            match action {
                'z' | '{' => self.erase_rect_line(y, l, r, action == '{'),
                'x' => {
                    self.split_wide_at(y, l);
                    self.split_wide_at(y, r);
                    self.erase_sized(y, l, r);
                    self.erase_sixel(y.0, y.0 + 1, l, r);
                    let mut cell = self.grid.cursor.template.clone();
                    cell.c = fill;
                    self.grid[y].cells_mut(l..r).fill(cell);
                    self.dirty_area(y, l, r);
                }
                'r' | 't' => {
                    let (l, r) = self.wide_bounds(y, l, r);
                    let attrs = p.get(4..).filter(|s| !s.is_empty()).unwrap_or(&[0]);
                    for cell in self.grid[y].cells_mut(l..r) {
                        for &a in attrs {
                            attribute(cell, a, action == 't')
                        }
                    }
                    self.dirty_area(y, l, r);
                }
                _ => (),
            }
        }
    }
}

fn attribute(c: &mut Cell, a: u16, toggle: bool) {
    let set = a < 20;
    let flag = match a {
        0 => Flags::BOLD | Flags::UNDERLINE | Flags::INVERSE,
        1 | 22 => Flags::BOLD,
        4 | 24 => Flags::UNDERLINE,
        7 | 27 => Flags::INVERSE,
        5 | 25 => Flags::empty(),
        _ => return,
    };
    if toggle && !set {
        return;
    }
    if matches!(a, 0 | 4 | 24) {
        let underlined = c.flags.intersects(Flags::ALL_UNDERLINES);
        c.flags.remove(Flags::ALL_UNDERLINES);
        c.flags
            .set(Flags::UNDERLINE, if toggle { !underlined } else { a == 4 });
    }
    let flag = flag & !Flags::UNDERLINE;
    if toggle {
        c.flags.toggle(flag)
    } else {
        c.flags.set(flag, set && a != 0);
    }
    if matches!(a, 0 | 5 | 25) {
        let blink = if toggle {
            u8::from(c.effects() & 3 == 0)
        } else {
            u8::from(a == 5)
        };
        c.update_effects(3, blink);
    }
}
