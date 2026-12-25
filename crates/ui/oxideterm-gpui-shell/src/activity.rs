//! Workspace navigation layout. The host chooses available actions and owns plugin views.
use crate::SidebarSection;
use gpui::{AnyElement, Div, Rgba, Stateful, div, prelude::*, px};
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
    mut render: impl FnMut(SidebarSection, LucideIcon) -> Option<AnyElement>,
) -> Stateful<Div> {
    let mut primary_items = div()
        .id("activity-primary-items")
        .min_h_0()
        .flex_1()
        .w_full()
        .pt(px(PRIMARY_SIDEBAR_CONTENT_TOP_INSET))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center();
    let mut rendered = false;
    let mut divided = false;
    for (index, (section, icon)) in SidebarSection::PRIMARY_ITEMS.into_iter().enumerate() {
        let Some(item) = render(section, icon) else {
            continue;
        };
        if index >= 3 && separate_tools && !divided && rendered {
            primary_items = primary_items.child(separator(tokens, divider));
        }
        rendered = true;
        divided |= index >= 3;
        primary_items = primary_items.child(item);
    }
    primary_items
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
