//! Layout shared by native and browser session navigators. Inputs, list
//! virtualization and node ownership stay with their respective hosts.
pub mod group;
pub mod tree;

use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions},
    disclosure_motion::DisclosureMotions,
    icons::LucideIcon,
    select::{OverlayAnchor, SelectAnchorId, select_anchor_probe},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

const ACTIVE_SESSION_SELECTION_MENU_WIDTH: f32 = 220.0;
const ACTIVE_SESSION_SELECTION_MENU_HEIGHT: f32 = 36.0;
const ACTIVE_SESSION_GROUPED_MENU_WIDTH: f32 = 216.0;
const ACTIVE_SESSION_GROUPED_MENU_ROW_HEIGHT: f32 = 30.0;

pub fn grouped_context_menu<H: 'static>(
    tokens: &ThemeTokens,
    i18n: &I18n,
    pointer: Point<Pixels>,
    window: &Window,
    groups: Vec<Vec<AnyElement>>,
    private: bool,
    toggle: fn(&mut H, &mut Context<H>),
    dismiss: fn(&mut H, &mut Context<H>),
    cx: &Context<H>,
) -> AnyElement {
    use oxideterm_gpui_ui::{
        menu::{menu_content, menu_item_with_icon, menu_separator},
        modal::popover_backdrop,
    };
    let non_empty_groups: Vec<Vec<AnyElement>> =
        groups.into_iter().filter(|g| !g.is_empty()).collect();
    let item_count: usize = non_empty_groups.iter().map(Vec::len).sum::<usize>() + 1;
    let separator_count = non_empty_groups.len();
    let menu_height = item_count as f32 * ACTIVE_SESSION_GROUPED_MENU_ROW_HEIGHT
        + separator_count as f32 * 9.0
        + 16.0;
    let viewport = window.viewport_size();
    let placement = oxideterm_gpui_ui::context_menu::clamp_context_menu_position(
        pointer.x.into(),
        pointer.y.into(),
        f32::from(viewport.width),
        f32::from(viewport.height),
        ACTIVE_SESSION_GROUPED_MENU_WIDTH,
        menu_height,
        tokens.spacing.two,
    );
    let mut popup = menu_content(tokens).w(px(ACTIVE_SESSION_GROUPED_MENU_WIDTH));
    for group in non_empty_groups {
        for item in group {
            popup = popup.child(item);
        }
        popup = popup.child(menu_separator(tokens));
    }
    popup = popup.child(
        menu_item_with_icon(
            tokens,
            if private {
                LucideIcon::EyeOff.path()
            } else {
                LucideIcon::Eye.path()
            },
            i18n.t("sessionManager.toolbar.privacy_mode"),
            false,
            false,
        )
        .when(private, |item| {
            item.child(
                svg()
                    .path(LucideIcon::Check.path())
                    .size(px(tokens.metrics.ui_menu_indicator_size))
                    .flex_none()
                    .text_color(rgb(if tokens.ui.is_light() {
                        tokens.ui.text
                    } else {
                        tokens.ui.accent
                    })),
            )
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |h, _, _, cx| {
                dismiss(h, cx);
                toggle(h, cx);
                cx.stop_propagation();
            }),
        ),
    );
    let close = || {
        cx.listener(move |h, _: &MouseDownEvent, _, cx| {
            dismiss(h, cx);
            cx.stop_propagation();
            cx.notify();
        })
    };
    popover_backdrop()
        .on_mouse_down(MouseButton::Left, close())
        .on_mouse_down(MouseButton::Right, close())
        .child(
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(point(px(placement.x), px(placement.y)))
                    .position_mode(AnchoredPositionMode::Window)
                    .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                        tokens,
                        "session-selection-menu-motion",
                        oxideterm_gpui_ui::context_menu::context_menu_event_boundary(
                            div().child(popup),
                        ),
                        -6.0,
                        point(0.5, 0.0),
                    )),
            )
            .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
        )
        .into_any_element()
}

