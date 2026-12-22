pub use oxideterm_gpui_shell::shortcuts::bindings::*;

use oxideterm_settings::{KeybindingSettings, ShortcutPriority};

pub(crate) fn terminal_ctrl_letter(action: &ActionDefinition, combo: &KeyCombo) -> Option<u8> {
    // Keep explicit clipboard commands and platform window controls available.
    if action.scope.local()
        || matches!(
            action.id.as_ref(),
            "app.quit"
                | "app.hide"
                | "app.hideOthers"
                | "app.minimize"
                | "app.minimizeAll"
                | "terminal.copy"
                | "terminal.copyAlternate"
                | "terminal.cut"
                | "terminal.paste"
                | "terminal.pasteAlternate"
                | WINDOWS_PASTE
        )
        || !combo.ctrl
        || combo.shift
        || combo.alt
        || combo.meta
    {
        return None;
    }
    ctrl_letter(&combo.key)
}

fn ctrl_letter(key: &str) -> Option<u8> {
    match key.as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => Some(letter.to_ascii_lowercase()),
        _ => None,
    }
}

/// Resolve action IDs once per settings change, not on the terminal input path.
#[derive(Default)]
pub struct TerminalCtrlKeys(Vec<(u8, gpui::SharedString)>);
impl gpui::Global for TerminalCtrlKeys {}

impl TerminalCtrlKeys {
    pub fn resolve(
        actions: &[ActionDefinition],
        settings: &KeybindingSettings,
        side: KeybindingSide,
    ) -> Self {
        if settings.priority == ShortcutPriority::Application {
            return Self::default();
        }
        let mut keys = Self::default();
        for action in actions {
            if action.scope.local()
                || (settings.priority == ShortcutPriority::Custom
                    && !settings.terminal_actions.contains(action.id.as_ref()))
            {
                continue;
            }
            for combo in effective_combos(action, &settings.overrides, side) {
                if let Some(letter) = terminal_ctrl_letter(action, &combo) {
                    keys.0.push((letter, Self::context(letter).into()));
                }
            }
        }
        keys
    }

    fn context(letter: u8) -> String {
        format!("TerminalCtrl_{}", char::from(letter))
    }

    // These bindings only outrank workspace actions on the terminal focus path.
    // Changing the parent context also releases old chords after a rebind.
    pub fn mask(action: &ActionDefinition, combo: &KeyCombo) -> Option<gpui::KeyBinding> {
        let letter = terminal_ctrl_letter(action, combo)?;
        Some(gpui::KeyBinding::new(
            &oxideterm_gpui_shell::shortcuts::combo_to_gpui(combo),
            gpui::NoAction {},
            Some(&format!("{} > TerminalInput", Self::context(letter))),
        ))
    }

    pub fn extend_context(&self, context: &mut gpui::KeyContext) {
        for (_, tag) in &self.0 {
            context.add(tag.clone());
        }
    }

    fn matches(&self, key: &gpui::Keystroke) -> bool {
        !self.0.is_empty()
            && key.modifiers == gpui::Modifiers::control()
            && ctrl_letter(&key.key).is_some_and(|letter| self.0.iter().any(|(k, _)| letter == *k))
    }

    pub fn install(self, cx: &mut gpui::App) {
        use gpui::AsKeystroke;
        use oxideterm_gpui_terminal_view::input::TerminalKeybindings;
        if !self.0.is_empty() {
            cx.global_mut::<TerminalKeybindings>()
                .bindings
                .retain(|(binding, _)| {
                    !binding
                        .keystrokes()
                        .first()
                        .is_some_and(|key| self.matches(key.as_keystroke()))
                });
        }
        cx.set_global(self);
    }

