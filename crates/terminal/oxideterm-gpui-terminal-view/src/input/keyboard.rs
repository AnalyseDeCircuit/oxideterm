//! The wire identity and the committed text are independent. Only the
//! former can be retained between key-down and key-up.
use std::fmt::Write as _;

use super::*;
use gpui::{Keystroke, NativeKey};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KittyKeyEventType {
    Press = 1,
    Repeat = 2,
    Release = 3,
}

#[derive(Clone, Copy)]
struct KittyCode {
    number: u32,
    suffix: char,
    shifted: Option<char>,
    base: Option<char>,
}

impl KittyCode {
    fn new(number: u32, suffix: char) -> Self {
        Self {
            number,
            suffix,
            shifted: None,
            base: None,
        }
    }

    fn encode(self, key: &Keystroke, mode: TermMode, event: KittyKeyEventType) -> String {
        let mut out = String::with_capacity(32);
        let _ = write!(out, "\x1b[{}", self.number);
        if let Some(shifted) = self
            .shifted
            .filter(|_| key.modifiers.shift || NativeKey::current().shift)
        {
            let _ = write!(out, ":{}", shifted as u32);
        } else if self.base.is_some() {
            out.push(':');
        }
        if let Some(base) = self.base {
            let _ = write!(out, ":{}", base as u32);
        }
        let _ = write!(out, ";{}", modifier_code(key));
        if mode.contains(TermMode::REPORT_EVENT_TYPES) {
            let _ = write!(out, ":{}", event as u8);
        }
        if event != KittyKeyEventType::Release
            && mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC | TermMode::REPORT_ASSOCIATED_TEXT)
            && self.suffix == 'u'
            && !key.modifiers.control
            && !key.modifiers.platform
            && let Some(text) = key.key_char.as_deref().filter(|s| printable(s))
        {
            out.push(';');
            append_text(&mut out, text);
        }
        out.push(self.suffix);
        out
    }
}

fn printable(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

fn append_text(out: &mut String, text: &str) {
    for (i, c) in text.chars().enumerate() {
        if i != 0 {
            out.push(':');
        }
        let _ = write!(out, "{}", c as u32);
    }
}

/// Only text input callbacks use this path. Pasted and programmatic bytes
/// have independent framing and must never become keyboard reports.
pub fn encoded_commit(mode: TermMode, text: &str) -> Option<String> {
    if mode.contains(TermMode::WIN32_INPUT) {
        return None;
    }
    if mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC | TermMode::REPORT_ASSOCIATED_TEXT) {
        if !printable(text) {
            return None;
        }
        let mut out = String::with_capacity(12 + text.len() * 3);
        out.push_str("\x1b[0;;");
        append_text(&mut out, text);
        out.push('u');
        return Some(out);
    }
    if mode.contains(TermMode::MODIFY_OTHER_KEYS_UNMODIFIED)
        && !mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL)
        && printable(text)
    {
        let mut out = String::with_capacity(text.len() * 10);
        for ch in text.chars() {
            append_xterm(&mut out, mode, 1, ch as u32);
        }
        return Some(out);
    }
    None
}

pub(super) fn append_xterm(out: &mut String, mode: TermMode, modifier: u32, code: u32) {
    if mode.contains(TermMode::FORMAT_OTHER_KEYS_CSI_U) {
        let _ = write!(out, "\x1b[{code};{modifier}u");
    } else {
        let _ = write!(out, "\x1b[27;{modifier};{code}~");
    }
}

pub fn modifier_code(key: &Keystroke) -> u32 {
    let native = NativeKey::current();
    let m = key.modifiers;
    let mut flags = u32::from(m.shift || native.shift)
        | (u32::from(m.alt) << 1)
        | (u32::from(m.control) << 2)
        | (u32::from(m.platform) << 3)
        | (u32::from(native.caps_lock) << 6)
        | (u32::from(native.num_lock) << 7);
    if native.hyper {
        flags |= 16;
    }
    if native.meta {
        flags |= 32;
    }
    flags + 1
}