pub fn selection_menu<H: 'static>(
    tokens: &ThemeTokens,
    i18n: &I18n,
    pointer: Point<Pixels>,
    window: &Window,
    actions: Vec<Div>,
    private: bool,
    toggle: fn(&mut H, &mut Context<H>),
    dismiss: fn(&mut H, &mut Context<H>),
    cx: &Context<H>,
) -> AnyElement {
    use oxideterm_gpui_ui::{modal::popover_backdrop, select::*};
    let extra_rows = actions.len();
    let menu_height =
        ACTIVE_SESSION_SELECTION_MENU_HEIGHT * (1 + extra_rows) as f32 + (extra_rows as f32 * 9.0);
    let viewport = window.viewport_size();
    let placement = oxideterm_gpui_ui::context_menu::clamp_context_menu_position(
        pointer.x.into(),
        pointer.y.into(),
        f32::from(viewport.width),
        f32::from(viewport.height),
        ACTIVE_SESSION_SELECTION_MENU_WIDTH,
        menu_height,
        tokens.spacing.two,
    );
    let mut popup = oxideterm_gpui_ui::select::select_overlay_popup(
        tokens,
        ACTIVE_SESSION_SELECTION_MENU_WIDTH,
    );
    for action in actions {
        popup = popup.child(action).child(select_separator(tokens));
    }
    popup = popup.child(select_option_action(
        select_option(
            tokens,
            i18n.t("sessionManager.toolbar.privacy_mode"),
            private,
        ),
        false,
        false,
        cx.listener(move |h, _, _, cx| {
            dismiss(h, cx);
            toggle(h, cx);
        }),
    ));
    let close = || {
        cx.listener(move |h, _: &MouseDownEvent, _, cx| {
            dismiss(h, cx);
            cx.stop_propagation();
            cx.notify();
        })
    };
    popover_backdrop()
        .on_mouse_down(MouseButton::Left, close())
        .on_mouse_down(MouseButton::Right, close())
        .child(
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(point(px(placement.x), px(placement.y)))
                    .position_mode(AnchoredPositionMode::Window)
                    .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                        tokens,
                        "session-selection-menu-motion",
                        oxideterm_gpui_ui::context_menu::context_menu_event_boundary(
                            div().child(popup),
                        ),
                        -6.0,
                        point(0.5, 0.0),
                    )),
            )
            .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
        )
        .into_any_element()
}

pub const SEARCH_HEIGHT: f32 = 36.0;
#[allow(clippy::too_many_arguments)]
pub fn panel(
    tokens: &ThemeTokens,
    transition_gen: Option<u64>,
    background: Rgba,
    blur: Option<Pixels>,
    header: AnyElement,
    search: Option<AnyElement>,
    sidebar_content: AnyElement,
    footer: Option<AnyElement>,
) -> AnyElement {
    let body_content = {
        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(sidebar_content);
        if let Some(transition_gen) = transition_gen {
            oxideterm_gpui_ui::motion::slide_fade_in_x(
                tokens,
                ("sidebar-section-body", transition_gen as usize),
                body,
                -10.0,
                oxideterm_gpui_ui::motion::MotionDuration::Micro,
            )
        } else {
            body.into_any_element()
        }
    };
    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .when_some(blur, |sidebar, radius| sidebar.backdrop_blur(radius))
        .child(header)
        .children(search)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                // Match the activity bar and context sidebar base surface
                // so the full-height navigation body does not read as a card.
                .bg(background)
                .child(body_content),
        )
        .children(footer)
        .into_any_element()
}

