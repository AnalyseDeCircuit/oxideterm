//! Single toolbar for the saved-connections drawer. Hosts only bind actions,
//! tooltips and the window-relative sort anchor.
use super::SessionManagerState;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions},
    icons::LucideIcon,
    motion::{MotionDuration, fade_in},
    select::{OverlayAnchor, SelectAnchorId, select_anchor_probe},
};
use oxideterm_theme::ThemeTokens;

#[derive(Clone, Copy)]
pub enum Action {
    NewConnection,
    OpenSessionManagerTab,
    ToggleSessionSort,
    ToggleSessionMultiSelect,
}

pub struct Button {
    pub action: Action,
    pub label_key: &'static str,
    pub icon: LucideIcon,
    pub color: Rgba,
    pub size: f32,
    pub options: IconButtonOptions,
}

pub fn actions(
    tokens: &ThemeTokens,
    manager: &SessionManagerState,
    transition: Option<u64>,
    search: AnyElement,
    mut bind: impl FnMut(Button) -> AnyElement,
    anchor: impl FnOnce(OverlayAnchor, &mut Window, &mut App) + 'static,
) -> AnyElement {
    use self::Action::*;
    let theme = tokens.ui;
    let mut button = |action, icon, label_key, active: bool| {
        div()
            .ml(px(2.))
            .child(bind(Button {
                action,
                label_key,
                icon,
                color: rgb(if active { theme.text } else { theme.text_muted }),
                size: tokens.metrics.sidebar_action_icon_size,
                options: IconButtonOptions {
                    has_background: active,
                    background: active.then_some(rgb(theme.bg_active)),
                    hover_background: Some(rgb(theme.bg_hover)),
                    ..IconButtonOptions::opaque_toolbar(
                        tokens.metrics.sidebar_action_size,
                        ButtonRadius::Md,
                    )
                },
            }))
            .into_any_element()
    };
    let sort = button(
        ToggleSessionSort,
        manager.sort_direction.icon(),
        "sidebar.tooltips.sort",
        manager.sidebar_sort_open,
    );
    let multi = manager.is_multi_select_active();
    let row = div()
        .flex()
        .items_center()
        .child(search)
        .child(
            div()
                .id("sidebar-session-manager-sort")
                .child(select_anchor_probe(
                    SelectAnchorId::SessionManagerSidebarSort,
                    sort,
                    anchor,
                )),
        )
        .child(button(
            ToggleSessionMultiSelect,
            LucideIcon::ListChecks,
            if multi {
                "sessionManager.batch.done"
            } else {
                "sessionManager.batch.select"
            },
            multi,
        ))
        .child(button(
            OpenSessionManagerTab,
            LucideIcon::ExternalLink,
            "sidebar.tooltips.open_in_tab",
            false,
        ))
        .child(button(
            NewConnection,
            LucideIcon::Plus,
            "sidebar.tooltips.new_connection",
            false,
        ));
    match transition {
        Some(generation) => fade_in(
            tokens,
            ("sidebar-header-actions", generation as usize),
            row,
            MotionDuration::Micro,
        ),
        None => row.into_any_element(),
    }
}
