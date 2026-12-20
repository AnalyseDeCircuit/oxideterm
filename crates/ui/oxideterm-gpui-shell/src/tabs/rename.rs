//! Both hosts own their native input method and retain the tab identity throughout the edit.
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
        toolbar_action_button,
    },
    modal::overlay_content_boundary,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

const TAB_RENAME_DIALOG_WIDTH: f32 = 420.;
pub const INPUT_HEIGHT: f32 = 34.;

pub fn can_submit(draft: &str) -> bool {
    !draft.trim().is_empty()
}

pub fn dialog<H: 'static>(
    tokens: &ThemeTokens,
    i18n: &I18n,
    draft: &str,
    input: impl IntoElement,
    finish: fn(&mut H, bool, &mut Window, &mut Context<H>),
    cx: &Context<H>,
) -> AnyElement {
    let button = |label, variant, commit| {
        toolbar_action_button(
            tokens,
            i18n.t(label),
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: commit && !can_submit(draft),
                },
                ..Default::default()
            },
            cx.listener(move |host, _, w, cx| finish(host, commit, w, cx)),
        )
    };
    let cancel_action = button("common.cancel", ButtonVariant::Secondary, false);
    let rename_action = button("tabbar.rename_tab_action", ButtonVariant::Default, true);
    let theme = tokens.ui;
    let content = oxideterm_gpui_ui::modal::dialog_content(tokens)
        .w(px(TAB_RENAME_DIALOG_WIDTH))
        .child(
            div()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(rgb(theme.border))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(i18n.t("tabbar.rename_tab")),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(i18n.t("tabbar.rename_tab_description")),
                ),
        )
        .child(div().px_4().py_4().child(input))
        .child(
            div()
                .px_4()
                .py_3()
                .border_t_1()
                .border_color(rgb(theme.border))
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(cancel_action)
                .child(rename_action),
        );
    oxideterm_gpui_ui::modal::staged_dialog_overlay(
        tokens,
        "tab-rename-dialog",
        oxideterm_gpui_ui::modal::TauriBackdropRole::Dialog,
        oxideterm_gpui_ui::modal::staged_overlay_root().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |host, _, window, cx| {
                finish(host, false, window, cx);
                cx.stop_propagation();
            }),
        ),
        overlay_content_boundary(content),
        8.,
        oxideterm_gpui_ui::motion::MotionDuration::Control,
        true,
    )
}
