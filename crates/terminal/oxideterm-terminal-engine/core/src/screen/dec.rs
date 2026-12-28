//! DEC controls use logical cell coordinates. Neither TERM nor a device report changes the SSH transport.
use super::*;
mod area;
mod download;
mod pages;
mod presentation;

/// Local DEC/xterm emulation profile applied to the terminal state machine.
///
/// Changing this mode adjusts local escape parsing, VT52 key encoding, and device
/// attribute replies immediately without clearing the screen or scrollback.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum TerminalEmulationMode {
    #[default]
    Auto,
    Xterm,
    Vt320,
    Vt220,
    Vt100,
    Vt52,
}

pub const TERMINAL_EMULATION_MODES: &[TerminalEmulationMode] = &[
    TerminalEmulationMode::Auto,
    TerminalEmulationMode::Xterm,
    TerminalEmulationMode::Vt320,
    TerminalEmulationMode::Vt220,
    TerminalEmulationMode::Vt100,
    TerminalEmulationMode::Vt52,
];

pub(super) const PROTECTED: u8 = 16;
#[derive(Default)]
pub(super) struct State {
    pub(super) pages: pages::Pages,
    pub(super) inactive: pages::Pages,
    pub(super) status: u16,
    pub(super) writing_status: bool,
    pub(super) status_cursor: Option<Box<crate::grid::Cursor<Cell>>>,
    pub(super) legacy: bool,
    pub(super) gr: Option<CharsetIndex>,
    pub(super) national: bool,
    fonts: [Option<Box<download::Font>>; 2],
    keys: download::Keys,
    pub(super) shift: Option<CharsetIndex>,
    pub(super) rectangular: bool,
    pub(super) level: u16,
    pub(super) c1: bool,
    pub(super) line_modes: bool,
    saved: Vec<(u16, bool)>,
}

impl<T> Term<T> {
    pub fn emulation_mode(&self) -> TerminalEmulationMode {
        if self.mode.contains(TermMode::VT52) {
            TerminalEmulationMode::Vt52
        } else {
            match self.dec.level {
                0 => TerminalEmulationMode::Auto,
                61 => TerminalEmulationMode::Vt100,
                62 => TerminalEmulationMode::Vt220,
                63 => TerminalEmulationMode::Vt320,
                _ => TerminalEmulationMode::Xterm,
            }
        }
    }

    /// Apply a local emulation profile without wiping screen contents or scrollback.
    pub fn set_emulation_mode(&mut self, mode: TerminalEmulationMode) {
        let was_vt52 = self.mode.contains(TermMode::VT52);
        match mode {
            TerminalEmulationMode::Auto => {
                self.mode.remove(TermMode::VT52);
                self.dec.level = 0;
                self.dec.c1 = false;
            }
            TerminalEmulationMode::Xterm => {
                self.mode.remove(TermMode::VT52);
                self.dec.level = 64;
                self.dec.c1 = false;
            }
            TerminalEmulationMode::Vt320 => {
                self.mode.remove(TermMode::VT52);
                self.dec.level = 63;
                self.dec.c1 = false;
            }
            TerminalEmulationMode::Vt220 => {
                self.mode.remove(TermMode::VT52);
                self.dec.level = 62;
                self.dec.c1 = false;
            }
            TerminalEmulationMode::Vt100 => {
                self.mode.remove(TermMode::VT52);
                self.dec.level = 61;
                self.dec.c1 = false;
            }
            TerminalEmulationMode::Vt52 => {
                self.mode.insert(TermMode::VT52);
                self.dec.level = 0;
                self.dec.c1 = false;
            }
        }
        if was_vt52 != self.mode.contains(TermMode::VT52) {
            self.dec.shift = None;
            self.active_charset = CharsetIndex::G0;
            self.grid.cursor.charsets = Default::default();
        }
    }

    pub(super) fn refresh_line_modes(&mut self) {
        self.dec.line_modes =
            (0..self.screen_lines()).any(|i| self.grid[Line(i as i32)].rendition() != 0);
        if self.dec.line_modes {
            self.grid.cursor.point.column.0 =
                self.grid.cursor.point.column.0.min(self.write_limit() - 1);
        }
    }

