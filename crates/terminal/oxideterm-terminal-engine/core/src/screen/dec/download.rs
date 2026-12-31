//! Volatile DEC resources. Downloads cannot invoke a key or change a host font.
use super::*;
use crate::attributes::SoftGlyph;
use zeroize::Zeroizing;

pub(super) struct Font {
    name: Vec<u8>,
    latin: bool,
    cells: [Option<Arc<SoftGlyph>>; 96],
}

type DownloadedKey = (u8, u8, Arc<Zeroizing<Vec<u8>>>);

#[derive(Default)]
pub(super) struct Keys {
    locked: bool,
    entries: Vec<DownloadedKey>,
}

const SELECTORS: [u8; 20] = [
    11, 12, 13, 14, 15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34,
];

impl Keys {
    fn load(&mut self, p: &[u16], data: &[u8]) -> Option<()> {
        let value = |i| p.get(i).copied().unwrap_or(0);
        if self.locked || value(0) > 1 || value(1) > 1 || value(2) > 4 {
            return None;
        }
        let modifier = match value(2) {
            0 | 2 => 1,
            1 => 0,
            3 => 2,
            _ => 3,
        };
        // Commit atomically: a malformed tail cannot partially redefine input.
        let mut entries = if value(0) == 1 {
            self.entries.clone()
        } else {
            Vec::new()
        };
        for field in data.split(|&b| b == b';').filter(|f| !f.is_empty()) {
            let (key, hex) = std::str::from_utf8(field).ok()?.split_once('/')?;
            let selector = key.parse::<u8>().ok()?;
            let key = (SELECTORS.iter().position(|&n| n == selector)? + 1) as u8;
            if hex.len() % 2 != 0 || hex.len() > 1608 {
                return None;
            }
            entries.retain(|(k, m, _)| (*k, *m) != (key, modifier));
            if hex.is_empty() {
                continue;
            }
            let mut bytes = Zeroizing::new(Vec::with_capacity(hex.len() / 2));
            for i in (0..hex.len()).step_by(2) {
                bytes.push(u8::from_str_radix(&hex[i..i + 2], 16).ok()?);
            }
            if entries.iter().map(|(_, _, v)| v.len()).sum::<usize>() + bytes.len() > 804 {
                return None;
            }
            entries.push((key, modifier, Arc::new(bytes)));
        }
        self.entries = entries;
        self.locked = value(1) == 0;
        Some(())
    }
}

impl<T> Term<T> {
    pub(in crate::screen) fn clear_downloads(&mut self) {
        self.dec.keys = Keys::default();
        self.dec.fonts = Default::default();
    }
    pub(in crate::screen) fn udk_locked(&self) -> bool {
        self.dec.keys.locked
    }

    pub fn function_key(
        &self,
        number: u8,
        shift: bool,
        alt: bool,
    ) -> Option<Arc<Zeroizing<Vec<u8>>>> {
        let mask = u8::from(shift) | (u8::from(alt) << 1);
        self.dec
            .keys
            .entries
            .iter()
            .find(|(n, m, _)| (*n, *m) == (number, mask))
            .map(|(_, _, v)| v.clone())
    }

    pub(in crate::screen) fn soft_glyph(&self, slot: u8, code: char) -> Option<Arc<SoftGlyph>> {
        let font = self.dec.fonts.get(usize::from(slot))?.as_ref()?;
        font.cells.get((code as usize).checked_sub(32)?)?.clone()
    }

    pub(in crate::screen) fn download_dec(&mut self, kind: char, p: &[u16], data: &[u8])
    where
        T: EventListener,
    {
        match kind {
            't' if !self.dec.writing_status && p.len() == 1 => {
                self.restore_presentation(p[0], data);
            }
            '|' => {
                self.dec.keys.load(p, data);
            }
            '{' => {
                self.load_glyphs(p, data);
            }
            _ => (),
        }
    }

