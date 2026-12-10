use super::*;
use crate::grid::{CellView, SingleScroll};

/// A later scalar can narrow a glyph after its second column has overwritten text
/// or caused a wrap. Retain only cells that a single wide write can displace.
#[derive(Default)]
pub(super) struct WideWrite {
    cells: Vec<(Point, Cell)>,
    pub(super) graphics_pending: bool,
    origin: Point,
    replaces_narrow: bool,
    scroll: Option<SingleScroll<Cell>>,
    selection_move: Option<(Option<Selection>, Option<Selection>)>,
    vi_move: Option<(ViModeCursor, ViModeCursor)>,
}

impl WideWrite {
    pub(super) fn committed_scrolled_out(&self) -> Option<usize> {
        self.scroll.as_ref().map(|scroll| scroll.scrolled_out)
    }

    pub(super) fn clear(&mut self) {
        self.cells.clear();
        self.graphics_pending = false;
        self.scroll = None;
        self.selection_move = None;
        self.vi_move = None;
    }

    fn remember(
        &mut self,
        grid: &Grid<Cell>,
        region: Range<Line>,
        insert: bool,
        replaces_narrow: bool,
    ) {
        self.cells.clear();
        self.origin = grid.cursor.point;
        self.replaces_narrow = replaces_narrow;
        let last = grid.last_column();
        let wraps = self.origin.column == last;
        let scrolls = wraps && self.origin.line + 1 == region.end;
        self.scroll = scrolls.then(|| grid.remember_single_scroll(region));
        // Overwriting half of a pre-existing wide glyph may also repair its neighbor.
        let mut save = |line: Line, first: usize, end: usize| {
            for col in first..end.min(grid.columns()) {
                let point = Point::new(line, Column(col));
                self.cells
                    .push((point, grid[line].cell(point.column).into_owned()));
            }
        };
        if self.origin.column.0 <= 1 && self.origin.line > grid.topmost_line() {
            save(self.origin.line - 1, last.0, last.0 + 1);
        }
        let first = self.origin.column.0.saturating_sub(1);
        let end = if insert {
            grid.columns()
        } else {
            self.origin.column.0 + 3
        };
        save(self.origin.line, first, end);
        if wraps && !scrolls {
            let dest = (self.origin.line + 1i32).min(grid.bottommost_line());
            save(dest, 0, if insert { grid.columns() } else { 3 });
        }
    }
}

// The full retained context is available for RI parity and conjunct boundaries.
fn extends_cluster(text: &str, boundary: usize) -> bool {
    boundary != 0
        && unicode_segmentation::GraphemeCursor::new(boundary, text.len(), true)
            .is_boundary(text, 0)
            == Ok(false)
}

impl<T: EventListener> Term<T> {
    pub(super) fn input_cluster_text(&mut self, text: &str) {
        if self.damage.graphics.is_some() || text.contains('\u{10eeee}') {
            text.chars().for_each(|c| self.input(c));
            return;
        }

        let mut text = text;
        while let Some(c) = text.chars().next() {
            let boundary = self.cluster.len();
            self.cluster.push(c);
            let joins = extends_cluster(&self.cluster, boundary);
            self.cluster.truncate(boundary);
            if !joins {
                break;
            }
            self.input(c);
            text = &text[c.len_utf8()..];
        }
        let mut clusters = text.graphemes(true).peekable();
        while let Some(cluster) = clusters.next() {
            let base = cluster.chars().next().unwrap();
            if clusters.peek().is_some() && cluster.len() == base.len_utf8() {
                // A complete singleton cannot change width in a future parser read.
                self.forget_cluster();
                self.write_character(base, char_width_fast(base).unwrap_or(0).min(2));
            } else {
                cluster.chars().for_each(|c| self.input(c));
            }
        }
    }

    pub(super) fn input_cluster_char(&mut self, c: char) {
        let mut text = mem::take(&mut self.cluster);
        let boundary = text.len();
        text.push(c);
        let extends = extends_cluster(&text, boundary)
            && !(self.wide_write.graphics_pending
                && self
                    .graphics_events
                    .as_ref()
                    .is_some_and(|e| !e.wide_write_pending()));
        if !extends {
            self.forget_cluster();
            text.clear();
            text.push(c);
        } else if self.cluster_suffixes == cell::MAX_ZEROWIDTH_CHARS {
            text.truncate(boundary);
            self.cluster = text;
            return;
        }
        let width = if extends {
            CharacterWidthMode::Grapheme.cluster_width(&text)
        } else {
            char_width_fast(c).unwrap_or(0).min(2)
        };
        let previous = if extends { self.cluster_width } else { 0 };
        let suffixes = self.cluster_suffixes + usize::from(extends);
        self.cluster_width = match (previous, width) {
            (_, 0) => {
                if self.zero_anchor.is_none() {
                    let point = self.zero_width_anchor();
                    self.zero_anchor =
                        Some((point, self.grid[point.line].cell(point.column).into_owned()));
                }
                self.write_character(c, 0);
                0
            }
            (old, new) if old == new => {
                let head = self.previous_glyph_head(width);
                self.grid[head.line].cell_mut(head.column).push_zerowidth(c);
                self.erase_sixel(
                    head.line.0,
                    head.line.0 + 1,
                    head.column.0,
                    head.column.0 + width,
                );
                self.damage.damage_line(
                    head.line.0 as usize,
                    head.column.0,
                    head.column.0 + width - 1,
                );
                width
            }
            _ => self.place_cluster(&text, previous, width),
        };
        self.cluster = text;
        self.cluster_suffixes = suffixes;
    }

