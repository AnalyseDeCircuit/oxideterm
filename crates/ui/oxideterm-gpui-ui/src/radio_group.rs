use gpui::{
    AnimationExt, CursorStyle, Div, ElementId, InteractiveElement, ParentElement, Styled, div,
    prelude::FluentBuilder as _, px, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

pub fn radio_group(tokens: &ThemeTokens) -> Div {
    div().grid().gap(px(tokens.spacing.two))
}

pub fn radio_group_item(tokens: &ThemeTokens, checked: bool, disabled: bool) -> Div {
    radio_group_item_inner(tokens, None, checked, disabled)
}

/// Animated radio indicator that keeps its inner dot mounted and scales it with
/// a spring on selection changes, matching Checkbox's `animated_checkmark`.
pub fn radio_group_item_animated(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    checked: bool,
    disabled: bool,
) -> Div {
    radio_group_item_inner(tokens, Some(id.into()), checked, disabled)
}

fn radio_group_item_inner(
    tokens: &ThemeTokens,
    animation_id: Option<ElementId>,
    checked: bool,
    disabled: bool,
) -> Div {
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
    // Keep the Modern checked dot even-sized (8px inside a borderless 16px
    // disc -> 4px inset on every side) so the inset stays an exact integer at
    // 100%/125%/150%/175%/200% Windows DPI scales without 1px off-center drift.
    let dot_size = if modern {
        (tokens.metrics.ui_radio_dot_size - 2.0).max(6.0)
    } else {
        tokens.metrics.ui_radio_dot_size
    };
    let dot_color = rgb(if modern {
        tokens.ui.accent_text
    } else {
        tokens.ui.accent
    });
    let ring = div()
        .size(px(tokens.metrics.ui_radio_size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .when(!(modern && checked), |item| {
            item.border_1().border_color(if checked {
                rgb(tokens.ui.accent)
            } else {
                unchecked_border
            })
        })
        .when(modern && !checked, |item| {
            item.bg(crate::surface::control_field_fill_color(tokens))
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
        .focus_visible(move |style| style.shadow(focus_ring));

    if let Some(id) = animation_id {
        let dot = div().rounded_full().bg(dot_color).with_spring(
            (id, "radio-dot"),
            crate::motion::glide_spring(tokens, if checked { 1.0 } else { 0.0 }),
            move |dot, progress| {
                let scale = progress.clamp(0.0, 1.08);
                dot.size(px(dot_size * scale))
                    .opacity(progress.clamp(0.0, 1.0))
            },
        );
        ring.child(dot)
    } else {
        ring.when(checked, |item| {
            item.child(div().size(px(dot_size)).rounded_full().bg(dot_color))
        })
    }
}
