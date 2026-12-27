//! Workspace actions and persisted bindings shared by native and browser windows.
pub mod bindings;
mod definitions;
use bindings::*;
pub use definitions::{def, workspace_definitions};
use gpui::Keystroke;
use serde_json::{Map, Value};

use crate::tabs::{TabLayout, strip::ShellTabRequest};
use oxideterm_workspace::TabId;
#[derive(Clone, Copy)]
pub enum TabShortcut {
    New,
    Close,
    Cycle {
        forward: bool,
        // The host owns the wrap preference so this crate stays settings-free.
        wrap: bool,
    },
    Index(usize),
}
impl TabShortcut {
    pub fn request<A: Clone + Eq + std::hash::Hash, M>(
        self,
        layout: &TabLayout<A, M>,
        container: Option<TabId>,
    ) -> Option<ShellTabRequest> {
        match self {
            Self::New => Some(ShellTabRequest::NewTab),
            Self::Close => Some(ShellTabRequest::CloseTab {
                tab: layout.focused_page_id(container?),
                select_first: false,
            }),
            Self::Index(index) => layout
                .group_tabs(layout.right_focused())
                .nth(index)
                .map(|(_, tab)| ShellTabRequest::Select(tab.id)),
            Self::Cycle { forward, wrap } => {
                let tabs: Vec<_> = layout
                    .group_tabs(layout.right_focused())
                    .map(|(_, tab)| tab.id)
                    .collect();
                if tabs.is_empty() {
                    return None;
                }
                let current = tabs
                    .iter()
                    .position(|id| Some(*id) == container)
                    .unwrap_or(0);
                let next = if forward {
                    match (current + 1 < tabs.len(), wrap) {
                        (true, _) => current + 1,
                        (false, true) => 0,
                        (false, false) => return None,
                    }
                } else {
                    match (current > 0, wrap) {
                        (true, _) => current - 1,
                        (false, true) => tabs.len() - 1,
                        (false, false) => return None,
                    }
                };
                Some(ShellTabRequest::Select(tabs[next]))
            }
        }
    }
}
pub fn context_bindings<T: std::marker::Copy>(
    definitions: &[ActionDefinition],
    actions: &[(&str, T)],
    overrides: &Map<String, Value>,
    side: KeybindingSide,
) -> Vec<(gpui::KeyBinding, T)> {
    let mut bindings = Vec::new();
    for &(id, action) in actions {
        if let Some(def) = definitions.iter().find(|def| def.id == id) {
            for combo in effective_combos(def, overrides, side) {
                bindings.push((
                    gpui::KeyBinding::new(&combo_to_gpui(&combo), gpui::NoAction {}, None),
                    action,
                ));
            }
        }
    }
    bindings
}

pub fn normalized_keystroke(key: &Keystroke) -> Option<Keystroke> {
    Keystroke::parse(&combo_to_gpui(&combo_from_keystroke(key)?)).ok()
}

pub fn combo_to_gpui(combo: &KeyCombo) -> String {
    let mut parts = Vec::new();
    if combo.meta {
        parts.push("cmd".to_string());
    }
    if combo.ctrl {
        parts.push("ctrl".to_string());
    }
    if combo.alt {
        parts.push("alt".to_string());
    }
    if combo.shift {
        parts.push("shift".to_string());
    }
    parts.push(match combo.key.as_str() {
        "arrowleft" => "left".to_string(),
        "arrowright" => "right".to_string(),
        "arrowup" => "up".to_string(),
        "arrowdown" => "down".to_string(),
        key => key.to_string(),
    });
    parts.join("-")
}

pub const WORKSPACE_CONTEXT: &str = "Workspace";
pub const RECORDING_CONTEXT: &str = "KeybindingRecording";
gpui::actions!(
    oxideterm,
    [
        NewTerminal,
        ShellLauncher,
        CloseTab,
        CloseOtherTabs,
        NewConnection,
        ToggleSidebar,
        CommandPalette,
        ZenMode,
        TogglePrivacyMode,
        ToggleFullscreen,
        NextTab,
        PrevTab,
        GoToTab1,
        GoToTab2,
        GoToTab3,
        GoToTab4,
        GoToTab5,
        GoToTab6,
        GoToTab7,
        GoToTab8,
        GoToTab9,
        FontIncrease,
        FontDecrease,
        FontReset,
        ShowShortcuts,
        Copy,
        Cut,
        Paste,
        Find,
        FindNext,
        FindPrev,
        CloseSearch,
        OpenSettings,
        SwitchLocaleEnglish,
        SwitchLocaleChinese,
        SwitchLocaleTraditionalChinese,
        SwitchLocaleGerman,
        SwitchLocaleSpanish,
        SwitchLocaleFrench,
        SwitchLocaleIndonesian,
        SwitchLocaleItalian,
        SwitchLocaleJapanese,
        SwitchLocaleKorean,
        SwitchLocalePolish,
        SwitchLocalePortugueseBrazil,
        SwitchLocaleRussian,
        SwitchLocaleTurkish,
        SwitchLocaleUkrainian,
        SwitchLocaleVietnamese,
        SplitHorizontal,
        SplitVertical,
        ClosePane,
        SplitNavLeft,
        SplitNavRight,
        TerminalAiPanel,
        TerminalClearScreen,
        TerminalRecording,
        TerminalFreeTypeMode,
        DuplicateTerminal,
        PaletteEventLog,
        PaletteAiSidebar,
        PaletteBroadcast,
        PaletteDisconnectAll,
        PaletteReconnectAll,
        PaletteCancelReconnect,
        PaletteHealthCheck,
        PaletteResetPanes,
        PaletteDetachTerminal,
        PaletteCleanupDead
    ]
);