    fn place_cluster(&mut self, text: &str, previous: usize, width: usize) -> usize {
        if let Some((point, cell)) = self.zero_anchor.take() {
            // A zero-column prefix now belongs to the new head, even across parser batches.
            *self.grid[point.line].cell_mut(point.column) = cell;
            self.damage
                .damage_point(Point::new(point.line.0 as usize, point.column));
        }
        let insert = self.mode.contains(TermMode::INSERT);
        let mut already_inserted = previous == 1;
        if previous == 2 {
            if self.wide_write.graphics_pending
                && let Some(events) = &self.graphics_events
            {
                events.finish_wide_write(false);
                self.wide_write.graphics_pending = false;
            }
            already_inserted = self.wide_write.replaces_narrow;
            if let Some(scroll) = self.wide_write.scroll.take() {
                self.grid.retract_single_scroll(scroll);
                if let Some((before, after)) = self.wide_write.selection_move.take()
                    && self.selection == after
                {
                    self.selection = before;
                }
                if let Some((before, after)) = self.wide_write.vi_move.take()
                    && self.vi_mode_cursor == after
                {
                    self.vi_mode_cursor = before;
                }
            }
            for (point, cell) in self.wide_write.cells.drain(..) {
                *self.grid[point.line].cell_mut(point.column) = cell;
            }
            self.grid.cursor.point = self.wide_write.origin;
            self.grid.cursor.input_needs_wrap = false;
            self.mark_fully_damaged();
        } else if previous == 1 {
            self.grid.cursor.point = self.previous_glyph_head(1);
            self.grid.cursor.input_needs_wrap = false;
        } else if self.grid.cursor.input_needs_wrap {
            // This wrap belongs to the preceding glyph and both possible widths share it.
            self.wrapline();
        }

        let origin = self.grid.cursor.point;
        let mut wide_write = mem::take(&mut self.wide_write);
        if width == 2 {
            if origin.column == self.last_column() && !self.mode.contains(TermMode::LINE_WRAP) {
                self.grid.cursor.input_needs_wrap = true;
                self.wide_write = wide_write;
                if previous == 1 {
                    // The base still occupies the last cell even though it cannot expand.
                    self.grid
                        .cursor_cell()
                        .push_zerowidth(text.chars().next_back().unwrap());
                    self.damage_cursor();
                }
                return previous;
            }
            wide_write.graphics_pending = self
                .graphics_events
                .as_ref()
                .is_some_and(|events| events.begin_wide_write(text));
            wide_write.remember(
                &self.grid,
                self.scroll_region.clone(),
                insert,
                already_inserted,
            );
        }
        if insert && already_inserted && (width == 1 || origin.column != self.last_column()) {
            if width == 2 {
                self.grid.cursor.point.column += 1;
                self.insert_blank(1);
                self.grid.cursor.point = origin;
            }
            self.mode.remove(TermMode::INSERT);
        }
        let old_view = wide_write
            .scroll
            .as_ref()
            .map(|_| (self.selection.clone(), self.vi_mode_cursor));
        let mut chars = text.chars();
        self.write_character(chars.next().unwrap(), width);
        if let Some((selection, cursor)) = old_view {
            wide_write.selection_move = Some((selection, self.selection.clone()));
            wide_write.vi_move = Some((cursor, self.vi_mode_cursor));
        }
        self.mode.set(TermMode::INSERT, insert);
        self.wide_write = wide_write;
        if !chars.as_str().is_empty() {
            let head = self.previous_glyph_head(width);
            let cell = self.grid[head.line].cell_mut(head.column);
            for suffix in chars {
                cell.push_zerowidth(suffix);
            }
        }
        width
    }

    fn previous_glyph_head(&self, width: usize) -> Point {
        let mut head = self.grid.cursor.point;
        let end = head.column.0 + usize::from(self.grid.cursor.input_needs_wrap);
        head.column = Column(end.saturating_sub(width));
        head
    }
}