pub fn header_title(
    tokens: &ThemeTokens,
    transition_gen: Option<u64>,
    title: AnyElement,
) -> AnyElement {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let title_inner = div()
        .flex()
        .items_center()
        .truncate()
        .text_size(px(tokens.metrics.sidebar_title_font_size))
        .font_weight(if modern {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .text_color(rgb(if modern {
            theme.text_heading
        } else {
            theme.text_secondary
        }))
        .child(title);
    if let Some(transition_gen) = transition_gen {
        oxideterm_gpui_ui::motion::fade_in(
            tokens,
            ("sidebar-header-title", transition_gen as usize),
            title_inner,
            oxideterm_gpui_ui::motion::MotionDuration::Micro,
        )
    } else {
        title_inner.into_any_element()
    }
}

pub fn header(
    tokens: &ThemeTokens,
    base: Div,
    title: AnyElement,
    background: Rgba,
    divider: Rgba,
) -> Div {
    base
        // Align sidebar titles with the neighboring workspace tab bar.
        .h(px(tokens.metrics.tabbar_height))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        // Use the same image-background opacity as the adjacent tab bar
        // without stacking it over the sidebar body's translucent tint.
        .bg(background)
        .when(!tokens.is_modern_shell(), |bar| {
            bar.border_b_1().border_color(divider)
        })
        .pl(px(10.0))
        .pr(px(10.0))
        .gap(px(4.0))
        .child(title)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HeaderAction {
    ReconnectAll,
    Search,
    Sort,
    View,
    New,
}
pub struct HeaderButton {
    pub action: HeaderAction,
    pub icon: LucideIcon,
    pub size: f32,
    pub color: Rgba,
    pub options: IconButtonOptions,
    pub label_key: &'static str,
}
pub struct HeaderActions {
    pub has_disconnected: bool,
    pub search_open: bool,
    pub sort_open: bool,
    pub host_view: bool,
    pub can_create: bool,
}
impl HeaderActions {
    pub fn render(
        self,
        tokens: &ThemeTokens,
        transition_gen: Option<u64>,
        mut bind: impl FnMut(HeaderButton) -> AnyElement,
        update_anchor: impl FnOnce(OverlayAnchor, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        use HeaderAction::*;
        let t = tokens.ui;
        let mut button = |action, icon, label_key, active: bool| {
            bind(HeaderButton {
                action,
                icon,
                label_key,
                size: tokens.metrics.sidebar_action_icon_size,
                color: rgb(if active { t.text } else { t.text_muted }),
                options: IconButtonOptions {
                    has_background: active,
                    background: active.then_some(rgb(t.bg_active)),
                    hover_background: Some(rgb(t.bg_hover)),
                    ..IconButtonOptions::opaque_toolbar(
                        tokens.metrics.sidebar_action_size,
                        ButtonRadius::Md,
                    )
                },
            })
        };
        let slot = |button: AnyElement| div().ml(px(2.0)).child(button);
        let actions = div()
            .flex()
            .items_center()
            .when(self.has_disconnected, |row| {
                row.child(div().mr(px(2.0)).child(button(
                    ReconnectAll,
                    LucideIcon::RefreshCw,
                    "sessions.tree.actions.reconnect_all",
                    false,
                )))
            })
            .child(button(
                Search,
                LucideIcon::Search,
                "sidebar.search.title",
                self.search_open,
            ))
            .child(div().ml(px(2.0)).child(select_anchor_probe(
                SelectAnchorId::ActiveSessionSort,
                button(
                    Sort,
                    LucideIcon::ArrowDownAZ,
                    "sidebar.sort.title",
                    self.sort_open,
                ),
                update_anchor,
            )))
            .child(slot(button(
                View,
                if self.host_view {
                    LucideIcon::Server
                } else {
                    LucideIcon::Folder
                },
                if self.host_view {
                    "sidebar.tooltips.switch_tree"
                } else {
                    "sidebar.tooltips.switch_host"
                },
                self.host_view,
            )))
            .when(self.can_create, |row| {
                row.child(slot(button(
                    New,
                    LucideIcon::Plus,
                    "sidebar.tooltips.new_connection",
                    false,
                )))
            });
        if let Some(transition_gen) = transition_gen {
            oxideterm_gpui_ui::motion::fade_in(
                tokens,
                ("sidebar-header-actions", transition_gen as usize),
                actions,
                oxideterm_gpui_ui::motion::MotionDuration::Micro,
            )
        } else {
            actions.into_any_element()
        }
    }
}

pub fn search_row(tokens: &ThemeTokens, background: Rgba, divider: Rgba) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .h(px(SEARCH_HEIGHT))
        .px_3()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one))
        .border_b_1()
        .border_color(divider)
        .bg(background)
}

pub fn search(
    tokens: &ThemeTokens,
    motions: &DisclosureMotions,
    key: &str,
    content: AnyElement,
) -> AnyElement {
    motions.render(
        key,
        tokens,
        div().flex_none().overflow_hidden().child(content),
        Some(SEARCH_HEIGHT),
    )
}

const EMPTY_STATE_TOP_SPACER_GROW: f32 = 1.0;
const EMPTY_STATE_BOTTOM_SPACER_GROW: f32 = 1.618;

pub fn empty(tokens: &ThemeTokens, title: AnyElement, subtitle: Option<AnyElement>) -> AnyElement {
    let theme = tokens.ui;
    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .px(px(tokens.metrics.empty_sidebar_padding_x))
        .py_4()
        // Place the empty state at the upper golden-ratio point (38.2% / 61.8%)
        // so it stays anchored to the sidebar header instead of sinking to dead center.
        .child(
            div()
                .flex_basis(px(0.0))
                .flex_grow(EMPTY_STATE_TOP_SPACER_GROW),
        )
        .child(
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div().mb(px(10.0)).child(
                        svg()
                            .path(LucideIcon::Server.path())
                            .size(px(22.0))
                            .text_color(rgba((theme.text_muted << 8) | 0x52)),
                    ),
                )
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .opacity(0.74)
                        .child(title),
                )
                .when_some(subtitle, |empty, subtitle| {
                    empty.child(
                        div()
                            .mt_1()
                            .w_full()
                            .text_center()
                            .text_size(px(tokens.metrics.empty_sidebar_subtitle_font_size))
                            .text_color(rgb(theme.text_muted))
                            .opacity(0.68)
                            .child(subtitle),
                    )
                }),
        )
        .child(
            div()
                .flex_basis(px(0.0))
                .flex_grow(EMPTY_STATE_BOTTOM_SPACER_GROW),
        )
        .into_any_element()
}

