// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use super::*;

impl Cell {
    // Speculative SGR spans and ordinary CSI dispatch must apply identical attributes.
    #[inline]
    pub(super) fn apply_attr(&mut self, attr: Attr) {
        trace!("Setting attribute: {attr:?}");
        match attr {
            Attr::Foreground(color) => self.fg = color,
            Attr::Background(color) => self.bg = color,
            Attr::UnderlineColor(color) => self.set_underline_color(color),
            Attr::Reset => {
                self.fg = Color::Named(NamedColor::Foreground);
                self.bg = Color::Named(NamedColor::Background);
                self.flags = Flags::empty();
                self.update_effects(15, 0);
                self.set_underline_color(None);
            },
            Attr::Reverse => self.flags.insert(Flags::INVERSE),
            Attr::CancelReverse => self.flags.remove(Flags::INVERSE),
            Attr::Bold => self.flags.insert(Flags::BOLD),
            Attr::CancelBold => self.flags.remove(Flags::BOLD),
            Attr::Dim => self.flags.insert(Flags::DIM),
            Attr::CancelBoldDim => self.flags.remove(Flags::BOLD | Flags::DIM),
            Attr::Italic => self.flags.insert(Flags::ITALIC),
            Attr::CancelItalic => self.flags.remove(Flags::ITALIC),
            Attr::Underline => {
                self.flags.remove(Flags::ALL_UNDERLINES);
                self.flags.insert(Flags::UNDERLINE);
            },
            Attr::DoubleUnderline => {
                self.flags.remove(Flags::ALL_UNDERLINES);
                self.flags.insert(Flags::DOUBLE_UNDERLINE);
            },
            Attr::Undercurl => {
                self.flags.remove(Flags::ALL_UNDERLINES);
                self.flags.insert(Flags::UNDERCURL);
            },
            Attr::DottedUnderline => {
                self.flags.remove(Flags::ALL_UNDERLINES);
                self.flags.insert(Flags::DOTTED_UNDERLINE);
            },
            Attr::DashedUnderline => {
                self.flags.remove(Flags::ALL_UNDERLINES);
                self.flags.insert(Flags::DASHED_UNDERLINE);
            },
            Attr::CancelUnderline => self.flags.remove(Flags::ALL_UNDERLINES),
            Attr::Hidden => self.flags.insert(Flags::HIDDEN),
            Attr::CancelHidden => self.flags.remove(Flags::HIDDEN),
            Attr::Strike => self.flags.insert(Flags::STRIKEOUT),
            Attr::CancelStrike => self.flags.remove(Flags::STRIKEOUT),
            Attr::BlinkSlow => self.update_effects(3, 1),
            Attr::BlinkFast => self.update_effects(3, 2),
            Attr::CancelBlink => self.update_effects(3, 0),
            Attr::Overline => self.update_effects(4, 4),
            Attr::CancelOverline => self.update_effects(4, 0),
            Attr::Frame => self.update_effects(8, 8),
            Attr::CancelFrame => self.update_effects(8, 0),
        }
    }
}

impl<T: EventListener> Term<T> {
    fn addressed_line(&self, line: i32) -> Line {
        if self.mode.contains(TermMode::ORIGIN) {
            let top = self.scroll_region.start;
            Line(top.0.saturating_add(line)).clamp(top, self.scroll_region.end - 1)
        } else {
            Line(line)
        }
    }

    fn addressed_column(&self, col: usize) -> usize {
        if self.mode.contains(TermMode::ORIGIN) {
            col.saturating_add(self.horizontal.start).min(self.horizontal.end - 1)
        } else { col }
    }

    // Callers resolve relative addressing once, before entering grid coordinates.
    pub(super) fn position_cursor(&mut self, line: Line, col: usize) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        self.damage_cursor();
        self.grid.cursor.point.line = if self.dec.writing_status {
            self.bottommost_line()
        } else {
            line.clamp(Line(0), Line(self.page_lines() as i32 - 1))
        };
        self.grid.cursor.point.column =
            Column(col.min(self.line_columns(self.grid.cursor.point.line) - 1));
        self.grid.cursor.input_needs_wrap = false;
        self.damage_cursor();
    }

    fn move_vertical(&mut self, delta: i32, carriage_return: bool) {
        let point = self.grid.cursor.point;
        let mut line = Line(point.line.0.saturating_add(delta));
        // Stop at the margin approached from inside. Outside a margin the
        // cursor may still move back into the region when origin mode is off.
        if delta < 0 && point.line >= self.scroll_region.start {
            line = line.max(self.scroll_region.start);
        } else if delta > 0 && point.line < self.scroll_region.end {
            line = line.min(self.scroll_region.end - 1);
        }
        self.position_cursor(line, if carriage_return { self.left_limit() } else { point.column.0 });
    }

    #[inline]
    fn can_batch_sgr(&self) -> bool {
        !self.mode.contains(TermMode::VT52) && self.grid.cursor.point.column == Column(0)
            && self.grid.cursor.point.line == self.bottommost_line()
            && !self.grid.cursor.input_needs_wrap
            && self.grid.cursor.template.extra.is_none()
            && self.can_scroll_records()
    }

    #[inline]
    fn can_scroll_records(&self) -> bool {
        !self.partial_width()
            && self.dec.shift.is_none()
            && !self.dec.line_modes
            && !self.has_sizing()
            && self.grid.cursor.charsets[self.active_charset] == StandardCharset::Ascii
            && self.pending_grapheme_prepend.is_empty()
            && !self.graphics_events.as_ref().is_some_and(|e| {
                e.has_fixed_sixel(self.mode.contains(TermMode::ALT_SCREEN))
            })
            && self.mode.contains(TermMode::LINE_WRAP)
            && !self.mode.contains(TermMode::INSERT)
            && self.scroll_region == (Line(0)..Line(self.screen_lines() as i32))
            && self.screen_lines() > 1
            && !self.grid.cursor.template.flags.intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            )
    }
}

impl<T: EventListener> Handler for Term<T> {
    fn vt52(&self) -> bool {
        self.mode.contains(TermMode::VT52)
    }
    fn c1_controls(&self) -> bool {
        self.dec.level != 61 && !self.vt52()
    }
    fn legacy_encoding(&self) -> bool {
        self.dec.legacy && !self.vt52()
    }
    fn national_encoding(&self) -> bool {
        self.dec.national
    }
    fn vt52_address(&mut self, row: u8, col: u8) {
        // VT100's VT52 emulation validates each axis independently.
        let p = self.grid.cursor.point;
        let y = if usize::from(row) < self.screen_lines() {
            Line(i32::from(row))
        } else {
            p.line
        };
        let x = if usize::from(col) < self.line_columns(y) {
            usize::from(col)
        } else {
            p.column.0
        };
        self.position_cursor(y, x);
    }
    fn designate_charset(&mut self, inter: &[u8], byte: u8) {
        self.escape_dec(inter, byte)
    }
    fn dec_escape(&mut self, inter: &[u8], byte: u8) {
        self.escape_dec(inter, byte)
    }
    fn download(&mut self, kind: char, params: &[u16], data: &[u8]) {
        self.download_dec(kind, params, data);
    }
    fn dec_control(&mut self, params: &[u16], inter: &[u8], action: char) {
        self.control_dec(params, inter, action)
    }
    #[inline]
    fn input_sgr_lines(&mut self, lines: &mut crate::parser::SgrLines<'_>) -> Option<char> {
        if !self.can_batch_sgr() {
            return None;
        }
        self.styled_records(lines, None)
    }

    #[inline]
    fn input_observed_sgr_lines(
        &mut self, lines: &mut crate::parser::SgrLines<'_>, observer: &mut dyn crate::stream::TextObserver,
    ) -> Option<char> {
        if !self.can_batch_sgr() {
            return None;
        }
        self.styled_records(lines, Some(observer))
    }

    #[inline]
    fn input(&mut self, c: char) {
        if c == '\u{10eeee}' || self.damage.graphics.is_some() {
            self.input_graphics_character(c);
        } else {
            self.input_character(c);
        }
    }

    #[inline]
    fn graphic(&self, c: char, single: bool) -> (StandardCharset, char) {
        let shift = if single { self.dec.shift } else { None };
        if self.dec.legacy && ('\u{a0}'..='ÿ').contains(&c) {
            let set = shift.or(self.dec.gr).map_or(StandardCharset::Latin1, |i| self.grid.cursor.charsets[i]);
            (set, char::from(c as u8 - 128))
        } else {
            (self.grid.cursor.charsets[shift.unwrap_or(self.active_charset)], c)
        }
    }

    fn repeat_graphic(&mut self, (set, c): (StandardCharset, char), count: usize) {
        // Both the bulk writer and scalar fallback must see the original
        // designation. REP must not consume a pending SS2/SS3.
        let shift = self.dec.shift.take();
        let legacy = std::mem::take(&mut self.dec.legacy);
        let active = self.active_charset;
        let old = std::mem::replace(&mut self.grid.cursor.charsets[active], set);
        self.repeat_character(c, count);
        self.grid.cursor.charsets[active] = old;
        self.dec.legacy = legacy;
        self.dec.shift = shift;
    }

