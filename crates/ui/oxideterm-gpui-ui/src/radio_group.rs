use gpui::{
    CursorStyle, Div, InteractiveElement, ParentElement, Styled, div, prelude::FluentBuilder as _,
    px, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

pub fn radio_group(tokens: &ThemeTokens) -> Div {
    div().grid().gap(px(tokens.spacing.two))
}

pub fn radio_group_item(tokens: &ThemeTokens, checked: bool, disabled: bool) -> Div {
    let modern = tokens.is_modern_shell();
    let focus_ring = crate::button::tauri_focus_visible_ring(tokens);
    let unchecked_border = if modern {
        if tokens.ui.is_light() {
            crate::surface::color_with_alpha(tokens.ui.border_strong, 0x85)
        } else {
            rgba(0xffffff3d)
        }
    } else {
        // Keep unchecked rings crisp against both card surfaces and elevated dialogs.
        rgba((tokens.ui.text_muted << 8) | 0x73)
    };
    div()
        .size(px(tokens.metrics.ui_radio_size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(if checked {
            rgb(tokens.ui.accent)
        } else {
            unchecked_border
        })
        .when(modern && !checked, |item| {
            item.bg(crate::surface::control_field_fill_color(tokens))
                .shadow(crate::surface::modern_input_shadow(tokens, false))
        })
        .when(modern && checked, |item| {
            item.bg(rgb(tokens.ui.accent))
                .shadow(crate::surface::modern_primary_button_shadow(tokens))
        })
        .text_color(rgb(tokens.ui.accent))
        .cursor(if disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .opacity(if disabled { 0.5 } else { 1.0 })
        .focus_visible(move |style| style.shadow(focus_ring))
        .when(checked, |item| {
            item.child(
                div()
                    .size(px(if modern {
                        (tokens.metrics.ui_radio_dot_size - 1.0).max(6.0)
                    } else {
                        tokens.metrics.ui_radio_dot_size
                    }))
                    .rounded_full()
                    .bg(rgb(if modern {
                        tokens.ui.accent_text
                    } else {
                        tokens.ui.accent
                    })),
            )
        })
}
