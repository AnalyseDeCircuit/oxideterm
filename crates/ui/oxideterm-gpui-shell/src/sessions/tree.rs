//! Shared node, terminal and command rows. The hosts supply display data and
//! bind operations by their own node, pane or terminal identities.
use crate::chrome::mix_rgb;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    disclosure_motion::DisclosureMotions,
    icons::LucideIcon,
    tree::{TreeGuideMetrics, tree_guide_child},
};
use oxideterm_theme::{AppUiColors, ThemeTokens};
use oxideterm_workspace::TerminalSessionId;
pub const SESSION_TREE_ICON_SIZE: f32 = 14.0;
pub const SESSION_TREE_CHILD_ICON_SIZE: f32 = 12.0;
pub const SESSION_ROW_SELECTED_BG_ALPHA: u32 = 0x1a;
const SESSION_ROW_PARENT_ACTIVE_BG_ALPHA: u32 = 0x10;
#[derive(Clone, Copy)]
pub enum SessionActionVariant {
    Primary,
    Danger,
}
fn glyph(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}
pub fn node_height(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        30.0_f32.max((tokens.metrics.ui_text_xs + 18.0).round())
    } else {
        28.0_f32.max((tokens.metrics.ui_text_xs + 16.0).round())
    }
}
pub fn item_height(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        28.0_f32.max((tokens.metrics.ui_text_xs + 16.0).round())
    } else {
        24.0_f32.max((tokens.metrics.ui_text_xs + 12.0).round())
    }
}
fn session_item_surface(tokens: &ThemeTokens, selected: bool) -> Div {
    let theme = tokens.ui;
    if tokens.is_modern_shell() {
        if selected {
            let surface = if theme.is_light() {
                rgb(theme.bg_card)
            } else {
                rgb(theme.bg_elevated)
            };
            let border =
                rgba((theme.border_strong << 8) | if theme.is_light() { 0x88 } else { 0x78 });
            div()
                .bg(surface)
                .border_1()
                .border_color(border)
                .shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(tokens))
        } else {
            let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(tokens);
            div().hover(move |style| style.bg(hover_bg))
        }
    } else if selected {
        div().bg(rgba((theme.accent << 8) | SESSION_ROW_SELECTED_BG_ALPHA))
    } else {
        div().hover(move |style| style.bg(rgb(theme.bg_hover)))
    }
}

/// Vertical selection marker shared by row surfaces: a 2px accent pill inset
/// from the row edges, drawn only while the row joins the batch selection.
pub fn session_row_accent_bar(theme: AppUiColors) -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(5.0))
        .bottom(px(5.0))
        .w(px(2.0))
        .rounded_full()
        .bg(rgb(theme.accent))
}

pub fn node_row(tokens: &ThemeTokens, selected: bool, accent_bar: bool, height: f32) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let radius = if modern {
        tokens.radii.modern_row()
    } else {
        tokens.radii.sm
    };
    let surface = if modern {
        // Reserve the bright elevated pill for the active child page; host headers
        // stay calm with a soft tint so parent and active child never compete.
        let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(tokens);
        if accent_bar {
            div().bg(rgba((theme.accent << 8) | SESSION_ROW_SELECTED_BG_ALPHA))
        } else if selected {
            div()
                .bg(oxideterm_gpui_ui::control_soft_fill_color(tokens))
                .hover(move |style| style.bg(hover_bg))
        } else {
            div().hover(move |style| style.bg(hover_bg))
        }
    } else if accent_bar {
        div().bg(rgba((theme.accent << 8) | SESSION_ROW_SELECTED_BG_ALPHA))
    } else if selected {
        div()
            .bg(rgba(
                (theme.accent << 8) | SESSION_ROW_PARENT_ACTIVE_BG_ALPHA,
            ))
            .hover(move |style| style.bg(rgb(theme.bg_hover)))
    } else {
        div().hover(move |style| style.bg(rgb(theme.bg_hover)))
    };
    surface
        .group("session-node-row")
        .relative()
        .w_full()
        .min_w_0()
        .h(px(height))
        .px_2()
        .flex()
        .items_center()
        .rounded(px(radius))
        .cursor_pointer()
        .when(accent_bar, |row| row.child(session_row_accent_bar(theme)))
}

