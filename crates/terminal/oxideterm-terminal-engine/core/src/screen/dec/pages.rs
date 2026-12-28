//! Page memory is volatile and separate for the normal and alternate buffers.
//! Only the first page owns scrollback. Additional pages allocate on first use.
use super::*;

#[derive(Default)]
pub(in crate::screen) struct Pages {
    pub(in crate::screen) active: usize,
    pub(in crate::screen) visible: usize,
    pub(super) uncoupled: bool,
    stored: Vec<(usize, Grid<Cell>, usize)>,
}

impl Pages {
    pub(in crate::screen) fn first<'a>(&'a self, grid: &'a Grid<Cell>) -> &'a Grid<Cell> {
        if self.active == 0 {
            return grid;
        }
        self.stored
            .iter()
            .find(|(n, _, _)| *n == 0)
            .map_or(grid, |(_, first, _)| first)
    }

    fn restore(&mut self, grid: &mut Grid<Cell>) {
        if let Some((_, primary, _)) = self.stored.iter_mut().find(|(n, _, _)| *n == 0) {
            mem::swap(primary, grid);
        }
    }
}

impl<T> Term<T> {
    pub(in crate::screen) fn page_lines(&self) -> usize {
        self.screen_lines()
            .saturating_sub(usize::from(self.dec.status != 0))
            .max(1)
    }

    pub fn visible_graphics_page(&self) -> usize {
        self.dec.pages.visible
    }

    pub(in crate::screen) fn visible_page(&self) -> &Grid<Cell> {
        let pages = &self.dec.pages;
        if pages.visible == pages.active {
            return &self.grid;
        }
        pages
            .stored
            .iter()
            .find(|(n, _, _)| *n == pages.visible)
            .map_or(&self.grid, |(_, g, _)| g)
    }

    pub(in crate::screen) fn restore_first_page(&mut self) {
        self.dec.pages.restore(&mut self.grid);
        self.dec.inactive.restore(&mut self.inactive_grid);
        self.dec.pages = Default::default();
        self.dec.inactive = Default::default();
    }

    pub(in crate::screen) fn page_memory_bytes(&self) -> usize {
        self.dec
            .pages
            .stored
            .iter()
            .chain(&self.dec.inactive.stored)
            .map(|(_, grid, _)| grid.memory_bytes())
            .sum()
    }

    pub(in crate::screen) fn resize_pages(&mut self, rows: usize, cols: usize) {
        let last = (262_144 / rows.saturating_mul(cols).max(1)).min(5);
        let alt = self.mode.contains(TermMode::ALT_SCREEN);
        if self.dec.pages.active > last || self.dec.inactive.active > last {
            self.restore_first_page();
            self.record_graphics_change(graphics::GraphicsGridChange::TrimPages { last: 0 });
        } else if last < 5 && [&self.dec.pages, &self.dec.inactive].iter()
            .any(|p| p.stored.iter().any(|(id, _, _)| *id > last))
        {
            self.record_graphics_change(graphics::GraphicsGridChange::TrimPages { last });
        }
        for (alternate, pages) in [(alt, &mut self.dec.pages), (!alt, &mut self.dec.inactive)] {
            pages.stored.retain(|(id, _, _)| *id <= last);
            if pages.visible > last {
                pages.visible = pages.active;
            }
            for (id, grid, bottom) in &mut pages.stored {
                if let Some(events) = &self.graphics_events {
                    // Inactive DEC pages resize independently of the two live grids.
                    events.record(graphics::GraphicsGridChange::Page { alternate, page: *id });
                    let points = events.anchors(alternate).into_iter()
                        .map(|(serial, point)| (serial, grid.logical_position(point)))
                        .collect::<Vec<_>>();
                    grid.resize(*id == 0, rows, cols);
                    if !points.is_empty() { events.reflow(alternate, grid, &points); }
                    events.record(graphics::GraphicsGridChange::Page { alternate, page: pages.active });
                } else {
                    grid.resize(*id == 0, rows, cols);
                }
                *bottom = (*bottom).min(rows);
            }
        }
    }

    pub(super) fn page_number(&self, number: usize) -> usize {
        // Cap auxiliary memory even on unusually large host grids.
        let cells = self.screen_lines().saturating_mul(self.columns()).max(1);
        number.saturating_sub(1).min(5).min(262_144 / cells)
    }

