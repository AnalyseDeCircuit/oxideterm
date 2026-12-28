// Terminal input encoding follows public VT/xterm/Kitty control-sequence
// protocols. Keep this module protocol-driven so key and mouse tables stay
// auditable and do not grow into vendor-specific copied blocks.

use std::borrow::Cow;

use gpui::{MouseButton, ScrollDelta, ScrollEvent, px};
use oxideterm_settings::{TerminalBackspaceSequence, TerminalDeleteSequence};
use oxideterm_terminal_emulator::{TermMode, TerminalCursorShape};

use crate::selection::TerminalPoint;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalBlinkMode {
    Off,
    TerminalControlled,
    On,
}

pub enum MouseFormat {
    Sgr,
    Normal { utf8: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalScrollAction {
    PageUp,
    PageDown,
    LineUp,
    LineDown,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalShortcut {
    Copy,
    SelectAll,
    CopyAll,
    Paste,
    Terminate,
    Kill,
    WordBackward,
    WordForward,
    SuggestPrevious,
    SuggestNext,
    PageUp,
    PageDown,
    LineUp,
    LineDown,
    Top,
    Bottom,
}

pub struct TerminalKeybindings {
    pub bindings: Vec<(gpui::KeyBinding, TerminalShortcut)>,
    pub normalize: fn(&gpui::Keystroke) -> Option<gpui::Keystroke>,
}
impl gpui::Global for TerminalKeybindings {}
impl TerminalKeybindings {
    pub fn resolve(&self, key: &gpui::Keystroke) -> Option<TerminalShortcut> {
        let key = (self.normalize)(key)?;
        self.bindings
            .iter()
            .find(|(binding, _)| {
                binding
                    .keystrokes()
                    .first()
                    .is_some_and(|binding| key.should_match(binding))
            })
            .map(|(_, action)| *action)
    }
}

impl TerminalShortcut {
    pub const BINDINGS: &'static [(&'static str, Self)] = &[
        ("terminal.copy", Self::Copy),
        ("terminal.selectAll", Self::SelectAll),
        ("terminal.copyAll", Self::CopyAll),
        ("terminal.paste", Self::Paste),
        ("terminal.copyAlternate", Self::Copy),
        ("terminal.pasteAlternate", Self::Paste),
        ("terminal.terminateTask", Self::Terminate),
        ("terminal.killTask", Self::Kill),
        ("terminal.wordBackward", Self::WordBackward),
        ("terminal.wordForward", Self::WordForward),
        ("terminal.suggestPrevious", Self::SuggestPrevious),
        ("terminal.suggestNext", Self::SuggestNext),
        ("terminal.scrollPageUp", Self::PageUp),
        ("terminal.scrollPageDown", Self::PageDown),
        ("terminal.scrollLineUp", Self::LineUp),
        ("terminal.scrollLineDown", Self::LineDown),
        ("terminal.scrollTop", Self::Top),
        ("terminal.scrollBottom", Self::Bottom),
        // Prefer existing explicit terminal bindings over the Windows paste default.
        ("terminal.pasteWindows", Self::Paste),
    ];

    pub fn scroll_action(self) -> Option<TerminalScrollAction> {
        Some(match self {
            Self::LineUp => TerminalScrollAction::LineUp,
            Self::LineDown => TerminalScrollAction::LineDown,
            Self::PageUp => TerminalScrollAction::PageUp,
            Self::PageDown => TerminalScrollAction::PageDown,
            Self::Top => TerminalScrollAction::Top,
            Self::Bottom => TerminalScrollAction::Bottom,
            _ => return None,
        })
    }
}

pub fn paste_needs_confirmation(text: &str) -> bool {
    text.contains(['\r', '\n'])
}

pub fn oxideterm_terminal_scroll_action(
    keystroke: &gpui::Keystroke,
) -> Option<TerminalScrollAction> {
    let modifiers = keystroke.modifiers;
    let shift_only = modifiers.shift && !modifiers.control && !modifiers.alt && !modifiers.platform;
    let platform_only =
        modifiers.platform && !modifiers.shift && !modifiers.control && !modifiers.alt;

    match keystroke.key.as_str() {
        "pageup" if shift_only => Some(TerminalScrollAction::PageUp),
        "pagedown" if shift_only => Some(TerminalScrollAction::PageDown),
        "up" if shift_only => Some(TerminalScrollAction::LineUp),
        "down" if shift_only => Some(TerminalScrollAction::LineDown),
        "home" if shift_only => Some(TerminalScrollAction::Top),
        "end" if shift_only => Some(TerminalScrollAction::Bottom),
        "up" if platform_only => Some(TerminalScrollAction::PageUp),
        "down" if platform_only => Some(TerminalScrollAction::PageDown),
        _ => None,
    }
}

pub fn terminal_scroll_delta(scroll_lines: i32) -> i32 {
    scroll_lines
}

pub fn should_blink_cursor_for_mode(
    mode: TerminalBlinkMode,
    focused: bool,
    terminal_enabled: bool,
    alt_screen: bool,
    cursor_shape: TerminalCursorShape,
) -> bool {
    focused
        && !alt_screen
        && cursor_shape != TerminalCursorShape::Hidden
        && match mode {
            TerminalBlinkMode::Off => false,
            TerminalBlinkMode::TerminalControlled => terminal_enabled,
            TerminalBlinkMode::On => true,
        }
}

/// Pixel reports are relative to the text area, never the window or a snapped cell.
pub fn pixel_mouse_point(x: f32, y: f32, scale: f32, width: f32, height: f32) -> TerminalPoint {
    let coordinate = |v: f32, extent: f32| {
        ((v * scale).floor().max(0.) as usize)
            .min(((extent * scale).ceil() as usize).saturating_sub(1))
    };
    TerminalPoint {
        col: coordinate(x, width),
        row: coordinate(y, height),
    }
}

impl MouseFormat {
    fn from_mode(mode: TermMode) -> Self {
        if mode.intersects(TermMode::SGR_MOUSE | TermMode::PIXEL_MOUSE) {
            MouseFormat::Sgr
        } else {
            MouseFormat::Normal {
                utf8: mode.contains(TermMode::UTF8_MOUSE),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalMouseButtonCode(u8);

impl TerminalMouseButtonCode {
    const LEFT: Self = Self(0);
    const MIDDLE: Self = Self(1);
    const RIGHT: Self = Self(2);
    const LEFT_MOVE: Self = Self(32);
    const MIDDLE_MOVE: Self = Self(33);
    const RIGHT_MOVE: Self = Self(34);
    const POINTER_MOVE: Self = Self(35);
    const SCROLL_UP: Self = Self(64);
    const SCROLL_DOWN: Self = Self(65);
}

impl TerminalMouseButtonCode {
    fn from_move_button(button: Option<MouseButton>) -> Option<Self> {
        match button {
            Some(MouseButton::Left) => Some(Self::LEFT_MOVE),
            Some(MouseButton::Middle) => Some(Self::MIDDLE_MOVE),
            Some(MouseButton::Right) => Some(Self::RIGHT_MOVE),
            Some(MouseButton::Navigate(_)) => None,
            None => Some(Self::POINTER_MOVE),
        }
    }

    fn from_button(button: MouseButton) -> Option<Self> {
        match button {
            MouseButton::Left => Some(Self::LEFT),
            MouseButton::Middle => Some(Self::MIDDLE),
            MouseButton::Right => Some(Self::RIGHT),
            MouseButton::Navigate(_) => None,
        }
    }

    fn from_scroll(event: &ScrollEvent) -> Self {
        let is_positive = match event.delta {
            ScrollDelta::Pixels(pixels) => pixels.y > px(0.0),
            ScrollDelta::Lines(lines) | ScrollDelta::Pages(lines) => lines.y > 0.0,
        };

        if is_positive {
            Self::SCROLL_UP
        } else {
            Self::SCROLL_DOWN
        }
    }
}

pub fn mouse_mode(mode: TermMode, shift: bool) -> bool {
    mode.intersects(TermMode::MOUSE_MODE) && !shift
}

pub fn mouse_button_report(
    point: TerminalPoint,
    button: MouseButton,
    modifiers: gpui::Modifiers,
    pressed: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    if let Some(button) = TerminalMouseButtonCode::from_button(button)
        && mode.intersects(TermMode::MOUSE_MODE)
    {
        if mode.contains(TermMode::X10_MOUSE) {
            return pressed
                .then(|| {
                    mouse_report(
                        point,
                        button,
                        true,
                        Default::default(),
                        MouseFormat::from_mode(mode),
                    )
                })
                .flatten();
        }
        return mouse_report(
            point,
            button,
            pressed,
            modifiers,
            MouseFormat::from_mode(mode),
        );
    }
    None
}

pub fn mouse_moved_report(
    point: TerminalPoint,
    button: Option<MouseButton>,
    modifiers: gpui::Modifiers,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let button = TerminalMouseButtonCode::from_move_button(button)?;

    if mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG) {
        if mode.contains(TermMode::MOUSE_DRAG) && button == TerminalMouseButtonCode::POINTER_MOVE {
            None
        } else {
            mouse_report(point, button, true, modifiers, MouseFormat::from_mode(mode))
        }
    } else {
        None
    }
}

pub fn mouse_scroll_report(
    point: TerminalPoint,
    event: &ScrollEvent,
    mode: TermMode,
) -> Option<Vec<u8>> {
    if mode.contains(TermMode::X10_MOUSE) {
        return None;
    }
    if mode.intersects(TermMode::MOUSE_MODE) {
        mouse_report(
            point,
            TerminalMouseButtonCode::from_scroll(event),
            true,
            event.modifiers,
            MouseFormat::from_mode(mode),
        )
    } else {
        None
    }
}

pub fn mouse_report(
    point: TerminalPoint,
    button: TerminalMouseButtonCode,
    pressed: bool,
    modifiers: gpui::Modifiers,
    format: MouseFormat,
) -> Option<Vec<u8>> {
    let button_code = button.0 + mouse_modifier_bits(modifiers);

    match format {
        MouseFormat::Sgr => Some(
            format!(
                "\x1b[<{};{};{}{}",
                button_code,
                point.col + 1,
                point.row + 1,
                if pressed { 'M' } else { 'm' },
            )
            .into_bytes(),
        ),
        MouseFormat::Normal { utf8 } => {
            let release_code = 3 + mouse_modifier_bits(modifiers);
            normal_mouse_report(
                point,
                if pressed { button_code } else { release_code },
                utf8,
            )
        }
    }
}

fn mouse_modifier_bits(modifiers: gpui::Modifiers) -> u8 {
    let mut bits = 0;
    bits += if modifiers.shift { 4 } else { 0 };
    bits += if modifiers.alt { 8 } else { 0 };
    bits += if modifiers.control { 16 } else { 0 };
    bits
}

pub fn normal_mouse_report(point: TerminalPoint, button: u8, utf8: bool) -> Option<Vec<u8>> {
    const REPORT_PREFIX: &[u8] = b"\x1b[M";
    const REPORT_OFFSET: u8 = 32;

    let coordinate_limit = if utf8 { 2015 } else { 223 };
    if point.row >= coordinate_limit || point.col >= coordinate_limit {
        return None;
    }

    let mut msg = Vec::with_capacity(8);
    msg.extend_from_slice(REPORT_PREFIX);
    msg.push(REPORT_OFFSET + button);
    append_mouse_position(&mut msg, point.col, utf8);
    append_mouse_position(&mut msg, point.row, utf8);
    Some(msg)
}

pub fn append_mouse_position(msg: &mut Vec<u8>, position: usize, utf8: bool) {
    let encoded = 32 + 1 + position;
    if utf8 && position >= 95 {
        msg.push((0xc0 + encoded / 64) as u8);
        msg.push((0x80 + (encoded & 63)) as u8);
    } else {
        msg.push(encoded as u8);
    }
}

pub fn alt_scroll(scroll_lines: i32) -> Vec<u8> {
    let suffix = if scroll_lines > 0 { b'A' } else { b'B' };
    std::iter::repeat_n([0x1b, b'O', suffix], scroll_lines.unsigned_abs() as usize)
        .flatten()
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TerminalKeyModifiers {
    shift: bool,
    alt: bool,
    control: bool,
    platform: bool,
}

impl TerminalKeyModifiers {
    fn from_keystroke(keystroke: &gpui::Keystroke) -> Self {
        Self {
            shift: keystroke.modifiers.shift,
            alt: keystroke.modifiers.alt,
            control: keystroke.modifiers.control,
            platform: keystroke.modifiers.platform,
        }
    }

    fn is_none(self) -> bool {
        !self.shift && !self.alt && !self.control && !self.platform
    }

    fn is_shift_only(self) -> bool {
        self.shift && !self.alt && !self.control && !self.platform
    }

    fn is_alt_only(self) -> bool {
        self.alt && !self.shift && !self.control && !self.platform
    }

    fn is_ctrl_only(self) -> bool {
        self.control && !self.shift && !self.alt && !self.platform
    }

    fn is_ctrl_shift_only(self) -> bool {
        self.control && self.shift && !self.alt && !self.platform
    }

    fn has_any(self) -> bool {
        self.shift || self.alt || self.control || self.platform
    }
}

pub fn configurable_key_escape_sequence(
    keystroke: &gpui::Keystroke,
    mode: &TermMode,
    option_as_meta: bool,
    backspace_sequence: TerminalBackspaceSequence,
    delete_sequence: TerminalDeleteSequence,
    event_type: KittyKeyEventType,
) -> Option<Cow<'static, str>> {
    key_escape_sequence(
        keystroke,
        mode,
        !cfg!(target_os = "macos") || option_as_meta,
        backspace_sequence,
        delete_sequence,
        event_type,
    )
}

// Ordinary digits must remain ordinary when the host has erased keypad identity.
pub fn application_keypad(key: &gpui::Keystroke, mode: TermMode) -> Option<&'static str> {
    let m = key.modifiers;
    if !mode.contains(TermMode::APP_KEYPAD)
        || mode.intersects(TermMode::WIN32_INPUT | TermMode::KITTY_KEYBOARD_PROTOCOL)
        || m.platform
        || m.control
        || m.alt
        || m.shift
    {
        return None;
    }
    let name = key.key.as_str();
    let native = gpui::NativeKey::current();
    let explicit = native
        .name
        .unwrap_or(name)
        .strip_prefix("kp_")
        .or_else(|| name.strip_prefix("numpad"))
        .or_else(|| name.strip_prefix("kp"));
    let pad = match explicit {
        Some(name) => name,
        None if matches!(
            name,
            "decimal" | "separator" | "add" | "subtract" | "multiply" | "divide"
        ) =>
        {
            name
        }
        None => return None,
    };
    if mode.contains(TermMode::VT52) {
        return Some(match pad {
            "0" => "\x1b?p",
            "1" => "\x1b?q",
            "2" => "\x1b?r",
            "3" => "\x1b?s",
            "4" => "\x1b?t",
            "5" => "\x1b?u",
            "6" => "\x1b?v",
            "7" => "\x1b?w",
            "8" => "\x1b?x",
            "9" => "\x1b?y",
            "enter" => "\x1b?M",
            "equal" => "\x1b?X",
            "multiply" => "\x1b?j",
            "add" => "\x1b?k",
            "separator" => "\x1b?l",
            "subtract" => "\x1b?m",
            "decimal" => "\x1b?n",
            "divide" => "\x1b?o",
            _ => return None,
        });
    }
    Some(match pad {
        "0" => "\x1bOp",
        "1" => "\x1bOq",
        "2" => "\x1bOr",
        "3" => "\x1bOs",
        "4" => "\x1bOt",
        "5" => "\x1bOu",
        "6" => "\x1bOv",
        "7" => "\x1bOw",
        "8" => "\x1bOx",
        "9" => "\x1bOy",
        "enter" => "\x1bOM",
        "equal" => "\x1bOX",
        "multiply" => "\x1bOj",
        "add" => "\x1bOk",
        "separator" => "\x1bOl",
        "subtract" => "\x1bOm",
        "decimal" => "\x1bOn",
        "divide" => "\x1bOo",
        _ => return None,
    })
}

// The browser's host OS is known at runtime, not from the WASM target triple.
pub(crate) fn key_escape_sequence(
    keystroke: &gpui::Keystroke,
    mode: &TermMode,
    alt_sends_escape: bool,
    backspace_sequence: TerminalBackspaceSequence,
    delete_sequence: TerminalDeleteSequence,
    event_type: KittyKeyEventType,
) -> Option<Cow<'static, str>> {
    encode_key(
        keystroke,
        *mode,
        alt_sends_escape,
        backspace_sequence,
        delete_sequence,
        event_type,
    )
    .map(|encoded| encoded.bytes)
}

fn legacy_sequence(
    keystroke: &gpui::Keystroke,
    mode: &TermMode,
    alt_sends_escape: bool,
    backspace_sequence: TerminalBackspaceSequence,
    delete_sequence: TerminalDeleteSequence,
) -> Option<Cow<'static, str>> {
    let modifiers = TerminalKeyModifiers::from_keystroke(keystroke);

