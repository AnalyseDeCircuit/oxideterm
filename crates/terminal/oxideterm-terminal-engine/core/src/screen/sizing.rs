//! OSC 66 blocks use decorated cells only. Ordinary grids retain compact row storage.
use super::*;
use crate::attributes::SizedCell;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

fn parse(meta: &[u8]) -> Option<SizedCell> {
    let mut size = SizedCell {
        raster: None,
        stretch: false,
        text: Arc::from(""),
        x: 0,
        y: 0,
        cols: 0,
        scale: 1,
        numerator: 0,
        denominator: 0,
        horizontal: 0,
        vertical: 0,
    };
    for field in str::from_utf8(meta)
        .ok()?
        .split(':')
        .filter(|s| !s.is_empty())
    {
        let (k, v) = field.split_once('=')?;
        let value = v.parse::<u8>().ok()?;
        match k {
            "s" if (1..=7).contains(&value) => size.scale = value,
            "w" if value <= 7 => size.cols = value,
            "n" if value <= 15 => size.numerator = value,
            "d" if value <= 15 => size.denominator = value,
            "h" if value <= 2 => size.horizontal = value,
            "v" if value <= 2 => size.vertical = value,
            "s" | "w" | "n" | "d" | "h" | "v" => return None,
            _ => (),
        }
    }
    if size.denominator != 0 && size.numerator >= size.denominator {
        return None;
    }
    Some(size)
}

impl<T> Term<T> {
    #[inline]
    pub(super) fn has_sizing(&self) -> bool {
        self.sized_bottom[usize::from(self.mode.contains(TermMode::ALT_SCREEN))] != 0
    }

    pub(super) fn erase_sized(&mut self, line: Line, start: usize, end: usize) {
        if !self.has_sizing() {
            return;
        }
        for col in start..end.min(self.columns()) {
            let Some(block) = self.grid[line].cell(Column(col)).sized().cloned() else {
                continue;
            };
            let Some(left) = col.checked_sub(block.x as usize) else {
                continue;
            };
            let right = (left + block.cols as usize).min(self.columns());
            let top = line.0 - i32::from(block.y);
            for y in top.max(0)..(top + i32::from(block.scale)).min(self.screen_lines() as i32) {
                let row = Line(y);
                for x in left..right {
                    if self.grid[row]
                        .cell(Column(x))
                        .sized()
                        .is_some_and(|other| Arc::ptr_eq(&other.text, &block.text))
                    {
                        self.grid.erase_cells(row, x..x + 1);
                    }
                }
                self.damage.damage_line(y as usize, left, right - 1);
            }
        }
    }

    pub(super) fn edit_sizing(&mut self, count: usize, insert: bool) {
        let p = self.grid.cursor.point;
        self.edit_sizing_at(p.line, p.column.0, self.write_limit(), count, insert);
    }

    pub(super) fn edit_sizing_at(
        &mut self,
        line: Line,
        start: usize,
        end: usize,
        count: usize,
        insert: bool,
    ) {
        let cut = if insert {
            end.saturating_sub(count)
        } else {
            start.saturating_add(count)
        };
        for x in start..end {
            if let Some(block) = self.grid[line].cell(Column(x)).sized()
                && (block.scale > 1
                    || x == start && block.x != 0
                    || if insert { x >= cut } else { x < cut })
            {
                self.erase_sized(line, x, x + 1);
            }
        }
    }

    pub(super) fn scroll_sizing(&mut self, origin: Line, lines: usize, down: bool) {
        let screen = usize::from(self.mode.contains(TermMode::ALT_SCREEN));
        let end = self.scroll_region.end.0 as usize;
        if !down && origin.0 == 0 && !self.partial_width() && self.sized_bottom[screen] <= end {
            self.sized_bottom[screen] = self.sized_bottom[screen].saturating_sub(lines);
            return;
        }
        let top = origin.0 as usize;
        let cols = self.horizontal.clone();
        for y in top..end.min(self.sized_bottom[screen]) {
            for x in cols.clone() {
                let Some(cell) = self.grid[Line(y as i32)].cell(Column(x)).sized() else {
                    continue;
                };
                let left = x.saturating_sub(cell.x as usize);
                let first = y.saturating_sub(cell.y as usize);
                let last = first + cell.scale as usize;
                let cut = if down {
                    end.saturating_sub(lines)
                } else {
                    top + lines
                };
                if left < cols.start
                    || left + cell.cols as usize > cols.end
                    || first < top
                    || last > end
                    || (first < cut && last > cut)
                {
                    self.erase_sized(Line(y as i32), x, x + 1);
                }
            }
        }
        if down {
            self.sized_bottom[screen] = self.sized_bottom[screen].max(end);
        }
    }