    pub(super) fn exchange_page(&mut self, page: usize) {
        if self.dec.pages.active == page {
            return;
        }
        self.capture_graphics_placeholders();
        self.record_graphics_change(graphics::GraphicsGridChange::Page {
            alternate: self.mode.contains(TermMode::ALT_SCREEN), page,
        });
        let rows = self.screen_lines();
        let cols = self.columns();
        let pages = &mut self.dec.pages;
        let i = pages
            .stored
            .iter()
            .position(|(n, _, _)| *n == page)
            .unwrap_or_else(|| {
                pages.stored.push((page, Grid::new(rows, cols, 0), 0));
                pages.stored.len() - 1
            });
        let (number, other, bottom) = &mut pages.stored[i];
        mem::swap(&mut pages.active, number);
        mem::swap(&mut self.grid.cursor, &mut other.cursor);
        if self.dec.status != 0 {
            let y = Line(rows as i32 - 1);
            mem::swap(&mut self.grid[y], &mut other[y]);
        }
        mem::swap(&mut self.grid, other);
        mem::swap(
            &mut self.sized_bottom[usize::from(self.mode.contains(TermMode::ALT_SCREEN))],
            bottom,
        );
    }

    pub(in crate::screen) fn address_status(&mut self, active: bool) where T: EventListener {
        if self.dec.writing_status == active || self.dec.status != 2 {
            return;
        }
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        let mut other = self.dec.status_cursor.take().unwrap_or_default();
        mem::swap(&mut *other, &mut self.grid.cursor);
        self.grid.cursor.charsets = other.charsets;
        self.grid.cursor.point.line = if active {
            self.bottommost_line()
        } else {
            self.grid
                .cursor
                .point
                .line
                .min(Line(self.page_lines() as i32 - 1))
        };
        self.grid.cursor.point.column.0 =
            self.grid.cursor.point.column.0.min(self.write_limit() - 1);
        self.dec.status_cursor = Some(other);
        self.dec.writing_status = active;
        self.mark_fully_damaged();
    }
}

impl<T: EventListener> Term<T> {
    pub(super) fn select_page(&mut self, page: usize) {
        let next = self.page_number(page + 1);
        if self.dec.pages.active == next {
            return;
        }
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        self.exchange_page(next);
        if !self.dec.pages.uncoupled {
            self.dec.pages.visible = next;
        }
        self.grid.cursor.input_needs_wrap = false;
        self.selection = None;
        self.history_switches = self.history_switches.wrapping_add(1);
        self.refresh_line_modes();
        self.mark_fully_damaged();
    }

    pub(in crate::screen) fn status_display(&mut self, kind: u16) {
        if self.screen_lines() < 2 || self.dec.status == kind {
            return;
        }
        self.address_status(false);
        self.dec.status_cursor = None;
        self.dec.status = kind;
        let y = self.bottommost_line();
        self.erase_sized(y, 0, self.columns());
        self.erase_sixel(y.0, y.0 + 1, 0, self.columns());
        self.grid.reset_region(y..);
        self.scroll_region = Line(0)..Line(self.page_lines() as i32);
        let p = self.grid.cursor.point;
        self.position_cursor(p.line, p.column.0);
        self.refresh_line_modes();
        self.update_indicator();
        self.mark_fully_damaged();
    }

    pub(crate) fn update_indicator(&mut self) {
        if self.dec.status != 1 {
            return;
        }
        let p = self.grid.cursor.point;
        let y = self.bottommost_line();
        let label = format!(
            "P{}  {}:{}",
            self.dec.pages.active + 1,
            p.line.0 + 1,
            p.column.0 + 1
        );
        let end = self.columns().min(32);
        for (cell, ch) in self.grid[y]
            .cells_mut(0..end)
            .iter_mut()
            .zip(label.chars().chain(std::iter::repeat(' ')))
        {
            cell.c = ch;
            cell.flags = Flags::INVERSE;
        }
        self.damage.damage_line(y.0 as usize, 0, end - 1);
    }

    pub(in crate::screen) fn clear_page(&mut self, mode: ansi::ClearMode) {
        let p = self.grid.cursor.point;
        let (start, end) = if self.dec.writing_status {
            (p.line.0, p.line.0 + 1)
        } else {
            (0, self.page_lines() as i32)
        };
        for i in start..end {
            let (left, right) = match mode {
                ansi::ClearMode::Above if i > p.line.0 => continue,
                ansi::ClearMode::Below if i < p.line.0 => continue,
                ansi::ClearMode::Above if i == p.line.0 => (0, p.column.0 + 1),
                ansi::ClearMode::Below if i == p.line.0 => (p.column.0, self.columns()),
                _ => (0, self.columns()),
            };
            let (left, right) = self.wide_bounds(Line(i), left, right);
            self.erase_sized(Line(i), left, right);
            self.erase_sixel(i, i + 1, left, right);
            self.grid.erase_cells(Line(i), left..right);
        }
        self.clear_grapheme_state();
        self.selection = None;
        self.mark_fully_damaged();
    }
}
