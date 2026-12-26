use gpui::{
    Div, InteractiveElement, ParentElement, Styled, div, prelude::FluentBuilder as _, px, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

pub fn segmented_tabs(tokens: &ThemeTokens) -> Div {
    tabs_list(tokens)
}

pub fn tabs_list(tokens: &ThemeTokens) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .h(px(tokens.metrics.ui_tabs_list_height))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .p(px(if modern { 3.0 } else { 2.0 }))
        .rounded(px(if modern {
            tokens.radii.md.max(10.0)
        } else {
            tokens.radii.md
        }))
        .border_1()
        .border_color(if modern && !tokens.ui.is_light() {
            rgba(0xffffff16)
        } else {
            crate::surface::control_border_color(tokens)
        })
        .bg(crate::surface::control_soft_fill_color(tokens))
        .when(modern, |track| {
            track.shadow(crate::surface::modern_input_shadow(tokens, false))
        })
        .text_color(rgb(tokens.ui.text_muted))
}

pub fn segmented_tab(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    tabs_trigger(tokens, label, selected)
}

pub fn tabs_trigger(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let focus_ring = crate::button::tauri_focus_visible_ring(tokens);
    let pill_radius = if modern {
        tokens.radii.sm.max(7.0)
    } else {
        tokens.radii.sm
    };
    let active_pill_bg = if theme.is_light() {
        theme.bg_card
    } else {
        theme.bg_elevated
    };
    let active_pill = selected.then(|| {
        // Exempt the selected pill from enclosing TabSurface tint budgets so
        // segmented controls never dissolve into floating text over wallpapers.
        crate::surface::opaque_control_surface(
            div()
                .absolute()
                .inset_0()
                .rounded(px(pill_radius))
                .border_1()
                .border_color(if modern && !theme.is_light() {
                    rgba(0xffffff22)
                } else {
                    crate::surface::control_border_color(tokens)
                })
                .bg(rgb(active_pill_bg))
                .shadow(if modern {
                    crate::surface::modern_control_shadow(tokens)
                } else {
                    crate::surface::theme_card_shadow(tokens)
                }),
        )
    });
    div()
        .relative()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .cursor_pointer()
        .rounded(px(pill_radius))
        .px(px(tokens.metrics.ui_tabs_trigger_padding_x))
        .py(px(tokens.metrics.ui_tabs_trigger_padding_y))
        .bg(rgba(0x00000000))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(if selected {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .text_color(if selected {
            rgb(theme.text_heading)
        } else {
            rgb(theme.text_muted)
        })
        .when(!selected, |trigger| {
            trigger.hover(move |style| style.text_color(rgb(theme.text)))
        })
        .focus_visible(move |style| style.shadow(focus_ring))
        .when_some(active_pill, |trigger, pill| trigger.child(pill))
        .child(div().relative().child(label))
}

pub fn tabs_content(tokens: &ThemeTokens, content: impl gpui::IntoElement) -> Div {
    div().mt(px(tokens.spacing.two)).child(content)
}