/// Right-aligned hover action capsule overlaid on a Modern session host row.
/// Anchoring absolutely keeps the hostname at full width while idle.
pub fn node_hover_actions(tokens: &ThemeTokens, buttons: Vec<AnyElement>) -> AnyElement {
    let theme = tokens.ui;
    let capsule_bg = if theme.is_light() {
        rgb(theme.bg_card)
    } else {
        rgb(theme.bg_elevated)
    };
    let capsule_border = oxideterm_gpui_ui::control_border_color(tokens);
    // Anchor left of the trailing 6px status dot (8px row padding + 6px dot +
    // 6px gap) so hovering quick actions never cover the live connection dot.
    div()
        .absolute()
        .right(px(20.0))
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .opacity(0.0)
        .group_hover("session-node-row", |el| el.opacity(1.0))
        .child(
            div()
                .h(px(22.0))
                .px(px(2.0))
                .flex()
                .items_center()
                .gap(px(1.0))
                .rounded(px(tokens.radii.modern_scaled(6.0, 10.0)))
                .bg(capsule_bg)
                .border_1()
                .border_color(capsule_border)
                .children(buttons),
        )
        .into_any_element()
}

pub fn node_hover_action_button(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    icon: LucideIcon,
    label: String,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    let tooltip_tokens = *tokens;
    let tooltip_label = label.clone();
    let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(tokens);
    div()
        .id(id)
        .group("session-hover-action-btn")
        .size(px(18.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(oxideterm_theme::UiRadii::modern_concentric(
            tokens.radii.modern_scaled(6.0, 10.0),
            2.0,
        )))
        .role(gpui::Role::Button)
        .aria_label(label)
        .tooltip(move |_window, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(
                tooltip_tokens,
                tooltip_label.clone(),
                None,
                cx,
            )
        })
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .child(
            svg()
                .path(icon.path())
                .size(px(12.0))
                .text_color(rgb(theme.text_muted))
                .group_hover("session-hover-action-btn", move |style| {
                    style.text_color(rgb(theme.text_heading))
                }),
        )
        .on_mouse_down(MouseButton::Left, on_press)
        .on_click(|_, _, cx| cx.stop_propagation())
        .into_any_element()
}

pub fn status_dot(color: u32) -> AnyElement {
    div()
        .ml(px(6.0))
        .size(px(6.0))
        .flex_none()
        .rounded_full()
        .bg(rgb(color))
        .into_any_element()
}

