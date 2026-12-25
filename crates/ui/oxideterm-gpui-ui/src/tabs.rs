use gpui::{
    Div, InteractiveElement, ParentElement, Styled, div, prelude::FluentBuilder as _, px, rgb,
};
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

pub fn tabs_trigger(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    let theme = tokens.ui;
    let focus_ring = crate::button::tauri_focus_visible_ring(tokens);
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
        .bg(if selected {
            rgb(theme.bg)
        } else {
            rgb(theme.bg_panel)
        })
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if selected {
            rgb(theme.text)
        } else {
            rgb(theme.text_muted)
        })
        .when(!selected, |trigger| {
            trigger.hover(move |style| style.text_color(rgb(theme.text)))
        })
        .focus_visible(move |style| style.shadow(focus_ring))
        .child(label)
}

pub fn tabs_content(tokens: &ThemeTokens, content: impl gpui::IntoElement) -> Div {
    div().mt(px(tokens.spacing.two)).child(content)
}
