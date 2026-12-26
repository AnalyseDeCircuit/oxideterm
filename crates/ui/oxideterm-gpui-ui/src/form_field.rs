use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px, rgb};
use oxideterm_theme::ThemeTokens;

/// Renders project-native label content above one form control.
pub fn form_field(
    tokens: &ThemeTokens,
    label: impl IntoElement,
    input: impl IntoElement,
) -> AnyElement {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    div()
        .flex()
        .flex_col()
        .gap(px(if modern {
            tokens.metrics.modal_field_gap.max(6.0)
        } else {
            tokens.metrics.modal_field_gap
        }))
        .child(
            div()
                .text_size(px(tokens.metrics.form_label_font_size))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(if modern {
                    theme.text_heading
                } else {
                    theme.text
                }))
                .child(label),
        )
        .child(input)
        .into_any_element()
}
