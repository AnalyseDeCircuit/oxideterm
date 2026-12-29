//! Workspace navigation layout. The host chooses available actions and owns plugin views.
use crate::SidebarSection;
use gpui::{AnimationExt, AnyElement, Div, Rgba, Stateful, div, prelude::*, px, rgb, rgba};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_theme::ThemeTokens;

pub const PRIMARY_SIDEBAR_CONTENT_TOP_INSET: f32 = 4.0;

pub fn separator(tokens: &ThemeTokens, divider: Rgba) -> Div {
    div()
        .flex_none()
        .w(px(tokens.metrics.divider_width))
        .h(px(tokens.metrics.divider_height))
        .mt(px(2.0))
        .mb(px(tokens.metrics.activity_icon_gap + 2.0))
        .bg(divider)
}

pub fn primary(
    tokens: &ThemeTokens,
    divider: Rgba,
    separate_tools: bool,
    active_section: Option<SidebarSection>,
    mut render: impl FnMut(SidebarSection, LucideIcon) -> Option<AnyElement>,
) -> Stateful<Div> {
    let mut children = Vec::new();
    let mut rendered = false;
    let mut divided = false;
    let mut cursor_y = PRIMARY_SIDEBAR_CONTENT_TOP_INSET;
    let mut active_y = None;
    let mut spacers_before_active = Vec::new();
    let item_step = tokens.metrics.activity_icon_size + tokens.metrics.activity_icon_gap;
    let sep_step = tokens.metrics.divider_height + 4.0 + tokens.metrics.activity_icon_gap;
    for (index, (section, icon)) in SidebarSection::PRIMARY_ITEMS.into_iter().enumerate() {
        let Some(item) = render(section, icon) else {
            continue;
        };
        if index >= 3 && separate_tools && !divided && rendered {
            children.push(separator(tokens, divider).into_any_element());
            if active_y.is_none() {
                spacers_before_active.push(
                    div()
                        .flex_none()
                        .w(px(tokens.metrics.divider_width))
                        .h(px(tokens.metrics.divider_height))
                        .mt(px(2.0))
                        .mb(px(tokens.metrics.activity_icon_gap + 2.0))
                        .into_any_element(),
                );
            }
            cursor_y += sep_step;
        }
        if active_section == Some(section) {
            active_y = Some(cursor_y);
        } else if active_y.is_none() {
            spacers_before_active.push(
                div()
                    .flex_none()
                    .size(px(tokens.metrics.activity_icon_size))
                    .mb(px(tokens.metrics.activity_icon_gap))
                    .into_any_element(),
            );
        }
        rendered = true;
        divided |= index >= 3;
        children.push(item);
        cursor_y += item_step;
    }

    let sliding_pill = (tokens.is_modern_shell())
        .then_some(active_y)
        .flatten()
        .map(|target_y| {
            let theme = tokens.ui;
            let active_bg = if theme.is_light() {
                rgb(theme.bg_card)
            } else {
                rgb(theme.bg_elevated)
            };
            let active_border =
                rgba((theme.border_strong << 8) | if theme.is_light() { 0x88 } else { 0x78 });
            let size = tokens.metrics.activity_icon_size;
            // Mirror the flex column above the active item with invisible spacers so
            // Taffy places the settled pill on the exact device-pixel row as its button
            // at every fractional DPI scale while keeping the pill painted behind all icons.
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .pt(px(PRIMARY_SIDEBAR_CONTENT_TOP_INSET))
                .flex()
                .flex_col()
                .items_center()
                .children(spacers_before_active)
                .child(
                    div().relative().flex_none().size(px(size)).child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(px(size))
                            .child(oxideterm_gpui_ui::surface::opaque_control_surface(
                                div()
                                    .size_full()
                                    .rounded(px(tokens.radii.modern_row()))
                                    .bg(active_bg)
                                    .border_1()
                                    .border_color(active_border)
                                    .shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(tokens)),
                            ))
                            .with_spring(
                                "activity-primary-active-pill",
                                oxideterm_gpui_ui::motion::glide_spring(tokens, target_y)
                                    .with_epsilon(0.25),
                                move |pill, y| {
                                    let offset = y - target_y;
                                    if offset.abs() <= 0.25 {
                                        pill.top_0()
                                    } else {
                                        pill.top(px(offset))
                                    }
                                },
                            ),
                    ),
                )
        });

    div()
        .id("activity-primary-items")
        .relative()
        .min_h_0()
        .flex_1()
        .w_full()
        .pt(px(PRIMARY_SIDEBAR_CONTENT_TOP_INSET))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .children(sliding_pill)
        .children(children)
}

pub fn footer(tokens: &ThemeTokens, divider: Rgba) -> Div {
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .w(px(tokens.metrics.divider_width))
                .h(px(tokens.metrics.divider_height))
                .mb(px(tokens.metrics.activity_icon_gap + 2.0))
                .bg(divider),
        )
}

pub fn left_body(
    primary_items: Stateful<Div>,
    bottom: Div,
    background: Rgba,
    mut render: impl FnMut(SidebarSection, LucideIcon) -> Option<AnyElement>,
    popover: Option<AnyElement>,
) -> Div {
    let bottom = bottom
        .children(
            SidebarSection::FOOTER_ITEMS
                .into_iter()
                .filter_map(|(section, icon)| render(section, icon)),
        )
        .children(popover);
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .pb_2()
        .flex()
        .flex_col()
        .items_center()
        // The content column keeps the lighter sidebar tint without
        // placing another translucent layer beneath the top chrome.
        .bg(background)
        .child(primary_items)
        .child(bottom)
}

pub fn right_body(
    tokens: &ThemeTokens,
    background: Rgba,
    tools: AnyElement,
    lock: Option<AnyElement>,
) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .pt(px(PRIMARY_SIDEBAR_CONTENT_TOP_INSET))
        .flex()
        .flex_col()
        .items_center()
        .bg(background)
        .child(tools)
        .when_some(lock, |body, button| {
            body.child(
                div()
                    .flex_none()
                    .pt(px(tokens.spacing.two))
                    .pb(px(tokens.spacing.two))
                    .mb(px(tokens.metrics.activity_icon_gap))
                    .child(button),
            )
        })
}