    if modifiers.is_none() {
        if mode.contains(TermMode::LINE_FEED_NEW_LINE)
            && (keystroke.key == "enter"
                || (!mode.contains(TermMode::APP_KEYPAD)
                    && matches!(
                        keystroke.key.as_str(),
                        "kp_enter" | "numpadenter" | "kpenter"
                    )))
        {
            return Some(Cow::Borrowed("\r\n"));
        }
        if mode.contains(TermMode::BACKARROW)
            && matches!(keystroke.key.as_str(), "backspace" | "back")
        {
            return Some(Cow::Borrowed("\x08"));
        }
        if mode.contains(TermMode::VT52) {
            let code = match keystroke.key.as_str() {
                "up" => Some("\x1bA"),
                "down" => Some("\x1bB"),
                "right" => Some("\x1bC"),
                "left" => Some("\x1bD"),
                "f1" => Some("\x1bP"),
                "f2" => Some("\x1bQ"),
                "f3" => Some("\x1bR"),
                "f4" => Some("\x1bS"),
                _ => application_keypad(keystroke, *mode),
            };
            if let Some(code) = code {
                return Some(Cow::Borrowed(code));
            }
        }
    }
    if let Some(sequence) = application_keypad(keystroke, *mode) {
        return Some(Cow::Borrowed(sequence));
    }
    if mode.intersects(
        TermMode::MODIFY_OTHER_KEYS
            | TermMode::MODIFY_OTHER_KEYS_ALL
            | TermMode::MODIFY_OTHER_KEYS_UNMODIFIED,
    ) && !mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL | TermMode::WIN32_INPUT)
        && let Some(sequence) = modify_other_keys_sequence(keystroke, modifiers, *mode)
    {
        return Some(sequence);
    }