pub fn empty_body(tokens: &ThemeTokens, i18n: &I18n, empty: Option<AnyElement>) -> Div {
    let body = div().flex_1().min_h(px(0.0)).w_full();
    match empty {
        Some(empty) => body.flex().flex_col().child(empty),
        None => body
            .p_4()
            .text_size(px(tokens.metrics.sidebar_title_font_size))
            .text_color(rgb(tokens.ui.text_muted))
            .child(i18n.t_ref("sidebar.search.empty")),
    }
}

pub fn list(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_h(px(0.))
        .w_full()
        .pt(px(crate::activity::PRIMARY_SIDEBAR_CONTENT_TOP_INSET))
}
pub fn list_item(content: AnyElement) -> Div {
    div().px_1().child(content)
}

pub fn footer(
    tokens: &ThemeTokens,
    i18n: &I18n,
    count: usize,
    selected: usize,
    summary: Option<(usize, usize)>,
    background: Rgba,
    divider: Rgba,
) -> AnyElement {
    let theme = tokens.ui;
    // Deletion outcome takes over the footer label until the next
    // selection action resets it; otherwise both live counts are shown.
    let label = if let Some((removed, skipped)) = summary {
        if skipped > 0 {
            i18n.t_with(
                "sidebar.session_removed_count_skipped",
                &[
                    ("removed", &removed.to_string()),
                    ("skipped", &skipped.to_string()),
                ],
            )
        } else {
            i18n.t_count("sidebar.session_removed_count", removed as u64)
        }
    } else {
        i18n.t_with(
            "sidebar.session_footer_counts",
            &[
                ("active", &count.to_string()),
                ("selected", &selected.to_string()),
            ],
        )
    };
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .h(px(oxideterm_gpui_ui::WORKSPACE_STATUS_BAR_HEIGHT))
        .px(px(tokens.spacing.three))
        .py_0()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.two))
        .when(!tokens.is_modern_shell(), |bar| {
            bar.border_t_1().border_color(divider)
        })
        .bg(background)
        .child(
            div()
                .flex_none()
                .size(px(6.0))
                .rounded_full()
                .opacity(if count > 0 { 1.0 } else { 0.55 })
                .bg(rgb(if count > 0 {
                    theme.success
                } else {
                    theme.text_muted
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(tokens.metrics.ui_text_xs))
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .text_color(rgb(theme.text_muted))
                .child(label),
        )
        .into_any_element()
}
