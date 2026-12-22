// SPDX-License-Identifier: MIT
// Adapted from vt100 0.16.2, copyright (c) 2016 Jesse Luehrs.
// See ../../UPSTREAM.md for the pinned source, changes and license.

//! SSP encodes differences between two screens, not a desktop render frame.
//! Only the screen and its wire formatter live here. Engine Core owns all
//! byte transitions, including partial scalars and control strings.

mod attrs;
mod cell;
mod grid;
mod row;
mod screen;
mod term;

pub use attrs::Color;
pub use cell::Cell;
pub use screen::{MouseProtocolEncoding, MouseProtocolMode, Screen};

use oxideterm_terminal_engine_core::parser::{EventSink, Params};

impl Screen {
    pub(super) fn empty(rows: u16, cols: u16) -> Self {
        Self::new(grid::Size { rows, cols }, 0)
    }
}

impl EventSink for Screen {
    // The remote model never reads a clipboard, title or other OSC payload.
    const CAPTURE_OSC: bool = false;

    fn print(&mut self, c: char) {
        if c != '\u{fffd}' && !('\u{80}'..='\u{9f}').contains(&c) {
            self.text(c);
        }
    }

    fn print_text(&mut self, text: &str) {
        for c in text.chars() {
            self.print(c);
        }
    }

    fn print_indexed_lines(&mut self, text: &str, ends: &[usize], _: Option<usize>) {
        let mut start = 0;
        for &end in ends {
            self.print_text(&text[start..end - 2]);
            self.cr();
            self.lf();
            start = end;
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            8 => self.bs(),
            9 => self.tab(),
            10 => self.lf(),
            11 => self.vt(),
            12 => self.ff(),
            13 => self.cr(),
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _: bool, byte: u8) {
        if !intermediates.is_empty() {
            return;
        }
        match byte {
            b'7' => self.decsc(),
            b'8' => self.decrc(),
            b'=' => self.deckpam(),
            b'>' => self.deckpnm(),
            b'M' => self.ri(),
            b'c' => self.ris(),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params<'_>, intermediates: &[u8], _: bool, action: char) {
        // Preserve the remote screen's parameter defaults and supported subset;
        // unsupported requests must not trigger local UI or device responses.
        let mut fields = params.iter().map(|group| group[0]);
        let raw = fields.next().unwrap_or(0);
        let count = raw.max(1);
        match (intermediates.first(), action) {
            (None, '@') => self.ich(count),
            (None, 'A') => self.cuu(count),
            (None, 'B') => self.cud(count),
            (None, 'C') => self.cuf(count),
            (None, 'D') => self.cub(count),
            (None, 'E') => self.cnl(count),
            (None, 'F') => self.cpl(count),
            (None, 'G') => self.cha(count),
            (None, 'H') => self.cup((count, fields.next().unwrap_or(0).max(1))),
            (None, 'J') => self.ed(raw, |_| {}),
            (None, 'K') => self.el(raw, |_| {}),
            (None, 'L') => self.il(count),
            (None, 'M') => self.dl(count),
            (None, 'P') => self.dch(count),
            (None, 'S') => self.su(count),
            (None, 'T') => self.sd(count),
            (None, 'X') => self.ech(count),
            (None, 'd') => self.vpa(count),
            (None, 'm') => self.sgr(params, |_| {}),
            (None, 'r') => {
                let bottom = fields
                    .next()
                    .filter(|&n| n != 0)
                    .unwrap_or_else(|| self.size().0);
                self.decstbm((count, bottom));
            }
            (Some(b'?'), 'J') => self.decsed(raw, |_| {}),
            (Some(b'?'), 'K') => self.decsel(raw, |_| {}),
            (Some(b'?'), 'h') => self.decset(params, |_| {}),
            (Some(b'?'), 'l') => self.decrst(params, |_| {}),
            _ => {}
        }
    }
}