    if let Some(sequence) =
        basic_key_sequence(keystroke.key.as_str(), modifiers, backspace_sequence)
    {
        return Some(sequence);
    }

    if let Some(sequence) = navigation_key_sequence(keystroke.key.as_str(), mode, modifiers) {
        return Some(sequence);
    }

    if let Some(sequence) = editing_key_sequence(keystroke.key.as_str(), modifiers, delete_sequence)
    {
        return Some(sequence);
    }

    if let Some(sequence) = function_key_sequence(keystroke.key.as_str(), modifiers) {
        return Some(sequence);
    }

    if let Some(sequence) = control_key_sequence(keystroke.key.as_str(), modifiers) {
        return Some(sequence);
    }

    if modifiers.has_any()
        && let Some(sequence) = modified_key_sequence(keystroke.key.as_str(), modifiers)
    {
        return Some(sequence);
    }

    if alt_sends_escape && is_meta_printable_ascii(keystroke, modifiers) {
        let key = if modifiers.shift {
            keystroke.key.to_ascii_uppercase()
        } else {
            keystroke.key.to_string()
        };
        return Some(Cow::Owned(format!("\x1b{}", key)));
    }

    None
}

fn win32_key_sequence(
    keystroke: &gpui::Keystroke,
    event_type: KittyKeyEventType,
) -> Option<Cow<'static, str>> {
    let modifiers = TerminalKeyModifiers::from_keystroke(keystroke);
    if let Some(info) = gpui::NativeKey::current().windows {
        let uc = match keystroke.key.as_str() {
            "enter" if modifiers.control => 10,
            "enter" => 13,
            "escape" => 27,
            "tab" => 9,
            "backspace" if modifiers.control => 127,
            "backspace" => 8,
            "space" if modifiers.control => 0,
            _ if modifiers.control && (0x41..=0x5a).contains(&info.virtual_key) => {
                info.virtual_key & 31
            }
            _ => {
                let mut units = keystroke
                    .key_char
                    .as_deref()
                    .unwrap_or_default()
                    .encode_utf16();
                let unit = units.next().unwrap_or_default();
                if units.next().is_some() {
                    return None;
                }
                unit
            }
        };
        let down = u8::from(event_type != KittyKeyEventType::Release);
        return Some(Cow::Owned(format!(
            "\x1b[{};{};{};{};{};{}_",
            info.virtual_key, info.scan, uc, down, info.state, info.repeat
        )));
    }
    if modifiers.platform {
        return None;
    }
    let (virtual_key, unicode_char) = match keystroke.key.as_str() {
        "enter" => (0x0d, if modifiers.control { 0x0a } else { 0x0d }),
        "tab" => (0x09, 0x09),
        "escape" => (0x1b, 0x1b),
        "backspace" | "back" => (0x08, if modifiers.control { 0x7f } else { 0x08 }),
        "space" | " " if modifiers.control || event_type == KittyKeyEventType::Release => {
            (0x20, if modifiers.control { 0 } else { 0x20 })
        }
        "pageup" => (0x21, 0),
        "pagedown" => (0x22, 0),
        "end" => (0x23, 0),
        "home" => (0x24, 0),
        "left" => (0x25, 0),
        "up" => (0x26, 0),
        "right" => (0x27, 0),
        "down" => (0x28, 0),
        "insert" => (0x2d, 0),
        "delete" => (0x2e, 0),
        key if key.starts_with('f') && key.len() > 1 => {
            let number = key[1..]
                .parse::<u16>()
                .ok()
                .filter(|n| (1..=24).contains(n))?;
            (0x70 + number - 1, 0)
        }
        key if (modifiers.control || modifiers.alt || event_type == KittyKeyEventType::Release)
            && key.len() == 1 =>
        {
            let character = key.as_bytes()[0];
            // GPUI exposes logical keys. Only letters have layout-independent
            // virtual-key identities; OEM punctuation keeps its existing VT path.
            if !character.is_ascii_alphabetic() {
                return None;
            }
            let unicode_char = if modifiers.control {
                character.to_ascii_uppercase() & 0x1f
            } else if modifiers.shift {
                character.to_ascii_uppercase()
            } else {
                character
            };
            (
                u16::from(character.to_ascii_uppercase()),
                u16::from(unicode_char),
            )
        }
        _ => return None,
    };
    // The protocol permits an unknown scan code (0). Never invent a physical
    // key position from a logical key on non-US layouts.
    let control_state = (u8::from(modifiers.alt) * 2)
        | (u8::from(modifiers.control) * 8)
        | (u8::from(modifiers.shift) * 16);
    let down = u8::from(event_type != KittyKeyEventType::Release);
    Some(Cow::Owned(format!(
        "\x1b[{virtual_key};0;{unicode_char};{down};{control_state};1_"
    )))
}