fn keypad(name: &str) -> Option<u32> {
    let pad = name
        .strip_prefix("kp_")
        .or_else(|| name.strip_prefix("numpad"))
        .or_else(|| name.strip_prefix("kp"))?;
    Some(match pad {
        d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
            57399 + (pad.as_bytes()[0] - b'0') as u32
        }
        "decimal" => 57409,
        "divide" => 57410,
        "multiply" => 57411,
        "subtract" => 57412,
        "add" => 57413,
        "enter" => 57414,
        "equal" => 57415,
        "separator" => 57416,
        "left" => 57417,
        "right" => 57418,
        "up" => 57419,
        "down" => 57420,
        "pageup" | "prior" => 57421,
        "pagedown" | "next" => 57422,
        "home" => 57423,
        "end" => 57424,
        "insert" => 57425,
        "delete" => 57426,
        "begin" => 57427,
        _ => return None,
    })
}

fn functional(name: &str) -> Option<u32> {
    Some(match name {
        "capslock" | "caps_lock" => 57358,
        "scrolllock" | "scroll_lock" => 57359,
        "numlock" | "num_lock" => 57360,
        "print" | "printscreen" => 57361,
        "pause" | "break" => 57362,
        "menu" | "contextmenu" => 57363,
        "mediaplay" | "xf86audioplay" => 57428,
        "mediapause" | "xf86audiopause" => 57429,
        "mediaplaypause" => 57430,
        "mediareverse" => 57431,
        "mediastop" | "xf86audiostop" => 57432,
        "mediafastforward" | "xf86audioforward" => 57433,
        "mediarewind" | "xf86audiorewind" => 57434,
        "medianext" | "mediatracknext" | "xf86audionext" => 57435,
        "mediaprevious" | "mediatrackprevious" | "xf86audioprev" => 57436,
        "mediarecord" | "xf86audiorecord" => 57437,
        "volumedown" | "audiovolumedown" | "xf86audiolowervolume" => 57438,
        "volumeup" | "audiovolumeup" | "xf86audioraisevolume" => 57439,
        "mute" | "audiovolumemute" | "xf86audiomute" => 57440,
        "shift_l" => 57441,
        "control_l" => 57442,
        "alt_l" => 57443,
        "super_l" => 57444,
        "hyper_l" => 57445,
        "meta_l" => 57446,
        "shift_r" => 57447,
        "control_r" => 57448,
        "alt_r" => 57449,
        "super_r" => 57450,
        "hyper_r" => 57451,
        "meta_r" => 57452,
        "iso_level3_shift" => 57453,
        "iso_level5_shift" => 57454,
        _ => {
            let n = name.strip_prefix('f')?.parse::<u32>().ok()?;
            if !(13..=35).contains(&n) {
                return None;
            }
            57376 + n - 13
        }
    })
}

fn single(s: &str) -> Option<char> {
    let c = s.chars().next()?;
    (c.len_utf8() == s.len() && !c.is_control()).then_some(c)
}

fn character(key: &Keystroke, native: NativeKey) -> Option<char> {
    if key.key == "space" {
        return Some(' ');
    }
    let typed = key.key_char.as_deref().and_then(single);
    native.unshifted.or_else(|| {
        if !key.modifiers.alt
            && !key.modifiers.control
            && let Some(ch) = typed.filter(|ch| !ch.is_ascii())
        {
            return ch.to_lowercase().next();
        }
        single(&key.key)
            .map(|c| c.to_ascii_lowercase())
            .or_else(|| typed.map(|c| c.to_ascii_lowercase()))
    })
}

