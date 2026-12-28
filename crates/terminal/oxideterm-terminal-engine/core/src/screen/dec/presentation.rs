//! DEC presentation state is validated in full before changing the active page.
use super::*;
use std::fmt::Write;

const SETS: [CharsetIndex; 4] = [
    CharsetIndex::G0,
    CharsetIndex::G1,
    CharsetIndex::G2,
    CharsetIndex::G3,
];

fn number(field: &[u8]) -> Option<usize> {
    if !field.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(field).ok()?.parse().ok()
}

fn bits(field: &[u8], mask: u8) -> Option<u8> {
    let [byte] = *field else { return None };
    (byte & !mask == 0x40).then_some(byte & mask)
}

impl<T: EventListener> Term<T> {
    pub(super) fn report_presentation(&self, kind: u16) {
        let mut reply = String::new();
        match kind {
            1 => {
                let cursor = &self.grid.cursor;
                let cell = &cursor.template;
                let rendition = 0x40
                    | u8::from(cell.flags.contains(Flags::BOLD))
                    | (u8::from(cell.flags.contains(Flags::UNDERLINE)) << 1)
                    | (u8::from(cell.effects() & 3 != 0) << 2)
                    | (u8::from(cell.flags.contains(Flags::INVERSE)) << 3);
                let protected = 0x40 | u8::from(cell.effects() & PROTECTED != 0);
                let flags = 0x40
                    | u8::from(self.mode.contains(TermMode::ORIGIN))
                    | (u8::from(self.dec.shift == Some(CharsetIndex::G2)) << 1)
                    | (u8::from(self.dec.shift == Some(CharsetIndex::G3)) << 2)
                    | (u8::from(cursor.input_needs_wrap) << 3);
                let mut sizes = 0x40u8;
                let mut names = arrayvec::ArrayString::<12>::new();
                for (i, set) in SETS.into_iter().enumerate() {
                    let (wide, name) = match cursor.charsets[set] {
                        StandardCharset::Ascii => (false, "B"),
                        StandardCharset::British => (false, "A"),
                        StandardCharset::SpecialCharacterAndLineDrawing => (false, "0"),
                        StandardCharset::Supplemental => (false, "%5"),
                        StandardCharset::Latin1 => (true, "A"),
                        StandardCharset::IsoSupplemental(id) => {
                            sizes |= 1 << i;
                            names.push(char::from(id));
                            continue;
                        }
                        StandardCharset::Soft(slot) => {
                            self.soft_designation(slot).unwrap_or((false, "B"))
                        }
                        StandardCharset::National(id) => match id {
                            b'P' => (false, "%6"),
                            b'T' => (false, "%2"),
                            b'h' => (false, "%="),
                            b'g' => (false, "\">"),
                            _ => {
                                names.push(char::from(id));
                                continue;
                            }
                        },
                        StandardCharset::Vt52Graphics => return,
                    };
                    if wide {
                        sizes |= 1 << i;
                    }
                    if names.try_push_str(name).is_err() {
                        return;
                    }
                }
                write!(
                    reply,
                    "\x1bP1$u{};{};{};{};{};{};{};{};{};{}",
                    cursor.point.line.0 + 1,
                    cursor.point.column.0 + 1,
                    self.dec.pages.active + 1,
                    char::from(rendition),
                    char::from(protected),
                    char::from(flags),
                    self.active_charset as u8,
                    self.dec.gr.unwrap_or(CharsetIndex::G1) as u8,
                    char::from(sizes),
                    names
                )
                .unwrap();
            }
            2 => {
                reply.push_str("\x1bP2$u");
                let mut sep = "";
                for (i, &stop) in self.tabs.tabs.iter().enumerate() {
                    if stop {
                        write!(reply, "{sep}{}", i + 1).unwrap();
                        sep = "/";
                    }
                }
            }
            _ => return,
        }
        reply.push_str("\x1b\\");
        self.send_dec_reply(reply);
    }

    pub(super) fn restore_presentation(&mut self, kind: u16, data: &[u8]) -> Option<()> {
        if kind == 2 {
            let mut stops = vec![false; self.columns()];
            if !data.is_empty() {
                for field in data.split(|&b| b == b'/') {
                    *stops.get_mut(number(field)?.checked_sub(1)?)? = true;
                }
            }
            self.tabs.tabs = stops;
            return Some(());
        }
        if kind != 1 {
            return None;
        }
        let mut fields = data.splitn(10, |&b| b == b';');
        let line = number(fields.next()?)?.checked_sub(1)?;
        let col = number(fields.next()?)?.checked_sub(1)?;
        let page = number(fields.next()?)?;
        if line >= self.page_lines() || col >= self.columns() || self.page_number(page) + 1 != page
        {
            return None;
        }
        let rendition = bits(fields.next()?, 15)?;
        let protected = bits(fields.next()?, 1)?;
        let flags = bits(fields.next()?, 15)?;
        let shift = match flags & 6 {
            0 => None,
            2 => Some(CharsetIndex::G2),
            4 => Some(CharsetIndex::G3),
            _ => return None,
        };
        let gl = *SETS.get(number(fields.next()?)?)?;
        let gr = *SETS.get(number(fields.next()?)?)?;
        let sizes = bits(fields.next()?, 15)?;
        let mut names = fields.next()?;
        let mut charsets = self.grid.cursor.charsets;
        for (i, set) in SETS.into_iter().enumerate() {
            let n = names.iter().position(|&b| !(0x20..=0x2f).contains(&b))?;
            if n > 2 {
                return None;
            }
            charsets[set] = self.designation(sizes & (1 << i) != 0, &names[..n], names[n])?;
            names = &names[n + 1..];
        }
        if !names.is_empty() {
            return None;
        }
        self.select_page(page - 1);
        self.position_cursor(Line(line as i32), col);
        self.mode.set(TermMode::ORIGIN, flags & 1 != 0);
        self.active_charset = gl;
        self.dec.gr = Some(gr);
        self.dec.shift = shift;
        self.grid.cursor.charsets = charsets;
        self.grid.cursor.input_needs_wrap = flags & 8 != 0;
        self.protect(protected != 0);
        let cell = &mut self.grid.cursor.template;
        cell.flags.set(Flags::BOLD, rendition & 1 != 0);
        cell.flags.set(Flags::UNDERLINE, rendition & 2 != 0);
        cell.flags.set(Flags::INVERSE, rendition & 8 != 0);
        cell.update_effects(3, u8::from(rendition & 4 != 0));
        Some(())
    }
}