fn modify_other_keys_sequence(
    key: &gpui::Keystroke,
    mut modifiers: TerminalKeyModifiers,
    mode: TermMode,
) -> Option<Cow<'static, str>> {
    let unmodified = mode.contains(TermMode::MODIFY_OTHER_KEYS_UNMODIFIED);
    let all = unmodified || mode.contains(TermMode::MODIFY_OTHER_KEYS_ALL);
    let mask = mode.other_keys_mask();
    modifiers.shift = (modifiers.shift || gpui::NativeKey::current().shift) && mask & 1 == 0;
    modifiers.alt &= mask & 2 == 0;
    modifiers.control &= mask & 4 == 0;
    if (modifiers.is_none() && !unmodified) || modifiers.platform {
        return None;
    }

    let code = match key.key.as_str() {
        "enter" => 13,
        "tab" if !all && modifiers.is_shift_only() => return None,
        "tab" => 9,
        "escape" if all || modifiers.alt => 27,
        "backspace" | "back" if unmodified || (all && !modifiers.is_ctrl_only()) => 127,
        "space" | " " if all || modifiers.alt => 32,
        // Shift alone produces text through the keyboard layout / IME, not a shortcut.
        name if name.len() == 1
            && name.as_bytes()[0].is_ascii_graphic()
            && (unmodified || !modifiers.is_shift_only()) =>
        {
            let byte = name.as_bytes()[0];
            if !all && !modifiers.alt {
                // Level 1 preserves the traditional C0 combinations and their aliases.
                if byte >= b'@' || byte == b'?' {
                    return None;
                }
                if let b'2'..=b'8' = byte {
                    return Some(Cow::Borrowed(match byte {
                        b'2' => "\0",
                        b'3' => "\x1b",
                        b'4' => "\x1c",
                        b'5' => "\x1d",
                        b'6' => "\x1e",
                        b'7' => "\x1f",
                        _ => "\x7f",
                    }));
                }
            }
            let printable = key
                .key_char
                .as_deref()
                .and_then(|text| match text.as_bytes() {
                    [ch] if ch.is_ascii_graphic() => Some(*ch),
                    _ => None,
                });
            printable.unwrap_or_else(|| {
                if modifiers.shift {
                    byte.to_ascii_uppercase()
                } else {
                    byte
                }
            })
        }
        name if !name.is_ascii()
            && (modifiers.alt || all)
            && (unmodified || !modifiers.is_shift_only())
            && name.chars().count() == 1 =>
        {
            let scalar = key.key_char.as_deref().unwrap_or(&key.key);
            let mut chars = scalar.chars();
            let first = chars.next()?;
            if first.is_control() || chars.next().is_some() {
                return None;
            }
            let mut out = String::with_capacity(18);
            keyboard::append_xterm(
                &mut out,
                mode,
                xterm_modifier_parameter(modifiers),
                first as u32,
            );
            return Some(Cow::Owned(out));
        }
        _ => return None,
    };
    let mut out = String::with_capacity(16);
    keyboard::append_xterm(
        &mut out,
        mode,
        xterm_modifier_parameter(modifiers),
        u32::from(code),
    );
    Some(Cow::Owned(out))
}