fn kitty_code(key: &Keystroke, mode: TermMode, event: KittyKeyEventType) -> Option<KittyCode> {
    let all = mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC);
    let disambiguate = all || mode.contains(TermMode::DISAMBIGUATE_ESC_CODES);
    let events = mode.contains(TermMode::REPORT_EVENT_TYPES);
    if !disambiguate && !events {
        return None;
    }
    if event == KittyKeyEventType::Release && !events {
        return None;
    }
    let m = key.modifiers;
    let native = NativeKey::current();
    let chord = m.control || m.alt || m.platform || native.hyper || native.meta;
    let name = native.name.unwrap_or(&key.key);
    if disambiguate && let Some(n) = keypad(name) {
        return Some(if n == 57427 {
            KittyCode::new(1, 'E')
        } else {
            KittyCode::new(n, 'u')
        });
    }
    let name = key.key.as_str();
    if let Some(suffix) = navigation_suffix(name).or_else(|| ss3_function_suffix(name)) {
        // CSI R is a cursor report. Only legacy keyboards use SS3 R for F3.
        return Some(if name == "f3" {
            KittyCode::new(13, '~')
        } else {
            KittyCode::new(1, suffix)
        });
    }
    if let Some(number) =
        csi_tilde_number(name).or_else(|| function_key_csi_number(name).filter(|n| *n <= 24))
    {
        return Some(KittyCode::new(number, '~'));
    }
    if let Some(number) = functional(name) {
        if number >= 57441 && !all {
            return None;
        }
        return Some(KittyCode::new(number, 'u'));
    }
    let shift = m.shift || native.shift;
    match name {
        "escape" if disambiguate => return Some(KittyCode::new(27, 'u')),
        "enter" | "backspace" | "back" | "tab" => {
            if !all && (!disambiguate || (!shift && !chord) || event == KittyKeyEventType::Release)
            {
                return None;
            }
            return Some(KittyCode::new(
                match name {
                    "enter" => 13,
                    "tab" => 9,
                    _ => 127,
                },
                'u',
            ));
        }
        _ if !all && (!disambiguate || !chord) => return None,
        _ => {}
    }
    let ch = character(key, native)?;
    let mut code = KittyCode::new(ch as u32, 'u');
    if mode.contains(TermMode::REPORT_ALTERNATE_KEYS) {
        if shift {
            code.shifted = native
                .shifted
                .or_else(|| key.key_char.as_deref().and_then(single))
                .or_else(|| ch.is_ascii_lowercase().then(|| ch.to_ascii_uppercase()))
                .filter(|c| *c != ch);
        }
        code.base = native.base.filter(|c| *c != ch);
    }
    Some(code)
}

pub fn kitty_keyboard_escape_sequence(
    key: &Keystroke,
    mode: &TermMode,
    event: KittyKeyEventType,
) -> Option<Cow<'static, str>> {
    let code = kitty_code(key, *mode, event)?;
    Some(Cow::Owned(code.encode(key, *mode, event)))
}

#[derive(Clone, Copy)]
enum Release {
    Kitty(KittyCode),
    Windows,
}

pub struct EncodedKey {
    pub bytes: Cow<'static, str>,
    release: Option<Release>,
}

impl EncodedKey {
    /// Plugins and command tracking see logical input. Do not decode a wire
    /// sequence or allocate a second copy of ordinary text.
    pub fn logical<'a>(
        &'a self,
        key: &'a Keystroke,
        mode: TermMode,
        back: TerminalBackspaceSequence,
        delete: TerminalDeleteSequence,
    ) -> Cow<'a, str> {
        if self.release.is_none()
            && !mode.intersects(
                TermMode::MODIFY_OTHER_KEYS
                    | TermMode::MODIFY_OTHER_KEYS_ALL
                    | TermMode::MODIFY_OTHER_KEYS_UNMODIFIED,
            )
        {
            return Cow::Borrowed(&self.bytes);
        }
        let m = TerminalKeyModifiers::from_keystroke(key);
        if !m.control
            && !m.alt
            && !m.platform
            && let Some(text) = key.key_char.as_deref().filter(|s| printable(s))
        {
            return Cow::Borrowed(text);
        }
        if let Some(sequence) = basic_key_sequence(&key.key, m, back) {
            return sequence;
        }
        if let Some(sequence) = control_key_sequence(&key.key, m) {
            return sequence;
        }
        if let Some(sequence) = editing_key_sequence(&key.key, m, delete) {
            return sequence;
        }
        if matches!(self.release, Some(Release::Windows)) {
            return navigation_key_sequence(&key.key, &mode, m)
                .or_else(|| function_key_sequence(&key.key, m))
                .or_else(|| modified_key_sequence(&key.key, m))
                .unwrap_or_else(|| Cow::Borrowed(""));
        }
        Cow::Borrowed(&self.bytes)
    }
}

