// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

use std::str;

use log::debug;

use super::{CursorShape, Handler, NamedColor, Rgb};

#[derive(PartialEq, Eq, Hash)]
pub struct Hyperlink {
    /// Identifier for the given hyperlink.
    pub id: Option<String>,
    /// Resource identifier of the hyperlink.
    pub uri: String,
}

impl std::fmt::Debug for Hyperlink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hyperlink([redacted])")
    }
}

/// Parse colors in XParseColor format.
pub(crate) fn xparse_color(color: &[u8]) -> Option<Rgb> {
    if !color.is_empty() && color[0] == b'#' {
        parse_legacy_color(&color[1..])
    } else if color.len() >= 4 && &color[..4] == b"rgb:" {
        parse_rgb_color(&color[4..])
    } else if let Some(raw) = color.strip_prefix(b"rgbi:") {
        let mut parts = str::from_utf8(raw).ok()?.split('/');
        let mut channel = || {
            let n = parts.next()?.parse::<f64>().ok()?;
            (0.0..=1.0).contains(&n).then(|| (n * 255.).round() as u8)
        };
        let rgb = Rgb {
            r: channel()?,
            g: channel()?,
            b: channel()?,
        };
        parts.next().is_none().then_some(rgb)
    } else {
        named_color(color)
    }
}

fn named_color(raw: &[u8]) -> Option<Rgb> {
    if raw.len() > 64 || !raw.is_ascii() {
        return None;
    }
    let name = str::from_utf8(raw)
        .ok()?
        .replace(' ', "")
        .to_ascii_lowercase();
    let code: u32 = match name.as_str() {
        "black" => 0,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" | "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "gray" | "grey" => 0xbebebe,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "orange" => 0xffa500,
        "purple" => 0xa020f0,
        "pink" => 0xffc0cb,
        "brown" => 0xa52a2a,
        "navy" | "navyblue" => 0x000080,
        "maroon" => 0xb03060,
        "gold" => 0xffd700,
        "lightblue" => 0xadd8e6,
        "darkblue" => 0x00008b,
        "darkgreen" => 0x006400,
        "darkred" => 0x8b0000,
        "violet" => 0xee82ee,
        "steelblue" => 0x4682b4,
        "lightgreen" => 0x90ee90,
        _ => {
            let n = name
                .strip_prefix("gray")
                .or_else(|| name.strip_prefix("grey"))?
                .parse::<u8>()
                .ok()?;
            if n > 100 {
                return None;
            }
            (u32::from(n) * 255 + 50) / 100 * 0x010101
        }
    };
    Some(Rgb {
        r: (code >> 16) as u8,
        g: (code >> 8) as u8,
        b: code as u8,
    })
}

/// Parse colors in `rgb:r(rrr)/g(ggg)/b(bbb)` format.
fn parse_rgb_color(color: &[u8]) -> Option<Rgb> {
    let mut colors = str::from_utf8(color).ok()?.split('/');
    let (r, g, b) = (colors.next()?, colors.next()?, colors.next()?);
    if colors.next().is_some() {
        return None;
    }

    // Scale values instead of filling with `0`s.
    let scale = |input: &str| {
        if input.is_empty()
            || input.len() > 4
            || !input.as_bytes().iter().all(u8::is_ascii_hexdigit)
        {
            None
        } else {
            let max = u32::pow(16, input.len() as u32) - 1;
            let value = u32::from_str_radix(input, 16).ok()?;
            Some((255 * value / max) as u8)
        }
    };

    Some(Rgb {
        r: scale(r)?,
        g: scale(g)?,
        b: scale(b)?,
    })
}

/// Parse colors in `#r(rrr)g(ggg)b(bbb)` format.
fn parse_legacy_color(color: &[u8]) -> Option<Rgb> {
    if !matches!(color.len(), 3 | 6 | 9 | 12) || !color.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let item_len = color.len() / 3;

    // Truncate/Fill to two byte precision.
    let color_from_slice = |slice: &[u8]| {
        let col = usize::from_str_radix(str::from_utf8(slice).ok()?, 16).ok()? << 4;
        Some((col >> (4 * slice.len().saturating_sub(1))) as u8)
    };

    Some(Rgb {
        r: color_from_slice(&color[0..item_len])?,
        g: color_from_slice(&color[item_len..item_len * 2])?,
        b: color_from_slice(&color[item_len * 2..])?,
    })
}