pub fn legacy_keys(
    backspace: TerminalBackspaceSequence,
    delete: TerminalDeleteSequence,
) -> oxideterm_terminal_emulator::LegacyKeys {
    oxideterm_terminal_emulator::LegacyKeys {
        backspace: backspace_code(backspace),
        delete: delete_code(delete),
    }
}

fn backspace_code(key: TerminalBackspaceSequence) -> &'static str {
    match key {
        TerminalBackspaceSequence::Delete => "\x7f",
        TerminalBackspaceSequence::ControlH => "\x08",
    }
}

fn delete_code(key: TerminalDeleteSequence) -> &'static str {
    match key {
        TerminalDeleteSequence::Csi3Tilde => "\x1b[3~",
        TerminalDeleteSequence::Delete => "\x7f",
        TerminalDeleteSequence::ControlH => "\x08",
    }
}

fn basic_key_sequence(
    key: &str,
    modifiers: TerminalKeyModifiers,
    backspace_sequence: TerminalBackspaceSequence,
) -> Option<Cow<'static, str>> {
    let configured_backspace = backspace_code(backspace_sequence);
    match key {
        "tab" if modifiers.is_none() => Some(Cow::Borrowed("\x09")),
        "tab" if modifiers.is_shift_only() => Some(Cow::Borrowed("\x1b[Z")),
        "escape" if modifiers.is_none() => Some(Cow::Borrowed("\x1b")),
        "enter" if modifiers.is_none() => Some(Cow::Borrowed("\x0d")),
        "enter" if modifiers.is_shift_only() => Some(Cow::Borrowed("\x0a")),
        "enter" if modifiers.is_alt_only() => Some(Cow::Borrowed("\x1b\x0d")),
        "backspace" | "back" if modifiers.is_none() => Some(Cow::Borrowed(configured_backspace)),
        "backspace" if modifiers.is_ctrl_only() => Some(Cow::Borrowed("\x08")),
        "backspace" if modifiers.is_alt_only() => {
            Some(Cow::Owned(format!("\x1b{configured_backspace}")))
        }
        "backspace" if modifiers.is_shift_only() => Some(Cow::Borrowed(configured_backspace)),
        "space" if modifiers.is_ctrl_only() => Some(Cow::Borrowed("\x00")),
        _ => None,
    }
}

