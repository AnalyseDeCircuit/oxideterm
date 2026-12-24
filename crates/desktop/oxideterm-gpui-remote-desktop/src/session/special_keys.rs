// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SpecialKeyCategory {
    Common,
    Windows,
    LinuxTty,
    Special,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CustomKeyGroup {
    System,
    Function,
    Letters,
    Digits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RemoteDesktopKeysMenuPage {
    Main,
    Windows,
    LinuxTty,
    Special,
    Custom,
    Mapping,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SpecialKeyPreset {
    pub id: &'static str,
    pub label_key: &'static str,
    pub label_arg: Option<&'static str>,
    pub category: SpecialKeyCategory,
    pub keycaps: &'static [&'static str],
    pub codes: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CustomKeyOption {
    pub code: &'static str,
    pub label: &'static str,
    pub keycap: &'static str,
    pub group: CustomKeyGroup,
}

// Keep the displayed keycaps paired with their physical codes.
macro_rules! preset {
    ($category:ident, $id:expr, $label:literal, $($cap:expr => $code:expr),+) => {
        SpecialKeyPreset {
            id: $id,
            label_key: concat!("remote_desktop.keys_preset_", $label),
            label_arg: None,
            category: SpecialKeyCategory::$category,
            keycaps: &[$($cap),+],
            codes: &[$($code),+],
        }
    };
}

macro_rules! tty {
    ($number:literal) => {
        SpecialKeyPreset {
            id: concat!("ctrl_alt_f", $number),
            label_key: "remote_desktop.keys_preset_tty",
            label_arg: Some($number),
            category: SpecialKeyCategory::LinuxTty,
            keycaps: &["Ctrl", "Alt", concat!("F", $number)],
            codes: &["ControlLeft", "AltLeft", concat!("F", $number)],
        }
    };
}

pub(super) static SPECIAL_KEY_PRESETS: &[SpecialKeyPreset] = &[
    preset!(Common, "ctrl_alt_del", "ctrl_alt_del", "Ctrl" => "ControlLeft", "Alt" => "AltLeft", "Del" => "Delete"),
    preset!(Common, "ctrl_shift_esc", "task_manager", "Ctrl" => "ControlLeft", "Shift" => "ShiftLeft", "Esc" => "Escape"),
    preset!(Common, "alt_tab", "switch_window", "Alt" => "AltLeft", "Tab" => "Tab"),
    preset!(Common, "alt_f4", "close_window", "Alt" => "AltLeft", "F4" => "F4"),
    preset!(Common, "win_l", "lock_screen", "Win" => "MetaLeft", "L" => "KeyL"),
    preset!(Windows, "win", "start_menu", "Win" => "MetaLeft"),
    preset!(Windows, "win_r", "run_dialog", "Win" => "MetaLeft", "R" => "KeyR"),
    preset!(Windows, "win_d", "show_desktop", "Win" => "MetaLeft", "D" => "KeyD"),
    preset!(Windows, "win_e", "file_explorer", "Win" => "MetaLeft", "E" => "KeyE"),
    preset!(Windows, "win_tab", "task_view", "Win" => "MetaLeft", "Tab" => "Tab"),
    preset!(Windows, "ctrl_alt_end", "nested_security", "Ctrl" => "ControlLeft", "Alt" => "AltLeft", "End" => "End"),
    tty!("1"),
    tty!("2"),
    tty!("3"),
    tty!("4"),
    tty!("5"),
    tty!("6"),
    tty!("7"),
    preset!(LinuxTty, "ctrl_alt_backspace", "restart_x", "Ctrl" => "ControlLeft", "Alt" => "AltLeft", "Backspace" => "Backspace"),
    preset!(Special, "print_screen", "print_screen", "PrtSc" => "PrintScreen"),
    preset!(Special, "insert", "insert", "Ins" => "Insert"),
    preset!(Special, "scroll_lock", "scroll_lock", "ScrLk" => "ScrollLock"),
    preset!(Special, "context_menu", "context_menu", "Menu" => "ContextMenu"),
    preset!(Special, "pause", "pause", "Pause" => "Pause"),
];

const fn option(
    group: CustomKeyGroup,
    code: &'static str,
    label: &'static str,
    keycap: &'static str,
) -> CustomKeyOption {
    CustomKeyOption {
        code,
        label,
        keycap,
        group,
    }
}

pub(super) static CUSTOM_KEY_OPTIONS: &[CustomKeyOption] = {
    use CustomKeyGroup::*;

    &[
        option(System, "Delete", "Delete", "Del"),
        option(System, "Escape", "Escape", "Esc"),
        option(System, "Tab", "Tab", "Tab"),
        option(System, "Backspace", "Backspace", "Backspace"),
        option(System, "Enter", "Enter", "Enter"),
        option(System, "Space", "Space", "Space"),
        option(System, "Insert", "Insert", "Ins"),
        option(System, "Home", "Home", "Home"),
        option(System, "End", "End", "End"),
        option(System, "PageUp", "Page Up", "PgUp"),
        option(System, "PageDown", "Page Down", "PgDn"),
        option(System, "PrintScreen", "Print Screen", "PrtSc"),
        option(System, "ScrollLock", "Scroll Lock", "ScrLk"),
        option(System, "ContextMenu", "Context Menu", "Menu"),
        option(System, "Pause", "Pause", "Pause"),
        option(Function, "F1", "F1", "F1"),
        option(Function, "F2", "F2", "F2"),
        option(Function, "F3", "F3", "F3"),
        option(Function, "F4", "F4", "F4"),
        option(Function, "F5", "F5", "F5"),
        option(Function, "F6", "F6", "F6"),
        option(Function, "F7", "F7", "F7"),
        option(Function, "F8", "F8", "F8"),
        option(Function, "F9", "F9", "F9"),
        option(Function, "F10", "F10", "F10"),
        option(Function, "F11", "F11", "F11"),
        option(Function, "F12", "F12", "F12"),
        option(Letters, "KeyA", "A", "A"),
        option(Letters, "KeyB", "B", "B"),
        option(Letters, "KeyC", "C", "C"),
        option(Letters, "KeyD", "D", "D"),
        option(Letters, "KeyE", "E", "E"),
        option(Letters, "KeyF", "F", "F"),
        option(Letters, "KeyG", "G", "G"),
        option(Letters, "KeyH", "H", "H"),
        option(Letters, "KeyI", "I", "I"),
        option(Letters, "KeyJ", "J", "J"),
        option(Letters, "KeyK", "K", "K"),
        option(Letters, "KeyL", "L", "L"),
        option(Letters, "KeyM", "M", "M"),
        option(Letters, "KeyN", "N", "N"),
        option(Letters, "KeyO", "O", "O"),
        option(Letters, "KeyP", "P", "P"),
        option(Letters, "KeyQ", "Q", "Q"),
        option(Letters, "KeyR", "R", "R"),
        option(Letters, "KeyS", "S", "S"),
        option(Letters, "KeyT", "T", "T"),
        option(Letters, "KeyU", "U", "U"),
        option(Letters, "KeyV", "V", "V"),
        option(Letters, "KeyW", "W", "W"),
        option(Letters, "KeyX", "X", "X"),
        option(Letters, "KeyY", "Y", "Y"),
        option(Letters, "KeyZ", "Z", "Z"),
        option(Digits, "Digit0", "0", "0"),
        option(Digits, "Digit1", "1", "1"),
        option(Digits, "Digit2", "2", "2"),
        option(Digits, "Digit3", "3", "3"),
        option(Digits, "Digit4", "4", "4"),
        option(Digits, "Digit5", "5", "5"),
        option(Digits, "Digit6", "6", "6"),
        option(Digits, "Digit7", "7", "7"),
        option(Digits, "Digit8", "8", "8"),
        option(Digits, "Digit9", "9", "9"),
    ]
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RemoteDesktopKeysMenuState {
    pub open: bool,
    pub(super) page: RemoteDesktopKeysMenuPage,
    pub custom_ctrl: bool,
    pub custom_alt: bool,
    pub custom_shift: bool,
    pub custom_meta: bool,
    pub custom_key: Option<&'static str>,
    pub(super) custom_group: CustomKeyGroup,
}

impl Default for RemoteDesktopKeysMenuState {
    fn default() -> Self {
        Self {
            open: false,
            page: RemoteDesktopKeysMenuPage::Main,
            custom_ctrl: true,
            custom_alt: true,
            custom_shift: false,
            custom_meta: false,
            custom_key: Some("Delete"),
            custom_group: CustomKeyGroup::System,
        }
    }
}

impl RemoteDesktopKeysMenuState {
    pub fn close(&mut self) {
        self.open = false;
        self.page = RemoteDesktopKeysMenuPage::Main;
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open = true;
        }
    }

    pub(super) fn set_page(&mut self, page: RemoteDesktopKeysMenuPage) {
        self.page = page;
    }

    fn custom_keys(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        [
            self.custom_ctrl.then_some(("ControlLeft", "Ctrl")),
            self.custom_alt.then_some(("AltLeft", "Alt")),
            self.custom_shift.then_some(("ShiftLeft", "Shift")),
            self.custom_meta.then_some(("MetaLeft", "Win")),
            self.custom_key.map(|code| {
                let keycap = CUSTOM_KEY_OPTIONS
                    .iter()
                    .find(|key| key.code == code)
                    .map_or(code, |key| key.keycap);
                (code, keycap)
            }),
        ]
        .into_iter()
        .flatten()
    }

    pub fn custom_codes(&self) -> Vec<&'static str> {
        self.custom_keys().map(|(code, _)| code).collect()
    }

    pub fn custom_keycaps(&self) -> Vec<&'static str> {
        self.custom_keys().map(|(_, keycap)| keycap).collect()
    }
}

