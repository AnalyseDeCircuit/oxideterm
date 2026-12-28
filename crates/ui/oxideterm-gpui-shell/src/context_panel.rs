//! Hosts provide title hit testing and platform content; the shell owns both rows.
use gpui::{prelude::*, *};
use oxideterm_theme::ThemeTokens;

pub fn title(tokens: &ThemeTokens, icon: AnyElement, label: AnyElement) -> AnyElement {
    let theme = tokens.ui;
    div()
        .w_full()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(tokens.spacing.two))
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(tokens.metrics.sidebar_title_font_size))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(theme.text_secondary))
                .child(label),
        )
        .into_any_element()
}
pub fn panel(
    tokens: &ThemeTokens,
    header: Div,
    title: AnyElement,
    toolbar: Option<AnyElement>,
    content: AnyElement,
    chrome: Rgba,
    divider: Rgba,
    background: Rgba,
) -> AnyElement {
    // Keep the draggable caption at its intrinsic width. The host selector
    // must be a sibling of the drag region for native title-bar hit testing.
    let title = if toolbar.is_some() {
        div()
            .h_full()
            .flex_initial()
            .flex()
            .items_center()
            .min_w_0()
            .max_w(relative(0.48))
            .overflow_hidden()
            .child(title)
            .into_any_element()
    } else {
        title
    };
    div()
        .relative()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .min_h_0()
        .child(
            div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .when_some(
                    (background.a > 0.0)
                        .then(|| oxideterm_gpui_ui::in_app_frosted_glass_blur(16.0))
                        .flatten(),
                    |region, radius| region.backdrop_blur(radius),
                )
                .child(
                    header
                        .w_full()
                        .min_w_0()
                        // The context sidebar header sits beside the main
                        // tabbar, so keep both chrome rows exactly aligned.
                        .h(px(tokens.metrics.tabbar_height))
                        .flex()
                        .flex_row()
                        .items_center()
                        .px_3()
                        // Match the center tab bar's chrome opacity instead
                        // of inheriting the more transparent sidebar body.
                        .bg(chrome)
                        // The context-sidebar titlebar is fixed chrome.
                        // Give it its own hitbox so wheel/drag events
                        // cannot fall through to a scrollable tool body.
                        .occlude()
                        .border_b_1()
                        .border_color(if tokens.is_modern_shell() {
                            oxideterm_gpui_ui::hairline_divider_color(tokens, background.a < 0.99)
                        } else {
                            divider
                        })
                        .child(title)
                        .children(toolbar),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        // Keep the sidebar tint below the titlebar so the
                        // translucent chrome is composited exactly once.
                        .bg(background)
                        .child(div().size_full().child(content)),
                ),
        )
        .into_any_element()
}