pub fn keystroke_matches_action(
    keystroke: &Keystroke,
    definition: &ActionDefinition,
    side: KeybindingSide,
    overrides: &Map<String, Value>,
) -> bool {
    let Some(combo) = combo_from_keystroke(keystroke) else {
        return false;
    };
    effective_combos(definition, overrides, side).contains(&combo)
}

pub fn matched_action_for_keystroke<'a>(
    definitions: &'a [ActionDefinition],
    side: KeybindingSide,
    keystroke: &Keystroke,
    overrides: &Map<String, Value>,
) -> Option<(&'a ActionDefinition, KeyCombo)> {
    let combo = combo_from_keystroke(keystroke)?;
    definitions
        .iter()
        .filter(|definition| !definition.scope.local())
        .find(|definition| effective_combo(definition, overrides, side).as_ref() == Some(&combo))
        .map(|definition| (definition, combo))
}

pub fn action_allowed_by_terminal_behavior(
    side: KeybindingSide,
    definition: &ActionDefinition,
    combo: &KeyCombo,
    terminal_active: bool,
    terminal_panel_open: bool,
) -> bool {
    if !terminal_active {
        return definition.terminal_behavior != TerminalBehavior::WhenPanelOpen
            || terminal_panel_open;
    }

    let mac_safe_meta = side == KeybindingSide::Mac && combo.meta && !combo.ctrl;
    if mac_safe_meta {
        return definition.terminal_behavior != TerminalBehavior::WhenPanelOpen
            || terminal_panel_open;
    }

    match definition.terminal_behavior {
        TerminalBehavior::Always => true,
        TerminalBehavior::Never => false,
        TerminalBehavior::WhenPanelOpen => terminal_panel_open,
    }
}

pub fn matched_scoped_action<'a>(
    definitions: &'a [ActionDefinition],
    side: KeybindingSide,
    keystroke: &Keystroke,
    scope: ActionScope,
    overrides: &Map<String, Value>,
) -> Option<&'a str> {
    let combo = combo_from_keystroke(keystroke)?;
    definitions
        .iter()
        .filter(|definition| definition.scope == scope)
        .find(|definition| effective_combos(definition, overrides, side).contains(&combo))
        .map(|definition| definition.id.as_ref())
}

#[cfg(test)]
mod tests {
    use super::TabShortcut;
    use crate::tabs::{TabLayout, strip::ShellTabRequest};
    use oxideterm_workspace::{Tab, TabId, TabKind, TabTitleSource};

    fn layout_with_tabs(count: usize) -> (TabLayout, Vec<TabId>) {
        let mut layout = TabLayout::default();
        let ids: Vec<TabId> = (0..count)
            .map(|_| {
                let id = layout.alloc_tab_id();
                layout.insert_tab(Tab {
                    id,
                    kind: TabKind::Settings,
                    title: String::new(),
                    title_source: TabTitleSource::Static,
                    root_pane: None,
                    active_pane_id: None,
                });
                id
            })
            .collect();
        (layout, ids)
    }

    fn selected(request: Option<ShellTabRequest>) -> Option<TabId> {
        match request {
            Some(ShellTabRequest::Select(id)) => Some(id),
            // Cycling must only ever select a tab; any other request is a shortcut bug.
            Some(_) => panic!("cycling must request a tab selection"),
            None => None,
        }
    }

    #[test]
    fn cycling_stops_at_strip_edges_without_wrap() {
        let (layout, ids) = layout_with_tabs(3);
        let cycle = |forward: bool, wrap: bool, current: TabId| {
            selected(TabShortcut::Cycle { forward, wrap }.request(&layout, Some(current)))
        };

        // Both edges still wrap while the preference is enabled.
        assert_eq!(cycle(true, true, ids[2]), Some(ids[0]));
        assert_eq!(cycle(false, true, ids[0]), Some(ids[2]));
        // Disabling wrap stops at the last and first tab instead of cycling.
        assert_eq!(cycle(true, false, ids[2]), None);
        assert_eq!(cycle(false, false, ids[0]), None);
        // Movement inside the strip stays untouched in both directions.
        assert_eq!(cycle(true, false, ids[0]), Some(ids[1]));
        assert_eq!(cycle(false, false, ids[2]), Some(ids[1]));
    }

    #[test]
    fn close_tab_shortcut_is_allowed_in_active_terminals_on_all_platforms() {
        use super::{
            KeyCombo, KeybindingSide, action_allowed_by_terminal_behavior, workspace_definitions,
        };
        let definitions = workspace_definitions();
        let close_tab = definitions
            .iter()
            .find(|definition| definition.id == "app.closeTab")
            .expect("app.closeTab definition");
        let close_panel = definitions
            .iter()
            .find(|definition| definition.id == "terminal.closePanel")
            .expect("terminal.closePanel definition");

        for (side, combo) in [
            (KeybindingSide::Mac, KeyCombo::cmd("w")),
            (KeybindingSide::Other, KeyCombo::ctrl("w")),
            (KeybindingSide::Other, KeyCombo::ctrl_shift("w")),
        ] {
            assert!(
                action_allowed_by_terminal_behavior(side, close_tab, &combo, true, false),
                "app.closeTab must work in terminal tabs for {side:?} {combo:?}"
            );
        }
        assert!(!action_allowed_by_terminal_behavior(
            KeybindingSide::Other,
            close_panel,
            &KeyCombo::plain("escape"),
            true,
            false,
        ));
        assert!(action_allowed_by_terminal_behavior(
            KeybindingSide::Other,
            close_panel,
            &KeyCombo::plain("escape"),
            true,
            true,
        ));
    }
}
