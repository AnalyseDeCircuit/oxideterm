use gpui::{Div, ParentElement, Styled, div, px, rgb};
use oxideterm_theme::ThemeTokens;

pub fn segmented_tabs(tokens: &ThemeTokens) -> Div {
    tabs_list(tokens)
}

pub fn tabs_list(tokens: &ThemeTokens) -> Div {
    div()
        .h(px(tokens.metrics.ui_tabs_list_height))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .p(px(tokens.metrics.ui_tabs_list_padding))
        .rounded(px(tokens.radii.xs))
        .bg(rgb(tokens.ui.bg_panel))
        .text_color(rgb(tokens.ui.text_muted))
}

pub fn segmented_tab(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    tabs_trigger(tokens, label, selected)
}

pub(crate) fn segment_glass(tokens: &ThemeTokens, radius: f32) -> Option<gpui::Background> {
    crate::modal::refractive_glass_enabled().then(|| {
        gpui::refractive_glass(
            rgb(tokens.ui.bg_card).alpha(0.9),
            rgb(tokens.ui.accent).alpha(0.78),
            2.0 * radius / tokens.metrics.ui_tabs_list_height,
            0.0,
        )
    })
}

pub fn sunken_segment_fill(tokens: &ThemeTokens, selected: bool) -> gpui::Background {
    if selected {
        segment_glass(tokens, tokens.radii.sm).unwrap_or_else(|| rgb(tokens.ui.bg_card).into())
    } else {
        gpui::rgba(0).into()
    }
}

pub fn tabs_trigger(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    let theme = tokens.ui;
    let fill = if selected {
        segment_glass(tokens, tokens.radii.xs).unwrap_or_else(|| rgb(theme.bg).into())
    } else {
        rgb(theme.bg_panel).into()
    };
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .cursor_pointer()
        .rounded(px(tokens.radii.xs))
        .px(px(tokens.metrics.ui_tabs_trigger_padding_x))
        .py(px(tokens.metrics.ui_tabs_trigger_padding_y))
        .bg(fill)
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if selected {
            rgb(theme.text)
        } else {
            rgb(theme.text_muted)
        })
        .child(label)
}

pub fn tabs_content(tokens: &ThemeTokens, content: impl gpui::IntoElement) -> Div {
    div().mt(px(tokens.spacing.two)).child(content)
}