fn navigation_key_sequence(
    key: &str,
    mode: &TermMode,
    modifiers: TerminalKeyModifiers,
) -> Option<Cow<'static, str>> {
    if !modifiers.is_none() {
        return None;
    }

    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let suffix = match key {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        _ => None,
    }?;

    Some(Cow::Owned(if app_cursor {
        format!("\x1bO{}", suffix)
    } else {
        format!("\x1b[{}", suffix)
    }))
}

fn editing_key_sequence(
    key: &str,
    modifiers: TerminalKeyModifiers,
    delete_sequence: TerminalDeleteSequence,
) -> Option<Cow<'static, str>> {
    if !modifiers.is_none() {
        return None;
    }

    if key == "delete" {
        return Some(Cow::Borrowed(delete_code(delete_sequence)));
    }

    csi_tilde_number(key).map(|number| Cow::Owned(format!("\x1b[{}~", number)))
}

fn function_key_sequence(key: &str, modifiers: TerminalKeyModifiers) -> Option<Cow<'static, str>> {
    if !modifiers.is_none() {
        return None;
    }

    if let Some(suffix) = ss3_function_suffix(key) {
        return Some(Cow::Owned(format!("\x1bO{}", suffix)));
    }

    function_key_csi_number(key).map(|number| Cow::Owned(format!("\x1b[{}~", number)))
}