    pub fn line_columns(&self, line: Line) -> usize {
        if self.dec.line_modes && self.grid[line].rendition() != 0 {
            (self.columns() / 2).max(1)
        } else {
            self.columns()
        }
    }
    pub(super) fn dec_mode(&self, n: u16) -> Option<bool> {
        let bit = match n {
            2 => return Some(!self.mode.contains(TermMode::VT52)),
            1 => TermMode::APP_CURSOR,
            5 => TermMode::REVERSE_VIDEO,
            6 => TermMode::ORIGIN,
            7 => TermMode::LINE_WRAP,
            9 => TermMode::X10_MOUSE,
            25 => TermMode::SHOW_CURSOR,
            42 => return Some(self.dec.national),
            64 => return Some(!self.dec.pages.uncoupled),
            45 => TermMode::REVERSE_WRAP,
            66 => TermMode::APP_KEYPAD,
            67 => TermMode::BACKARROW,
            69 => TermMode::LR_MARGIN,
            1000 => TermMode::MOUSE_REPORT_CLICK,
            1002 => TermMode::MOUSE_DRAG,
            1003 => TermMode::MOUSE_MOTION,
            1004 => TermMode::FOCUS_IN_OUT,
            1005 => TermMode::UTF8_MOUSE,
            1006 => TermMode::SGR_MOUSE,
            1007 => TermMode::ALTERNATE_SCROLL,
            1016 => TermMode::PIXEL_MOUSE,
            2004 => TermMode::BRACKETED_PASTE,
            2048 => TermMode::IN_BAND_RESIZE,
            _ => return None,
        };
        Some(self.mode.contains(bit))
    }
}

impl<T: EventListener> Term<T> {
    pub(super) fn send_dec_reply(&self, text: String) {
        if !self.dec.c1 {
            self.event_proxy.send_event(Event::PtyWrite(text));
            return;
        }
        let mut bytes = text.into_bytes();
        let (mut read, mut written) = (0, 0);
        while read < bytes.len() {
            let b = bytes[read];
            read += 1;
            bytes[written] = if b == 27 && matches!(bytes.get(read), Some(b'[' | b'P' | b'\\' | b']')) {
                read += 1;
                bytes[read - 1] + 64
            } else { b };
            written += 1;
        }
        bytes.truncate(written);
        self.event_proxy.send_event(Event::PtyWriteC1(bytes));
    }
    pub(super) fn set_dec_mode(&mut self, n: u16, on: bool) -> bool {
        match n {
            2 if self.dec.writing_status => (),
            64 => {
                self.dec.pages.uncoupled = !on;
                if on {
                    self.dec.pages.visible = self.dec.pages.active;
                }
                self.mark_fully_damaged();
            }
            2 => {
                self.mode.set(TermMode::VT52, !on);
                self.dec.shift = None;
                self.active_charset = CharsetIndex::G0;
                self.grid.cursor.charsets = Default::default();
            }
            5 => {
                if self.mode.contains(TermMode::REVERSE_VIDEO) != on {
                    self.mode.set(TermMode::REVERSE_VIDEO, on);
                    self.mark_fully_damaged();
                }
            }
            42 => self.dec.national = on,
            45 => self.mode.set(TermMode::REVERSE_WRAP, on),
            9 => {
                if on {
                    self.mode.remove(TermMode::MOUSE_MODE);
                }
                self.mode.set(TermMode::X10_MOUSE, on);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            }
            67 => self.mode.set(TermMode::BACKARROW, on),
            _ => return false,
        }
        true
    }

