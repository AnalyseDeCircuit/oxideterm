use gpui::{AnyElement, div, prelude::*, px, rgb};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

pub fn ssh_two_factor_hints(tokens: &ThemeTokens, i18n: &I18n) -> [AnyElement; 3] {
    [
        ("ssh.form.two_factor_desc", tokens.ui.text_muted),
        ("ssh.form.two_factor_hint", tokens.ui.text_muted),
        ("ssh.form.two_factor_warning", tokens.ui.warning),
    ]
    .map(|(key, color)| {
        div()
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(rgb(color))
            .child(i18n.t(key))
            .into_any_element()
    })
}

pub fn ssh_agent_status(tokens: &ThemeTokens, i18n: &I18n, available: Option<bool>) -> AnyElement {
    let (color, label) = match available {
        Some(true) => (tokens.ui.success, i18n.t("ssh.form.agent_detected")),
        Some(false) => (tokens.ui.error, i18n.t("ssh.form.agent_not_detected")),
        None => (tokens.ui.text_muted, "...".into()),
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(tokens.metrics.ui_text_xs))
        .child(div().size(px(8.0)).rounded_full().bg(rgb(color)))
        .child(div().text_color(rgb(color)).child(label))
        .into_any_element()
}
