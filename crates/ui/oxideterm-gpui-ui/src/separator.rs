use gpui::{Div, Styled, div, prelude::*, px, rgb, rgba};
use oxideterm_theme::ThemeTokens;

pub const SIDEBAR_RESIZE_DIVIDER_WIDTH: f32 = 1.0;
pub const SIDEBAR_RESIZE_HOTZONE_WIDTH: f32 = 9.0;
pub const MODERN_SIDEBAR_RESIZE_HOTZONE_INSET: f32 = 2.0;
pub const MODERN_SIDEBAR_RESIZE_PILL_WIDTH: f32 = 3.0;
pub const MODERN_SIDEBAR_RESIZE_PILL_HEIGHT: f32 = 36.0;
const MODERN_SIDEBAR_GUTTER_WIDTH: f32 = 6.0;

pub fn sidebar_resize_hotzone_chrome(
    element_id: &'static str,
    line_color: gpui::Rgba,
    divider_at_right: bool,
) -> gpui::Stateful<Div> {
    sidebar_resize_hotzone_chrome_with_idle(
        element_id,
        line_color,
        line_color.alpha(1.0),
        divider_at_right,
    )
}

pub fn sidebar_resize_hotzone_chrome_with_idle(
    element_id: &'static str,
    idle_color: gpui::Rgba,
    hover_color: gpui::Rgba,
    divider_at_right: bool,
) -> gpui::Stateful<Div> {
    div()
        .id(element_id)
        .group(element_id)
        .absolute()
        .w(px(SIDEBAR_RESIZE_HOTZONE_WIDTH))
        .cursor_col_resize()
        // Keep the full drag target inside the sidebar so adjacent content
        // remains selectable even when it has no padding.
        .occlude()
        .bg(rgba(0x00000000))
        .child(
            div()
                .absolute()
                .when(divider_at_right, |divider| divider.right_0())
                .when(!divider_at_right, |divider| divider.left_0())
                .top_0()
                .bottom_0()
                .w(px(SIDEBAR_RESIZE_DIVIDER_WIDTH))
                // Keep the resize cursor when the pointer lands on the painted line itself.
                .cursor_col_resize()
                .bg(idle_color)
                .group_hover(element_id, move |style| style.bg(hover_color)),
        )
}

/// Resize hotzone for docked Modern sidebars: spans the 6px gutter between the
/// sidebar and the rounded workspace sheet (`[seam - 2 .. seam + 7]`) and reveals
/// a vertically centered 3x36px grab pill on hover or while actively dragging.
pub fn modern_sidebar_resize_pill_hotzone(
    element_id: &'static str,
    hover_color: gpui::Rgba,
    active_color: gpui::Rgba,
    active: bool,
    sidebar_on_left: bool,
) -> gpui::Stateful<Div> {
    let pill_offset = MODERN_SIDEBAR_RESIZE_HOTZONE_INSET
        + (MODERN_SIDEBAR_GUTTER_WIDTH - MODERN_SIDEBAR_RESIZE_PILL_WIDTH) * 0.5;
    div()
        .id(element_id)
        .group(element_id)
        .absolute()
        .w(px(SIDEBAR_RESIZE_HOTZONE_WIDTH))
        .flex()
        .items_center()
        .cursor_col_resize()
        .occlude()
        .bg(rgba(0x00000000))
        .child(
            div()
                .flex_none()
                .when(sidebar_on_left, |pill| pill.ml(px(pill_offset)))
                .when(!sidebar_on_left, |pill| pill.ml_auto().mr(px(pill_offset)))
                .w(px(MODERN_SIDEBAR_RESIZE_PILL_WIDTH))
                .h(px(MODERN_SIDEBAR_RESIZE_PILL_HEIGHT))
                .rounded_full()
                .cursor_col_resize()
                .when(active, |pill| pill.bg(active_color))
                .when(!active, |pill| {
                    pill.bg(rgba(0x00000000))
                        .group_hover(element_id, move |style| style.bg(hover_color))
                }),
        )
}

/// Internal split-seam resize hotzone for a docked context panel living inside
/// the Modern rounded workbench sheet. Invisible at rest so the sheet's own
/// 1px hairline stays crisp; reveals a centered 2px split guide on hover or
/// active drag.
pub fn modern_workbench_split_hotzone(
    element_id: &'static str,
    hover_color: gpui::Rgba,
    active_color: gpui::Rgba,
    active: bool,
) -> gpui::Stateful<Div> {
    div()
        .id(element_id)
        .group(element_id)
        .absolute()
        .w(px(SIDEBAR_RESIZE_HOTZONE_WIDTH))
        .flex()
        .justify_center()
        .cursor_col_resize()
        .occlude()
        .bg(rgba(0x00000000))
        .child(
            div()
                .w(px(2.0))
                .h_full()
                .cursor_col_resize()
                .when(active, |line| line.bg(active_color))
                .when(!active, |line| {
                    line.bg(rgba(0x00000000))
                        .group_hover(element_id, move |style| style.bg(hover_color))
                }),
        )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeparatorOrientation {
    Horizontal,
    Vertical,
}

pub fn separator(tokens: &ThemeTokens, orientation: SeparatorOrientation) -> Div {
    let base = div().flex_none().bg(rgb(tokens.ui.border));
    match orientation {
        SeparatorOrientation::Horizontal => base.h(px(1.0)).w_full(),
        SeparatorOrientation::Vertical => base.h_full().w(px(1.0)),
    }
}