pub struct NodeHeader<'a> {
    pub id: &'a str,
    pub title: String,
    pub port: Option<String>,
    pub leading_icon: AnyElement,
    pub expanded: bool,
    pub chevron_label: String,
    pub mono_font_family: SharedString,
    pub terminal_count: usize,
    pub local_group: bool,
    pub show_ssh_badge: bool,
    pub dot_color: u32,
    pub reorder_hint: bool,
    pub dim_chevron: bool,
    pub trailing_actions: Option<AnyElement>,
}
impl NodeHeader<'_> {
    pub fn render(
        self,
        tokens: &ThemeTokens,
        row: Stateful<Div>,
        toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let Self {
            id,
            title: display_node_title,
            port,
            leading_icon,
            expanded,
            chevron_label,
            mono_font_family,
            terminal_count,
            local_group,
            show_ssh_badge,
            dot_color,
            reorder_hint,
            dim_chevron,
            trailing_actions,
        } = self;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let text_size = tokens.metrics.ui_text_xs;
        let meta_text_size = tokens.metrics.ui_text_2xs;
        let muted_text = rgb(theme.text_muted);
        let row_text = rgb(theme.text_heading);
        let icon_selector = format!("session-header-icon-{id}");
        let title_selector = format!("session-header-title-{id}");
        let focus_ring = oxideterm_gpui_ui::button::tauri_focus_visible_ring(tokens);
        // In Modern mode show the count only while collapsed as a clean digit so
        // the hostname keeps maximum width and expanded rows stay visually quiet.
        let show_count = if modern {
            !expanded && terminal_count > 0
        } else {
            terminal_count > 0
        };
        let has_hover_actions = trailing_actions.is_some();
        row.child(
            div()
                .id(gpui::SharedString::from(format!(
                    "session-node-toggle-{}",
                    id
                )))
                .w(px(12.0))
                .h(px(20.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(tokens.radii.sm))
                .when(modern && dim_chevron, |el| el.opacity(0.35))
                .role(gpui::Role::Button)
                .aria_label(chevron_label)
                .focusable()
                .tab_stop(true)
                .focus_visible(move |style| style.shadow(focus_ring))
                .child(oxideterm_gpui_ui::motion::animated_chevron(
                    tokens,
                    (
                        SharedString::from(format!("session-node-chevron-{id}")),
                        expanded as usize,
                    ),
                    svg()
                        .path(LucideIcon::ChevronRight.path())
                        .size(px(12.0))
                        .text_color(muted_text),
                    expanded,
                ))
                .on_click(toggle),
        )
        .child(
            div()
                .ml(px(6.0))
                .w(px(14.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .debug_selector(move || icon_selector)
                .child(leading_icon),
        )
        .child(
            div()
                .ml(px(6.0))
                .min_w(px(0.0))
                .flex_1()
                .truncate()
                .text_size(px(text_size))
                .font_weight(if modern {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(row_text)
                .debug_selector(move || title_selector)
                .child(display_node_title),
        )
        .when_some(port, |row, display_port_text| {
            row.child(
                div()
                    .ml_2()
                    .flex_none()
                    .child(oxideterm_gpui_ui::monospace_datum(
                        tokens,
                        display_port_text,
                        Some(mono_font_family.clone()),
                        oxideterm_gpui_ui::MonospaceDatumOptions::new(
                            oxideterm_gpui_ui::MonospaceDatumTone::Muted,
                        )
                        .text_size(meta_text_size),
                    )),
            )
        })
        .when(show_count, |row| {
            row.child(
                div()
                    .ml_2()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(3.0))
                    .when(has_hover_actions, |el| {
                        el.group_hover("session-node-row", |el| el.opacity(0.0))
                    })
                    .when(!local_group && !modern, |count| {
                        count.child(glyph(
                            LucideIcon::Terminal,
                            SESSION_TREE_CHILD_ICON_SIZE,
                            muted_text,
                        ))
                    })
                    .child(oxideterm_gpui_ui::monospace_datum(
                        tokens,
                        terminal_count.to_string(),
                        Some(mono_font_family),
                        oxideterm_gpui_ui::MonospaceDatumOptions::new(
                            oxideterm_gpui_ui::MonospaceDatumTone::Muted,
                        )
                        .text_size(meta_text_size),
                    )),
            )
        })
        .when(show_ssh_badge, |row| {
            row.child(
                div()
                    .ml(px(6.0))
                    .flex_none()
                    .when(has_hover_actions, |el| {
                        el.group_hover("session-node-row", |el| el.opacity(0.0))
                    })
                    .child(oxideterm_gpui_ui::protocol_micro_badge(
                        tokens,
                        "SSH",
                        oxideterm_gpui_ui::StatusTone::Neutral,
                    )),
            )
        })
        .child(status_dot(dot_color))
        .when(!modern && reorder_hint, |row| {
            row.child(div().ml(px(4.0)).flex_none().child(glyph(
                LucideIcon::ArrowUpDown,
                12.0,
                muted_text,
            )))
        })
        .when_some(trailing_actions, |row, actions| row.child(actions))
    }
}

pub fn node(
    tokens: &ThemeTokens,
    motions: &DisclosureMotions,
    key: &str,
    header: AnyElement,
    children: Vec<AnyElement>,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .when(tokens.is_modern_shell(), |el| el.pb(px(4.0)))
        .child(header)
        .when(!children.is_empty(), |row| {
            row.child(
                motions.render(
                    key,
                    tokens,
                    div()
                        .w_full()
                        .pt(px(2.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(children),
                    None,
                ),
            )
        })
        .into_any_element()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalRowBadge {
    pub icon: LucideIcon,
    pub color: u32,
    pub progress: Option<u8>,
    pub attention: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn terminal(
    tokens: &ThemeTokens,
    session_id: TerminalSessionId,
    active: bool,
    text: String,
    icon: AnyElement,
    activity: Option<TerminalRowBadge>,
    close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    focus: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    let item_height = item_height(tokens);
    let text_size = tokens.metrics.ui_text_xs;
    let icon_selector = format!("session-terminal-icon-{}", session_id.0);
    let label_selector = format!("session-terminal-label-{}", session_id.0);
    let modern = tokens.is_modern_shell();
    session_item_surface(tokens, active)
        .id(SharedString::from(format!(
            "session-terminal-row-{}",
            session_id.0
        )))
        .group("session-terminal-item")
        .relative()
        .w_full()
        .h(px(item_height))
        .pl(px(if modern { 8.0 } else { 6.0 }))
        .pr(px(if modern { 6.0 } else { 8.0 }))
        .gap(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .rounded(px(if modern {
            tokens.radii.modern_row()
        } else {
            tokens.radii.sm
        }))
        .cursor_pointer()
        .when(!modern && active, |row| {
            row.child(session_row_accent_bar(theme))
        })
        .child(
            div()
                .w(px(14.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .debug_selector(move || icon_selector)
                .child(icon),
        )
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .truncate()
                .text_size(px(text_size))
                .font_weight(if active {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(rgb(if active {
                    theme.text_heading
                } else {
                    theme.text_secondary
                }))
                .debug_selector(move || label_selector)
                .child(text),
        )
        .when_some(activity, |row, badge| {
            let bg_alpha = if badge.attention {
                if modern { 0x26 } else { 0x20 }
            } else if modern {
                0x1c
            } else {
                0x16
            };
            let border_alpha = if badge.attention { 0x4d } else { 0x33 };
            row.child(
                div()
                    .h(px(15.0))
                    .px(px(if badge.progress.is_some() { 5.0 } else { 3.5 }))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.5))
                    .rounded(px(if modern { 999.0 } else { tokens.radii.sm }))
                    .bg(rgba((badge.color << 8) | bg_alpha))
                    .border_1()
                    .border_color(rgba((badge.color << 8) | border_alpha))
                    .child(glyph(badge.icon, 9.5, rgb(badge.color)))
                    .when_some(badge.progress, |pill, pct| {
                        pill.child(
                            div()
                                .text_size(px(9.5))
                                .line_height(px(11.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(badge.color))
                                .child(format!("{pct}%")),
                        )
                    }),
            )
        })
        .child(
            div()
                .id(SharedString::from(format!(
                    "session-terminal-close-{}",
                    session_id.0
                )))
                .size(px(20.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(tokens.radii.sm))
                .opacity(0.0)
                .group_hover("session-terminal-item", |button| button.opacity(0.75))
                .hover(move |button| button.opacity(1.0).bg(rgb(theme.bg_hover)))
                .child(glyph(LucideIcon::X, 12.0, rgb(theme.text_muted)))
                .on_mouse_down(MouseButton::Left, close)
                .on_click(|_, _, cx| cx.stop_propagation()),
        )
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, focus)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn open_page(
    tokens: &ThemeTokens,
    id_suffix: &str,
    active: bool,
    text: String,
    icon: LucideIcon,
    close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    focus: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    let item_height = item_height(tokens);
    let text_size = tokens.metrics.ui_text_xs;
    let modern = tokens.is_modern_shell();
    let icon_color = if active {
        rgb(theme.accent)
    } else {
        rgb(theme.text_muted)
    };
    session_item_surface(tokens, active)
        .id(SharedString::from(format!("session-page-row-{id_suffix}")))
        .group("session-page-item")
        .relative()
        .w_full()
        .h(px(item_height))
        .pl(px(if modern { 8.0 } else { 6.0 }))
        .pr(px(if modern { 6.0 } else { 8.0 }))
        .gap(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .rounded(px(if modern {
            tokens.radii.modern_row()
        } else {
            tokens.radii.sm
        }))
        .cursor_pointer()
        .when(!modern && active, |row| {
            row.child(session_row_accent_bar(theme))
        })
        .child(
            div()
                .w(px(14.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(icon, SESSION_TREE_CHILD_ICON_SIZE, icon_color)),
        )
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .truncate()
                .text_size(px(text_size))
                .font_weight(if active {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(rgb(if active {
                    theme.text_heading
                } else {
                    theme.text_secondary
                }))
                .child(text),
        )
        .child(
            div()
                .id(SharedString::from(format!(
                    "session-page-close-{id_suffix}"
                )))
                .size(px(20.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(tokens.radii.sm))
                .opacity(0.0)
                .group_hover("session-page-item", |button| button.opacity(0.75))
                .hover(move |button| button.opacity(1.0).bg(rgb(theme.bg_hover)))
                .child(glyph(LucideIcon::X, 12.0, rgb(theme.text_muted)))
                .on_mouse_down(MouseButton::Left, close)
                .on_click(|_, _, cx| cx.stop_propagation()),
        )
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, focus)
        .into_any_element()
}

/// Renders only live terminal and open page rows under a Modern session node,
/// keeping tree guides accurate when jump-host children continue below.
#[allow(clippy::too_many_arguments)]
pub fn active_page_segments<T, P>(
    tokens: &ThemeTokens,
    depth: usize,
    ancestor_continues: &[bool],
    continues: bool,
    terminals: &[T],
    pages: &[P],
    mut terminal: impl FnMut(&T, usize) -> AnyElement,
    mut page: impl FnMut(&P) -> AnyElement,
) -> Vec<AnyElement> {
    let mut remaining = terminals.len() + pages.len();
    let mut children = Vec::with_capacity(remaining);
    let guide = |last, child| {
        tree_guide_child(
            tokens,
            TreeGuideMetrics::session_tree(),
            depth,
            ancestor_continues,
            last,
            child,
        )
    };
    for (index, id) in terminals.iter().enumerate() {
        remaining -= 1;
        children.push(guide(!continues && remaining == 0, terminal(id, index + 1)));
    }
    for entry in pages {
        remaining -= 1;
        children.push(guide(!continues && remaining == 0, page(entry)));
    }
    children
}

#[allow(clippy::too_many_arguments)]
pub fn action(
    tokens: &ThemeTokens,
    owner_key: &str,
    debug_key: &'static str,
    icon: LucideIcon,
    label: String,
    variant: SessionActionVariant,
    active: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    let item_height = item_height(tokens);
    let text_size = tokens.metrics.ui_text_xs;
    let idle_label_color = mix_rgb(theme.text, theme.text_muted, 0.42);
    let idle_icon_color = theme.text_muted;
    let modern = tokens.is_modern_shell();
    let (hover_bg, hover_fg) = match variant {
        SessionActionVariant::Primary => (
            if modern {
                oxideterm_gpui_ui::control_soft_hover_color(tokens)
            } else {
                rgb(theme.bg_hover)
            },
            if modern {
                theme.text_heading
            } else {
                theme.text
            },
        ),
        SessionActionVariant::Danger => (
            if modern {
                rgba((theme.error << 8) | if theme.is_light() { 0x18 } else { 0x24 })
            } else {
                rgb(mix_rgb(theme.bg_hover, theme.error, 0.14))
            },
            theme.error,
        ),
    };
    let active_surface = if theme.is_light() {
        rgb(theme.bg_card)
    } else {
        rgb(theme.bg_elevated)
    };
    let row_selector = format!("session-action-row-{debug_key}");
    let icon_selector = format!("session-action-icon-{debug_key}");
    let label_selector = format!("session-action-label-{debug_key}");
    div()
        // Stateful id + row text_color ensures GPUI resolves hovered label
        // colors during request_layout, before GroupHitboxes::push runs in paint.
        .id(SharedString::from(format!(
            "session-action-{owner_key}-{debug_key}"
        )))
        .group("session-action-row")
        .h(px(item_height))
        .w_full()
        .pl(px(if modern { 8.0 } else { 6.0 }))
        .pr(px(8.0))
        .gap(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .relative()
        .rounded(px(if modern {
            tokens.radii.modern_row()
        } else {
            tokens.radii.sm
        }))
        .text_size(px(text_size))
        .when(modern && active, |row| {
            row.font_weight(gpui::FontWeight::MEDIUM)
        })
        .text_color(rgb(if active {
            if modern {
                theme.text_heading
            } else {
                theme.text
            }
        } else {
            idle_label_color
        }))
        .cursor_pointer()
        .when(active && modern, |row| {
            row.bg(active_surface)
                .border_1()
                .border_color(rgba(
                    (theme.border_strong << 8) | if theme.is_light() { 0x88 } else { 0x78 },
                ))
                .shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(tokens))
        })
        .when(active && !modern, |row| {
            row.bg(rgba((theme.accent << 8) | SESSION_ROW_SELECTED_BG_ALPHA))
                .child(session_row_accent_bar(theme))
        })
        .when(!active || !modern, |row| {
            row.hover(move |row| row.bg(hover_bg).text_color(rgb(hover_fg)))
        })
        .debug_selector(move || row_selector)
        .child(
            div()
                .w(px(14.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .debug_selector(move || icon_selector)
                .child(
                    svg()
                        .path(icon.path())
                        .size(px(SESSION_TREE_CHILD_ICON_SIZE))
                        // Mirror the terminal child rows: the icon takes
                        // the accent color while the row is active.
                        .text_color(rgb(if active {
                            theme.accent
                        } else {
                            idle_icon_color
                        }))
                        .group_hover("session-action-row", move |icon| {
                            icon.text_color(rgb(hover_fg))
                        }),
                ),
        )
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .truncate()
                .debug_selector(move || label_selector)
                .child(label),
        )
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, listener)
        .into_any_element()
}

/// Only the final visible child ends its guide. A jump host may have nested
/// nodes following the command rows, in which case its rail continues.
#[allow(clippy::too_many_arguments)]
pub fn segments<T, A>(
    tokens: &ThemeTokens,
    depth: usize,
    ancestor_continues: &[bool],
    continues: bool,
    terminals: &[T],
    tools: impl ExactSizeIterator<Item = A>,
    lifecycle: impl ExactSizeIterator<Item = A>,
    mut terminal: impl FnMut(&T, usize) -> AnyElement,
    mut action: impl FnMut(A, bool) -> AnyElement,
) -> Vec<AnyElement> {
    let has_tools = tools.len() > 0;
    let has_lifecycle = lifecycle.len() > 0;
    let mut remaining = terminals.len() + tools.len() + lifecycle.len();
    let mut children = Vec::with_capacity(remaining + 2);
    let guide = |last, child| {
        tree_guide_child(
            tokens,
            TreeGuideMetrics::session_tree(),
            depth,
            ancestor_continues,
            last,
            child,
        )
    };
    for (index, id) in terminals.iter().enumerate() {
        remaining -= 1;
        children.push(guide(!continues && remaining == 0, terminal(id, index + 1)));
    }
    if !terminals.is_empty() && (has_tools || has_lifecycle) {
        children.push(guide(
            false,
            div()
                .w_full()
                .h(px(7.0))
                .pl(px(6.0))
                .pr(px(8.0))
                .flex()
                .items_center()
                .child(
                    div()
                        .w_full()
                        .h(px(1.0))
                        .bg(rgba((tokens.ui.border << 8) | 0x38)),
                )
                .into_any_element(),
        ));
    }
    for tool in tools {
        remaining -= 1;
        children.push(guide(!continues && remaining == 0, action(tool, false)));
    }
    if has_tools && has_lifecycle {
        children.push(guide(false, div().w_full().h(px(2.0)).into_any_element()));
    }
    for last in lifecycle {
        remaining -= 1;
        children.push(guide(!continues && remaining == 0, action(last, true)));
    }
    children
}
