//! Visibility preferences affect entry points, not actions or running tasks.
use crate::{ShellHost, ShellRequest, SidebarSection};
use gpui::{
    AnchoredPositionMode, AnyElement, Context, Corner, MouseButton, MouseDownEvent, Pixels, Point,
    ScrollHandle, Window, anchored, deferred, div, prelude::*, px, rgb,
};
use oxideterm_gpui_ui::{
    context_menu::*,
    menu::estimate_menu_width,
    select::{OpenSelectKey, open_select_key},
};
use oxideterm_i18n::I18n;
use oxideterm_settings::SidebarUiState;
use oxideterm_theme::ThemeTokens;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Navigation,
    Tools,
    Terminal,
}

#[derive(Clone, Copy)]
pub enum Choice {
    Dismiss,
    SwapSides,
    HideBar,
    Toggle(usize),
    Reset,
}

struct MenuItem {
    id: String,
    label: String,
    locked: bool,
}

pub struct ToolbarMenu {
    pub allow_swap: bool,
    pub allow_hide: bool,
    area: Area,
    position: Point<Pixels>,
    items: Vec<MenuItem>,
    separators: BTreeSet<usize>,
    selected: Option<usize>,
    scroll: ScrollHandle,
}

impl ToolbarMenu {
    pub fn new(area: Area, position: Point<Pixels>) -> Self {
        Self {
            allow_swap: false,
            allow_hide: false,
            area,
            position,
            items: Vec::new(),
            separators: BTreeSet::new(),
            selected: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn add(&mut self, id: impl Into<String>, label: String) {
        self.items.push(MenuItem {
            id: id.into(),
            label,
            locked: false,
        });
    }

    pub fn add_locked(&mut self, id: impl Into<String>, label: String) {
        self.items.push(MenuItem {
            id: id.into(),
            label,
            locked: true,
        });
    }

    pub fn separator(&mut self) {
        if !self.items.is_empty() {
            self.separators.insert(self.items.len());
        }
    }

    pub fn navigation(&mut self, mut label: impl FnMut(SidebarSection) -> Option<String>) {
        for (section, _) in SidebarSection::PRIMARY_ITEMS {
            if let Some(label) = label(section) {
                self.add(section.as_settings_key(), label);
            }
        }
        self.separator();
        for (section, _) in SidebarSection::FOOTER_ITEMS {
            if let Some(label) = label(section) {
                if section == SidebarSection::Settings {
                    self.add_locked(section.as_settings_key(), label);
                } else {
                    self.add(section.as_settings_key(), label);
                }
            }
        }
    }

    pub fn plugin_id(kind: &str, plugin: &str, item: &str) -> String {
        format!("{kind}:{}:{plugin}:{item}", plugin.len())
    }

    pub fn key(&mut self, key: &str) -> Option<Choice> {
        let extras = usize::from(self.allow_swap) + usize::from(self.allow_hide);
        let len = self.items.len() + 1 + extras;
        let current = self.selected.unwrap_or(if matches!(key, "up" | "arrowup") {
            0
        } else {
            len - 1
        });
        match open_select_key(key, current, len)? {
            OpenSelectKey::Dismiss => Some(Choice::Dismiss),
            OpenSelectKey::Activate(_) if self.selected.is_none() => None,
            OpenSelectKey::Activate(index) => Some(self.choice(index)),
            OpenSelectKey::Highlight(index) => {
                self.selected = Some(index);
                self.scroll.scroll_to_item(index);
                None
            }
        }
    }

    fn choice(&self, index: usize) -> Choice {
        let mut cursor = self.items.len();
        if self.allow_swap {
            if index == cursor {
                return Choice::SwapSides;
            }
            cursor += 1;
        }
        if self.allow_hide {
            if index == cursor {
                return Choice::HideBar;
            }
            cursor += 1;
        }
        if index >= cursor {
            Choice::Reset
        } else {
            Choice::Toggle(index)
        }
    }

    pub fn is_group_host_tools_toggle(&self, choice: Choice) -> bool {
        matches!(choice, Choice::Toggle(index) if self.area == Area::Tools
            && self.items.get(index).is_some_and(|item| item.id == "__group_host_tools__"))
    }

    pub fn apply(&self, choice: Choice, sidebar: &mut SidebarUiState) {
        let hidden = match self.area {
            Area::Navigation => &mut sidebar.hidden_toolbar_items.navigation,
            Area::Tools => &mut sidebar.hidden_toolbar_items.tools,
            Area::Terminal => &mut sidebar.hidden_toolbar_items.terminal,
        };
        match choice {
            Choice::Dismiss | Choice::SwapSides | Choice::HideBar => {}
            Choice::Reset => {
                hidden.clear();
                if self.area == Area::Tools {
                    sidebar.group_host_tools = true;
                    sidebar.pinned_host_tools.clear();
                    if self.items.iter().any(|item| item.id == "app_lock") {
                        sidebar.show_app_lock_icon = true;
                    }
                }
            }
            Choice::Toggle(index) => {
                let Some(item) = self.items.get(index) else {
                    return;
                };
                if item.locked {
                    return;
                }
                if self.area == Area::Tools && item.id == "__group_host_tools__" {
                    sidebar.group_host_tools = !sidebar.group_host_tools;
                } else if self.area == Area::Tools && item.id == "app_lock" {
                    sidebar.show_app_lock_icon = !sidebar.show_app_lock_icon;
                } else if !hidden.remove(&item.id) {
                    hidden.insert(item.id.clone());
                }
            }
        }
    }

    pub fn render<H: ShellHost>(
        &self,
        sidebar: &SidebarUiState,
        tokens: &ThemeTokens,
        i18n: &I18n,
        window: &Window,
        cx: &Context<H>,
    ) -> AnyElement {
        let hidden: &BTreeSet<String> = match self.area {
            Area::Navigation => &sidebar.hidden_toolbar_items.navigation,
            Area::Tools => &sidebar.hidden_toolbar_items.tools,
            Area::Terminal => &sidebar.hidden_toolbar_items.terminal,
        };
        let reset = i18n.t("terminal.toolbar_customize.restore_defaults");
        let swap = self
            .allow_swap
            .then(|| i18n.t("sidebar.actions.swap_sides"));
        let hide = self
            .allow_hide
            .then(|| i18n.t("terminal.toolbar_customize.hide_bar"));
        let viewport = window.viewport_size();
        let width = estimate_menu_width(
            tokens,
            200.,
            360.,
            true,
            self.items
                .iter()
                .map(|item| item.label.as_str())
                .chain(swap.as_deref())
                .chain(hide.as_deref())
                .chain([reset.as_str()]),
        )
        .min((f32::from(viewport.width) - 16.).max(1.));
        let mut menu = context_menu_content(tokens)
            .w(px(width))
            .id("toolbar-customization")
            .max_h(px((f32::from(viewport.height) - 16.).max(1.)))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let dispatch = |choice| {
            cx.listener(move |host, _: &MouseDownEvent, window, cx| {
                host.request(ShellRequest::ToolbarChoice(choice), window, cx);
                cx.stop_propagation();
            })
        };
        let swap_index = self.allow_swap.then_some(self.items.len());
        let hide_index = self
            .allow_hide
            .then_some(self.items.len() + usize::from(self.allow_swap));
        let total_rows =
            self.items.len() + usize::from(self.allow_swap) + usize::from(self.allow_hide) + 1;
        for index in 0..total_rows {
            let mut locked = false;
            let row = if let Some(item) = self.items.get(index) {
                locked = item.locked;
                let checked = if item.locked {
                    true
                } else if self.area == Area::Tools && item.id == "__group_host_tools__" {
                    sidebar.group_host_tools
                } else if self.area == Area::Tools && item.id == "app_lock" {
                    sidebar.show_app_lock_icon
                } else {
                    !hidden.contains(&item.id)
                };
                context_menu_item(
                    tokens,
                    item.label.clone(),
                    ContextMenuItemKind::Checkbox(checked),
                    false,
                    item.locked,
                )
            } else if swap_index == Some(index)
                && let Some(label) = swap.as_ref()
            {
                context_menu_item_with_icon(
                    tokens,
                    "lucide/arrow-left-right.svg",
                    label.clone(),
                    false,
                    false,
                )
            } else if hide_index == Some(index)
                && let Some(label) = hide.as_ref()
            {
                context_menu_item_with_icon(
                    tokens,
                    "lucide/eye-off.svg",
                    label.clone(),
                    false,
                    false,
                )
            } else {
                context_menu_item(
                    tokens,
                    reset.clone(),
                    ContextMenuItemKind::Plain,
                    true,
                    false,
                )
            };
            let row = row
                .when(!locked && self.selected == Some(index), |d| {
                    d.bg(rgb(tokens.ui.bg_hover))
                })
                .when(!locked, |d| {
                    d.on_mouse_down(MouseButton::Left, dispatch(self.choice(index)))
                });
            let needs_separator = index == self.items.len() || self.separators.contains(&index);
            menu = menu.child(
                div()
                    .when(needs_separator, |d| d.child(context_menu_separator(tokens)))
                    .child(row),
            );
        }
        context_menu_backdrop()
            .on_mouse_down(MouseButton::Left, dispatch(Choice::Dismiss))
            .on_mouse_down(MouseButton::Right, dispatch(Choice::Dismiss))
            .child(
                deferred(
                    anchored()
                        .anchor(Corner::TopLeft)
                        .position_mode(AnchoredPositionMode::Window)
                        .position(self.position)
                        .snap_to_window_with_margin(px(8.))
                        .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                            tokens,
                            "toolbar-customization-menu-motion",
                            context_menu_event_boundary(
                                div().relative().child(menu).child(
                                    oxideterm_gpui_ui::scroll::Scrollbar::new(&self.scroll)
                                        .id("toolbar-menu-scrollbar"),
                                ),
                            ),
                            -4.0,
                            gpui::point(0.0, 0.0),
                        )),
                )
                .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn keyboard_toggle_survives_reload_and_restore_only_affects_this_rail() {
        let mut ui = SidebarUiState::default();
        ui.hidden_toolbar_items.terminal.insert("search".into());
        let mut menu = ToolbarMenu::new(Area::Navigation, point(px(0.), px(0.)));
        menu.navigation(|section| Some(section.as_settings_key().to_owned()));
        menu.allow_swap = true;
        menu.key("home");
        menu.key("down");
        let choice = menu.key("space").unwrap();
        menu.apply(choice, &mut ui);
        let settings_index = menu
            .items
            .iter()
            .position(|item| item.id == "settings")
            .unwrap();
        menu.apply(Choice::Toggle(settings_index), &mut ui);
        assert!(
            !ui.hidden_toolbar_items.navigation.contains("settings"),
            "Settings must stay pinned so the user cannot lock themselves out"
        );
        let saved = serde_json::to_value(&ui).unwrap();
        assert_eq!(
            saved["hiddenToolbarItems"]["navigation"],
            serde_json::json!(["session_manager"])
        );
        let mut restored: SidebarUiState = serde_json::from_value(saved).unwrap();
        menu.key("end");
        menu.key("up");
        assert!(matches!(menu.key("enter"), Some(Choice::SwapSides)));
        menu.key("end");
        let choice = menu.key("enter").unwrap();
        menu.apply(choice, &mut restored);
        assert_eq!(restored.hidden_toolbar_items.navigation, BTreeSet::new());
        assert_eq!(
            restored.hidden_toolbar_items.terminal,
            ["search".to_owned()].into()
        );
    }
}