    fn load_glyphs(&mut self, p: &[u16], data: &[u8]) -> Option<()> {
        let param = |i| usize::from(p.get(i).copied().unwrap_or(0));
        let end = data.iter().position(|&b| !(32..48).contains(&b))?;
        if end > 2
            || !(48..=126).contains(&data[end])
            || param(2) > 2
            || param(5) > 2
            || param(7) > 1
        {
            return None;
        }
        let name = &data[..=end];
        let latin = param(7) == 1;
        let (start, limit) = if latin {
            (param(1), 96)
        } else {
            (param(1).max(1), 95)
        };
        let slot = match param(0) {
            0 => self
                .dec
                .fonts
                .iter()
                .position(|f| {
                    f.as_ref()
                        .is_some_and(|f| f.name == name && f.latin == latin)
                })
                .or_else(|| self.dec.fonts.iter().position(Option::is_none))
                .unwrap_or(0),
            n @ 1..=2 => n - 1,
            _ => return None,
        };
        let narrow = matches!(param(4), 2 | 12 | 22);
        let width = match param(3) {
            0 => {
                if narrow {
                    6
                } else {
                    10
                }
            }
            n @ 2..=4 => n + 3,
            n @ 5..=16 => n,
            _ => return None,
        };
        let height = match param(6) {
            0 if (2..=4).contains(&param(3)) => 10,
            0 => 16,
            n @ 1..=16 => n,
            _ => return None,
        };
        let mut cells = if param(2) == 1
            && let Some(old) = &self.dec.fonts[slot]
            && old.name == name
            && old.latin == latin
        {
            old.cells.clone()
        } else {
            std::array::from_fn(|_| None)
        };
        let body = &data[end + 1..];
        if !body.is_empty() {
            for (index, shape) in body.split(|&b| b == b';').enumerate() {
                if start + index >= limit {
                    return None;
                }
                let mut rows = [0u16; 16];
                for (band, part) in shape.split(|&b| b == b'/').enumerate() {
                    if band * 6 >= height || part.len() > width {
                        return None;
                    }
                    for (x, &byte) in part.iter().enumerate() {
                        if !(63..=126).contains(&byte) {
                            return None;
                        }
                        for bit in 0..6.min(height - band * 6) {
                            if (byte - 63) & (1 << bit) != 0 {
                                rows[band * 6 + bit] |= 1 << x;
                            }
                        }
                    }
                }
                cells[start + index] = Some(Arc::new(SoftGlyph {
                    rows,
                    width: width as u8,
                    height: height as u8,
                }));
            }
        }
        if param(2) == 2 {
            self.dec.fonts = Default::default();
        }
        self.dec.fonts[slot] = Some(Box::new(Font {
            name: name.to_vec(),
            latin,
            cells,
        }));
        Some(())
    }

    pub(super) fn designate(&mut self, inter: &[u8], byte: u8) {
        let set = match inter[0] {
            b'(' => CharsetIndex::G0,
            b')' | b'-' => CharsetIndex::G1,
            b'*' | b'.' => CharsetIndex::G2,
            _ => CharsetIndex::G3,
        };
        if let Some(charset) = self.designation(inter[0] >= b'-', &inter[1..], byte) {
            self.grid.cursor.charsets[set] = charset;
        }
    }

    pub(super) fn designation(&self, latin: bool, prefix: &[u8], byte: u8) -> Option<StandardCharset> {
        let soft = self.dec.fonts.iter().position(|f| {
            f.as_ref()
                .is_some_and(|f| f.latin == latin && f.name.split_last() == Some((&byte, prefix)))
        });
        Some(match (soft, latin, prefix, byte) {
            (Some(i), ..) => StandardCharset::Soft(i as u8),
            (_, true, [], b'A' | b'<') => StandardCharset::Latin1,
            (_, true, [], b'B' | b'F' | b'H' | b'L' | b'M') => StandardCharset::IsoSupplemental(byte),
            (_, true, ..) => return None,
            (_, _, [], b'A') => StandardCharset::British,
            (_, _, [], b'B' | b'1') => StandardCharset::Ascii,
            (_, _, [], b'0' | b'2') => StandardCharset::SpecialCharacterAndLineDrawing,
            (_, _, [], b'<') | (_, _, b"%", b'5') => StandardCharset::Supplemental,
            (
                _,
                _,
                [],
                b'4' | b'C' | b'5' | b'R' | b'f' | b'Q' | b'9' | b'K' | b'Y' | b'E' | 96 | b'6'
                | b'Z' | b'H' | b'7' | b'=',
            ) => StandardCharset::National(byte),
            (_, _, b"%", b'6') => StandardCharset::National(b'P'),
            (_, _, b"%", b'2') => StandardCharset::National(b'T'),
            (_, _, b"%", b'=') => StandardCharset::National(b'h'),
            (_, _, b"\"", b'>') => StandardCharset::National(b'g'),
            _ => return None,
        })
    }

    pub(super) fn soft_designation(&self, slot: u8) -> Option<(bool, &str)> {
        let font = self.dec.fonts.get(usize::from(slot))?.as_ref()?;
        Some((font.latin, std::str::from_utf8(&font.name).ok()?))
    }
}
