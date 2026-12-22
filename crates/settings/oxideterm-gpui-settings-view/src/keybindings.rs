pub use oxideterm_gpui_shell::shortcuts::bindings::*;

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_gpui_shell::shortcuts::{
        context_bindings, normalized_keystroke, workspace_definitions,
    };
    use oxideterm_gpui_terminal_view::input::{TerminalKeybindings, TerminalShortcut};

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