    fn repeat_character(&mut self, c: char, mut count: usize) {
        let mapped = self.grid.cursor.charsets[self.active_charset].map(c);
        let width = mapped.width().unwrap_or(0);
        let columns = self.columns();
        if count <= 1
            || matches!(self.grid.cursor.charsets[self.active_charset], StandardCharset::Soft(_))
            || self.dec.shift.is_some()
            || self.dec.line_modes
            || self.partial_width()
            || self.has_sizing()
            || !(1..=2).contains(&width)
            || width > columns
            || mapped == '\u{10eeee}'
            || !self.mode.contains(TermMode::LINE_WRAP)
            || self.mode.contains(TermMode::INSERT)
            || self.grid.cursor.template.flags.intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            )
            || (self.mode.contains(TermMode::GRAPHEME_CLUSTER)
                && (!grapheme::is_grapheme_fast_path_safe(mapped)
                    || !self.pending_grapheme_prepend.is_empty()
                    || self.last_grapheme_may_continue_with_fast_path_char()))
        {
            for _ in 0..count { self.input(c); }
            return;
        }

        self.insert_evicted_tail = None;
        let mut glyph = self.grid.cursor.template.clone();
        glyph.c = mapped;
        if width == 2 {
            glyph.flags.insert(Flags::WIDE_CHAR);
        }
        while count != 0 {
            if self.grid.cursor.input_needs_wrap {
                self.wrapline();
            }
            let point = self.grid.cursor.point;
            let start = point.column.0;
            let copies = count.min((columns - start) / width);
            if copies == 0 {
                // The scalar writer owns the leading spacer across a wide wrap.
                self.input(c);
                count -= 1;
                continue;
            }
            let end = start + copies * width;
            let (left, right) = self.prepare_overwrite(point.line, start, end);
            self.erase_sixel(point.line.0, point.line.0 + 1, left, right);
            self.damage.damage_line(point.line.0 as usize, left, right - 1);
            batch::repeat_glyph(&mut self.grid[point.line], start..end, &glyph);
            self.grid.cursor.input_needs_wrap = end == columns;
            self.grid.cursor.point.column = Column(end.min(columns - 1));
            self.record_grapheme_anchor(point.line, Column(end - width));
            count -= copies;
        }
    }

    /// Write printable text without splitting UTF-8 or losing terminal cell boundaries.
    fn input_text(&mut self, text: &str) {
        if self.partial_width()
            || self.has_sizing()
            || self.dec.shift.is_some()
            || self.dec.line_modes
        {
            text.chars().for_each(|c| self.input(c));
        } else if text.is_ascii() {
            self.input_ascii(text);
        } else {
            self.input_mixed_text(text);
        }
    }

    // Line batches have already passed the parser's printable ASCII scan.
    fn input_ascii(&mut self, text: &str) {
        debug_assert!(text.is_ascii());
        let active_charset = self.grid.cursor.charsets[self.active_charset];
        if matches!(active_charset, StandardCharset::Soft(_)) || self.partial_width()
            || self.dec.shift.is_some()
            || self.dec.line_modes
            || self.has_sizing()
            || !self.pending_grapheme_prepend.is_empty()
            || !self.mode.contains(TermMode::LINE_WRAP)
            || self.mode.contains(TermMode::INSERT)
            || self.grid.cursor.template.flags.intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            )
        {
            for character in text.chars() {
                self.input(character);
            }
            return;
        }

        let bytes = text.as_bytes();
        let columns = self.columns();
        let template = self.grid.cursor.template.clone();
        let plain = template.extra.is_none().then(|| CellCore::plain(&template));
        let mut processed = 0;
        while processed < bytes.len() {
            if self.grid.cursor.input_needs_wrap {
                self.wrapline();
            }

            let line = self.grid.cursor.point.line;
            let start = self.grid.cursor.point.column.0;
            let write_len = (columns - start).min(bytes.len() - processed);
            if let Some(events) = &self.damage.graphics { events.dirty_row(line.0); }
            let end = start + write_len;
            let (left, right) = self.prepare_overwrite(line, start, end);
            self.erase_sixel(line.0, line.0 + 1, left, right);

            let src = &bytes[processed..processed + write_len];
            if active_charset == StandardCharset::Ascii {
                self.grid[line].write_ascii(start, &text[processed..processed + write_len], &template);
            } else if let Some(mut core) = plain
                && let Some(cells) = self.grid[line].core_cells_mut(start..end)
            {
                for (cell, &byte) in cells.iter_mut().zip(src) {
                    core.c = active_charset.map(char::from(byte));
                    *cell = core;
                }
            } else {
                for (cell, &byte) in self.grid[line].cells_mut(start..end).iter_mut().zip(src) {
                    cell.c = active_charset.map(char::from(byte));
                    cell.fg = template.fg;
                    cell.bg = template.bg;
                    cell.flags = template.flags;
                    cell.extra.clone_from(&template.extra);
                }
            }

            processed += write_len;
            if end == columns {
                self.grid.cursor.point.column = self.last_column();
                self.grid.cursor.input_needs_wrap = true;
            } else {
                self.grid.cursor.point.column = Column(end);
            }
            if write_len > 0 && self.mode.contains(TermMode::GRAPHEME_CLUSTER) {
                self.record_grapheme_anchor(line, Column(end - 1));
            }
        }
    }

    fn input_text_lines(&mut self, text: &str, _: usize, max: usize) {
        self.unindexed_lines(text, Some(max));
    }

    fn input_utf8_lines(&mut self, text: &str, _: usize) {
        self.unindexed_lines(text, None);
    }

    fn input_indexed_lines(&mut self, text: &str, ends: &[usize], ascii_max: Option<usize>) {
        #[cfg(feature = "bench")]
        if ascii_max.is_some() {
            self.batch_stats.ascii_lines += ends.len();
        } else {
            self.batch_stats.utf8_lines += ends.len();
        }
        let lines = Lines { text, ends };
        let ascii = ascii_max.is_some();
        let can_scroll = ends.len() >= 2 && self.can_scroll_records();
        let mut start = 0;
        if !can_scroll {
            for i in 0..ends.len() {
                self.input_record(lines.get(i), ascii);
            }
            return;
        }
        // Consume partial cursor rows and non-scrolling rows before measuring.
        while start < ends.len() && (self.grid.cursor.input_needs_wrap
            || self.grid.cursor.point.column != Column(0)
            || self.grid.cursor.point.line != self.bottommost_line())
        {
            self.input_record(lines.get(start), ascii);
            start += 1;
        }
        if start == ends.len() {
            return;
        }
        if let Some(max) = ascii_max {
            let columns = self.columns();
            if max > columns {
                for i in start..ends.len() {
                    let line = lines.get(i);
                    if line.len() > columns {
                        self.scroll_ascii(lines, start, i - start);
                        self.input_record(line, true);
                        start = i + 1;
                    }
                }
            }
            self.scroll_ascii(lines, start, ends.len() - start);
        } else {
            self.measured_records(lines, start);
        }
        self.clear_grapheme_state();
    }

    #[inline]
    fn decaln(&mut self) {
        self.clear_grapheme_state();
        trace!("Decalnning");
        self.dec.line_modes = false;
        self.erase_sixel(0, self.screen_lines() as i32, 0, self.columns());

        for line in (0..self.screen_lines()).map(Line::from) {
            self.grid[line].set_rendition(0);
            for column in 0..self.columns() {
                let cell = self.grid[line].cell_mut(Column(column));
                *cell = Cell::default();
                cell.c = 'E';
            }
        }

        self.mark_fully_damaged();
    }

    #[inline]
    fn goto(&mut self, line: i32, col: usize) {
        self.position_cursor(self.addressed_line(line), self.addressed_column(col));
    }

    #[inline]
    fn goto_line(&mut self, line: i32) {
        trace!("Going to line: {line}");
        self.position_cursor(self.addressed_line(line), self.grid.cursor.point.column.0);
    }

    #[inline]
    fn goto_col(&mut self, col: usize) {
        trace!("Going to column: {col}");
        self.position_cursor(self.grid.cursor.point.line, self.addressed_column(col))
    }

    #[inline]
    fn insert_blank(&mut self, count: usize) {
        self.flush_pending_grapheme_prepend();
        if self.has_sizing() {
            self.edit_sizing(count, true);
        }
        self.clear_grapheme_state();
        let cursor = &self.grid.cursor;
        let bg = cursor.template.bg;

        // Ensure inserting within terminal bounds
        let limit = self.write_limit();
        let count = cmp::min(count, limit - cursor.point.column.0);

        let source = cursor.point.column;

        let line = cursor.point.line;
        if count == 0 { return; }
        self.split_wide_at(line, source.0);
        self.split_wide_at(line, limit - count);
        self.split_wide_at(line, limit);
        self.shift_sixel_columns(line.0, source.0, count, true);
        self.damage.damage_line(line.0 as usize, 0, self.columns() - 1);

        if limit == self.columns() {
            self.grid[line].shift_cells(source.0, count, true, bg.into());
        } else {
            self.grid[line].shift_range(source.0..limit, count, true, bg.into());
        }
    }

    #[inline]
    fn move_up(&mut self, lines: usize) {
        trace!("Moving up: {lines}");

        self.move_vertical(-(lines as i32), false)
    }

    #[inline]
    fn move_down(&mut self, lines: usize) {
        trace!("Moving down: {lines}");

        self.move_vertical(lines as i32, false)
    }

    #[inline]
    fn move_forward(&mut self, cols: usize) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving forward: {cols}");
        let last_column = cmp::min(self.grid.cursor.point.column + cols, Column(self.write_limit() - 1));

        let cursor_line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(cursor_line, self.grid.cursor.point.column.0, last_column.0);

        self.grid.cursor.point.column = last_column;
        self.grid.cursor.input_needs_wrap = false;
    }

    #[inline]
    fn move_backward(&mut self, cols: usize) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving backward: {cols}");
        let column = self.grid.cursor.point.column.saturating_sub(cols).max(self.left_limit());

        let cursor_line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(cursor_line, column, self.grid.cursor.point.column.0);

        self.grid.cursor.point.column = Column(column);
        self.grid.cursor.input_needs_wrap = false;
    }

    #[inline]
    fn identify_terminal(&mut self, intermediate: Option<char>) {
        match intermediate {
            None => {
                trace!("Reporting primary device attributes");
                let text = if self.dec.level == 61 {
                    String::from("\x1b[?1;2c")
                } else if self.dec.level >= 62 {
                    let sixel = if self
                        .graphics_events
                        .as_ref()
                        .is_some_and(|e| e.sixel_enabled())
                    {
                        ";4"
                    } else {
                        ""
                    };
                    let rect = if self.dec.level >= 64 { ";28" } else { "" };
                    format!("\x1b[?{}{};6;22{}c", self.dec.level, sixel, rect)
                } else if self
                    .graphics_events
                    .as_ref()
                    .is_some_and(|e| e.sixel_enabled())
                {
                    String::from("\x1b[?62;4c")
                } else {
                    String::from("\x1b[?6c")
                };
                self.send_dec_reply(text);
            },
            Some('>') => {
                trace!("Reporting secondary device attributes");
                let version = version_number(DA2_COMPAT_VERSION);
                let text = format!("\x1b[>0;{version};1c");
                self.send_dec_reply(text);
            },
            // A terminal unit ID must not expose the host's device identity.
            Some('=') => self.send_dec_reply("\x1bP!|00000000\x1b\\".into()),
            _ => debug!("Unsupported device attributes intermediate"),
        }
    }

    fn set_modify_other_keys(&mut self, mode: ansi::ModifyOtherKeys) {
        use ansi::ModifyOtherKeys::*;
        self.mode
            .set(TermMode::MODIFY_OTHER_KEYS, mode == EnableExceptWellDefined);
        self.mode
            .set(TermMode::MODIFY_OTHER_KEYS_ALL, mode == EnableAll);
        self.mode.set(
            TermMode::MODIFY_OTHER_KEYS_UNMODIFIED,
            mode == IncludeUnmodified,
        );
        self.mode.remove(TermMode::OTHER_KEYS_MASK);
    }

    fn set_other_keys_mask(&mut self, mask: u8) {
        self.mode.remove(TermMode::OTHER_KEYS_MASK);
        self.mode.insert(TermMode::from_bits_retain(
            u64::from(mask) << TermMode::OTHER_KEYS_MASK.bits().trailing_zeros(),
        ));
    }

    fn set_other_keys_format(&mut self, csi_u: bool) {
        self.mode.set(TermMode::FORMAT_OTHER_KEYS_CSI_U, csi_u);
    }

    fn report_other_keys_format(&mut self) {
        let format = u8::from(self.mode.contains(TermMode::FORMAT_OTHER_KEYS_CSI_U));
        self.send_dec_reply(format!("\x1b[>4;{format}f"));
    }

    fn report_modify_other_keys(&mut self) {
        let level = self.modify_other_keys_level();
        let mask = self.mode.other_keys_mask();
        self.send_dec_reply(if mask == 0 {
            format!("\x1b[>4;{level}m")
        } else {
            format!("\x1b[>4:{mask};{level}m")
        });
    }

    #[inline]
    fn report_keyboard_mode(&mut self) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Reporting active keyboard mode");
        let current_mode = self
            .keyboard_mode_stack
            .last()
            .unwrap_or(&KeyboardModes::NO_MODE)
            .bits();
        let text = format!("\x1b[?{current_mode}u");
        self.send_dec_reply(text);
    }

    #[inline]
    fn push_keyboard_mode(&mut self, mode: KeyboardModes) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Pushing `{mode:?}` keyboard mode into the stack");

        if self.keyboard_mode_stack.len() >= KEYBOARD_MODE_STACK_MAX_DEPTH {
            let removed = self.keyboard_mode_stack.remove(0);
            trace!(
                "Removing '{removed:?}' from bottom of keyboard mode stack that exceeds its \
                 maximum depth"
            );
        }

        self.keyboard_mode_stack.push(mode);
        self.refresh_keyboard_mode();
    }

    #[inline]
    fn pop_keyboard_modes(&mut self, to_pop: u16) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Attempting to pop {to_pop} keyboard modes from the stack");
        let new_len = self
            .keyboard_mode_stack
            .len()
            .saturating_sub(to_pop as usize);
        self.keyboard_mode_stack.truncate(new_len);

        self.refresh_keyboard_mode();
    }

    #[inline]
    fn set_keyboard_mode(&mut self, mode: KeyboardModes, apply: KeyboardModesApplyBehavior) {
        if !self.config.kitty_keyboard {
            return;
        }

        let current = self.keyboard_mode_stack.last().copied().unwrap_or_default();
        let next = match apply {
            KeyboardModesApplyBehavior::Replace => mode,
            KeyboardModesApplyBehavior::Union => current.union(mode),
            KeyboardModesApplyBehavior::Difference => current.difference(mode),
        };
        if let Some(top) = self.keyboard_mode_stack.last_mut() {
            *top = next;
        } else if !next.is_empty() {
            self.keyboard_mode_stack.push(next);
        }
        self.refresh_keyboard_mode();
    }

    #[inline]
    fn device_status(&mut self, arg: usize) {
        trace!("Reporting device status: {arg}");
        match arg {
            5 => {
                let text = String::from("\x1b[0n");
                self.send_dec_reply(text);
            },
            6 => self.report_position(false),
            _ => debug!("unknown device status query: {arg}"),
        };
    }

    #[inline]
    fn private_device_status(&mut self, arg: usize) {
        let status = match arg {
            6 => return self.report_position(true),
            15 => 13, // No printer.
            25 => if self.udk_locked() { 21 } else { 20 },
            26 => return self.send_dec_reply("\x1b[?27;1;0;0n".into()),
            53 | 55 => 53, // No DEC locator.
            56 => return self.send_dec_reply("\x1b[?57;0n".into()),
            62 => return self.send_dec_reply("\x1b[0*{".into()),
            75 => 70,
            85 => 83,
            996 => return self.event_proxy.send_event(Event::ColorSchemeRequest),
            _ => return,
        };
        self.send_dec_reply(format!("\x1b[?{status}n"));
    }

    fn report_macro_checksum(&mut self, request: u16) {
        // DECMSR reports zero macro storage. DECCKSR identifies the same
        // empty store, never the contents of the terminal or host memory.
        self.send_dec_reply(format!("\x1bP{request}!~0000\x1b\\"));
    }

    fn report_version(&mut self) {
        let version = self.config.program_version.filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic()));
        let text = match version {
            Some(v) => format!("\x1bP>|OxideTerm({v})\x1b\\"),
            None => "\x1bP>|OxideTerm Engine\x1b\\".to_owned(),
        };
        self.send_dec_reply(text);
    }

    fn request_status_string(&mut self, selector: &[u8]) {
        self.send_dec_reply(self.status_string(selector));
    }

    fn request_termcap(&mut self, names: &[u8]) {
        self.send_dec_reply(self.termcap_reply(names, false));
    }

    fn request_resources(&mut self, names: &[u8]) {
        self.send_dec_reply(self.termcap_reply(names, true));
    }

    #[inline]
    fn move_down_and_cr(&mut self, lines: usize) {
        trace!("Moving down and cr: {lines}");

        self.move_vertical(lines as i32, true)
    }

    #[inline]
    fn move_up_and_cr(&mut self, lines: usize) {
        trace!("Moving up and cr: {lines}");

        self.move_vertical(-(lines as i32), true)
    }

    /// Insert tab at cursor position.
    #[inline]
    fn put_tab(&mut self, mut count: u16) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        // A tab after the last column is the same as a linebreak.
        if self.grid.cursor.input_needs_wrap {
            self.wrapline();
            return;
        }

        let limit = self.write_limit();
        while self.grid.cursor.point.column < limit && count != 0 {
            count -= 1;

            let c = self.grid.cursor.charsets[self.active_charset].map('\t');
            let cell = self.grid.cursor_cell();
            if cell.c == ' ' {
                cell.c = c;
            }

            loop {
                if (self.grid.cursor.point.column + 1) == limit {
                    break;
                }

                self.grid.cursor.point.column += 1;

                if self.tabs[self.grid.cursor.point.column] {
                    break;
                }
            }
        }
    }

    /// Backspace.
    #[inline]
    fn backspace(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Backspace");
        if self.grid.cursor.point.column.0 == self.left_limit()
            && self
                .mode
                .contains(TermMode::REVERSE_WRAP | TermMode::LINE_WRAP)
            && self.grid.cursor.point.line > self.scroll_region.start
        {
            let line = self.grid.cursor.point.line - 1;
            self.position_cursor(line, self.horizontal.end - 1);
            return;
        }

        if self.grid.cursor.point.column > Column(self.left_limit()) {
            let line = self.grid.cursor.point.line.0 as usize;
            let column = self.grid.cursor.point.column.0;
            self.grid.cursor.point.column -= 1;
            self.grid.cursor.input_needs_wrap = false;
            self.damage.damage_line(line, column - 1, column);
        }
    }

    /// Carriage return.
    #[inline]
    fn carriage_return(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Carriage return");
        let new_col = self.left_limit();
        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, new_col, self.grid.cursor.point.column.0);
        self.grid.cursor.point.column = Column(new_col);
        self.grid.cursor.input_needs_wrap = false;
    }

    /// Linefeed.
    #[inline]
    fn linefeed(&mut self) {
        if self.dec.writing_status { return; }
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Linefeed");
        let next = self.grid.cursor.point.line + 1;
        if next == self.scroll_region.end {
            if self.horizontal.contains(&self.grid.cursor.point.column.0) { self.scroll_up(1); }
        } else if next < self.page_lines() {
            self.damage_cursor();
            self.grid.cursor.point.line += 1;
            if self.dec.line_modes {
                self.grid.cursor.point.column.0 =
                    self.grid.cursor.point.column.0.min(self.write_limit() - 1);
            }
            self.damage_cursor();
        }
    }

    /// Set current position as a tabstop.
    #[inline]
    fn bell(&mut self) {
        trace!("Bell");
        self.event_proxy.send_event(Event::Bell);
    }

    #[inline]
    fn substitute(&mut self) {
        self.input(char::REPLACEMENT_CHARACTER);
    }

    /// Run LF/NL.
    ///
    /// LF/NL mode has some interesting history. According to ECMA-48 4th
    /// edition, in LINE FEED mode,
    ///
    /// > The execution of the formatter functions LINE FEED (LF), FORM FEED
    /// > (FF), LINE TABULATION (VT) cause only movement of the active position in
    /// > the direction of the line progression.
    ///
    /// In NEW LINE mode,
    ///
    /// > The execution of the formatter functions LINE FEED (LF), FORM FEED
    /// > (FF), LINE TABULATION (VT) cause movement to the line home position on
    /// > the following line, the following form, etc. In the case of LF this is
    /// > referred to as the New Line (NL) option.
    ///
    /// Additionally, ECMA-48 4th edition says that this option is deprecated.
    /// ECMA-48 5th edition only mentions this option (without explanation)
    /// saying that it's been removed.
    ///
    /// As an emulator, we need to support it since applications may still rely
    /// on it.
    #[inline]
    fn newline(&mut self) {
        self.linefeed();

        if self.mode.contains(TermMode::LINE_FEED_NEW_LINE) {
            self.carriage_return();
        }
    }

    #[inline]
    fn set_horizontal_tabstop(&mut self) {
        trace!("Setting horizontal tabstop");
        self.tabs[self.grid.cursor.point.column] = true;
    }

    #[inline]
    fn scroll_up(&mut self, lines: usize) {
        self.flush_pending_grapheme_prepend();
        if self.dec.writing_status { return; }
        let origin = self.scroll_region.start;
        self.scroll_up_relative(origin, lines);
    }

    #[inline]
    fn scroll_down(&mut self, lines: usize) {
        self.flush_pending_grapheme_prepend();
        if self.dec.writing_status { return; }
        let origin = self.scroll_region.start;
        self.scroll_down_relative(origin, lines);
    }

    #[inline]
    fn insert_blank_lines(&mut self, lines: usize) {
        self.flush_pending_grapheme_prepend();
        trace!("Inserting blank {lines} lines");

        let origin = self.grid.cursor.point.line;
        if self.scroll_region.contains(&origin) && self.horizontal.contains(&self.grid.cursor.point.column.0) {
            self.scroll_down_relative(origin, lines);
        }
    }

    #[inline]
    fn delete_lines(&mut self, lines: usize) {
        self.flush_pending_grapheme_prepend();
        let origin = self.grid.cursor.point.line;
        let lines = cmp::min(self.screen_lines() - origin.0 as usize, lines);

        trace!("Deleting {lines} lines");

        if lines > 0 && self.scroll_region.contains(&origin) && self.horizontal.contains(&self.grid.cursor.point.column.0) {
            self.scroll_up_relative(origin, lines);
        }
    }

    #[inline]
    fn erase_chars(&mut self, count: usize) {
        self.flush_pending_grapheme_prepend();
        if self.has_sizing() {
            let p = self.grid.cursor.point;
            self.erase_sized(
                p.line,
                p.column.0,
                p.column.0.saturating_add(count).min(self.write_limit()),
            );
        }
        self.clear_grapheme_state();
        let cursor = &self.grid.cursor;

        trace!("Erasing chars: count={}, col={}", count, cursor.point.column);

        let start = cursor.point.column;
        let end = cmp::min(start + count, Column(self.write_limit()));

        let line = cursor.point.line;
        let (left, right) = self.wide_bounds(line, start.0, end.0);
        self.erase_sixel(line.0, line.0 + 1, left, right);
        self.damage.damage_line(line.0 as usize, left, right);
        self.grid.erase_cells(line, left..right);
    }

    #[inline]
    fn delete_chars(&mut self, count: usize) {
        self.flush_pending_grapheme_prepend();
        if self.has_sizing() {
            self.edit_sizing(count, false);
        }
        self.clear_grapheme_state();
        let columns = self.write_limit();
        let cursor = &self.grid.cursor;
        let bg = cursor.template.bg;

        // Ensure deleting within terminal bounds.
        let count = cmp::min(count, columns - cursor.point.column.0);

        let start = cursor.point.column.0;
        let line = cursor.point.line;
        if count == 0 { return; }
        self.split_wide_at(line, start);
        self.split_wide_at(line, start + count);
        self.split_wide_at(line, columns);
        self.shift_sixel_columns(line.0, start, count, false);
        self.damage.damage_line(line.0 as usize, 0, self.columns() - 1);
        self.grid[line].shift_range(start..columns, count, false, bg.into());
    }

    #[inline]
    fn move_backward_tabs(&mut self, count: u16) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving backward {count} tabs");

        let old_col = self.grid.cursor.point.column.0;
        for _ in 0..count {
            let mut col = self.grid.cursor.point.column;

            if col.0 == self.left_limit() {
                break;
            }

            let limit = self.left_limit();
            for i in (limit..col.0).rev() {
                col = Column(i);
                if self.tabs[index::Column(i)] {
                    col = index::Column(i);
                    break;
                }
            }
            self.grid.cursor.point.column = col;
        }

        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, self.grid.cursor.point.column.0, old_col);
    }

    #[inline]
    fn move_forward_tabs(&mut self, count: u16) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving forward {count} tabs");

        let num_cols = self.write_limit();
        let old_col = self.grid.cursor.point.column.0;
        for _ in 0..count {
            let mut col = self.grid.cursor.point.column;

            if col == num_cols - 1 {
                break;
            }

            for i in col.0 + 1..num_cols {
                col = index::Column(i);
                if self.tabs[col] {
                    break;
                }
            }

            self.grid.cursor.point.column = col;
        }

        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, old_col, self.grid.cursor.point.column.0);
    }

    #[inline]
    fn save_cursor_position(&mut self) {
        trace!("Saving cursor position");
        self.save_cursor_modes();
        self.grid.saved_cursor = self.grid.cursor.clone();
    }

    #[inline]
    fn restore_cursor_position(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Restoring cursor position");

        self.damage_cursor();
        self.grid.cursor = self.grid.saved_cursor.clone();
        self.grid.cursor.point.line = if self.dec.writing_status { self.bottommost_line() }
            else { self.grid.cursor.point.line.min(Line(self.page_lines() as i32 - 1)) };
        self.restore_cursor_modes();
        if self.dec.line_modes {
            self.grid.cursor.point.column.0 =
                self.grid.cursor.point.column.0.min(self.write_limit() - 1);
        }
        self.damage_cursor();
    }

    #[inline]
    fn clear_line(&mut self, mode: ansi::LineClearMode) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Clearing line: {mode:?}");

        let cursor = &self.grid.cursor;
        let point = cursor.point;

        let (left, right) = match mode {
            ansi::LineClearMode::Right if cursor.input_needs_wrap => return,
            ansi::LineClearMode::Right => (point.column, Column(self.columns())),
            ansi::LineClearMode::Left => (Column(0), point.column + 1),
            ansi::LineClearMode::All => (Column(0), Column(self.columns())),
        };

        if self.has_sizing() {
            self.erase_sized(point.line, left.0, right.0);
        }
        let (left, right) = self.wide_bounds(point.line, left.0, right.0);
        self.damage.damage_line(point.line.0 as usize, left, right - 1);
        self.erase_sixel(point.line.0, point.line.0 + 1, left, right);
        self.grid.erase_cells(point.line, left..right);

        let range = self.grid.cursor.point.line..=self.grid.cursor.point.line;
        self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
    }

    /// Set the indexed color value.
    #[inline]
    fn special_color_mode(&mut self, slot: u8, enabled: bool) {
        if slot >= 5 {
            return;
        }
        let old = self.colors.1;
        self.colors.1 = if enabled {
            old | (1 << slot)
        } else {
            old & !(1 << slot)
        };
        if self.colors.1 != old {
            self.mark_fully_damaged();
        }
    }

    fn kitty_colors(&mut self, fields: &[&[u8]], bell: bool) {
        self.apply_kitty_colors(fields, bell);
    }

    fn set_color(&mut self, index: usize, color: Rgb) {
        trace!("Setting color[{index}] = {color:?}");

        if self.colors[index] != Some(color) || self.colors.dynamic(index) {
            self.mark_fully_damaged();
        }
        self.colors.2 &= !color::dynamic_bit(index);
        self.colors[index] = Some(color);
    }

    /// Respond to a color query escape sequence.
    #[inline]
    fn dynamic_color_sequence(&mut self, prefix: String, index: usize, terminator: &str) {
        trace!("Requested write of escape sequence for color code {prefix}: color[{index}]");

        let terminator = terminator.to_owned();
        // The transport may drain replies after a later palette reset.
        let requested = self.colors[index];
        self.event_proxy.send_event(Event::ColorRequest(
            index,
            Arc::new(move |color| {
                let color = requested.unwrap_or(color);
                format!(
                    "\x1b]{};rgb:{1:02x}{1:02x}/{2:02x}{2:02x}/{3:02x}{3:02x}{4}",
                    prefix, color.r, color.g, color.b, terminator
                )
            }),
        ));
    }

    /// Reset the indexed color to original value.
    #[inline]
    fn reset_color(&mut self, index: usize) {
        trace!("Resetting color[{index}]");

        if self.colors[index].is_some() || self.colors.dynamic(index) {
            self.mark_fully_damaged();
        }
        self.colors.2 &= !color::dynamic_bit(index);
        self.colors[index] = None;
    }

    /// Store data into clipboard.
    #[inline]
    fn clipboard_store(&mut self, clipboard: u8, base64: &[u8]) {
        if !matches!(self.config.osc52, Osc52::OnlyCopy | Osc52::CopyPaste) {
            debug!("Denied osc52 store");
            return;
        }

        let clipboard_type = match clipboard {
            b'c' => ClipboardType::Clipboard,
            b'p' | b's' => ClipboardType::Selection,
            _ => return,
        };

        if let Ok(bytes) = Base64.decode(base64) {
            if let Ok(text) = String::from_utf8(bytes) {
                self.event_proxy.send_event(Event::ClipboardStore(clipboard_type, text));
            }
        }
    }

    /// Load data from clipboard.
    #[inline]
    fn clipboard_load(&mut self, clipboard: u8, terminator: &str) {
        if !matches!(self.config.osc52, Osc52::OnlyPaste | Osc52::CopyPaste) {
            debug!("Denied osc52 load");
            return;
        }

        let clipboard_type = match clipboard {
            b'c' => ClipboardType::Clipboard,
            b'p' | b's' => ClipboardType::Selection,
            _ => return,
        };

        let terminator = terminator.to_owned();

        self.event_proxy.send_event(Event::ClipboardLoad(
            clipboard_type,
            Arc::new(move |text| {
                let base64 = Base64.encode(text);
                format!("\x1b]52;{};{}{}", clipboard as char, base64, terminator)
            }),
        ));
    }

    #[inline]
    fn clear_screen(&mut self, mode: ansi::ClearMode) {
        self.flush_pending_grapheme_prepend();
        if self.dec.status != 0 && !matches!(mode, ansi::ClearMode::Saved) {
            self.clear_page(mode);
            return;
        }
        if self.has_sizing() {
            let p = self.grid.cursor.point;
            match mode {
                ansi::ClearMode::Above => {
                    self.erase_sized(p.line, 0, p.column.0 + 1);
                    if p.line.0 > 0 { self.erase_sized(p.line - 1, 0, self.columns()); }
                }
                ansi::ClearMode::Below => {
                    self.erase_sized(p.line, p.column.0, self.columns());
                    if p.line < self.bottommost_line() { self.erase_sized(p.line + 1, 0, self.columns()); }
                }
                ansi::ClearMode::All => {
                    self.sized_bottom[usize::from(self.mode.contains(TermMode::ALT_SCREEN))] = 0
                }
                _ => (),
            }
        }
        self.clear_grapheme_state();
        trace!("Clearing screen: {mode:?}");
        // A saved-lines command invalidates shell coordinates even on an empty grid.
        if matches!(mode, ansi::ClearMode::Saved) {
            self.saved_history_clears = self.saved_history_clears.wrapping_add(1);
        }
        if matches!(mode, ansi::ClearMode::All | ansi::ClearMode::Saved) {
            self.record_graphics_change(graphics::GraphicsGridChange::Clear { alternate: self.mode.contains(TermMode::ALT_SCREEN), history: matches!(mode, ansi::ClearMode::Saved) });
        }
        let screen_lines = self.screen_lines();

        match mode {
            ansi::ClearMode::Above => {
                let cursor = self.grid.cursor.point;
                self.erase_sixel(0, cursor.line.0, 0, self.columns());
                let (_, end) = self.wide_bounds(cursor.line, 0, cursor.column.0 + 1);
                self.erase_sixel(cursor.line.0, cursor.line.0 + 1, 0, end);

                // If clearing more than one line.
                if cursor.line > 0 {
                    // Fully clear all lines before the current line.
                    self.grid.reset_region(..cursor.line);
                }

                // Clear up to the current column in the current line.
                self.grid.erase_cells(cursor.line, 0..end);

                let range = Line(0)..=cursor.line;
                self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
            },
            ansi::ClearMode::Below => {
                let cursor = self.grid.cursor.point;
                let columns = self.columns();
                let (start, _) = self.wide_bounds(cursor.line, cursor.column.0, columns);
                self.erase_sixel(cursor.line.0, cursor.line.0 + 1, start, columns);
                self.erase_sixel(cursor.line.0 + 1, screen_lines as i32, 0, columns);
                self.grid.erase_cells(cursor.line, start..columns);

                if (cursor.line.0 as usize) < screen_lines - 1 {
                    self.grid.reset_region((cursor.line + 1)..);
                }

                let range = cursor.line..Line(screen_lines as i32);
                self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
            },
            ansi::ClearMode::All => {
                if self.mode.contains(TermMode::ALT_SCREEN) {
                    self.grid.reset_region(..);
                } else {
                    let old_offset = self.grid.display_offset();

                    let scrolled = self.grid.clear_viewport();
                    if scrolled > 0 {
                        self.record_graphics_change(graphics::GraphicsGridChange::Scroll { alternate: false, start: 0, end: screen_lines as i32, delta: -(scrolled as i32), topmost: self.grid.topmost_line().0, history: true });
                    }

                    // Compute number of lines scrolled by clearing the viewport.
                    let lines = self.grid.display_offset().saturating_sub(old_offset);

                    self.vi_mode_cursor.point.line =
                        (self.vi_mode_cursor.point.line - lines).grid_clamp(self, Boundary::Grid);
                }

                self.selection = None;
            },
            ansi::ClearMode::Saved if self.history_size() > 0 => {
                self.grid.clear_history();

                self.vi_mode_cursor.point.line =
                    self.vi_mode_cursor.point.line.grid_clamp(self, Boundary::Cursor);

                self.selection = self.selection.take().filter(|s| !s.intersects_range(..Line(0)));
            },
            // We have no history to clear.
            ansi::ClearMode::Saved => (),
        }

        if self.dec.line_modes {
            self.refresh_line_modes();
        }
        self.mark_fully_damaged();
    }

    #[inline]
    fn clear_tabs(&mut self, mode: ansi::TabulationClearMode) {
        trace!("Clearing tabs: {mode:?}");
        match mode {
            ansi::TabulationClearMode::Current => {
                self.tabs[self.grid.cursor.point.column] = false;
            },
            ansi::TabulationClearMode::All => {
                self.tabs.clear_all();
            },
        }
    }

    fn set_tabs(&mut self, interval: u16) {
        if interval != 0 {
            for (col, stop) in self.tabs.tabs.iter_mut().enumerate() {
                *stop = col % usize::from(interval) == 0;
            }
        }
    }

    fn save_or_set_margins(&mut self, left: usize, right: Option<usize>) {
        if !self.mode.contains(TermMode::LR_MARGIN) {
            if left == 0 && right.is_none() { self.save_cursor_position(); }
            return;
        }
        let left = left.max(1);
        let right = right.filter(|r| *r != 0).unwrap_or(self.columns()).min(self.columns());
        if left < right {
            self.horizontal = left - 1..right;
            self.goto(0, 0);
        }
    }

    fn soft_reset(&mut self) {
        self.address_status(false);
        self.dec.national = false;
        self.dec.gr = None;
        self.dec.shift = None;
        self.dec.rectangular = false;
        self.mode
            .remove(TermMode::VT52 | TermMode::REVERSE_WRAP | TermMode::BACKARROW);
        // DECSTR does not erase cells, scrollback, titles or tab stops.
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        self.horizontal = 0..self.columns();
        self.scroll_region = Line(0)..Line(self.page_lines() as i32);
        self.mode.remove(TermMode::INSERT | TermMode::ORIGIN | TermMode::LR_MARGIN |
            TermMode::APP_CURSOR | TermMode::APP_KEYPAD | TermMode::LINE_FEED_NEW_LINE);
        self.mode.insert(TermMode::SHOW_CURSOR | TermMode::LINE_WRAP);
        self.active_charset = CharsetIndex::G0;
        self.grid.cursor.charsets = Default::default();
        self.grid.cursor.template = Cell::default();
        self.grid.cursor.input_needs_wrap = false;
        self.grid.saved_cursor = Default::default();
        self.saved_modes[usize::from(self.mode.contains(TermMode::ALT_SCREEN))] = None;
        self.set_cursor_style(None);
        self.damage_cursor();
    }

    /// Reset all important fields in the term struct.
    #[inline]
    fn reset_state(&mut self) {
        self.clear_grapheme_state();
        self.restore_first_page();
        self.dec = dec::State::default();
        self.sized_bottom = [0; 2];
        self.mime = None;
        if let Some(signals) = self.signals.get() {
            signals.reset(&self.event_proxy, false);
        }
        self.pending_notifications.clear();
        self.mouse_shapes = Default::default();
        self.record_graphics_change(graphics::GraphicsGridChange::Reset);
        if self.mode.contains(TermMode::ALT_SCREEN) {
            mem::swap(&mut self.grid, &mut self.inactive_grid);
        }
        self.active_charset = Default::default();
        self.saved_modes = [None; 2];
        self.cursor_style = None;
        self.grid.reset();
        self.inactive_grid.reset();
        self.horizontal = 0..self.columns();
        self.scroll_region = Line(0)..Line(self.screen_lines() as i32);
        self.tabs = TabStops::new(self.columns());
        self.title_stack = Vec::new();
        self.title = None;
        self.selection = None;
        self.vi_mode_cursor = Default::default();
        self.keyboard_mode_stack = Default::default();
        self.inactive_keyboard_mode_stack = Default::default();

        // Preserve vi mode across resets.
        self.mode &= TermMode::VI;
        self.mode.insert(TermMode::default());
        self.apply_unicode_width_policy(self.config.unicode_width_policy);

        self.event_proxy.send_event(Event::CursorBlinkingChange);
        self.mark_fully_damaged();
    }

    #[inline]
    fn reverse_index(&mut self) {
        if self.dec.writing_status { return; }
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Reversing index");
        // If cursor is at the top.
        if self.grid.cursor.point.line == self.scroll_region.start {
            if self.horizontal.contains(&self.grid.cursor.point.column.0) { self.scroll_down(1); }
        } else {
            self.damage_cursor();
            self.grid.cursor.point.line = cmp::max(self.grid.cursor.point.line - 1, Line(0));
            if self.dec.line_modes {
                self.grid.cursor.point.column.0 =
                    self.grid.cursor.point.column.0.min(self.write_limit() - 1);
            }
            self.damage_cursor();
        }
    }

    #[inline]
    fn request_notification(&mut self, id: &[u8], mut when: crate::event::NotificationWhen, done: bool, content: bool) {
        let pending = &mut self.pending_notifications;
        if let Some(index) = pending.iter().position(|(key, _)| key.as_slice() == id) {
            when = when.max(pending[index].1);
            if !done {
                pending[index].1 = when;
                return;
            }
            pending.remove(index);
        } else if !content {
            return;
        } else if !done {
            if pending.len() == 16 { pending.remove(0); }
            pending.push((zeroize::Zeroizing::new(id.to_vec()), when));
            return;
        }
        // Limit the producer before queuing UI work. RIS must not reset this budget.
        if self.last_notification.is_some_and(|last| last.elapsed().as_secs() < 5) {
            return;
        }
        self.last_notification = Some(web_time::Instant::now());
        self.event_proxy.send_event(Event::Notification(when));
    }

    fn mime_clipboard(&mut self, fields: &[&[u8]]) {
        if self.config.osc52 == Osc52::CopyPaste {
            self.mime
                .get_or_insert_default()
                .receive(fields, &self.event_proxy);
        }
    }

    fn resume_program(&mut self, body: &[u8]) {
        if self.config.local_resume && body.len() <= 16384 && body != b"?" {
            self.event_proxy
                .send_event(Event::ProgramResume(Arc::new(zeroize::Zeroizing::new(
                    body.to_vec(),
                ))));
        }
    }

    fn sized_text(&mut self, metadata: &[u8], text: &str, accepted: &mut dyn FnMut(&str)) {
        self.write_sized(metadata, text, accepted);
    }

    fn program_activity(&mut self, fields: &[&[u8]]) {
        if matches!(fields[0], b"133" | b"633") {
            if fields.starts_with(&[b"133", b"L"])
                && !self.mode.contains(TermMode::ALT_SCREEN)
                && self.grid.cursor.point.column.0 != 0
            {
                self.carriage_return();
                self.linefeed();
            }
            // A shell observer consumes C/D after checking the producer. Raw
            // engine consumers reach this handler directly instead.
            match (fields[0], fields.get(1).copied()) {
                (_, Some(b"C")) => self.shell_command_started(),
                (_, Some(b"D")) => {
                    let code = fields.get(2)
                        .and_then(|v| std::str::from_utf8(v).ok()?.trim_ascii().parse().ok());
                    self.shell_command_finished(code);
                }
                (_, Some(b"A")) | (b"133", Some(b"N" | b"P"))
                    if !fields.iter().any(|field| matches!(*field, b"k=s" | b"k=r" | b"k=c")) =>
                {
                    if let Some(signals) = self.signals.get() {
                        signals.prompt(&self.event_proxy);
                    }
                }
                _ => (),
            }
            return;
        }
        crate::signals::update(&self.signals, &self.event_proxy, fields);
    }

    fn set_mouse_cursor_icon(&mut self, icon: crate::ansi::CursorIcon) {
        self.mouse_pointer(icon.name());
    }

    fn mouse_pointer(&mut self, value: &str) {
        fn supported(name: &str) -> Option<&'static str> {
            if name == "none" { return Some("none"); }
            let name = name.parse::<crate::ansi::CursorIcon>().ok()?.name();
            matches!(name, "default" | "text" | "pointer" | "crosshair" | "grab" | "grabbing"
                | "alias" | "copy" | "context-menu" | "not-allowed" | "no-drop" | "vertical-text"
                | "w-resize" | "e-resize" | "n-resize" | "s-resize" | "ew-resize" | "ns-resize"
                | "nesw-resize" | "nwse-resize" | "col-resize" | "row-resize").then_some(name)
        }
        if value.len() > 1024 { return; }
        let screen = usize::from(self.mode.contains(TermMode::ALT_SCREEN));
        let stack = &mut self.mouse_shapes[screen];
        if let Some(query) = value.strip_prefix('?') {
            let mut reply = String::from("\x1b]22;");
            for (index, name) in query.split(',').take(32).enumerate() {
                if index != 0 { reply.push(','); }
                reply.push_str(match name {
                    "__current__" => stack.last().copied().unwrap_or("0"),
                    "__default__" => "text",
                    "__grabbed__" => "default",
                    _ if supported(name).is_some() => "1",
                    _ => "0",
                });
            }
            reply.push_str("\x1b\\");
            self.send_dec_reply(reply);
        } else if value.starts_with('<') {
            stack.pop();
        } else if let Some(names) = value.strip_prefix('>') {
            for shape in names.split(',').filter_map(supported) {
                if stack.len() == 16 { stack.remove(0); }
                stack.push(shape);
            }
        } else {
            let name = value.strip_prefix('=').unwrap_or(value);
            if name.is_empty() { stack.clear(); }
            else if let Some(shape) = supported(name) {
                stack.pop();
                stack.push(shape);
            }
        }
    }

    fn set_hyperlink(&mut self, hyperlink: Option<Hyperlink>) {
        trace!("OSC hyperlink active: {}", hyperlink.is_some());
        self.grid.cursor.template.set_hyperlink(hyperlink.map(|e| e.into()));
    }

    /// Set a terminal attribute.
    #[inline]
    fn terminal_attribute(&mut self, attr: Attr) {
        self.grid.cursor.template.apply_attr(attr);
    }

    #[inline]
    fn set_private_mode(&mut self, mode: PrivateMode) {
        if self.set_dec_mode(mode.raw(), true) {
            return;
        }
        let mode = match mode {
            PrivateMode::Named(mode) => mode,
            PrivateMode::Unknown(mode) => {
                if self.graphics_events.as_ref().is_some_and(|e| e.set_sixel_mode(mode, true)) {
                    return;
                }
                debug!("Ignoring unknown mode {mode} in set_private_mode");
                return;
            },
        };

        trace!("Setting private mode: {mode:?}");
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.insert(TermMode::URGENCY_HINTS),
            NamedPrivateMode::NumericKeypad => self.set_keypad_application_mode(),
            NamedPrivateMode::LeftRightMargins => {
                if self.dec.line_modes {
                    for y in 0..self.screen_lines() {
                        self.grid[Line(y as i32)].set_rendition(0);
                    }
                    self.dec.line_modes = false;
                    self.mark_fully_damaged();
                }
                self.mode.insert(TermMode::LR_MARGIN);
            }
            NamedPrivateMode::SaveCursor => self.save_cursor_position(),
            NamedPrivateMode::AlternateScreen | NamedPrivateMode::AlternateScreenClear
            | NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if !self.mode.contains(TermMode::ALT_SCREEN) {
                    self.switch_screen(mode);
                }
            },
            NamedPrivateMode::ShowCursor => self.mode.insert(TermMode::SHOW_CURSOR),
            NamedPrivateMode::CursorKeys => self.mode.insert(TermMode::APP_CURSOR),
            // Mouse protocols are mutually exclusive.
            NamedPrivateMode::ReportMouseClicks => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_REPORT_CLICK);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportCellMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_DRAG);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportAllMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_MOTION);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportFocusInOut => self.mode.insert(TermMode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.insert(TermMode::BRACKETED_PASTE),
            NamedPrivateMode::ReportColorScheme => self.mode.insert(TermMode::REPORT_COLOR_SCHEME),
            NamedPrivateMode::Win32Input => self.mode.insert(TermMode::WIN32_INPUT),
            NamedPrivateMode::MimePaste => {
                if self.config.osc52 == Osc52::CopyPaste {
                    self.mode.insert(TermMode::MIME_PASTE);
                }
            }
            NamedPrivateMode::InBandResize => {
                self.mode.insert(TermMode::IN_BAND_RESIZE);
                self.report_geometry();
            }
            NamedPrivateMode::PixelMouse => {
                self.mode.remove(TermMode::SGR_MOUSE | TermMode::UTF8_MOUSE);
                self.mode.insert(TermMode::PIXEL_MOUSE);
            }
            // Mouse encodings are mutually exclusive.
            NamedPrivateMode::SgrMouse => {
                self.mode
                    .remove(TermMode::UTF8_MOUSE | TermMode::PIXEL_MOUSE);
                self.mode.insert(TermMode::SGR_MOUSE);
            },
            NamedPrivateMode::Utf8Mouse => {
                self.mode
                    .remove(TermMode::SGR_MOUSE | TermMode::PIXEL_MOUSE);
                self.mode.insert(TermMode::UTF8_MOUSE);
            },
            NamedPrivateMode::AlternateScroll => self.mode.insert(TermMode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.insert(TermMode::LINE_WRAP),
            NamedPrivateMode::Origin => {
                self.mode.insert(TermMode::ORIGIN);
                self.goto(0, 0);
            },
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                style.blinking = true;
                self.event_proxy.send_event(Event::CursorBlinkingChange);
            },
            NamedPrivateMode::SyncUpdate => (),
            NamedPrivateMode::GraphemeCluster => {
                if self.config.unicode_width_policy != UnicodeWidthPolicy::Codepoint {
                    self.mode.insert(TermMode::GRAPHEME_CLUSTER);
                }
            },
        }
    }

    #[inline]
    fn unset_private_mode(&mut self, mode: PrivateMode) {
        if self.set_dec_mode(mode.raw(), false) {
            return;
        }
        let mode = match mode {
            PrivateMode::Named(mode) => mode,
            PrivateMode::Unknown(mode) => {
                if self.graphics_events.as_ref().is_some_and(|e| e.set_sixel_mode(mode, false)) {
                    return;
                }
                debug!("Ignoring unknown mode {mode} in unset_private_mode");
                return;
            },
        };

        trace!("Unsetting private mode: {mode:?}");
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.remove(TermMode::URGENCY_HINTS),
            NamedPrivateMode::NumericKeypad => self.unset_keypad_application_mode(),
            NamedPrivateMode::LeftRightMargins => {
                self.mode.remove(TermMode::LR_MARGIN);
                self.horizontal = 0..self.columns();
                self.grid.cursor.input_needs_wrap = false;
            },
            NamedPrivateMode::SaveCursor => self.restore_cursor_position(),
            NamedPrivateMode::AlternateScreen | NamedPrivateMode::AlternateScreenClear
            | NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if self.mode.contains(TermMode::ALT_SCREEN) {
                    self.switch_screen(mode);
                }
            },
            NamedPrivateMode::ShowCursor => self.mode.remove(TermMode::SHOW_CURSOR),
            NamedPrivateMode::CursorKeys => self.mode.remove(TermMode::APP_CURSOR),
            NamedPrivateMode::ReportMouseClicks => {
                self.mode.remove(TermMode::MOUSE_REPORT_CLICK);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportCellMouseMotion => {
                self.mode.remove(TermMode::MOUSE_DRAG);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportAllMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MOTION);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportFocusInOut => self.mode.remove(TermMode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.remove(TermMode::BRACKETED_PASTE),
            NamedPrivateMode::ReportColorScheme => self.mode.remove(TermMode::REPORT_COLOR_SCHEME),
            NamedPrivateMode::Win32Input => self.mode.remove(TermMode::WIN32_INPUT),
            NamedPrivateMode::MimePaste => self.mode.remove(TermMode::MIME_PASTE),
            NamedPrivateMode::InBandResize => self.mode.remove(TermMode::IN_BAND_RESIZE),
            NamedPrivateMode::PixelMouse => self.mode.remove(TermMode::PIXEL_MOUSE),
            NamedPrivateMode::SgrMouse => self.mode.remove(TermMode::SGR_MOUSE),
            NamedPrivateMode::Utf8Mouse => self.mode.remove(TermMode::UTF8_MOUSE),
            NamedPrivateMode::AlternateScroll => self.mode.remove(TermMode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.remove(TermMode::LINE_WRAP),
            NamedPrivateMode::Origin => {
                self.mode.remove(TermMode::ORIGIN);
                self.goto(0, 0);
            },
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                style.blinking = false;
                self.event_proxy.send_event(Event::CursorBlinkingChange);
            },
            NamedPrivateMode::SyncUpdate => (),
            NamedPrivateMode::GraphemeCluster => {
                if self.config.unicode_width_policy != UnicodeWidthPolicy::Grapheme {
                    self.flush_pending_grapheme_prepend();
                    self.mode.remove(TermMode::GRAPHEME_CLUSTER);
                    self.clear_grapheme_state();
                }
            },
        }
    }

    #[inline]
    fn graphics_attribute(&mut self, item: u16, action: u16, value: [u16; 2]) {
        if let Some(response) = self
            .graphics_events
            .as_ref()
            .and_then(|e| e.sixel_attribute(item, action, value))
        {
            self.send_dec_reply(response);
        }
    }

    fn report_private_mode(&mut self, mode: PrivateMode) {
        trace!("Reporting private mode {mode:?}");
        let state = match mode {
            PrivateMode::Named(mode) => match mode {
                NamedPrivateMode::CursorKeys => self.mode.contains(TermMode::APP_CURSOR).into(),
                NamedPrivateMode::Origin => self.mode.contains(TermMode::ORIGIN).into(),
                NamedPrivateMode::LineWrap => self.mode.contains(TermMode::LINE_WRAP).into(),
                NamedPrivateMode::BlinkingCursor => {
                    let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                    style.blinking.into()
                },
                NamedPrivateMode::ShowCursor => self.mode.contains(TermMode::SHOW_CURSOR).into(),
                NamedPrivateMode::ReportMouseClicks => {
                    self.mode.contains(TermMode::MOUSE_REPORT_CLICK).into()
                },
                NamedPrivateMode::ReportCellMouseMotion => {
                    self.mode.contains(TermMode::MOUSE_DRAG).into()
                },
                NamedPrivateMode::ReportAllMouseMotion => {
                    self.mode.contains(TermMode::MOUSE_MOTION).into()
                },
                NamedPrivateMode::ReportFocusInOut => {
                    self.mode.contains(TermMode::FOCUS_IN_OUT).into()
                },
                NamedPrivateMode::Utf8Mouse => self.mode.contains(TermMode::UTF8_MOUSE).into(),
                NamedPrivateMode::SgrMouse => self.mode.contains(TermMode::SGR_MOUSE).into(),
                NamedPrivateMode::PixelMouse => self.mode.contains(TermMode::PIXEL_MOUSE).into(),
                NamedPrivateMode::MimePaste => {
                    if self.config.osc52 == Osc52::CopyPaste {
                        self.mode.contains(TermMode::MIME_PASTE).into()
                    } else {
                        ModeState::NotSupported
                    }
                }
                NamedPrivateMode::InBandResize => {
                    self.mode.contains(TermMode::IN_BAND_RESIZE).into()
                }
                NamedPrivateMode::AlternateScroll => {
                    self.mode.contains(TermMode::ALTERNATE_SCROLL).into()
                },
                NamedPrivateMode::UrgencyHints => {
                    self.mode.contains(TermMode::URGENCY_HINTS).into()
                },
                // 1048 is an action, not a persistent buffer-selection mode.
                NamedPrivateMode::SaveCursor => ModeState::Reset,
                NamedPrivateMode::NumericKeypad => self.mode.contains(TermMode::APP_KEYPAD).into(),
                NamedPrivateMode::LeftRightMargins => self.mode.contains(TermMode::LR_MARGIN).into(),
                NamedPrivateMode::AlternateScreen | NamedPrivateMode::AlternateScreenClear
                | NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                    self.mode.contains(TermMode::ALT_SCREEN).into()
                },
                NamedPrivateMode::BracketedPaste => {
                    self.mode.contains(TermMode::BRACKETED_PASTE).into()
                },
                NamedPrivateMode::SyncUpdate => ModeState::Reset,
                NamedPrivateMode::GraphemeCluster => match self.config.unicode_width_policy {
                    UnicodeWidthPolicy::Codepoint => ModeState::PermanentlyReset,
                    UnicodeWidthPolicy::Grapheme => ModeState::PermanentlySet,
                    UnicodeWidthPolicy::Auto => {
                        self.mode.contains(TermMode::GRAPHEME_CLUSTER).into()
                    },
                },
                NamedPrivateMode::ReportColorScheme => {
                    self.mode.contains(TermMode::REPORT_COLOR_SCHEME).into()
                },
                NamedPrivateMode::ColumnMode => ModeState::NotSupported,
                NamedPrivateMode::Win32Input => self.mode.contains(TermMode::WIN32_INPUT).into(),
            },
            PrivateMode::Unknown(mode) => self
                .dec_mode(mode)
                .or_else(|| {
                    self.graphics_events
                        .as_ref()
                        .and_then(|e| e.sixel_mode(mode))
                })
                .map(ModeState::from)
                .unwrap_or(ModeState::NotSupported),
        };

        self.send_dec_reply(format!(
            "\x1b[?{};{}$y",
            mode.raw(),
            state as u8,
        ));
    }

    #[inline]
    fn set_mode(&mut self, mode: ansi::Mode) {
        let mode = match mode {
            ansi::Mode::Named(mode) => mode,
            ansi::Mode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in set_mode");
                return;
            },
        };

        trace!("Setting public mode: {mode:?}");
        match mode {
            NamedMode::Insert => {
                self.flush_pending_grapheme_prepend();
                self.clear_grapheme_state();
                self.mode.insert(TermMode::INSERT);
            },
            NamedMode::LineFeedNewLine => self.mode.insert(TermMode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn unset_mode(&mut self, mode: ansi::Mode) {
        let mode = match mode {
            ansi::Mode::Named(mode) => mode,
            ansi::Mode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in unset_mode");
                return;
            },
        };

        trace!("Setting public mode: {mode:?}");
        match mode {
            NamedMode::Insert => {
                self.flush_pending_grapheme_prepend();
                self.clear_grapheme_state();
                self.mode.remove(TermMode::INSERT);
                self.mark_fully_damaged();
            },
            NamedMode::LineFeedNewLine => self.mode.remove(TermMode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn report_mode(&mut self, mode: ansi::Mode) {
        trace!("Reporting mode {mode:?}");
        let state = match mode {
            ansi::Mode::Named(mode) => match mode {
                NamedMode::Insert => self.mode.contains(TermMode::INSERT).into(),
                NamedMode::LineFeedNewLine => {
                    self.mode.contains(TermMode::LINE_FEED_NEW_LINE).into()
                },
            },
            ansi::Mode::Unknown(_) => ModeState::NotSupported,
        };

        self.send_dec_reply(format!(
            "\x1b[{};{}$y",
            mode.raw(),
            state as u8,
        ));
    }

    #[inline]
    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        if self.dec.writing_status { return; }
        let page_lines = self.page_lines();
        let bottom = bottom.unwrap_or(page_lines);

        // Validate before clipping: a region starting on the last row can
        // legitimately shrink to one row, but must never become empty.
        if top == 0 || top > page_lines || top >= bottom {
            debug!("Invalid scrolling region: ({top};{bottom})");
            return;
        }

        // Bottom should be included in the range, but range end is not
        // usually included. One option would be to use an inclusive
        // range, but instead we just let the open range end be 1
        // higher.
        let start = Line(top as i32 - 1);
        let end = Line(bottom.min(page_lines) as i32);

        trace!("Setting scrolling region: ({start};{end})");

        self.scroll_region = start..end;
        self.goto(0, 0);
    }

    #[inline]
    fn set_keypad_application_mode(&mut self) {
        trace!("Setting keypad application mode");
        self.mode.insert(TermMode::APP_KEYPAD);
    }

    #[inline]
    fn unset_keypad_application_mode(&mut self) {
        trace!("Unsetting keypad application mode");
        self.mode.remove(TermMode::APP_KEYPAD);
    }

    #[inline]
    fn configure_charset(&mut self, index: CharsetIndex, charset: StandardCharset) {
        trace!("Configuring charset {index:?} as {charset:?}");
        self.grid.cursor.charsets[index] = charset;
    }

    #[inline]
    fn set_active_charset(&mut self, index: CharsetIndex) {
        trace!("Setting active charset {index:?}");
        self.active_charset = index;
    }

    #[inline]
    fn set_cursor_style(&mut self, style: Option<CursorStyle>) {
        trace!("Setting cursor style {style:?}");
        self.cursor_style = style;

        // Notify UI about blinking changes.
        self.event_proxy.send_event(Event::CursorBlinkingChange);
    }

    #[inline]
    fn set_cursor_shape(&mut self, shape: CursorShape) {
        trace!("Setting cursor shape {shape:?}");

        let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
        style.shape = shape;
    }

    #[inline]
    fn set_title(&mut self, title: Option<String>) {
        trace!("OSC title updated");

        self.title.clone_from(&title);

        let title_event = match title {
            Some(title) => Event::Title(title),
            None => Event::ResetTitle,
        };

        self.event_proxy.send_event(title_event);
    }

    #[inline]
    fn push_title(&mut self) {

        if self.title_stack.len() >= TITLE_STACK_MAX_DEPTH {
            self.title_stack.remove(0);
        }

        self.title_stack.push(self.title.clone());
    }

    #[inline]
    fn pop_title(&mut self) {
        trace!("Attempting to pop title from stack...");

        if let Some(popped) = self.title_stack.pop() {
            self.set_title(popped);
        }
    }

    #[inline]
    fn cell_size_pixels(&mut self) {
        let (width, height) = self.cell_pixels;
        self.send_dec_reply(format!("\x1b[6;{height};{width}t"));
    }

    fn report_iterm_cell(&mut self, terminator: &str) {
        let (width, height) = self.cell_pixels;
        self.send_dec_reply(format!("\x1b]1337;ReportCellSize={height};{width}{terminator}"));
    }

    fn text_area_size_pixels(&mut self) {
        if let Some((width,height))=self.area_pixels{
            self.send_dec_reply(format!("\x1b[4;{height};{width}t"));
            return;
        }
        if self.dec.c1 {
            let (cw, ch) = self.cell_pixels;
            let height = self.screen_lines() * usize::from(ch);
            let width = self.columns() * usize::from(cw);
            self.send_dec_reply(format!("\x1b[4;{height};{width}t"));
            return;
        }
        self.event_proxy.send_event(Event::TextAreaSizeRequest(Arc::new(move |window_size| {
            let height = u32::from(window_size.num_lines) * u32::from(window_size.cell_height);
            let width = u32::from(window_size.num_cols) * u32::from(window_size.cell_width);
            format!("\x1b[4;{height};{width}t")
        })));
    }

    #[inline]
    fn text_area_size_chars(&mut self) {
        let text = format!("\x1b[8;{};{}t", self.screen_lines(), self.columns());
        self.send_dec_reply(text);
    }
}
