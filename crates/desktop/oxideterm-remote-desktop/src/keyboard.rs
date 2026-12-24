// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopModifierPreset {
    #[default]
    Passthrough,
    MacCommandToControl,
    SwapCommandControl,
    SwapAltMeta,
}

impl RemoteDesktopModifierPreset {
    pub fn remap_modifiers(
        self,
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
    ) -> (bool, bool, bool, bool) {
        match self {
            Self::Passthrough => (ctrl, alt, shift, meta),
            Self::MacCommandToControl => (ctrl || meta, alt, shift, false),
            Self::SwapCommandControl => (meta, alt, shift, ctrl),
            Self::SwapAltMeta => (ctrl, meta, shift, alt),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopLocalShortcut {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub meta: bool,
}

impl RemoteDesktopLocalShortcut {
    pub fn normalize_key(raw: &str) -> String {
        if raw == " " {
            return "space".into();
        }
        let key = raw.trim();
        if key.len() == 4
            && key.as_bytes()[..3].eq_ignore_ascii_case(b"key")
            && key.as_bytes()[3].is_ascii_alphabetic()
        {
            return key[3..].to_ascii_lowercase();
        }
        let key = key.to_lowercase();
        match key.as_str() {
            "esc" => "escape".into(),
            "del" => "delete".into(),
            "return" => "enter".into(),
            "ins" => "insert".into(),
            _ => key,
        }
    }

    pub fn matches(&self, key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> bool {
        if (self.ctrl, self.alt, self.shift, self.meta) != (ctrl, alt, shift, meta) {
            return false;
        }
        let expected = Self::normalize_key(&self.key);
        !expected.is_empty() && expected == Self::normalize_key(key)
    }

    pub fn is_valid(&self) -> bool {
        !matches!(
            Self::normalize_key(&self.key).as_str(),
            "" | "control"
                | "ctrl"
                | "alt"
                | "option"
                | "shift"
                | "meta"
                | "cmd"
                | "command"
                | "super"
                | "win"
                | "controlleft"
                | "controlright"
                | "altleft"
                | "altright"
                | "shiftleft"
                | "shiftright"
                | "metaleft"
                | "metaright"
        )
    }

    pub fn keycaps(&self, macos: bool) -> Vec<String> {
        let mut caps: Vec<String> = [
            self.ctrl.then_some("Ctrl"),
            self.alt.then_some(if macos { "Opt" } else { "Alt" }),
            self.shift.then_some("Shift"),
            self.meta.then_some(if macos { "Cmd" } else { "Win" }),
        ]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect();
        let key = Self::normalize_key(&self.key);
        let name = match key.as_str() {
            "" => return caps,
            "escape" => "Esc".into(),
            "delete" => "Del".into(),
            "insert" => "Ins".into(),
            "pageup" => "PgUp".into(),
            "pagedown" => "PgDn".into(),
            "space" => "Space".into(),
            "enter" => "Enter".into(),
            "tab" => "Tab".into(),
            "backspace" => "Backspace".into(),
            _ => key.to_uppercase(),
        };
        caps.push(name);
        caps
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopKeyMappingRule {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub local: RemoteDesktopLocalShortcut,
    pub remote_codes: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopKeyboardSettings {
    #[serde(default)]
    pub modifier_preset: RemoteDesktopModifierPreset,
    #[serde(default)]
    pub custom_mappings: Vec<RemoteDesktopKeyMappingRule>,
}

pub fn remote_desktop_code_keycap(code: &str) -> &str {
    match code {
        "ControlLeft" | "ControlRight" => "Ctrl",
        "AltLeft" | "AltRight" => "Alt",
        "ShiftLeft" | "ShiftRight" => "Shift",
        "MetaLeft" | "MetaRight" => "Win",
        "Delete" => "Del",
        "Escape" => "Esc",
        "PageUp" => "PgUp",
        "PageDown" => "PgDn",
        "PrintScreen" => "PrtSc",
        "ScrollLock" => "ScrLk",
        "ContextMenu" => "Menu",
        "Insert" => "Ins",
        _ => match code.as_bytes() {
            [b'K', b'e', b'y', b'A'..=b'Z'] => &code[3..],
            [b'D', b'i', b'g', b'i', b't', b'0'..=b'9'] => &code[5..],
            _ => code,
        },
    }
}

pub fn resolve_modifier_preset(
    session_override: Option<RemoteDesktopModifierPreset>,
    connection_override: Option<RemoteDesktopModifierPreset>,
    global_default: RemoteDesktopModifierPreset,
) -> RemoteDesktopModifierPreset {
    session_override
        .or(connection_override)
        .unwrap_or(global_default)
}

pub fn find_matching_key_mapping<'a>(
    rules: &'a [RemoteDesktopKeyMappingRule],
    disabled_ids: &HashSet<String>,
    key: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
) -> Option<&'a RemoteDesktopKeyMappingRule> {
    rules.iter().find(|rule| {
        rule.enabled
            && !disabled_ids.contains(&rule.id)
            && !rule.remote_codes.is_empty()
            && rule.local.matches(key, ctrl, alt, shift, meta)
            && rule.local.is_valid()
    })
}

pub fn should_clear_key_text(
    preset: RemoteDesktopModifierPreset,
    local: (bool, bool, bool, bool),
    remote: (bool, bool, bool, bool),
) -> bool {
    // A locally composed character may not represent the remapped shortcut.
    remote.0
        || remote.3
        || (preset != RemoteDesktopModifierPreset::Passthrough
            && (local.0, local.1, local.3) != (remote.0, remote.1, remote.3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use RemoteDesktopModifierPreset::*;

    #[test]
    fn presets_preserve_unmapped_modifiers_and_clear_shortcut_text() {
        let cmd = (false, false, false, true);
        let ctrl = (true, false, false, false);
        let alt = (false, true, false, false);
        let both = (true, false, false, true);
        let shifted_alt = (false, true, true, false);
        for (preset, local, remote, clear) in [
            (Passthrough, shifted_alt, shifted_alt, false),
            (Passthrough, ctrl, ctrl, true),
            (Passthrough, cmd, cmd, true),
            (MacCommandToControl, cmd, ctrl, true),
            (MacCommandToControl, both, ctrl, true),
            (MacCommandToControl, shifted_alt, shifted_alt, false),
            (SwapCommandControl, cmd, ctrl, true),
            (SwapCommandControl, ctrl, cmd, true),
            (SwapAltMeta, cmd, alt, true),
            (SwapAltMeta, alt, cmd, true),
            (SwapAltMeta, ctrl, ctrl, true),
        ] {
            let (c, a, s, m) = local;
            assert_eq!(
                preset.remap_modifiers(c, a, s, m),
                remote,
                "{preset:?} {local:?}"
            );
            assert_eq!(
                should_clear_key_text(preset, local, remote),
                clear,
                "{preset:?} {local:?}"
            );
        }
    }

    #[test]
    fn local_shortcuts_require_exact_modifiers_and_a_non_modifier_key() {
        for (stored, event) in [
            (" KeyC ", "c"),
            ("esc", "Escape"),
            ("delete", "DEL"),
            ("return", "enter"),
            ("ins", "insert"),
            (" ", "space"),
        ] {
            let shortcut = RemoteDesktopLocalShortcut {
                key: stored.into(),
                alt: true,
                meta: true,
                ..Default::default()
            };
            assert!(
                shortcut.matches(event, false, true, false, true),
                "{stored}"
            );
            assert!(
                !shortcut.matches(event, false, true, true, true),
                "{stored}"
            );
        }
        for key in [
            "",
            "  ",
            "Ctrl",
            "Option",
            "Command",
            "ShiftLeft",
            "MetaRight",
        ] {
            let shortcut = RemoteDesktopLocalShortcut {
                key: key.into(),
                ..Default::default()
            };
            assert!(!shortcut.is_valid(), "{key}");
        }
    }

    #[test]
    fn explicit_passthrough_overrides_inherited_presets() {
        let global: RemoteDesktopKeyboardSettings =
            serde_json::from_str(r#"{"modifierPreset":"mac-command-to-control"}"#).unwrap();
        let connection: crate::RemoteDesktopKeyboardOptions =
            serde_json::from_str(r#"{"modifierPreset":"swap-alt-meta"}"#).unwrap();
        let inherited: crate::RemoteDesktopKeyboardOptions = serde_json::from_str("{}").unwrap();
        for (session, connection, expected) in [
            (None, inherited.modifier_preset, MacCommandToControl),
            (None, connection.modifier_preset, SwapAltMeta),
            (Some(Passthrough), connection.modifier_preset, Passthrough),
        ] {
            assert_eq!(
                resolve_modifier_preset(session, connection, global.modifier_preset),
                expected
            );
        }
    }
}
