// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

use super::{
    Attr, CharsetIndex, ClearMode, CursorIcon, CursorShape, CursorStyle, Hyperlink, KeyboardModes,
    KeyboardModesApplyBehavior, LineClearMode, Mode, ModifyOtherKeys, PrivateMode, Rgb,
    ScpCharPath, ScpUpdateMode, StandardCharset, TabulationClearMode,
};

/// Screen operations emitted by the ANSI interpreter. A handler can ignore
/// unsupported controls without changing how the byte stream is consumed.
pub trait Handler {
    fn vt52(&self) -> bool {
        false
    }
    fn legacy_encoding(&self) -> bool { false }
    fn national_encoding(&self) -> bool { false }
    fn download(&mut self, _kind: char, _params: &[u16], _data: &[u8]) {}
    fn c1_controls(&self) -> bool {
        false
    }
    fn vt52_address(&mut self, _row: u8, _col: u8) {}
    fn dec_escape(&mut self, _intermediates: &[u8], _byte: u8) {}
    fn dec_control(&mut self, _params: &[u16], _intermediates: &[u8], _action: char) {}
    /// Do not reinterpret opaque APC bytes as terminal text or Kitty images.
    fn apc(&mut self, _event: crate::parser::Apc<'_>) {}

    /// Commit only complete styled records and return the last glyph for REP.
    fn input_sgr_lines(&mut self, _lines: &mut crate::parser::SgrLines<'_>) -> Option<char> {
        None
    }

    /// Handlers without a separate styled batch consumer retain scalar dispatch.
    fn input_observed_sgr_lines(
        &mut self, lines: &mut crate::parser::SgrLines<'_>, _observer: &mut dyn crate::stream::TextObserver,
    ) -> Option<char> {
        self.input_sgr_lines(lines)
    }

    /// Offsets point just past each CRLF, relative to this text slice.
    fn input_indexed_lines(&mut self, text: &str, ends: &[usize], ascii_max: Option<usize>) {
        let mut start = 0;
        for &end in ends {
            let line = &text[start..end - 2];
            if ascii_max.is_some() {
                self.input_ascii(line);
            } else {
                self.input_text(line);
            }
            self.carriage_return();
            self.linefeed();
            start = end;
        }
    }

    /// OSC to set window title.
    fn set_title(&mut self, _: Option<String>) {}

    /// Set the cursor style.
    fn set_cursor_style(&mut self, _: Option<CursorStyle>) {}

    /// Set the cursor shape.
    fn set_cursor_shape(&mut self, _shape: CursorShape) {}

    /// A character to be displayed.
    fn input(&mut self, _c: char) {}

    /// Capture the designation before a single shift is consumed.
    fn graphic(&self, c: char, _single: bool) -> (StandardCharset, char) {
        (StandardCharset::Ascii, c)
    }

    fn repeat_graphic(&mut self, (set, c): (StandardCharset, char), count: usize) {
        self.repeat_character(set.map(c), count);
    }

    /// REP replays a graphic character, not new bytes on the input stream.
    fn repeat_character(&mut self, c: char, count: usize) {
        for _ in 0..count {
            self.input(c);
        }
    }

    /// Printable text to display, with scalar behavior retained for existing handlers.
    fn input_text(&mut self, text: &str) {
        for character in text.chars() {
            self.input(character);
        }
    }

    /// A printable ASCII span already classified by the parser.
    fn input_ascii(&mut self, text: &str) {
        self.input_text(text);
    }

    /// Complete printable ASCII lines terminated by carriage return and line feed.
    ///
    /// `line_count` and `max_line_length` describe the parser-validated `text`.
    fn input_text_lines(&mut self, text: &str, _line_count: usize, _max_line_length: usize) {
        for line in text.split_inclusive("\r\n") {
            if let Some(printable) = line.strip_suffix("\r\n") {
                self.input_text(printable);
                self.carriage_return();
                self.linefeed();
            } else {
                self.input_text(line);
            }
        }
    }

    /// Complete printable UTF-8 lines terminated by carriage return and line feed.
    fn input_utf8_lines(&mut self, text: &str, _line_count: usize) {
        for line in text.split_inclusive("\r\n") {
            if let Some(printable) = line.strip_suffix("\r\n") {
                self.input_text(printable);
                self.carriage_return();
                self.linefeed();
            } else {
                self.input_text(line);
            }
        }
    }

    /// Set cursor to position.
    fn goto(&mut self, _line: i32, _col: usize) {}

    /// Set cursor to specific row.
    fn goto_line(&mut self, _line: i32) {}

    /// Set cursor to specific column.
    fn goto_col(&mut self, _col: usize) {}

    /// Insert blank characters in current line starting from cursor.
    fn insert_blank(&mut self, _: usize) {}

    /// Move cursor up `rows`.
    fn move_up(&mut self, _: usize) {}

    /// Move cursor down `rows`.
    fn move_down(&mut self, _: usize) {}

    /// Identify the terminal (should write back to the pty stream).
    fn identify_terminal(&mut self, _intermediate: Option<char>) {}

    fn report_version(&mut self) {}
    fn request_status_string(&mut self, _selector: &[u8]) {}
    fn request_termcap(&mut self, _names: &[u8]) {}
    fn request_resources(&mut self, _names: &[u8]) {}

    /// Report device status.
    fn device_status(&mut self, _: usize) {}

    /// Report DEC private device status.
    fn private_device_status(&mut self, _: usize) {}

    fn report_macro_checksum(&mut self, _request: u16) {}

    /// Move cursor forward `cols`.
    fn move_forward(&mut self, _col: usize) {}

    /// Move cursor backward `cols`.
    fn move_backward(&mut self, _col: usize) {}

    /// Move cursor down `rows` and set to column 1.
    fn move_down_and_cr(&mut self, _row: usize) {}

    /// Move cursor up `rows` and set to column 1.
    fn move_up_and_cr(&mut self, _row: usize) {}

    /// Put `count` tabs.
    fn put_tab(&mut self, _count: u16) {}

    /// Backspace `count` characters.
    fn backspace(&mut self) {}

    /// Carriage return.
    fn carriage_return(&mut self) {}

    /// Linefeed.
    fn linefeed(&mut self) {}

    /// Ring the bell.
    ///
    /// Hopefully this is never implemented.
    fn bell(&mut self) {}

    fn sized_text(&mut self, _metadata: &[u8], _text: &str, _accepted: &mut dyn FnMut(&str)) {}
    fn program_activity(&mut self, _fields: &[&[u8]]) {}
    fn mime_clipboard(&mut self, _fields: &[&[u8]]) {}
    fn resume_program(&mut self, _body: &[u8]) {}

    fn request_notification(&mut self, _id: &[u8], _when: crate::event::NotificationWhen, _done: bool, _content: bool) {}

    /// Substitute char under cursor.
    fn substitute(&mut self) {}

    /// Newline.
    fn newline(&mut self) { self.linefeed(); }

    /// Set current position as a tabstop.
    fn set_horizontal_tabstop(&mut self) {}

    /// Scroll up `rows` rows.
    fn scroll_up(&mut self, _: usize) {}

    /// Scroll down `rows` rows.
    fn scroll_down(&mut self, _: usize) {}

    /// Insert `count` blank lines.
    fn insert_blank_lines(&mut self, _: usize) {}

    /// Delete `count` lines.
    fn delete_lines(&mut self, _: usize) {}

    /// Erase `count` chars in current line following cursor.
    ///
    /// Erase means resetting to the default state (default colors, no content,
    /// no mode flags).
    fn erase_chars(&mut self, _: usize) {}

    /// Delete `count` chars.
    ///
    /// Deleting a character is like the delete key on the keyboard - everything
    /// to the right of the deleted things is shifted left.
    fn delete_chars(&mut self, _: usize) {}

    /// Move backward `count` tabs.
    fn move_backward_tabs(&mut self, _count: u16) {}

    /// Move forward `count` tabs.
    fn move_forward_tabs(&mut self, _count: u16) {}

    /// Save current cursor position.
    fn save_cursor_position(&mut self) {}

    /// Restore cursor position.
    fn restore_cursor_position(&mut self) {}

    /// Clear current line.
    fn clear_line(&mut self, _mode: LineClearMode) {}

    /// Clear screen.
    fn clear_screen(&mut self, _mode: ClearMode) {}

    /// Clear tab stops.
    fn clear_tabs(&mut self, _mode: TabulationClearMode) {}

    /// Set tab stops at every `interval`.
    fn set_tabs(&mut self, _interval: u16) {}

    /// Reset terminal state.
    fn reset_state(&mut self) {}

    fn soft_reset(&mut self) {}

    fn save_or_set_margins(&mut self, left: usize, _right: Option<usize>) {
        if left == 0 { self.save_cursor_position(); }
    }

    /// Reverse Index.
    ///
    /// Move the active position to the same horizontal position on the
    /// preceding line. If the active position is at the top margin, a scroll
    /// down is performed.
    fn reverse_index(&mut self) {}

    /// Set a terminal attribute.
    fn terminal_attribute(&mut self, _attr: Attr) {}

    /// Set mode.
    fn set_mode(&mut self, _mode: Mode) {}

    /// Unset mode.
    fn unset_mode(&mut self, _mode: Mode) {}

    /// DECRPM - report mode.
    fn report_mode(&mut self, _mode: Mode) {}

    /// Set private mode.
    fn set_private_mode(&mut self, _mode: PrivateMode) {}

    /// Unset private mode.
    fn unset_private_mode(&mut self, _mode: PrivateMode) {}

    /// DECRPM - report private mode.
    fn report_private_mode(&mut self, _mode: PrivateMode) {}

    /// Set or request raster graphics attributes (XTSMGRAPHICS).
    fn graphics_attribute(&mut self, _item: u16, _action: u16, _value: [u16; 2]) {}

    /// DECSTBM - Set the terminal scrolling region.
    fn set_scrolling_region(&mut self, _top: usize, _bottom: Option<usize>) {}

    /// DECKPAM - Set keypad to applications mode (ESCape instead of digits).
    fn set_keypad_application_mode(&mut self) {}

    /// DECKPNM - Set keypad to numeric mode (digits instead of ESCape seq).
    fn unset_keypad_application_mode(&mut self) {}

    /// Set one of the graphic character sets, G0 to G3, as the active charset.
    ///
    /// 'Invoke' one of G0 to G3 in the GL area. Also referred to as shift in,
    /// shift out and locking shift depending on the set being activated.
    fn set_active_charset(&mut self, _: CharsetIndex) {}

    /// Assign a graphic character set to G0, G1, G2 or G3.
    ///
    /// 'Designate' a graphic character set as one of G0 to G3, so that it can
    /// later be 'invoked' by `set_active_charset`.
    fn configure_charset(&mut self, _: CharsetIndex, _: StandardCharset) {}

    fn designate_charset(&mut self, inter: &[u8], byte: u8) {
        let index = match inter {
            [b'('] => CharsetIndex::G0,
            [b')'] => CharsetIndex::G1,
            [b'*'] => CharsetIndex::G2,
            [b'+'] => CharsetIndex::G3,
            _ => return,
        };
        let set = match byte {
            b'A' => StandardCharset::British,
            b'B' | b'1' => StandardCharset::Ascii,
            b'0' | b'2' => StandardCharset::SpecialCharacterAndLineDrawing,
            _ => return,
        };
        self.configure_charset(index, set);
    }

    /// Set an indexed color value.
    fn set_color(&mut self, _: usize, _: Rgb) {}
    fn special_color_mode(&mut self, _slot: u8, _enabled: bool) {}
    fn kitty_colors(&mut self, _fields: &[&[u8]], _bell: bool) {}

    /// Respond to a color query escape sequence.
    fn dynamic_color_sequence(&mut self, _: String, _: usize, _: &str) {}

    /// Reset an indexed color to original value.
    fn reset_color(&mut self, _: usize) {}

    /// Store data into clipboard.
    fn clipboard_store(&mut self, _: u8, _: &[u8]) {}

    /// Load data from clipboard.
    fn clipboard_load(&mut self, _: u8, _: &str) {}

    /// Run the decaln routine.
    fn decaln(&mut self) {}

    /// Push a title onto the stack.
    fn push_title(&mut self) {}

    /// Pop the last title from the stack.
    fn pop_title(&mut self) {}

    /// Report text area size in pixels.
    fn text_area_size_pixels(&mut self) {}

    fn cell_size_pixels(&mut self) {}
    fn report_iterm_cell(&mut self, _terminator: &str) {}

    /// Report text area size in characters.
    fn text_area_size_chars(&mut self) {}

    /// Set hyperlink.
    fn set_hyperlink(&mut self, _: Option<Hyperlink>) {}

    /// Set mouse cursor icon.
    fn set_mouse_cursor_icon(&mut self, _: CursorIcon) {}

    fn mouse_pointer(&mut self, value: &str) {
        if let Ok(icon) = value.parse() {
            self.set_mouse_cursor_icon(icon);
        }
    }

    /// Report current keyboard mode.
    fn report_keyboard_mode(&mut self) {}

    /// Push keyboard mode into the keyboard mode stack.
    fn push_keyboard_mode(&mut self, _mode: KeyboardModes) {}

    /// Pop the given amount of keyboard modes from the
    /// keyboard mode stack.
    fn pop_keyboard_modes(&mut self, _to_pop: u16) {}

    /// Set the [`keyboard mode`] using the given [`behavior`].
    ///
    /// [`keyboard mode`]: crate::ansi::KeyboardModes
    /// [`behavior`]: crate::ansi::KeyboardModesApplyBehavior
    fn set_keyboard_mode(&mut self, _mode: KeyboardModes, _behavior: KeyboardModesApplyBehavior) {}

    /// Set XTerm's [`ModifyOtherKeys`] option.
    fn set_modify_other_keys(&mut self, _mode: ModifyOtherKeys) {}

    fn set_other_keys_mask(&mut self, _mask: u8) {}
    fn set_other_keys_format(&mut self, _csi_u: bool) {}
    fn report_other_keys_format(&mut self) {}

    /// Report XTerm's [`ModifyOtherKeys`] state.
    ///
    /// The output is of form `CSI > 4 ; mode m`.
    fn report_modify_other_keys(&mut self) {}

    // Set SCP control.
    fn set_scp(&mut self, _char_path: ScpCharPath, _update_mode: ScpUpdateMode) {}
}