    pub fn forwards(key: &gpui::Keystroke, window: &gpui::Window, cx: &gpui::App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|keys| keys.matches(key))
            && window
                .context_stack()
                .last()
                .is_some_and(|context| context.contains("TerminalInput"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_gpui_shell::shortcuts::{
        context_bindings, normalized_keystroke, workspace_definitions,
    };
    use oxideterm_gpui_terminal_view::input::{TerminalKeybindings, TerminalShortcut};

    #[test]
    fn terminal_priority_follows_the_rebound_action_only_in_terminal_focus() {
        use gpui::{KeyBinding, KeyContext, Keymap, Keystroke};
        use oxideterm_gpui_shell::shortcuts::CloseTab;
        let mut definitions = workspace_definitions();
        definitions.push(windows_paste_action());
        let close = definitions.iter().find(|a| a.id == "app.closeTab").unwrap();
        let mut settings = KeybindingSettings::default();
        let side = KeybindingSide::Other;
        let mut map = Keymap::default();
        for key in ["w", "r"] {
            map.add_bindings([
                KeyBinding::new(&format!("ctrl-{key}"), CloseTab, Some("Workspace")),
                TerminalCtrlKeys::mask(close, &KeyCombo::ctrl(key)).unwrap(),
            ]);
        }
        let handled_by_app = |settings: &KeybindingSettings, focus: &str, chord: &str| {
            let keys = TerminalCtrlKeys::resolve(&definitions, settings, side);
            let mut workspace = KeyContext::parse("Workspace").unwrap();
            keys.extend_context(&mut workspace);
            let input = [Keystroke::parse(chord).unwrap()];
            let contexts = [workspace, KeyContext::parse(focus).unwrap()];
            let (bindings, _) = map.bindings_for_input(&input, &contexts);
            bindings
                .iter()
                .any(|binding| binding.action().as_any().is::<CloseTab>())
        };
        assert!(handled_by_app(&settings, "TerminalInput", "ctrl-w"));
        settings.priority = ShortcutPriority::Terminal;
        assert!(!handled_by_app(&settings, "TerminalInput", "ctrl-w"));
        assert!(handled_by_app(&settings, "TextEditor", "ctrl-w"));
        assert!(
            !TerminalCtrlKeys::resolve(&definitions, &settings, side)
                .matches(&Keystroke::parse("ctrl-v").unwrap())
        );
        settings.priority = ShortcutPriority::Custom;
        assert!(handled_by_app(&settings, "TerminalInput", "ctrl-w"));
        settings.terminal_actions.insert("app.closeTab".into());
        settings.overrides.insert(
            "app.closeTab".into(),
            serde_json::json!({"other":{"ctrl":true,"key":"r"}}),
        );
        assert!(handled_by_app(&settings, "TerminalInput", "ctrl-w"));
        assert!(!handled_by_app(&settings, "TerminalInput", "ctrl-r"));
    }

    #[test]
    fn windows_clipboard_switch_and_conflicts_follow_the_same_terminal_binding() {
        let mut definitions = workspace_definitions();
        definitions.push(windows_paste_action());
        let side = KeybindingSide::Other;
        let mut overrides = serde_json::Map::new();
        let chord = KeyCombo::ctrl("v");
        for enabled in [true, false, true] {
            set_windows_ctrl_v_paste(&mut overrides, enabled);
            let conflicts =
                conflicts_in_definitions("terminal.search", &chord, &overrides, side, &definitions);
            assert_eq!(
                conflicts.iter().map(|d| d.id.as_ref()).collect::<Vec<_>>(),
                if enabled { vec![WINDOWS_PASTE] } else { vec![] }
            );
            let editor_conflicts =
                conflicts_in_definitions("editor.save", &chord, &overrides, side, &definitions);
            assert_eq!(
                editor_conflicts
                    .iter()
                    .map(|d| d.id.as_ref())
                    .collect::<Vec<_>>(),
                ["editor.paste"]
            );
            let bindings = TerminalKeybindings {
                bindings: context_bindings(
                    &definitions,
                    TerminalShortcut::BINDINGS,
                    &overrides,
                    side,
                ),
                normalize: normalized_keystroke,
            };
            for (key, active) in [
                ("ctrl-v", enabled),
                ("ctrl-shift-v", true),
                ("shift-insert", true),
            ] {
                assert_eq!(
                    bindings.resolve(&gpui::Keystroke::parse(key).unwrap()),
                    active.then_some(TerminalShortcut::Paste),
                    "{key}"
                );
            }
        }
    }
}