    pub(super) fn repair_sizing(&mut self) {
        let current = usize::from(self.mode.contains(TermMode::ALT_SCREEN));
        for (i, grid) in [
            (current, &mut self.grid),
            (1 - current, &mut self.inactive_grid),
        ] {
            self.sized_bottom[i] = 0;
            for y in 0..grid.screen_lines() {
                let row = Line(y as i32);
                for x in 0..grid.columns() {
                    let Some(b) = grid[row].cell(Column(x)).sized() else {
                        continue;
                    };
                    let left = x.checked_sub(b.x as usize);
                    let intact = left.is_some_and(|l| {
                        let top = row.0 - i32::from(b.y);
                        l + b.cols as usize <= grid.columns()
                            && top >= grid.topmost_line().0
                            && top + i32::from(b.scale) <= grid.screen_lines() as i32
                            && (0..b.scale).all(|dy| {
                                (0..b.cols).all(|dx| {
                                    grid[Line(top + i32::from(dy))]
                                        .cell(Column(l + usize::from(dx)))
                                        .sized()
                                        .is_some_and(|s| {
                                            s.x == dx && s.y == dy && Arc::ptr_eq(&s.text, &b.text)
                                        })
                                })
                            })
                    });
                    if intact {
                        self.sized_bottom[i] = y + 1;
                    } else {
                        // A block wider than the resized viewport cannot be drawn as fragments.
                        let cell = grid[row].cell_mut(Column(x));
                        if cell.flags.contains(Flags::MULTI_SPACER) {
                            *cell = Cell::default();
                        } else if let Some(extra) = &mut cell.extra {
                            Arc::make_mut(extra).sized = None;
                        }
                    }
                }
            }
        }
    }

    pub(super) fn combine_sized(&mut self, line: Line, col: Column, ch: char) -> bool {
        let Some(block) = self.grid[line].cell(col).sized().cloned() else {
            return false;
        };
        let left = col.0.saturating_sub(block.x as usize);
        let top = line.0 - i32::from(block.y);
        if top < 0 || block.text.len() + ch.len_utf8() > 4096 {
            return true;
        }
        let mut text = block.text.to_string();
        text.push(ch);
        let new: Arc<str> = text.into();
        for y in top..(top + i32::from(block.scale)).min(self.screen_lines() as i32) {
            for x in left..(left + block.cols as usize).min(self.columns()) {
                let cell = self.grid[Line(y)].cell_mut(Column(x));
                if let Some(extra) = cell.extra.as_mut()
                    && let Some(s) = Arc::make_mut(extra).sized.as_mut()
                    && Arc::ptr_eq(&block.text, &s.text)
                {
                    s.text = new.clone();
                }
            }
            self.damage.damage_line(
                y as usize,
                left,
                (left + block.cols as usize).min(self.columns()) - 1,
            );
        }
        self.grid[Line(top)]
            .cell_mut(Column(left))
            .push_zerowidth(ch);
        true
    }
}