fn control_key_sequence(key: &str, modifiers: TerminalKeyModifiers) -> Option<Cow<'static, str>> {
    if !(modifiers.is_ctrl_only() || modifiers.is_ctrl_shift_only()) {
        return None;
    }

    let ch = key.chars().next()?;
    if key.chars().nth(1).is_some() {
        return None;
    }

    if ch.is_ascii_alphabetic() {
        const CTRL: &str = "\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f\x10\x11\x12\x13\x14\x15\x16\x17\x18\x19\x1a";
        let i = (ch.to_ascii_lowercase() as u8 - b'a') as usize;
        return Some(Cow::Borrowed(&CTRL[i..=i]));
    }

    Some(Cow::Borrowed(match ch {
        '@' | ' ' => "\0",
        '[' => "\x1b",
        '\\' => "\x1c",
        ']' => "\x1d",
        '^' => "\x1e",
        '_' => "\x1f",
        '?' => "\x7f",
        _ => return None,
    }))
}

fn modified_key_sequence(key: &str, modifiers: TerminalKeyModifiers) -> Option<Cow<'static, str>> {
    let modifier = xterm_modifier_parameter(modifiers);
    if let Some(suffix) = navigation_suffix(key).or_else(|| ss3_function_suffix(key)) {
        return Some(Cow::Owned(format!("\x1b[1;{}{}", modifier, suffix)));
    }

    csi_tilde_number(key)
        .or_else(|| function_key_csi_number(key))
        .map(|number| Cow::Owned(format!("\x1b[{};{}~", number, modifier)))
}