pub fn encode_key(
    key: &Keystroke,
    mode: TermMode,
    alt_escape: bool,
    back: TerminalBackspaceSequence,
    delete: TerminalDeleteSequence,
    event: KittyKeyEventType,
) -> Option<EncodedKey> {
    if mode.contains(TermMode::WIN32_INPUT) {
        if event != KittyKeyEventType::Release
            && key.modifiers.control
            && key.modifiers.alt
            && key.key_char.is_some()
        {
            return None;
        }
        if let Some(bytes) = win32_key_sequence(key, event) {
            return Some(EncodedKey {
                bytes,
                release: Some(Release::Windows),
            });
        }
    } else if mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL)
        && let Some(code) = kitty_code(key, mode, event)
    {
        return Some(EncodedKey {
            bytes: Cow::Owned(code.encode(key, mode, event)),
            release: Some(Release::Kitty(code)),
        });
    }
    if event == KittyKeyEventType::Release
        || (key.key.len() >= 5 && matches!(functional(&key.key), Some(57441..=57454)))
    {
        return None;
    }
    legacy_sequence(key, &mode, alt_escape, back, delete).map(|bytes| EncodedKey {
        bytes,
        release: None,
    })
}

#[derive(Default)]
pub struct ReportedKeys {
    keys: Vec<HeldKey>,
}

struct HeldKey {
    physical: u32,
    fallback: String,
    source: Option<gpui::EntityId>,
    mode: TermMode,
    release: Option<Release>,
    forwarded: bool,
}

impl ReportedKeys {
    pub fn clear(&mut self) {
        self.keys.clear();
    }
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn index(&self, key: &Keystroke, source: Option<gpui::EntityId>) -> Option<usize> {
        let physical = NativeKey::current().physical;
        self.keys.iter().position(|k| {
            k.source == source && k.physical == physical && (physical != 0 || k.fallback == key.key)
        })
    }

    pub fn forget(&mut self, key: &Keystroke, source: Option<gpui::EntityId>) {
        if let Some(i) = self.index(key, source) {
            self.keys.swap_remove(i);
        }
    }

    pub fn delivered(
        &mut self,
        key: &Keystroke,
        mode: TermMode,
        encoded: &EncodedKey,
        source: Option<gpui::EntityId>,
        forwarded: bool,
    ) {
        let mut release = encoded.release;
        if let Some(Release::Kitty(_)) = release
            && (!mode.contains(TermMode::REPORT_EVENT_TYPES)
                || (!mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC)
                    && matches!(key.key.as_str(), "enter" | "backspace" | "back" | "tab")
                    && NativeKey::current().name.is_none()))
        {
            release = None;
        }
        if release.is_none() && !forwarded {
            return;
        }
        let physical = NativeKey::current().physical;
        if let Some(i) = self.index(key, source) {
            self.keys[i].release = release;
            self.keys[i].forwarded |= forwarded;
            self.keys[i].mode = mode;
            return;
        }
        // A swallowed key-up must not allow an unbounded number of stale entries.
        if self.keys.len() >= 128 {
            self.keys.clear();
        }
        self.keys.push(HeldKey {
            physical,
            fallback: if physical == 0 {
                key.key.clone()
            } else {
                String::new()
            },
            source,
            mode,
            release,
            forwarded,
        });
    }

    pub fn release(
        &mut self,
        key: &Keystroke,
        mode: TermMode,
        source: Option<gpui::EntityId>,
    ) -> (Option<Cow<'static, str>>, bool) {
        let Some(i) = self.index(key, source) else {
            return (None, false);
        };
        let held = self.keys.swap_remove(i);
        if (held.mode ^ mode).intersects(
            TermMode::ALT_SCREEN | TermMode::WIN32_INPUT | TermMode::KITTY_KEYBOARD_PROTOCOL,
        ) {
            return (None, held.forwarded);
        }
        let wire = match held.release {
            Some(Release::Kitty(code)) => Some(Cow::Owned(code.encode(
                key,
                mode,
                KittyKeyEventType::Release,
            ))),
            Some(Release::Windows) => win32_key_sequence(key, KittyKeyEventType::Release),
            None => None,
        };
        (wire, held.forwarded)
    }
}
