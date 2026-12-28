// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use super::*;

impl<T: EventListener> Term<T> {
    #[inline]
    pub(super) fn record_grapheme_anchor(&mut self, line: Line, cell_col: Column) {
        if self.mode.contains(TermMode::GRAPHEME_CLUSTER) {
            self.last_grapheme_anchor = Some(grapheme::GraphemeAnchor {
                line,
                cell_col,
                expected_cursor_col: self.grid.cursor.point.column,
                expected_needs_wrap: self.grid.cursor.input_needs_wrap,
            });
        }
    }

    #[inline]
    pub(super) fn last_grapheme_may_continue_with_fast_path_char(&self) -> bool {
        let Some(anchor) = self.last_grapheme_anchor else {
            return false;
        };
        if anchor.line != self.grid.cursor.point.line
            || anchor.expected_cursor_col != self.grid.cursor.point.column
            || anchor.expected_needs_wrap != self.grid.cursor.input_needs_wrap
            || anchor.cell_col.0 >= self.columns()
        {
            return false;
        }
        grapheme::cell_may_continue_with_fast_path_char(self.grid[anchor.line].cell(anchor.cell_col))
    }

    pub(super) fn flush_pending_grapheme_prepend(&mut self) {
        if self.pending_grapheme_prepend.is_empty() {
            return;
        }
        let pending = mem::take(&mut self.pending_grapheme_prepend);
        let width = grapheme::slice_display_width(&pending);
        self.write_grapheme_sequence(&pending, width);
    }