enum ChordModifier {
    Ctrl,
    Alt,
    Shift,
    Meta,
}

fn chord_modifier(code: &str) -> Option<ChordModifier> {
    match code {
        "ControlLeft" | "ControlRight" => Some(ChordModifier::Ctrl),
        "AltLeft" | "AltRight" => Some(ChordModifier::Alt),
        "ShiftLeft" | "ShiftRight" => Some(ChordModifier::Shift),
        "MetaLeft" | "MetaRight" => Some(ChordModifier::Meta),
        _ => None,
    }
}

pub(super) fn protocol_supports_key_code(protocol: RemoteDesktopProtocol, code: &str) -> bool {
    if code == "Pause" {
        return protocol == RemoteDesktopProtocol::Vnc;
    }
    chord_modifier(code).is_some() || CUSTOM_KEY_OPTIONS.iter().any(|key| key.code == code)
}

pub(super) fn protocol_supports_chord(protocol: RemoteDesktopProtocol, codes: &[&str]) -> bool {
    !codes.is_empty()
        && codes
            .iter()
            .all(|code| protocol_supports_key_code(protocol, code))
}

pub(super) fn build_key_chord_requests(codes: &[&str]) -> Vec<RemoteDesktopHelperRequest> {
    use RemoteDesktopKeyState::{Pressed, Released};

    let mut requests = Vec::with_capacity(codes.len() * 2);
    let mut releases = Vec::with_capacity(codes.len());
    let mut held = RemoteDesktopModifierState::default();
    for &code in codes {
        let request =
            |state, modifiers: RemoteDesktopModifierState| RemoteDesktopHelperRequest::Key {
                key: RemoteDesktopKey {
                    code: code.to_owned(),
                    text: None,
                    ctrl: modifiers.ctrl,
                    alt: modifiers.alt,
                    shift: modifiers.shift,
                    meta: modifiers.meta,
                },
                state,
            };
        // Reverse release restores the exact pre-press state, even with both sides held.
        releases.push(request(Released, held));
        match chord_modifier(code) {
            Some(ChordModifier::Ctrl) => held.ctrl = true,
            Some(ChordModifier::Alt) => held.alt = true,
            Some(ChordModifier::Shift) => held.shift = true,
            Some(ChordModifier::Meta) => held.meta = true,
            None => {}
        }
        requests.push(request(Pressed, held));
    }
    requests.extend(releases.into_iter().rev());
    requests
}

impl RemoteDesktopSessionEntity {
    pub(super) fn special_keys_available(&self) -> bool {
        !self.profile.read_only
            && self.state.snapshot().status == RemoteDesktopSessionStatus::Connected
    }

    pub fn send_key_chord(&mut self, codes: &[&str]) -> bool {
        if !self.special_keys_available() || !protocol_supports_chord(self.profile.protocol, codes)
        {
            return false;
        }
        self.sync_modifiers(gpui::Modifiers::default());
        for request in build_key_chord_requests(codes) {
            self.send_request(request);
        }
        true
    }

    pub(super) fn close_keys_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.keys_menu.open {
            return false;
        }
        self.keys_menu.close();
        cx.notify();
        true
    }

    pub(super) fn toggle_keys_menu(&mut self, cx: &mut Context<Self>) {
        if !self.keys_menu.open && !self.special_keys_available() {
            return;
        }
        self.keys_menu.toggle();
        if self.keys_menu.open {
            self.spice.usb_menu_open = false;
            self.spice.display_menu_open = false;
        }
        cx.notify();
    }

    pub(super) fn reset_keys_menu(&mut self) {
        self.keys_anchor = None;
        self.keys_menu.close();
        self.keys_menu_escape_held = false;
    }
}
