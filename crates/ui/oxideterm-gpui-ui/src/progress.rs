use gpui::{Div, ParentElement, Styled, div, prelude::*, px, relative, rgb};
use oxideterm_theme::ThemeTokens;

pub fn progress(tokens: &ThemeTokens, value: Option<f32>, indeterminate: bool) -> Div {
    let pct = value.unwrap_or(0.0).clamp(0.0, 100.0);
    let modern = tokens.is_modern_shell();
    let track_height = tokens.metrics.ui_progress_height;
    let modern_radius = tokens.radii.modern_capsule(track_height);
    div()
        .relative()
        .h(px(track_height))
        .w_full()
        .overflow_hidden()
        .when(modern, |track| {
            track
                .rounded(px(modern_radius))
                .bg(crate::surface::control_soft_fill_color(tokens))
        })
        .when(!modern, |track| {
            track
                .rounded_full()
                .bg(rgb(tokens.ui.bg_panel))
                .border_1()
                .border_color(rgb(tokens.ui.border))
        })
        .child(
            div()
                .h_full()
                .when(modern, |bar| bar.rounded(px(modern_radius)))
                .when(!modern, |bar| bar.rounded_full())
                .bg(rgb(tokens.ui.accent))
                .when(indeterminate, |bar| bar.w_1_3())
                .when(!indeterminate, |bar| bar.w(relative(pct / 100.0))),
        )
}