pub(super) fn parse_number(input: &[u8]) -> Option<u8> {
    if input.is_empty() {
        return None;
    }
    let mut num: u8 = 0;
    for c in input {
        let c = *c as char;
        let digit = c.to_digit(10)?;
        num = num.checked_mul(10).and_then(|v| v.checked_add(digit as u8))?;
    }
    Some(num)
}

fn palette_index(code: &[u8], value: &[u8]) -> Option<(usize, usize)> {
    let n: usize = str::from_utf8(value).ok()?.parse().ok()?;
    let index = match (code, n) {
        (b"4" | b"104", 0..=255) => n,
        (b"4" | b"104", 256..=260) => crate::screen::color::SPECIAL + n - 256,
        (b"5" | b"105", 0..=4) => crate::screen::color::SPECIAL + n,
        _ => return None,
    };
    Some((n, index))
}

#[inline]
pub(super) fn dispatch(handler: &mut impl Handler, params: &[&[u8]], bell_terminated: bool) {
    use crate::event::NotificationWhen;
    use crate::screen::color::{SELECTION_BACKGROUND, SELECTION_FOREGROUND, SPECIAL};
    let terminator = if bell_terminated { "\x07" } else { "\x1b\\" };

    // OSC payloads can contain clipboard text, tokens or private URLs.
    fn unhandled(params: &[&[u8]]) {
        debug!("unhandled OSC ({} fields)", params.len());
    }

    if params.is_empty() || params[0].is_empty() {
        return;
    }

    match params[0] {
        b"1337" if params.get(1) == Some(&b"ReportCellSize".as_slice()) => handler.report_iterm_cell(terminator),
        b"5522" => handler.mime_clipboard(params),
        b"7577" if params.len() == 2 => handler.resume_program(params[1]),
        b"7501" | b"3008" | b"133" | b"633" => handler.program_activity(params),
        b"9" if params.get(1) == Some(&b"4".as_slice()) => handler.program_activity(params),
        // Never forward remote text, identifiers, links or buttons to the desktop.
        b"9" if params.len() >= 2 && !params[1].is_empty() => {
            // Numeric subcommands belong to ConEmu (e.g. OSC 9;4 progress).
            if params.len() == 2 || !params[1].iter().all(u8::is_ascii_digit) {
                handler.request_notification(&[], NotificationWhen::Always, true, true);
            }
        },
        b"777" if params.get(1) == Some(&b"notify".as_slice()) && params[2..].iter().any(|field| !field.is_empty()) => {
            handler.request_notification(&[], NotificationWhen::Always, true, true);
        },
        b"99" if params.len() >= 3 && params[1].len() <= 1024 => {
            let mut when = NotificationWhen::Always;
            let mut id = &[][..];
            let mut done = true;
            for field in params[1].split(|b| *b == b':') {
                match field {
                    b"p=title" | b"p=body" | b"d=1" | b"o=always" => (),
                    b"o=unfocused" => when = when.max(NotificationWhen::Unfocused),
                    b"o=invisible" => when = NotificationWhen::Invisible,
                    b"d=0" => done = false,
                    _ if field.starts_with(b"i=") => {
                        id = &field[2..];
                        if id.len() > 64 { return; }
                    },
                    // Only the final title/body chunk may trigger attention.
                    _ if field.starts_with(b"p=") || field.starts_with(b"d=") || field.starts_with(b"o=") => return,
                    _ => (),
                }
            }
            handler.request_notification(id, when, done, params[2..].iter().any(|field| !field.is_empty()));
        },
        // VT520 uses the same number for a title. Only a color expression
        // or a recognized bare reset key belongs to the Kitty extension.
        b"21" if params[1..].iter().any(|field| field.contains(&b'='))
            || params.get(1).is_some_and(|v| matches!(*v,b"foreground"|b"background"|b"selection_background"|b"selection_foreground"|b"cursor"|b"cursor_text") || parse_number(v).is_some()) => {
            handler.kitty_colors(&params[1..], bell_terminated);
        },
        b"0" | b"2" | b"21" => {
            if params.len() >= 2 {
                let mut fields = params[1..].iter().filter_map(|field| str::from_utf8(field).ok());
                let first = fields.next().unwrap_or_default();
                let title = if params.len() == 2 {
                    first.trim().to_owned()
                } else {
                    let mut title = String::with_capacity(params[1..].iter().map(|f| f.len() + 1).sum());
                    title.push_str(first);
                    for field in fields {
                        title.push(';');
                        title.push_str(field);
                    }
                    let start = title.len() - title.trim_start().len();
                    title.drain(..start);
                    title.truncate(title.trim_end().len());
                    title
                };
                handler.set_title(Some(title));
                return;
            }
            unhandled(params);
        },

        b"6" | b"106" if params.len() == 3 => {
            if let (Some(slot), Some(flag)) = (parse_number(params[1]), parse_number(params[2])) {
                handler.special_color_mode(slot, flag != 0);
            }
        },
        b"4" | b"5" if params.len() % 2 == 1 => {
            for chunk in params[1..].as_chunks::<2>().0 {
                let Some((number,index)) = palette_index(params[0], chunk[0]) else { continue };
                if let Some(c) = xparse_color(chunk[1]) {
                    handler.set_color(index, c);
                } else if chunk[1] == b"?" {
                    let prefix = format!("{};{number}", params[0][0] as char);
                    handler.dynamic_color_sequence(prefix, index, terminator);
                }
            }
        },

        // Hyperlink.
        b"8" if params.len() > 2 => {
            let link_params = params[1];

            // NOTE: The escape sequence is of form 'OSC 8 ; params ; URI ST', where
            // URI is URL-encoded. However `;` is a special character and might be
            // passed as is, thus we need to rebuild the URI.
            let mut uri = str::from_utf8(params[2]).unwrap_or_default().to_string();
            for param in params[3..].iter() {
                uri.push(';');
                uri.push_str(str::from_utf8(param).unwrap_or_default());
            }

            // The OSC 8 escape sequence must be stopped when getting an empty `uri`.
            if uri.is_empty() {
                handler.set_hyperlink(None);
                return;
            }

            // Link parameters are in format of `key1=value1:key2=value2`. Currently only
            // key `id` is defined.
            let id = link_params
                .split(|&b| b == b':')
                .find_map(|kv| kv.strip_prefix(b"id="))
                .and_then(|kv| str::from_utf8(kv).ok().map(|e| e.to_owned()));

            handler.set_hyperlink(Some(Hyperlink { id, uri }));
        },

        b"10" | b"11" | b"12" | b"17" | b"19" => {
            let first = parse_number(params[0]).unwrap_or(10);
            for (code, param) in (first..=19).zip(&params[1..]) {
                let index = match code {
                    10..=12 => NamedColor::Foreground as usize + code as usize - 10,
                    17 => SELECTION_BACKGROUND,
                    19 => SELECTION_FOREGROUND,
                    _ => continue,
                };
                if let Some(color) = xparse_color(param) {
                    handler.set_color(index, color);
                } else if param == b"?" {
                    handler.dynamic_color_sequence(code.to_string(), index, terminator);
                }
            }
        },

        // Set mouse cursor shape.
        b"22" if params.len() == 2 => {
            if let Ok(shape) = str::from_utf8(params[1]) {
                handler.mouse_pointer(shape);
            }
        },

        // Set cursor style.
        b"50" => {
            if params.len() >= 2
                && params[1].len() >= 13
                && params[1][0..12] == *b"CursorShape="
            {
                let shape = match params[1][12] as char {
                    '0' => CursorShape::Block,
                    '1' => CursorShape::Beam,
                    '2' => CursorShape::Underline,
                    _ => return unhandled(params),
                };
                handler.set_cursor_shape(shape);
                return;
            }
            unhandled(params);
        },

        // Set clipboard.
        b"52" => {
            if params.len() != 3 {
                return unhandled(params);
            }

            let clipboard = params[1].first().unwrap_or(&b'c');
            match params[2] {
                b"?" => handler.clipboard_load(*clipboard, terminator),
                base64 => handler.clipboard_store(*clipboard, base64),
            }
        },

        b"104" | b"105" => {
            if params.len() == 1 || params[1].is_empty() {
                for i in if params[0] == b"104" { 0..256 } else { SPECIAL..SPECIAL+5 } {
                    handler.reset_color(i);
                }
            } else {
                for param in &params[1..] {
                    if let Some((_, index)) = palette_index(params[0], param) {
                        handler.reset_color(index);
                    }
                }
            }
        },
        b"117" => handler.reset_color(SELECTION_BACKGROUND),
        b"119" => handler.reset_color(SELECTION_FOREGROUND),

        // Reset foreground color.
        b"110" => handler.reset_color(NamedColor::Foreground as usize),

        // Reset background color.
        b"111" => handler.reset_color(NamedColor::Background as usize),

        // Reset text cursor color.
        b"112" => handler.reset_color(NamedColor::Cursor as usize),

        _ => unhandled(params),
    }
}
