//! The browser owns a single catalog, even when its mount moves between
//! the navigation rail and a tab. No second selection or search model.
use super::super::catalog_view::header::{self, Action};
use super::*;
use gpui::{AnyElement, Rgba, SharedString, svg};
use oxideterm_gpui_shell::sessions;
use oxideterm_gpui_ui::button::icon_button;

#[derive(Clone, PartialEq)]
pub struct CatalogLayout {
    pub sidebar: bool,
    pub privacy_mode: bool,
    pub transition: Option<u64>,
    pub background: Rgba,
    pub divider: Rgba,
    pub font: SharedString,
    pub chrome_width: f32,
    pub wallpaper: bool,
    pub show_badges: bool,
}

pub(super) struct SidebarViews {
    pub(super) search: Entity<CatalogView>,
    pub(super) button: Entity<CatalogView>,
}

impl PortableCatalogView {
    pub(super) fn is_sidebar(&self) -> bool {
        self.layout.as_ref().is_some_and(|l| l.sidebar)
    }

    pub fn captures_keys(&self, window: &Window, cx: &App) -> bool {
        let state = self.manager.read(cx);
        self.focus.is_focused(window)
            && (state.focused_input.is_some()
                || state.sidebar_sort_open
                || state.row_action_menu.is_some()
                || state.show_group_manager
                || state.delete_confirm.is_some()
                || state.show_batch_move)
    }

    pub fn sync_layout(owner: &Entity<Self>, layout: CatalogLayout, cx: &mut App) {
        if owner.read(cx).layout.as_ref() == Some(&layout) {
            return;
        }
        owner.update(cx, |view, cx| {
            let changed = view.is_sidebar() != layout.sidebar;
            if changed {
                view.tooltip = None;
                view.sidebar_sort_anchor = None;
                view.manager.update(cx, |state, cx| {
                    close_session_menu_state(state);
                    state.sidebar_sort_open = false;
                    state.sidebar_search_open = layout.sidebar && state.search_active();
                    state.focused_input = None;
                    cx.notify();
                });
                let mount = if layout.sidebar {
                    CatalogMount::Rows
                } else {
                    CatalogMount::Main
                };
                view.body.update(cx, |body, _| body.mount = mount);
            }
            view.layout = Some(layout);
            view.refresh(cx);
        });
    }

    pub(super) fn toggle_sidebar_search(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(window) = window {
            window.focus(&self.focus, cx);
        }
        self.manager.update(cx, |manager, cx| {
            manager.sidebar_sort_open = false;
            if !manager.close_sidebar_search(cx) {
                manager.open_sidebar_search(cx);
            }
        });
        self.refresh(cx);
    }

    pub(super) fn render_sidebar(
        &mut self,
        layout: &CatalogLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let views = self.sidebar.get_or_insert_with(|| {
            let mut child = |kind| {
                self.body
                    .update(cx, |body, cx| cx.new(|cx| body.sibling(kind, cx)))
            };
            SidebarViews {
                search: child(CatalogMount::SidebarSearch),
                button: child(CatalogMount::SidebarSearchButton),
            }
        });
        let tokens = &self.environment.tokens;
        let i18n = &self.environment.i18n;
        let manager = self.manager.read(cx);
        let title = sessions::header_title(
            tokens,
            layout.transition,
            div()
                .truncate()
                .text_color(gpui::rgb(tokens.ui.text_muted))
                .child(i18n.t("sidebar.panels.connections_header"))
                .into_any_element(),
        );
        let owner = cx.weak_entity();
        let actions = header::actions(
            tokens,
            manager,
            layout.transition,
            views.button.clone().into_any_element(),
            |button| {
                let action = button.action;
                let label = i18n.t(button.label_key);
                let t = *tokens;
                let glyph = svg()
                    .path(button.icon.path())
                    .size(gpui::px(button.size))
                    .text_color(button.color);
                let activate = move |this: &mut Self, cx: &mut Context<Self>| match action {
                    Action::NewConnection => {
                        cx.emit(PortableCatalogEvent::CreateConnection { group: None })
                    }
                    Action::OpenSessionManagerTab => cx.emit(PortableCatalogEvent::OpenInTab),
                    Action::ToggleSessionMultiSelect => this
                        .manager
                        .update(cx, SessionManagerState::toggle_multi_select_mode),
                    Action::ToggleSessionSort => this.manager.update(cx, |m, cx| {
                        m.set_sidebar_sort_open(!m.sidebar_sort_open, cx);
                    }),
                };
                let target = cx.weak_entity();
                icon_button(tokens, glyph.into_any_element(), button.options)
                    .id(button.label_key)
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(t, label.clone(), None, cx)
                    })
                    .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                        let _ = target.update(cx, activate);
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        activate(this, cx);
                        cx.stop_propagation();
                    }))
                    .into_any_element()
            },
            move |anchor, w, cx| {
                w.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if view.is_sidebar() && view.sidebar_sort_anchor != Some(anchor) {
                            view.sidebar_sort_anchor = Some(anchor);
                            if view.manager.read(cx).sidebar_sort_open {
                                App::notify(cx, view.body.entity_id());
                            }
                        }
                    });
                })
            },
        );
        let header = sessions::header(
            tokens,
            div().w_full().min_w_0().occlude(),
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(title)
                .into_any_element(),
            layout.background,
            layout.divider,
        )
        .child(actions);
        let search = manager.sidebar_search_open.then(|| {
            div()
                .flex_none()
                .overflow_hidden()
                .child(views.search.clone())
                .into_any_element()
        });
        sessions::panel(
            tokens,
            layout.transition,
            layout.background,
            None,
            header.into_any_element(),
            search,
            self.body.clone().into_any_element(),
            None,
        )
    }
}