impl<T: EventListener> Term<T> {
    pub(super) fn place_sized(&mut self, width: usize, height: usize) -> bool {
        let margin = self.left_limit();
        if width > self.write_limit().saturating_sub(margin) || height > self.screen_lines() {
            return false;
        }
        // A continuation row is occupied even when autowrap is disabled.
        let mut skipped = false;
        for _ in 0..=self
            .screen_lines()
            .saturating_mul(self.columns())
            .saturating_add(1)
        {
            let mut p = self.grid.cursor.point;
            let limit = self.write_limit();
            if p.column.0 + width > limit {
                if self.mode.contains(TermMode::LINE_WRAP) || skipped {
                    if p.line == self.bottommost_line() && p.line + 1 != self.scroll_region.end {
                        return false;
                    }
                    self.linefeed();
                    self.grid.cursor.point.column = Column(margin);
                    if self.grid.cursor.point.line == p.line
                        && !self.horizontal.contains(&p.column.0)
                    {
                        return false;
                    }
                } else {
                    self.grid.cursor.point.column = Column(limit - width);
                }
                p = self.grid.cursor.point;
            }
            let right = p.column.0 + width;
            if right > self.columns() {
                return false;
            }
            let mut skip_to = None;
            for x in p.column.0..right {
                if let Some(cell) = self.grid[p.line].cell(Column(x)).sized()
                    && cell.y != 0
                {
                    skip_to = Some(x + usize::from(cell.cols - cell.x));
                    break;
                }
            }
            if let Some(next) = skip_to {
                skipped = true;
                self.grid.cursor.point.column = Column(next.min(self.columns() - 1));
                if next >= limit {
                    if p.line == self.bottommost_line() && p.line + 1 != self.scroll_region.end {
                        return false;
                    }
                    self.linefeed();
                    self.grid.cursor.point.column = Column(margin);
                }
                continue;
            }
            let bottom = if self.scroll_region.contains(&p.line) {
                self.scroll_region.end.0 as usize
            } else if self.dec.writing_status {
                self.screen_lines()
            } else {
                self.page_lines()
            };
            if height > bottom
                || self.scroll_region.contains(&p.line)
                    && height > (self.scroll_region.end - self.scroll_region.start).0 as usize
            {
                return false;
            }
            let overflow = (p.line.0 as usize + height).saturating_sub(bottom);
            if overflow != 0 {
                if !self.scroll_region.contains(&p.line) {
                    return false;
                }
                self.scroll_up(overflow);
                self.grid.cursor.point.line -= overflow;
            }
            for y in 0..height {
                self.erase_sized(self.grid.cursor.point.line + y, p.column.0, right);
            }
            return true;
        }
        false
    }

    pub(super) fn write_sized(&mut self, meta: &[u8], text: &str, accepted: &mut dyn FnMut(&str)) {
        let Some(mut size) = parse(meta) else {
            return;
        };
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        if size.cols != 0 {
            size.cols *= size.scale;
            if !text.is_empty() && self.write_block(size, text) {
                accepted(text);
            }
        } else {
            for cluster in text.graphemes(true) {
                let width = cluster.width();
                if width == 0 {
                    self.input_text(cluster);
                    accepted(cluster);
                    continue;
                }
                if width > 7 {
                    continue;
                }
                let mut next = size.clone();
                next.cols = width as u8 * size.scale;
                if self.write_block(next, cluster) {
                    accepted(cluster);
                }
            }
        }
    }

    fn write_block(&mut self, mut block: SizedCell, text: &str) -> bool {
        let width = block.cols as usize;
        let height = block.scale as usize;
        if width > self.write_limit().saturating_sub(self.left_limit())
            || height > self.screen_lines()
        {
            return false;
        }
        if self.grid.cursor.input_needs_wrap {
            self.wrapline();
        }
        if !self.place_sized(width, height) {
            return false;
        }
        let p = self.grid.cursor.point;
        let left = p.column.0;
        let end = left + width;
        if (0..height).any(|dy| end > self.line_columns(p.line + dy)) {
            return false;
        }
        self.sized_used = true;
        block.text = Arc::from(text);
        let template = self.grid.cursor.template.clone();
        for y in 0..height {
            let line = p.line + y;
            let (a, b) = self.prepare_overwrite(line, left, end);
            self.damage.damage_line(line.0 as usize, a, b - 1);
            self.erase_sixel(line.0, line.0 + 1, a, b);
            for x in 0..width {
                let mut cell = template.clone();
                let extra = Arc::make_mut(cell.extra.get_or_insert_default());
                extra.sized = Some(SizedCell {
                    x: x as u8,
                    y: y as u8,
                    ..block.clone()
                });
                if x == 0 && y == 0 {
                    let mut chars = text.chars();
                    cell.c = chars.next().unwrap_or(' ');
                    extra.zerowidth.extend(chars);
                } else {
                    cell.c = ' ';
                    cell.flags.insert(Flags::MULTI_SPACER);
                }
                *self.grid[line].cell_mut(Column(left + x)) = cell;
            }
        }
        let index = usize::from(self.mode.contains(TermMode::ALT_SCREEN));
        self.sized_bottom[index] = self.sized_bottom[index].max(p.line.0 as usize + height);
        let limit = self.write_limit();
        self.grid.cursor.input_needs_wrap = end == limit;
        self.grid.cursor.point.column = Column(end.min(limit - 1));
        true
    }
}