    pub(super) fn escape_dec(&mut self, inter: &[u8], byte: u8) {
        if self.vt52() {
            match byte {
                b'<' => {
                    self.set_dec_mode(2, true);
                }
                b'A' => self.move_up(1),
                b'B' => self.move_down(1),
                b'C' => self.move_forward(1),
                b'D' => self.move_backward(1),
                b'H' => self.position_cursor(Line(0), 0),
                b'I' => self.reverse_index(),
                b'J' => self.clear_screen(ansi::ClearMode::Below),
                b'K' => self.clear_line(ansi::LineClearMode::Right),
                b'=' => self.set_keypad_application_mode(),
                b'>' => self.unset_keypad_application_mode(),
                b'F' | b'G' => self.configure_charset(
                    CharsetIndex::G0,
                    if byte == b'F' {
                        StandardCharset::Vt52Graphics
                    } else {
                        StandardCharset::Ascii
                    },
                ),
                b'Z' => self
                    .event_proxy
                    .send_event(Event::PtyWrite("\x1b/Z".into())),
                _ => (),
            }
            return;
        }
        match (inter, byte) {
            ([b'%'], b'@' | b'G' | b'8') => self.dec.legacy = byte == b'@',
            ([], b'~' | b'}' | b'|') => {
                self.dec.gr = Some(match byte {
                    b'~' => CharsetIndex::G1,
                    b'}' => CharsetIndex::G2,
                    _ => CharsetIndex::G3,
                })
            }
            ([b'('..=b'+' | b'-'..=b'/', ..], _) => self.designate(inter, byte),
            ([], b'N' | b'O') => {
                self.dec.shift = Some(if byte == b'N' {
                    CharsetIndex::G2
                } else {
                    CharsetIndex::G3
                })
            }
            ([], b'V' | b'W') => self.protect(byte == b'V'),
            ([], b'6' | b'9') => {
                let col = self.grid.cursor.point.column.0;
                match byte {
                    b'6' if col == self.horizontal.start => self.shift_columns(false, true, 1),
                    b'9' if col + 1 == self.horizontal.end => self.shift_columns(false, false, 1),
                    b'6' => self.move_backward(1),
                    _ => self.move_forward(1),
                }
            }
            ([b' '], b'F' | b'G') => self.dec.c1 = byte == b'G' && self.dec.level != 61,
            ([b'#'], b'3'..=b'6') => {
                if self.mode.contains(TermMode::LR_MARGIN) {
                    return;
                }
                self.flush_pending_grapheme_prepend();
                let p = self.grid.cursor.point;
                let kind = match byte {
                    b'3' => 2,
                    b'4' => 3,
                    b'6' => 1,
                    _ => 0,
                };
                self.grid[p.line].set_rendition(kind);
                self.dec.line_modes |= kind != 0;
                let width = self.line_columns(p.line);
                if width < self.columns() {
                    self.split_wide_at(p.line, width);
                    self.erase_sized(p.line, width, self.columns());
                    self.grid.erase_cells(p.line, width..self.columns());
                }
                self.position_cursor(p.line, p.column.0.min(width - 1));
                self.damage
                    .damage_line(p.line.0 as usize, 0, self.columns() - 1);
                if kind == 0 {
                    self.refresh_line_modes();
                }
            }
            _ => (),
        }
    }
    fn protect(&mut self, on: bool) {
        self.grid
            .cursor
            .template
            .update_effects(PROTECTED, if on { PROTECTED } else { 0 });
    }

    pub(super) fn control_dec(&mut self, p: &[u16], inter: &[u8], action: char) {
        let n = p.first().copied().unwrap_or(0);
        match (action, inter) {
            ('p', [b'"']) if (61..=65).contains(&n) && p.get(1).copied().unwrap_or(0) <= 2 => {
                self.reset_state();
                self.dec.level = n;
                self.dec.c1 = n > 61 && p.get(1) != Some(&1);
            }
            ('q', [b'"']) if n <= 2 => self.protect(n == 1),
            ('J' | 'K', [b'?']) if n <= 2 => self.selective_erase(action == 'K', n),
            ('x', [b'*']) if n <= 2 => self.dec.rectangular = n == 2,
            ('s' | 'r', [b'?']) => {
                for &mode in p {
                    if action == 's' {
                        if let Some(on) = self.dec_mode(mode) {
                            self.dec.saved.retain(|(k, _)| *k != mode);
                            self.dec.saved.push((mode, on));
                        }
                    } else if let Some(&(_, on)) = self.dec.saved.iter().find(|(k, _)| *k == mode) {
                        let m = PrivateMode::new(mode);
                        if on {
                            self.set_private_mode(m)
                        } else {
                            self.unset_private_mode(m)
                        }
                    }
                }
            }
            ('x', []) if n <= 1 => self.send_dec_reply(format!("\x1b[{};1;1;112;112;1;0x", n + 2)),
            ('@' | 'A', [b' ']) => self.shift_columns(false, action == 'A', n.max(1) as usize),
            ('}' | '~', [b'\'']) => self.shift_columns(true, action == '}', n.max(1) as usize),
            ('w', [b'$']) if p.len() == 1 && !self.dec.writing_status => self.report_presentation(n),
            ('~', [b'$']) if n <= 2 => self.status_display(n),
            ('}', [b'$']) if n <= 1 => self.address_status(n == 1),
            ('P' | 'Q' | 'R', [b' ']) | ('U' | 'V', []) if !self.dec.writing_status => {
                let count = usize::from(n.max(1));
                let page = match action {
                    'Q' | 'U' => self.dec.pages.active + count,
                    'R' | 'V' => self.dec.pages.active.saturating_sub(count),
                    _ => count - 1,
                };
                self.select_page(page);
                if matches!(action, 'U' | 'V') {
                    self.goto(0, 0);
                }
            }
            (_, [b'$']) if !self.dec.writing_status => self.area_control(action, p),
            _ => (),
        }
    }
}