fn navigation_suffix(key: &str) -> Option<char> {
    match key {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        _ => None,
    }
}

fn ss3_function_suffix(key: &str) -> Option<char> {
    match key {
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    }
}

fn csi_tilde_number(key: &str) -> Option<u32> {
    match key {
        "insert" => Some(2),
        "delete" => Some(3),
        "pageup" => Some(5),
        "pagedown" => Some(6),
        _ => None,
    }
}

fn function_key_csi_number(key: &str) -> Option<u32> {
    let n = key.strip_prefix('f')?.parse::<u32>().ok()?;
    let number = match n {
        5 => 15,
        6 => 17,
        7 => 18,
        8 => 19,
        9 => 20,
        10 => 21,
        11 => 23,
        12 => 24,
        13 => 25,
        14 => 26,
        15 => 28,
        16 => 29,
        17 => 31,
        18 => 32,
        19 => 33,
        20 => 34,
        _ => return None,
    };
    Some(number)
}

fn is_meta_printable_ascii(keystroke: &gpui::Keystroke, modifiers: TerminalKeyModifiers) -> bool {
    keystroke.key.is_ascii()
        && (modifiers.is_alt_only()
            || (modifiers.alt && modifiers.shift && !modifiers.control && !modifiers.platform))
}

fn xterm_modifier_parameter(modifiers: TerminalKeyModifiers) -> u32 {
    let mut bits = 0;
    bits += if modifiers.shift { 1 } else { 0 };
    bits += if modifiers.alt { 2 } else { 0 };
    bits += if modifiers.control { 4 } else { 0 };
    bits + 1
}

mod keyboard;
pub use keyboard::*;
