// SPDX-License-Identifier: Apache-2.0
//! Queries expose emulated state only, never host terminfo, environment
//! variables, screen contents, or titles supplied by another application.
use super::*;
use std::fmt::Write;

impl<T: EventListener> Term<T> {
    pub(super) fn report_position(&self, private: bool) {
        let point = self.grid.cursor.point;
        let top = if self.mode.contains(TermMode::ORIGIN) {
            self.scroll_region.start.0
        } else {
            0
        };
        let row = (point.line.0 - top).max(0) + 1;
        let prefix = if private { "?" } else { "" };
        let left = if self.mode.contains(TermMode::ORIGIN) {
            self.horizontal.start
        } else {
            0
        };
        self.send_dec_reply(format!(
            "\x1b[{prefix}{row};{}R",
            point.column.0.saturating_sub(left) + 1
        ));
    }

    pub(super) fn status_string(&self, selector: &[u8]) -> String {
        let mut reply = String::from("\x1bP1$r");
        match selector {
            b"t" => write!(reply, "{}t", self.page_lines()).unwrap(),
            b"$|" => write!(reply, "{}$|", self.columns()).unwrap(),
            b"*|" => write!(reply, "{}*|", self.screen_lines()).unwrap(),
            b"$~" => write!(reply, "{}$~", self.dec.status).unwrap(),
            b"$}" => write!(reply, "{}$}}", u8::from(self.dec.writing_status)).unwrap(),
            b"\"q" => write!(
                reply,
                "{}\"q",
                u8::from(self.grid.cursor.template.effects() & dec::PROTECTED != 0)
            )
            .unwrap(),
            b"\"p" => write!(
                reply,
                "{};{}\"p",
                if self.dec.level == 0 {
                    62
                } else {
                    self.dec.level
                },
                if self.dec.c1 { 0 } else { 1 }
            )
            .unwrap(),
            b"*x" => write!(reply, "{}*x", if self.dec.rectangular { 2 } else { 0 }).unwrap(),
            b"m" => sgr(&mut reply, &self.grid.cursor.template),
            b"r" => write!(
                reply,
                "{};{}r",
                self.scroll_region.start.0 + 1,
                self.scroll_region.end.0
            )
            .unwrap(),
            b"s" => write!(
                reply,
                "{};{}s",
                self.horizontal.start + 1,
                self.horizontal.end
            )
            .unwrap(),
            b" q" => {
                // Vi navigation is a local overlay, not a change to DECSCUSR.
                let style = self
                    .cursor_style
                    .unwrap_or(self.config.default_cursor_style);
                let steady = match style.shape {
                    CursorShape::Block | CursorShape::HollowBlock | CursorShape::Hidden => 2,
                    CursorShape::Underline => 4,
                    CursorShape::Beam => 6,
                };
                write!(reply, "{} q", steady - u8::from(style.blinking)).unwrap();
            }
            b">4m" => {
                let mask = self.mode.other_keys_mask();
                reply.push_str(">4");
                if mask != 0 { write!(reply, ":{mask}").unwrap(); }
                write!(reply, ";{}m", self.modify_other_keys_level()).unwrap();
            },
            b">4f" => write!(reply, ">4;{}f", u8::from(self.mode.contains(TermMode::FORMAT_OTHER_KEYS_CSI_U))).unwrap(),
            _ => return "\x1bP0$r\x1b\\".into(),
        }
        reply.push_str("\x1b\\");
        reply
    }

    pub(super) fn modify_other_keys_level(&self) -> u8 {
        if self.mode.contains(TermMode::MODIFY_OTHER_KEYS_UNMODIFIED) {
            3
        } else if self.mode.contains(TermMode::MODIFY_OTHER_KEYS_ALL) {
            2
        } else {
            u8::from(self.mode.contains(TermMode::MODIFY_OTHER_KEYS))
        }
    }

    pub(super) fn termcap_reply(&self, names: &[u8], resources: bool) -> String {
        // xterm stops at the first unknown name. Only echo validated hex,
        // with all successful results in a single, bounded response.
        let mut reply = String::new();
        for encoded in names.split(|&b| b == b';').take(64) {
            let Some(name) = decode_name(encoded) else {
                break;
            };
            let terminal = self.terminal_name.as_deref().unwrap_or("xterm-256color");
            let mut number = arrayvec::ArrayString::<24>::new();
            let value = match name.as_str() {
                "termName" if resources => terminal,
                "saveLines" if resources => {
                    write!(number, "{}", self.config.scrolling_history).unwrap();
                    number.as_str()
                }
                "cursorBlink" if resources => if self.config.default_cursor_style.blinking { "true" } else { "false" },
                _ if resources => break,
                "TN" | "name" => terminal,
                "kb" | "kbs" => {
                    if self.mode.contains(TermMode::BACKARROW) {
                        "\x08"
                    } else {
                        self.legacy_keys.backspace
                    }
                }
                "kD" | "kdch1" => self.legacy_keys.delete,
                "@8" | "kent" => {
                    if self.mode.contains(TermMode::APP_KEYPAD) {
                        "\x1bOM"
                    } else if self.mode.contains(TermMode::LINE_FEED_NEW_LINE) {
                        "\r\n"
                    } else {
                        "\r"
                    }
                }
                other => {
                    let Some(value) = capability(other, self.mode.contains(TermMode::APP_CURSOR))
                    else {
                        break;
                    };
                    value
                }
            };
            if reply.is_empty() {
                reply.push_str(if resources { "\x1bP1+R" } else { "\x1bP1+r" });
            } else {
                reply.push(';');
            }
            reply.push_str(std::str::from_utf8(encoded).unwrap());
            reply.push('=');
            for byte in value.bytes() {
                write!(reply, "{byte:02X}").unwrap();
            }
        }
        if reply.is_empty() {
            reply.push_str(if resources { "\x1bP0+R" } else { "\x1bP0+r" });
        }
        reply.push_str("\x1b\\");
        reply
    }
}