    fn capture_insert_wide_evicted_tail(row: &[Cell], col: usize) -> Option<(Cell, Option<Cell>)> {
        let cols = row.len();
        if col + 2 >= cols {
            return None;
        }
        // A single retained tail cell must never resurrect a cut OSC 66 block.
        if row[cols - 2].extra.as_ref().is_some_and(|e| e.sized.is_some()) {
            return None;
        }
        if cols >= 3 && cols - 3 >= col && row[cols - 3].flags.contains(Flags::WIDE_CHAR) {
            // A wide pair at `cols - 3..=cols - 2` gets orphaned at `cols - 1` by a 2-column
            // shift, but fits intact at `cols - 2..=cols - 1` if narrowed back to 1 column.
            return Some((row[cols - 3].clone(), Some(row[cols - 2].clone())));
        }
        if !row[cols - 2].flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) {
            return Some((row[cols - 2].clone(), None));
        }
        None
    }

    fn write_grapheme_sequence(&mut self, chars: &[char], width: usize) {
        let Some(&base_char) = chars.first() else {
            return;
        };
        if self.grid.cursor.input_needs_wrap {
            self.wrapline();
        }

        if self.has_sizing() && !self.place_sized(width, 1) {
            return;
        }
        let mut columns = self.write_limit();
        self.insert_evicted_tail = None;
        if self.mode.contains(TermMode::INSERT) && self.grid.cursor.point.column + width < columns {
            if self.has_sizing() { self.edit_sizing(width, true); }
            let line = self.grid.cursor.point.line;
            let col = self.grid.cursor.point.column;
            self.split_wide_at(line, col.0);
            self.split_wide_at(line, columns);
            self.shift_sixel_columns(line.0, col.0, width, true);
            let row = self.grid[line].as_mut_slice();
            if width == 2 {
                self.insert_evicted_tail = Self::capture_insert_wide_evicted_tail(&row[..columns], col.0);
            }
            for c_idx in (col.0..(columns - width)).rev() {
                row[c_idx + width] = mem::take(&mut row[c_idx]);
            }
            for blank in &mut row[col.0..(col.0 + width)] {
                *blank = Cell::default();
            }
            if row[columns - 1].flags.contains(Flags::WIDE_CHAR) {
                let tail_bg = row[columns - 1].bg;
                row[columns - 1] = Cell { bg: tail_bg, ..Cell::default() };
            }
        }

        let mut written_col = self.grid.cursor.point.column;
        if width == 1 {
            self.write_at_cursor(base_char);
        } else if columns < 2 {
            self.grid.cursor.input_needs_wrap = true;
            return;
        } else if self.grid.cursor.point.column + 1 < columns && self.try_write_wide_pair(base_char) {
            self.grid.cursor.point.column += 1;
        } else {
            let mut wrapped_source_line = None;
            if self.grid.cursor.point.column + 1 >= columns {
                if self.mode.contains(TermMode::LINE_WRAP) {
                    // Use `write_at_cursor(' ')` so overwriting half of an existing wide glyph
                    // or a Sixel image at the right margin runs normal wide-cell repair and erase.
                    let blank_bg = self.grid.cursor.template.bg;
                    let saved_template = mem::replace(
                        &mut self.grid.cursor.template,
                        Cell { bg: blank_bg, ..Cell::default() },
                    );
                    self.write_at_cursor(' ');
                    self.grid.cursor.template = saved_template;
                    wrapped_source_line = self.wrapline();
                    columns = self.write_limit();
                    if columns < 2 {
                        return;
                    }
                    written_col = self.grid.cursor.point.column;
                    let left = written_col.0;
                    if self.mode.contains(TermMode::INSERT) && left + 2 < columns {
                        if self.has_sizing() { self.edit_sizing(2, true); }
                        let new_line = self.grid.cursor.point.line;
                        self.split_wide_at(new_line, left);
                        self.split_wide_at(new_line, columns);
                        self.shift_sixel_columns(new_line.0, left, 2, true);
                        let row = self.grid[new_line].as_mut_slice();
                        self.insert_evicted_tail = Self::capture_insert_wide_evicted_tail(&row[..columns], left);
                        for c_idx in (left..(columns - 2)).rev() {
                            row[c_idx + 2] = mem::take(&mut row[c_idx]);
                        }
                        row[left] = Cell::default();
                        row[left + 1] = Cell::default();
                        if row[columns - 1].flags.contains(Flags::WIDE_CHAR) {
                            let tail_bg = row[columns - 1].bg;
                            row[columns - 1] = Cell { bg: tail_bg, ..Cell::default() };
                        }
                    }
                } else {
                    self.grid.cursor.input_needs_wrap = true;
                    return;
                }
            }

            // Write full width glyph to current cursor cell.
            self.grid.cursor.template.flags.insert(Flags::WIDE_CHAR);
            self.write_at_cursor(base_char);
            self.grid.cursor.template.flags.remove(Flags::WIDE_CHAR);

            // Write spacer to cell following the wide glyph.
            self.grid.cursor.point.column += 1;
            self.grid.cursor.template.flags.insert(Flags::WIDE_CHAR_SPACER);
            self.write_at_cursor(' ');
            self.grid.cursor.template.flags.remove(Flags::WIDE_CHAR_SPACER);

            if let Some(source_line) = wrapped_source_line {
                let last_col = Column(self.line_columns(source_line) - 1);
                self.grid[source_line]
                    .cell_mut(last_col)
                    .flags
                    .insert(Flags::LEADING_WIDE_CHAR_SPACER);
            }
        }

        let final_written_line = self.grid.cursor.point.line;
        if chars.len() > 1 {
            let cell = self.grid[final_written_line].cell_mut(written_col);
            for &extra in &chars[1..] {
                cell.push_zerowidth(extra);
            }
        }

        if self.grid.cursor.point.column + 1 < columns {
            self.grid.cursor.point.column += 1;
        } else {
            self.grid.cursor.input_needs_wrap = true;
        }
        self.record_grapheme_anchor(final_written_line, written_col);
    }

    /// Forward-only in-place grapheme continuation for DEC Mode 2027.
    ///
    /// Returns `true` when `c` was merged into the preceding grapheme cell.
    fn try_continue_grapheme_cluster(&mut self, c: char) -> bool {
        let Some(anchor) = self.last_grapheme_anchor else {
            return false;
        };
        if anchor.line != self.grid.cursor.point.line
            || anchor.expected_cursor_col != self.grid.cursor.point.column
            || anchor.expected_needs_wrap != self.grid.cursor.input_needs_wrap
            || anchor.cell_col.0 >= self.columns()
        {
            self.clear_grapheme_state();
            return false;
        }
        let prev_cell = self.grid[anchor.line].cell(anchor.cell_col);
        if prev_cell.zerowidth().map_or(0, |z| z.len()) >= cell::MAX_ZEROWIDTH_CHARS {
            // Do not silently swallow additional characters once the cell's zerowidth buffer is full.
            self.clear_grapheme_state();
            return false;
        }
        let Some(new_width) = grapheme::grapheme_continuation_width(prev_cell, c) else {
            return false;
        };
        let old_width = if prev_cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        let cols = self.write_limit();

        self.grid[anchor.line].cell_mut(anchor.cell_col).push_zerowidth(c);

        match (old_width, new_width) {
            (1, 2) if anchor.cell_col.0 + 1 < cols => {
                if self.has_sizing() {
                    let next = anchor.cell_col.0 + 1;
                    if self.mode.contains(TermMode::INSERT) && next + 1 < cols {
                        self.edit_sizing(1, true);
                    } else {
                        self.erase_sized(anchor.line, next, next + 1);
                    }
                }
                let (fg, bg, base_flags) = {
                    let cell = self.grid[anchor.line].cell_mut(anchor.cell_col);
                    cell.flags.insert(Flags::WIDE_CHAR);
                    (cell.fg, cell.bg, cell.flags & !Flags::WIDE_CHAR)
                };
                if self.mode.contains(TermMode::INSERT) && anchor.cell_col.0 + 2 < cols {
                    // Shift trailing cells right by 1 without rotating the evicted tail cell back
                    // into `shift_start` (which could be a WIDE_CHAR_SPACER that causes
                    // `write_at_cursor` to wipe the wide glyph we are expanding).
                    let shift_start = anchor.cell_col.0 + 1;
                    self.shift_sixel_columns(anchor.line.0, shift_start, 1, true);
                    let row = self.grid[anchor.line].as_mut_slice();
                    for col in (shift_start..(cols - 1)).rev() {
                        row[col + 1] = mem::take(&mut row[col]);
                    }
                    row[shift_start] = Cell::default();
                    if row[cols - 1].flags.contains(Flags::WIDE_CHAR) {
                        let tail_bg = row[cols - 1].bg;
                        row[cols - 1] = Cell { bg: tail_bg, ..Cell::default() };
                    }
                }
                let saved_template = mem::replace(
                    &mut self.grid.cursor.template,
                    Cell {
                        c: ' ',
                        fg,
                        bg,
                        flags: base_flags | Flags::WIDE_CHAR_SPACER,
                        extra: None,
                    },
                );
                self.grid.cursor.point.column = Column(anchor.cell_col.0 + 1);
                self.grid.cursor.input_needs_wrap = false;
                self.write_at_cursor(' ');
                self.grid.cursor.template = saved_template;
                if anchor.cell_col.0 + 2 < cols {
                    self.grid.cursor.point.column = Column(anchor.cell_col.0 + 2);
                    self.grid.cursor.input_needs_wrap = false;
                } else {
                    self.grid.cursor.point.column = Column(cols - 1);
                    self.grid.cursor.input_needs_wrap = true;
                }
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, anchor.cell_col.0 + 2);
                let damage_right = if self.mode.contains(TermMode::INSERT) {
                    cols - 1
                } else {
                    anchor.cell_col.0 + 1
                };
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, damage_right);
                self.record_grapheme_anchor(anchor.line, anchor.cell_col);
            },
            (1, 2) if cols >= 2 && self.mode.contains(TermMode::LINE_WRAP) => {
                let (moved_c, moved_fg, moved_bg, base_flags, moved_extra) = {
                    let cell = self.grid[anchor.line].cell(anchor.cell_col);
                    (cell.c, cell.fg, cell.bg, cell.flags & !Flags::WIDE_CHAR, cell.extra.cloned())
                };
                {
                    let cell = self.grid[anchor.line].cell_mut(anchor.cell_col);
                    cell.c = ' ';
                    cell.extra = None;
                    cell.flags = base_flags;
                }
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, cols);
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, anchor.cell_col.0);

                // Forward wrap onto the next row; never rolls back history or scroll state.
                let wrapped_source_line = self.wrapline();
                let new_line = self.grid.cursor.point.line;
                let cols = self.write_limit();
                self.insert_evicted_tail = None;
                let left = self.grid.cursor.point.column.0;
                let fits = left + 1 < cols;
                if self.has_sizing() {
                    if fits && self.mode.contains(TermMode::INSERT) && left + 2 < cols {
                        self.edit_sizing(2, true);
                    } else {
                        self.erase_sized(new_line, left, (left + 2).min(cols));
                    }
                }
                if self.mode.contains(TermMode::INSERT) && left + 2 < cols {
                    self.shift_sixel_columns(new_line.0, left, 2, true);
                    let row = self.grid[new_line].as_mut_slice();
                    self.insert_evicted_tail = Self::capture_insert_wide_evicted_tail(&row[..cols], left);
                    for col in (left..(cols - 2)).rev() {
                        row[col + 2] = mem::take(&mut row[col]);
                    }
                    row[left] = Cell::default();
                    row[left + 1] = Cell::default();
                    if row[cols - 1].flags.contains(Flags::WIDE_CHAR) {
                        let tail_bg = row[cols - 1].bg;
                        row[cols - 1] = Cell { bg: tail_bg, ..Cell::default() };
                    }
                }
                let saved_template = mem::replace(
                    &mut self.grid.cursor.template,
                    Cell {
                        c: moved_c,
                        fg: moved_fg,
                        bg: moved_bg,
                        flags: if fits { base_flags | Flags::WIDE_CHAR } else { base_flags },
                        extra: moved_extra,
                    },
                );
                self.write_at_cursor(moved_c);
                if fits {
                    self.grid.cursor.point.column = Column(left + 1);
                    self.grid.cursor.template = Cell {
                        c: ' ',
                        fg: moved_fg,
                        bg: moved_bg,
                        flags: base_flags | Flags::WIDE_CHAR_SPACER,
                        extra: None,
                    };
                    self.write_at_cursor(' ');
                }
                self.grid.cursor.template = saved_template;

                // Install LEADING_WIDE_CHAR_SPACER only when wrap actually preserved the source
                // row above the cursor, and after writing the wide pair so clearing a pre-existing
                // wide char at (new_line, 0) cannot strip our new leading spacer flag.
                if let Some(source_line) = wrapped_source_line {
                    let last_col = Column(self.line_columns(source_line) - 1);
                    self.grid[source_line]
                        .cell_mut(last_col)
                        .flags
                        .insert(Flags::LEADING_WIDE_CHAR_SPACER);
                }

                if left + 2 < cols {
                    self.grid.cursor.point.column = Column(left + 2);
                    self.grid.cursor.input_needs_wrap = false;
                } else {
                    self.grid.cursor.point.column = Column(cols - 1);
                    self.grid.cursor.input_needs_wrap = true;
                }
                let damage_right = if self.mode.contains(TermMode::INSERT) { cols - 1 } else { (left + 1).min(cols - 1) };
                self.damage.damage_line(new_line.0 as usize, left, damage_right);
                self.record_grapheme_anchor(new_line, Column(left));
            },
            (2, 1) if anchor.cell_col.0 + 1 < cols => {
                self.grid[anchor.line].cell_mut(anchor.cell_col).flags.remove(Flags::WIDE_CHAR);
                let spacer_col = anchor.cell_col.0 + 1;
                let spacer_bg = self.grid[anchor.line].cell(Column(spacer_col)).bg;
                // Release the spacer using its own background and empty `extra` so intervening
                // SGR or OSC 8 hyperlink template updates do not bleed onto the cleared cell.
                let clean_blank = Cell { bg: spacer_bg, ..Cell::default() };
                // Erase the old wide glyph's Sixel coverage BEFORE shifting right-hand columns left
                // so a shifted Sixel slice at `spacer_col` is not immediately erased.
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, anchor.cell_col.0 + 2);
                if self.mode.contains(TermMode::INSERT) && spacer_col + 1 < cols {
                    if self.has_sizing() {
                        self.edit_sizing_at(anchor.line, spacer_col, cols, 1, false);
                    }
                    self.shift_sixel_columns(anchor.line.0, spacer_col, 1, false);
                    let row = self.grid[anchor.line].as_mut_slice();
                    for col in spacer_col..(cols - 1) {
                        row[col] = mem::take(&mut row[col + 1]);
                    }
                    match self.insert_evicted_tail.take() {
                        Some((wide_base, Some(wide_spacer)))
                            if cols >= 2 && spacer_col <= cols - 2 =>
                        {
                            row[cols - 2] = wide_base;
                            row[cols - 1] = wide_spacer;
                        },
                        Some((single, None)) => {
                            row[cols - 1] = single;
                        },
                        _ => {
                            row[cols - 1] = clean_blank;
                        },
                    }
                } else {
                    self.insert_evicted_tail = None;
                    *self.grid[anchor.line].cell_mut(Column(spacer_col)) = clean_blank;
                }
                self.grid.cursor.point.column = Column(spacer_col);
                self.grid.cursor.input_needs_wrap = false;
                let damage_right = if self.mode.contains(TermMode::INSERT) {
                    cols - 1
                } else {
                    spacer_col
                };
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, damage_right);
                self.record_grapheme_anchor(anchor.line, anchor.cell_col);
            },
            _ => {
                let right = (anchor.cell_col.0 + old_width).min(cols);
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, right);
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, right - 1);
            },
        }
        true
    }

    /// A character to be displayed.
    #[inline(never)]
    pub(super) fn input_character(&mut self, c: char) {
        let shift = self.dec.shift.take();
        let (charset, code) = if self.dec.legacy && ('\u{a0}'..='ÿ').contains(&c) {
            let set = shift.or(self.dec.gr).map_or(StandardCharset::Latin1, |i| self.grid.cursor.charsets[i]);
            (set, char::from(c as u8 - 128))
        } else {
            (self.grid.cursor.charsets[shift.unwrap_or(self.active_charset)], c)
        };
        if let StandardCharset::Soft(slot) = charset {
            if let Some(glyph) = self.soft_glyph(slot, code) {
                self.flush_pending_grapheme_prepend();
                let old = self.grid.cursor.template.extra.clone();
                Arc::make_mut(self.grid.cursor.template.extra.get_or_insert_default()).raster = Some(glyph);
                self.write_grapheme_sequence(&[code], 1);
                self.grid.cursor.template.extra = old;
                return;
            }
        }
        let mapped = charset.map(code);
        let grapheme_mode = self.mode.contains(TermMode::GRAPHEME_CLUSTER);
        if grapheme_mode && mapped != '\u{10eeee}' {
            if self.pending_grapheme_prepend.is_empty() {
                if self.try_continue_grapheme_cluster(mapped) {
                    return;
                }
                if grapheme::is_prepend(mapped) {
                    // UAX #29 GB9b: Prepend characters bind to the following base character,
                    // regardless of whether the Prepend scalar itself reports width 0 or 1.
                    self.last_grapheme_anchor = None;
                    self.insert_evicted_tail = None;
                    self.pending_grapheme_prepend.push(mapped);
                    return;
                }
            } else {
                if grapheme::is_prepend(mapped) {
                    if self.pending_grapheme_prepend.len() < cell::MAX_ZEROWIDTH_CHARS {
                        self.pending_grapheme_prepend.push(mapped);
                        return;
                    }
                    self.flush_pending_grapheme_prepend();
                    self.pending_grapheme_prepend.push(mapped);
                    return;
                }
                if let Some(width) =
                    grapheme::pending_prepend_joins(&self.pending_grapheme_prepend, mapped)
                {
                    let mut cluster = mem::take(&mut self.pending_grapheme_prepend);
                    cluster.push(mapped);
                    // Non-Prepend follower (base or combining mark) terminates the pending
                    // Prepend buffer; commit it now so subsequent chars use normal continuation
                    // and break cleanly after `\u{0605}\u{0301}` before `A`.
                    self.write_grapheme_sequence(&cluster, width);
                    return;
                }
                self.flush_pending_grapheme_prepend();
            }
        }

        // Number of cells the char will occupy.
        let width = match mapped.width() {
            Some(width) => width,
            None => return,
        };

        // Handle zero-width characters.
        if width == 0 {
            // Get previous column.
            let mut column = self.grid.cursor.point.column;
            if !self.grid.cursor.input_needs_wrap {
                column.0 = column.saturating_sub(1).max(self.left_limit());
            }

            // Put zerowidth characters over first fullwidth character cell.
            let line = self.grid.cursor.point.line;
            if self.has_sizing() && self.combine_sized(line,column,mapped) {return;}
            if self.grid[line].cell(column).flags.contains(Flags::WIDE_CHAR_SPACER) {
                column.0 = column.saturating_sub(1);
            }

            self.grid[line].cell_mut(column).push_zerowidth(mapped);
            let width = if self.grid[line].cell(column).flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            let right = (column.0 + width).min(self.columns());
            self.erase_sixel(line.0, line.0 + 1, column.0, right);
            // A zero-width mark mutates the cell behind the cursor without
            // moving the cursor onto it, so without explicit damage both
            // repaint and selection pruning miss the change.
            self.damage.damage_line(line.0 as usize, column.0, right - 1);
            return;
        }

        self.write_grapheme_sequence(&[mapped], width);
    }

    #[inline]
    fn try_write_wide_pair(&mut self, c: char) -> bool {
        if self.mode.contains(TermMode::INSERT)
            || self.graphics_events.as_ref().is_some_and(|events| {
                events.has_sixel(self.mode.contains(TermMode::ALT_SCREEN))
            })
        {
            return false;
        }

        let point = self.grid.cursor.point;
        let template = self.grid.cursor.template.clone();
        if template.extra.is_none()
            && let Some(pair) = self.grid[point.line].core_cells_mut(point.column.0..point.column.0 + 2)
        {
            if (pair[0].flags | pair[1].flags).intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            ) {
                return false;
            }
            write_glyph(pair, &CellCore::plain(&template), c, 2);
            return true;
        }
        let pair = self.grid[point.line].cells_mut(point.column.0..point.column.0 + 2);
        // Overwriting half a wide glyph can also require repairing a neighboring row.
        let wide = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        if (pair[0].flags | pair[1].flags).intersects(wide) {
            return false;
        }
        pair[0] = Cell { c, flags: template.flags | Flags::WIDE_CHAR, ..template.clone() };
        pair[1] = Cell { c: ' ', flags: template.flags | Flags::WIDE_CHAR_SPACER, ..template };
        true
    }

    /// Only extend a cut across a verified pair. An orphan spacer must
    /// never erase unrelated text on its left.
    #[inline]
    pub(super) fn wide_bounds(&mut self, line: Line, start: usize, end: usize) -> (usize, usize) {
        let row = &self.grid[line];
        let occupied = row.occupied_len();
        if start >= occupied || start == end {
            return (start, end);
        }
        let first = row.cell(Column(start)).flags;
        let left = start > 0 && first.contains(Flags::WIDE_CHAR_SPACER)
            && row.cell(Column(start - 1)).flags.contains(Flags::WIDE_CHAR);
        let right = end < occupied && row.cell(Column(end - 1)).flags.contains(Flags::WIDE_CHAR)
            && row.cell(Column(end)).flags.contains(Flags::WIDE_CHAR_SPACER);
        let pair = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER;
        let leading = start <= 1 && (first.intersects(pair)
            || (start == 0 && end > 1 && row.cell(Column(1)).flags.intersects(pair)));
        if leading { self.clear_leading_spacer(line); }
        (start - usize::from(left), end + usize::from(right))
    }

    /// Insertion and deletion move the two sides independently. Clear a
    /// glyph straddling either cut before its halves can move apart.
    pub(super) fn split_wide_at(&mut self, line: Line, col: usize) {
        if col == 0 || col >= self.grid[line].occupied_len()
            || !self.grid[line].cell(Column(col)).flags.contains(Flags::WIDE_CHAR_SPACER)
        {
            return;
        }
        let (left, right) = self.wide_bounds(line, col, col + 1);
        self.erase_sixel(line.0, line.0 + 1, left, right);
        self.grid.erase_cells(line, left..right);
    }

    #[inline]
    pub(super) fn prepare_overwrite(&mut self, line: Line, start: usize, end: usize) -> (usize, usize) {
        let (left, right) = self.wide_bounds(line, start, end);
        if left < start {
            if let Some(cells) = self.grid[line].core_cells_mut(start - 1..start) {
                cells[0].c = ' ';
                cells[0].flags.remove(Flags::WIDE_CHAR);
            } else {
                self.grid[line].cell_mut(Column(start - 1)).clear_wide();
            }
        }
        if right > end {
            if let Some(cells) = self.grid[line].core_cells_mut(end..end + 1) {
                cells[0].flags.remove(Flags::WIDE_CHAR_SPACER);
            } else {
                self.grid[line].cell_mut(Column(end)).flags.remove(Flags::WIDE_CHAR_SPACER);
            }
        }
        (left, right)
    }

    #[inline(never)]
    pub(super) fn input_mixed_text(&mut self, text: &str) {
        let chars = text.chars();
        let wide = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        if !self.mode.contains(TermMode::LINE_WRAP)
            || self.mode.contains(TermMode::INSERT)
            || self.grid.cursor.charsets[self.active_charset] != StandardCharset::Ascii
            || self.grid.cursor.template.flags.intersects(wide)
            || self.graphics_events.as_ref().is_some_and(|events| {
                events.has_sixel(self.mode.contains(TermMode::ALT_SCREEN))
            })
        {
            chars.for_each(|c| self.input(c));
            return;
        }

        if self.mode.contains(TermMode::GRAPHEME_CLUSTER) {
            self.write_mixed::<true>(chars);
        } else {
            self.write_mixed::<false>(chars);
        }
    }

    // Specialize once per slice so Codepoint never runs a grapheme check.
    fn write_mixed<const GRAPHEME: bool>(&mut self, mut chars: str::Chars<'_>) {
        let columns = self.columns();
        let template = self.grid.cursor.template.clone();
        while !chars.as_str().is_empty() {
            let point = self.grid.cursor.point;
            if self.grid.cursor.input_needs_wrap || (GRAPHEME && (
                !self.pending_grapheme_prepend.is_empty()
                    || self.last_grapheme_may_continue_with_fast_path_char()
            )) {
                self.input(chars.next().unwrap());
                continue;
            }

            let start = point.column.0;
            if start < self.grid[point.line].occupied_len() {
                // Determine both cuts before overwriting an existing row. A
                // nontrivial first scalar may still attach to a prior packet.
                let text = chars.as_str();
                if !GRAPHEME || grapheme::is_grapheme_fast_path_safe(text.chars().next().unwrap()) {
                    let line = measure_utf8_prefix(text, columns - start, GRAPHEME);
                    if line.cols != 0 {
                        self.commit_measured(line, &template);
                        chars = text[line.text().len()..].chars();
                        if chars.as_str().is_empty() { return; }
                    }
                }
                // The first rejected scalar owns wrapping or cluster repair.
                self.input(chars.next().unwrap());
                continue;
            }

            // On a fresh tail the writer needs no target reads or width prepass.
            let mut slow = None;
            let mut last_width = 0;
            let written = write_mixed_prefix::<GRAPHEME>(
                &mut self.grid[point.line], start, &template, &mut chars, &mut slow, &mut last_width,
            );
            let end = start + written;
            self.grid.cursor.point.column = Column(end.min(columns - 1));
            self.grid.cursor.input_needs_wrap = end == columns;
            if GRAPHEME && written > 0 {
                self.record_grapheme_anchor(point.line, Column(end - last_width));
            }
            if let Some(c) = slow { self.input(c); }
        }
    }

    // Keep placeholder bookkeeping out of the ordinary scalar writer.
    pub(super) fn input_graphics_character(&mut self, c: char) {
        if c == '\u{10eeee}' {
            self.flush_pending_grapheme_prepend();
        }
        if let Some(events) = &self.damage.graphics { events.dirty_row(self.grid.cursor.point.line.0); }
        self.input_character(c);
        if c == '\u{10eeee}' && let Some(events) = &self.graphics_events {
            // Wrapping can move the placeholder onto a different row.
            events.placeholder_written(self.grid.cursor.point.line.0);
            if self.damage.graphics.is_none() { self.damage.graphics = Some(events.clone()); }
        } else if let Some(events) = &self.damage.graphics {
            events.dirty_row(self.grid.cursor.point.line.0);
        }
    }

    // Direct Handler users have no parser index. Production batches arrive
    // through input_indexed_lines and never rebuild these offsets.
    pub(super) fn unindexed_lines(&mut self, text: &str, max: Option<usize>) {
        let mut ends = arrayvec::ArrayVec::<usize, { crate::parser::LINE_BATCH_LIMIT }>::new();
        let mut base = 0;
        for (offset, _) in text.match_indices("\r\n") {
            ends.push(offset + 2 - base);
            if ends.is_full() {
                self.input_indexed_lines(&text[base..offset + 2], &ends, max);
                base = offset + 2;
                ends.clear();
            }
        }
        if !ends.is_empty() {
            self.input_indexed_lines(&text[base..], &ends, max);
        }
    }

    pub(super) fn input_record(&mut self, text: &str, ascii: bool) {
        if ascii { self.input_ascii(text); } else { self.input_text(text); }
        self.carriage_return();
        self.linefeed();
    }

    // Keep the bounded scratch space off the ASCII and single-record paths.
    #[inline(never)]
    pub(super) fn measured_records(&mut self, lines: Lines<'_>, start: usize) {
        let mut measured = arrayvec::ArrayVec::<MeasuredLine<'_>, { crate::parser::LINE_BATCH_LIMIT }>::new();
        let columns = self.columns();
        let grapheme = self.mode.contains(TermMode::GRAPHEME_CLUSTER);
        for i in start..lines.ends.len() {
            let text = lines.get(i);
            let line = measure_utf8_prefix(text, columns, grapheme);
            if line.text().len() == text.len() {
                measured.push(line);
                if !measured.is_full() {
                    continue;
                }
                self.scroll_measured(&measured);
            } else {
                // Commit older rows before applying an exception at the cursor.
                // The suffix still owns the wrapping glyph or cluster continuation.
                self.scroll_measured(&measured);
                let consumed = if self.write_measured_prefix(line) { line.text().len() } else { 0 };
                self.input_record(&text[consumed..], false);
            }
            measured.clear();
        }
        self.scroll_measured(&measured);
    }

    /// Only the first row of a deferred scroll, or an interrupted record,
    /// needs cursor state. Preserve the normal repair path over existing text.
    fn write_measured_prefix(&mut self, line: MeasuredLine<'_>) -> bool {
        let point = self.grid.cursor.point;
        if line.cols == 0
            || point.column != Column(0)
            || self.grid.cursor.input_needs_wrap
            || !self.pending_grapheme_prepend.is_empty()
            || self.last_grapheme_anchor.is_some()
            || self.graphics_events.as_ref().is_some_and(|events| {
                events.has_sixel(self.mode.contains(TermMode::ALT_SCREEN))
            })
        {
            return false;
        }
        let template = self.grid.cursor.template.clone();
        self.commit_measured(line, &template);
        true
    }

    fn commit_measured(&mut self, line: MeasuredLine<'_>, template: &Cell) {
        let point = self.grid.cursor.point;
        let columns = self.columns();
        let end = point.column.0 + line.cols;
        if let Some(events) = &self.damage.graphics { events.dirty_row(point.line.0); }
        self.prepare_overwrite(point.line, point.column.0, end);
        write_measured_line(&mut self.grid[point.line], point.column.0, line, template);
        self.grid.cursor.input_needs_wrap = end == columns;
        self.grid.cursor.point.column = Column(end.min(columns - 1));
        if self.mode.contains(TermMode::GRAPHEME_CLUSTER) {
            self.record_grapheme_anchor(point.line, Column(end - line.final_width()));
        }
    }

    /// Build records only for this parser slice. The first row may overwrite
    /// existing cells; subsequent rows are exposed by the grouped scroll.
    #[inline(never)]
    pub(super) fn styled_records(
        &mut self, lines: &mut crate::parser::SgrLines<'_>, observer: Option<&mut dyn crate::stream::TextObserver>,
    ) -> Option<char> {
        use crate::grid::StyledLine;
        use crate::parser::LINE_BATCH_LIMIT;
        use arrayvec::ArrayVec;

        let columns = self.columns();
        let mut spans = ArrayVec::<_, LINE_BATCH_LIMIT>::new();
        let mut records = ArrayVec::<_, LINE_BATCH_LIMIT>::new();
        let mut scratch = crate::parser::ParamBuffer::default();
        let mut template = self.grid.cursor.template.clone();
        let mut max_cols = 0;
        'record: while !spans.is_full() {
            let mut trial = *lines;
            let mut style = template.clone();
            let start = spans.len();
            let mut cols = 0;
            let mut controls = 0;
            loop {
                let text = trial.take_ascii();
                if !text.is_empty() {
                    cols += text.len();
                    if cols > columns || spans.try_push((text, style.clone())).is_err() {
                        break 'record;
                    }
                }
                if trial.take_crlf() {
                    break;
                }
                // Bound speculative work on TUI streams without line breaks.
                if controls == 16 {
                    break 'record;
                }
                let Some(params) = trial.take_sgr(&mut scratch) else { break 'record };
                controls += 1;
                ansi::attrs_from_sgr_parameters(&mut params.iter(), |attr| style.apply_attr(attr));
                if style.extra.is_some() {
                    break 'record;
                }
            }
            // Every recycled row in a scroll shares one erase color. Changing
            // it, or returning to plain records, resumes normal dispatch.
            if cols == 0 || (!records.is_empty() && (controls == 0 || style.bg != template.bg)) {
                break;
            }
            records.push((start..spans.len(), cols));
            max_cols = max_cols.max(cols);
            template = style;
            *lines = trial;
        }
        let (range, _) = records.last()?;
        let last = spans[range.end - 1].0.as_bytes().last().copied().map(char::from);
        let at = |i: usize| StyledLine { spans: &spans[records[i].0.clone()], cols: records[i].1 };
        // A rejected trial can leave extra spans. Only committed ranges
        // belong to this batch; ordinary CSI will revisit the remainder.
        if let Some(observer) = observer {
            for (range, _) in &records {
                observer.styled_line(&spans[range.clone()]);
            }
        }
        let first = at(0);
        let bottom = self.bottommost_line();
        let (left, right) = self.prepare_overwrite(bottom, 0, first.cols);
        self.erase_sixel(bottom.0, bottom.0 + 1, left, right);
        self.grid[bottom].write_styled(first);
        self.grid.cursor.template = template;
        // Every accepted record starts at column zero and includes its CRLF.
        self.clear_grapheme_state();
        self.damage.damage_line(bottom.0 as usize, 0, max_cols.min(columns - 1));
        self.scroll_batches(
            records.len(),
            |grid, region, batch, original, previous| {
                grid.scroll_up_styled(region, batch, |i| (i >= original).then(|| at(previous + i)));
            },
            |i| (records[i].1, at(i)),
            |row, line| row.write_styled(line),
        );
        last
    }

    // Plain records need neither width descriptors nor per-span style storage.
    pub(super) fn scroll_ascii(&mut self, lines: Lines<'_>, start: usize, count: usize) {
        if count == 0 { return; }
        self.input_ascii(lines.get(start));
        self.carriage_return();
        let template = self.grid.cursor.template.clone();
        self.scroll_batches(
            count,
            |grid, region, batch, original, previous| {
                grid.scroll_up_ascii(region, batch, &template, |i| {
                    (i >= original).then(|| lines.get(start + previous + i))
                });
            },
            |i| {
                let text = lines.get(start + i);
                (text.len(), text)
            },
            |row, text| row.write_ascii(0, text, &template),
        );
    }

    fn scroll_measured(&mut self, lines: &[MeasuredLine<'_>]) {
        let Some(&first) = lines.first() else { return };
        // Only the existing cursor row can have a suffix or wide cell to repair.
        if first.wide_count == 0 && first.text().len() == first.cols {
            self.input_ascii(first.text());
        } else if !self.write_measured_prefix(first) {
            self.input_mixed_text(first.text());
        }
        self.carriage_return();

        let template = self.grid.cursor.template.clone();
        self.scroll_batches(
            lines.len(),
            |grid, region, batch, original, previous| {
                grid.scroll_up_utf8(region, batch, &template, |i| {
                    (i >= original).then(|| lines[previous + i])
                });
            },
            |i| (lines[i].cols, lines[i]),
            |row, line| write_measured_line(row, 0, line, &template),
        );
    }

    #[inline]
    fn scroll_batches<R>(
        &mut self, count: usize,
        pack: impl Fn(&mut Grid<Cell>, &Range<Line>, usize, usize, usize),
        record: impl Fn(usize) -> (usize, R),
        write: impl Fn(&mut crate::grid::Row<Cell>, R),
    ) {
        let height = self.screen_lines();
        let capacity = height - 1;
        let region = Line(0)..Line(height as i32);
        let bottom = self.bottommost_line();
        let mut base = 0;
        while base < count {
            let remaining = count - base;
            let batch = remaining.min(capacity);
            let original = height.saturating_sub(base).min(batch);
            if original == batch {
                self.scroll_up(batch);
            } else {
                // The row evicted by this scroll was deferred exactly one
                // window earlier. It still borrows the original input slice.
                let previous = base - capacity;
                pack(&mut self.grid, &region, batch, original, previous);
                self.finish_scroll_up(region.clone(), batch);
            }
            #[cfg(feature = "bench")]
            {
                self.batch_stats.batch_scroll_rows += batch;
                self.batch_stats.direct_history_rows += (batch - original).min(self.grid.history_size());
            }
            let hidden = remaining.saturating_sub(capacity).min(batch);
            let prewritten = usize::from(base == 0);
            let start = if self.graphics_events.as_ref()
                .is_some_and(|events| events.has_sixel(self.mode.contains(TermMode::ALT_SCREEN)))
            {
                prewritten
            } else {
                prewritten.max(hidden)
            };
            for i in start..batch {
                let (cols, line) = record(base + i);
                let index = bottom - (batch - i) as i32;
                self.erase_sixel(index.0, index.0 + 1, 0, cols);
                if i >= hidden {
                    write(&mut self.grid[index], line);
                }
            }
            base += batch;
        }
    }

    /// Only host palette changes notify subscribers; application OSC changes do not.
    pub fn notify_palette_changed(&mut self) {
        if self.mode.contains(TermMode::REPORT_COLOR_SCHEME) {
            self.private_device_status(996);
        }
    }
}
