// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use std::ops::{Index, IndexMut};

use crate::attributes::{NamedColor, Rgb};

/// Number of terminal colors.
pub const SELECTION_BACKGROUND: usize = 269;
pub const SELECTION_FOREGROUND: usize = 270;
pub const CURSOR_TEXT: usize = 271;
pub const SPECIAL: usize = 272;
pub const COUNT: usize = SPECIAL + 5;

/// Array of indexed colors.
///
/// | Indices  | Description       |
/// | -------- | ----------------- |
/// | 0..16    | Named ANSI colors |
/// | 16..232  | Color cube        |
/// | 233..256 | Grayscale ramp    |
/// | 256      | Foreground        |
/// | 257      | Background        |
/// | 258      | Cursor            |
/// | 259..267 | Dim colors        |
/// | 267      | Bright foreground |
/// | 268      | Dim background    |
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Colors([Option<Rgb>; COUNT], pub(super) u8, pub(super) u8);

impl Default for Colors {
    fn default() -> Self {
        Self([None; COUNT], 0, 0)
    }
}

impl Colors {
    pub fn special_modes(&self) -> u8 {
        self.1
    }

    pub fn dynamic(&self, index: usize) -> bool {
        self.2 & dynamic_bit(index) != 0
    }
}

fn dynamic_bit(index: usize) -> u8 {
    match index {
        258 => 1,
        SELECTION_BACKGROUND => 2,
        SELECTION_FOREGROUND => 4,
        CURSOR_TEXT => 8,
        _ => 0,
    }
}

type ColorQuery = (String, Option<(usize, Option<Rgb>)>);

/// Capture overrides in wire order. A later set in the same read must not
/// change a queued query; only the host's base theme is resolved at delivery.
#[derive(Clone)]
pub struct ColorBatch {
    fields: Vec<ColorQuery>,
    bell: bool,
}

impl ColorBatch {
    pub fn reply(&self, default: impl Fn(usize) -> Rgb) -> String {
        use std::fmt::Write as _;
        let mut result = String::from("\x1b]21");
        for (key, value) in &self.fields {
            result.push(';');
            result.push_str(key);
            if let Some((index, color)) = value {
                let c = color.unwrap_or_else(|| default(*index));
                let _ = write!(result, "rgb:{:02x}/{:02x}/{:02x}", c.r, c.g, c.b);
            }
        }
        result.push_str(if self.bell { "\x07" } else { "\x1b\\" });
        result
    }
}

impl<T: crate::event::EventListener> super::Term<T> {
    pub(super) fn set_color_override(&mut self, index: usize, color: Option<Rgb>, dynamic: bool) {
        if self.colors[index] == color && self.colors.dynamic(index) == dynamic {
            return;
        }
        self.colors[index] = color;
        let bit = dynamic_bit(index);
        if dynamic {
            self.colors.2 |= bit;
        } else {
            self.colors.2 &= !bit;
        }

        // Cursor paint changes need a frame even when the cursor stays still.
        // prepare_damage already includes the cursor; no text cells changed.
        if index == NamedColor::Cursor as usize || index == CURSOR_TEXT {
            self.display_revision = self.display_revision.wrapping_add(1);
        } else {
            self.mark_fully_damaged();
        }
    }

    pub(super) fn apply_kitty_colors(&mut self, fields: &[&[u8]], bell: bool) {
        use crate::ansi::Handler;
        use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
        let mut queries = Vec::new();
        for field in fields {
            let Ok(field) = std::str::from_utf8(field) else {
                continue;
            };
            let (key, value) = field
                .split_once('=')
                .map_or((field, None), |(k, v)| (k, Some(v)));
            let index = match key {
                "foreground" => NamedColor::Foreground as usize,
                "background" => NamedColor::Background as usize,
                "cursor" => NamedColor::Cursor as usize,
                "cursor_text" => CURSOR_TEXT,
                "selection_background" => SELECTION_BACKGROUND,
                "selection_foreground" => SELECTION_FOREGROUND,
                _ => match key.parse::<u8>() {
                    Ok(i) if key.bytes().all(|c| c.is_ascii_digit()) => i as usize,
                    _ => {
                        if value == Some("?") && key.len() <= 256 {
                            queries
                                .push((format!("unknown={}", STANDARD_NO_PAD.encode(key)), None));
                        }
                        continue;
                    }
                },
            };
            match value {
                Some("?") => {
                    let answer =
                        (!self.colors.dynamic(index)).then_some((index, self.colors[index]));
                    queries.push((format!("{key}="), answer));
                }
                None => self.reset_color(index),
                Some("") if dynamic_bit(index) != 0 => {
                    self.set_color_override(index, None, true);
                }
                Some(spec) => {
                    if let Some(rgb) = crate::ansi::osc::xparse_color(spec.as_bytes()) {
                        self.set_color(index, rgb);
                    }
                }
            }
        }
        if !queries.is_empty() {
            self.event_proxy
                .send_event(crate::event::Event::ColorBatch(ColorBatch {
                    fields: queries,
                    bell,
                }));
        }
    }
}

impl Index<usize> for Colors {
    type Output = Option<Rgb>;

    #[inline]
    fn index(&self, index: usize) -> &Self::Output {
        &self.0[index]
    }
}

impl IndexMut<usize> for Colors {
    #[inline]
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        &mut self.0[index]
    }
}

impl Index<NamedColor> for Colors {
    type Output = Option<Rgb>;

    #[inline]
    fn index(&self, index: NamedColor) -> &Self::Output {
        &self.0[index as usize]
    }
}

impl IndexMut<NamedColor> for Colors {
    #[inline]
    fn index_mut(&mut self, index: NamedColor) -> &mut Self::Output {
        &mut self.0[index as usize]
    }
}