fn sgr(reply: &mut String, cell: &Cell) {
    reply.push('0');
    for (flag, code) in [
        (Flags::BOLD, ";1"),
        (Flags::DIM, ";2"),
        (Flags::ITALIC, ";3"),
        (Flags::UNDERLINE, ";4"),
        (Flags::DOUBLE_UNDERLINE, ";4:2"),
        (Flags::UNDERCURL, ";4:3"),
        (Flags::DOTTED_UNDERLINE, ";4:4"),
        (Flags::DASHED_UNDERLINE, ";4:5"),
        (Flags::INVERSE, ";7"),
        (Flags::HIDDEN, ";8"),
        (Flags::STRIKEOUT, ";9"),
    ] {
        if cell.flags.contains(flag) {
            reply.push_str(code);
        }
    }
    for (effect, code) in [(1, ";5"), (2, ";6"), (8, ";51"), (4, ";53")] {
        if cell.effects() & effect != 0 {
            reply.push_str(code);
        }
    }
    for (base, color) in [
        (38u16, Some(cell.fg)),
        (48, Some(cell.bg)),
        (58, cell.underline_color()),
    ] {
        match color {
            Some(Color::Named(n)) if (n as u16) < 16 => {
                let i = n as u16;
                let code = base - 8 + i % 8 + if i >= 8 { 60 } else { 0 };
                write!(reply, ";{code}").unwrap();
            }
            Some(Color::Indexed(index)) => write!(reply, ";{base};5;{index}").unwrap(),
            Some(Color::Spec(Rgb { r, g, b })) => write!(reply, ";{base};2;{r};{g};{b}").unwrap(),
            // SGR 0 already selects the default colors.
            _ => (),
        }
    }
    reply.push('m');
}

fn decode_name(encoded: &[u8]) -> Option<arrayvec::ArrayString<32>> {
    if encoded.is_empty() || encoded.len() > 64 || !encoded.len().is_multiple_of(2) {
        return None;
    }
    let mut name = arrayvec::ArrayString::new();
    for pair in encoded.as_chunks::<2>().0 {
        let hi = char::from(pair[0]).to_digit(16)?;
        let lo = char::from(pair[1]).to_digit(16)?;
        let byte = (hi * 16 + lo) as u8;
        if !byte.is_ascii_graphic() {
            return None;
        }
        name.push(char::from(byte));
    }
    Some(name)
}

fn capability(name: &str, app_cursor: bool) -> Option<&'static str> {
    Some(match name {
        "Co" | "colors" => "256",
        "RGB" => "8/8/8",
        "Tc" => "1",
        "setrgbf" => "\x1b[38;2;%p1%d;%p2%d;%p3%dm",
        "setrgbb" => "\x1b[48;2;%p1%d;%p2%d;%p3%dm",
        "Sync" => "\x1b[?2026%?%p1%{1}%-%tl%eh%;",
        "Su" => "1",
        "Setulc" => "\x1b[58:2::%p1%{65536}%/%d:%p1%{256}%/%{255}%&%d:%p1%{255}%&%dm",
        "Ss" => "\x1b[%p1%d q",
        "Se" => "\x1b[0 q",
        "Smulx" => "\x1b[4:%p1%dm",
        "ku" | "kcuu1" => {
            if app_cursor {
                "\x1bOA"
            } else {
                "\x1b[A"
            }
        }
        "kd" | "kcud1" => {
            if app_cursor {
                "\x1bOB"
            } else {
                "\x1b[B"
            }
        }
        "kr" | "kcuf1" => {
            if app_cursor {
                "\x1bOC"
            } else {
                "\x1b[C"
            }
        }
        "kl" | "kcub1" => {
            if app_cursor {
                "\x1bOD"
            } else {
                "\x1b[D"
            }
        }
        "kh" | "khome" => {
            if app_cursor {
                "\x1bOH"
            } else {
                "\x1b[H"
            }
        }
        "@7" | "kend" => {
            if app_cursor {
                "\x1bOF"
            } else {
                "\x1b[F"
            }
        }
        "kI" | "kich1" => "\x1b[2~",
        "kP" | "kpp" => "\x1b[5~",
        "kN" | "knp" => "\x1b[6~",
        "kB" | "kcbt" => "\x1b[Z",
        "k1" | "kf1" => "\x1bOP",
        "k2" | "kf2" => "\x1bOQ",
        "k3" | "kf3" => "\x1bOR",
        "k4" | "kf4" => "\x1bOS",
        "k5" | "kf5" => "\x1b[15~",
        "k6" | "kf6" => "\x1b[17~",
        "k7" | "kf7" => "\x1b[18~",
        "k8" | "kf8" => "\x1b[19~",
        "k9" | "kf9" => "\x1b[20~",
        "k;" | "kf10" => "\x1b[21~",
        "F1" | "kf11" => "\x1b[23~",
        "F2" | "kf12" => "\x1b[24~",
        "F3" | "kf13" => "\x1b[25~",
        "F4" | "kf14" => "\x1b[26~",
        "F5" | "kf15" => "\x1b[28~",
        "F6" | "kf16" => "\x1b[29~",
        "F7" | "kf17" => "\x1b[31~",
        "F8" | "kf18" => "\x1b[32~",
        "F9" | "kf19" => "\x1b[33~",
        "FA" | "kf20" => "\x1b[34~",
        _ => return None,
    })
}
