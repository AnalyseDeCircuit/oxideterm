use crate::surface::nav::render_icon;
use crate::{
    components::{SettingsCalloutTone, SettingsComponents},
    dialog::settings_dialog_transition,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
    toolbar_action_button,
};
use oxideterm_gpui_ui::{
    modal::{
        dialog_content, dialog_description, dialog_footer, dialog_header, dialog_title,
        dismissible_dialog_backdrop,
    },
    motion::ExitPhase,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

const SSH_CONFIG_IMPORT_DIALOG_WIDTH: f32 = 720.0;
const SSH_CONFIG_IMPORT_DIALOG_HEIGHT: f32 = 560.0;
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum ImportFocus {
    Row(usize),
    SelectAll,
    Close,
    Submit,
}

pub struct ImportPreview<'a> {
    pub ui: SettingsComponents<'a>,
    pub available: usize,
    pub selected: usize,
    pub focus: Option<ImportFocus>,
}

impl ImportPreview<'_> {
    pub fn list_frame(&self) -> Div {
        let ui = &self.ui;
        div()
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h(px(0.0))
            .rounded(px(ui.tokens.radii.md))
            .border_1()
            .border_color(rgb(ui.tokens.ui.border))
            .bg(ui.settings_panel_background(ui.tokens.ui.bg_panel))
            .p(px(8.0))
    }
    pub fn empty(&self) -> AnyElement {
        let ui = &self.ui;
        div()
            .w_full()
            .max_w(px(672.0))
            .h(px(256.0))
            .rounded(px(ui.tokens.radii.md))
            .border_1()
            .border_color(rgb(ui.tokens.ui.border))
            .bg(ui.settings_panel_background(ui.tokens.ui.bg_panel))
            .p(px(8.0))
            .flex()
            .items_center()
            .justify_center()
            .text_align(gpui::TextAlign::Center)
            .text_size(px(ui.tokens.metrics.ui_text_sm))
            .text_color(rgb(ui.tokens.ui.text_muted))
            .child(ui.i18n.t("settings_view.connections.ssh_config.no_hosts"))
            .into_any_element()
    }
    pub fn render(
        self,
        description: String,
        status: Option<String>,
        phase: ExitPhase,
        list: impl IntoElement,
        toggle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        import: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        close: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let ui = &self.ui;
        let tokens = ui.tokens;
        let close = std::rc::Rc::new(close);
        let dismiss = close.clone();
        let backdrop =
            dismissible_dialog_backdrop().on_mouse_down(MouseButton::Left, move |_, w, cx| {
                dismiss(false, w, cx);
                cx.stop_propagation();
            });
        let body = div()
            .flex_1()
            .min_h(px(0.0))
            .px(px(24.0))
            .py(px(18.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(self.available > 0, |body| {
                body.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(self.toggle_button(toggle))
                        .when(self.selected > 0, |toolbar| {
                            toolbar.child(self.batch_button(import))
                        }),
                )
            })
            .when_some(status, |body, status| {
                body.child(
                    ui.settings_callout(
                        SettingsCalloutTone::Info,
                        None,
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .child(status)
                            .into_any_element(),
                    ),
                )
            })
            .child(list);
        let form = dialog_content(tokens)
            .w(px(SSH_CONFIG_IMPORT_DIALOG_WIDTH))
            .max_w(relative(0.92))
            .h(px(SSH_CONFIG_IMPORT_DIALOG_HEIGHT))
            .max_h(relative(0.88))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .child(
                dialog_header(tokens)
                    .child(dialog_title(
                        tokens,
                        ui.i18n.t("settings_view.connections.ssh_config.title"),
                    ))
                    .child(dialog_description(tokens, description)),
            )
            .child(body)
            .child(dialog_footer(tokens).child(toolbar_action_button(
                tokens,
                ui.i18n.t("settings_view.connections.ssh_config.close"),
                None,
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: ButtonVariant::Secondary,
                        disabled: false,
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Md,
                    },
                    focus_visible: self.focus == Some(ImportFocus::Close),
                    ..Default::default()
                },
                move |_, w, cx| {
                    close(true, w, cx);
                    cx.stop_propagation();
                },
            )));
        settings_dialog_transition(
            tokens,
            "ssh-config-import-dialog-form",
            backdrop,
            form,
            phase,
        )
    }

    fn toggle_button(
        &self,
        toggle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let ui = &self.ui;
        let all_selected = self.available > 0 && self.available == self.selected;
        let label = if all_selected {
            ui.i18n
                .t("settings_view.connections.ssh_config.deselect_all")
        } else {
            ui.i18n.t("settings_view.connections.ssh_config.select_all")
        };
        let button = div()
            .text_size(px(ui.tokens.metrics.ui_text_xs))
            .text_color(rgb(ui.tokens.ui.accent_secondary))
            .opacity(1.0)
            .cursor_pointer()
            .hover(|style| style.text_color(rgb(ui.tokens.ui.accent_hover)))
            .child(label)
            .on_mouse_down(MouseButton::Left, toggle);
        oxideterm_gpui_ui::button::button_focus_visible(
            ui.tokens,
            button,
            self.focus == Some(ImportFocus::SelectAll),
        )
        .into_any_element()
    }
    fn batch_button(
        &self,
        import: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let ui = &self.ui;
        let selected_count = self.selected;
        let label = ui
            .i18n
            .t("settings_view.connections.ssh_config.import_selected")
            .replace("{{count}}", &selected_count.to_string());
        toolbar_action_button(
            ui.tokens,
            label,
            Some(render_icon(
                "lucide/folder-input.svg",
                14.0,
                rgb(ui.tokens.ui.text),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                background: Some(ui.settings_panel_background(ui.tokens.ui.bg_panel)),
                border: Some(rgb(ui.tokens.ui.border)),
                text_color: Some(rgb(ui.tokens.ui.text)),
                hover_background: Some(rgb(ui.tokens.ui.bg_hover)),
                height: Some(28.0),
                padding_x: Some(10.0),
                font_size: Some(ui.tokens.metrics.ui_text_xs),
                focus_visible: self.focus == Some(ImportFocus::Submit),
                ..ToolbarButtonOptions::default()
            },
            import,
        )
        .into_any_element()
    }
}

pub fn host_row(
    tokens: &ThemeTokens,
    i18n: &I18n,
    alias: String,
    detail: String,
    selected: bool,
    disabled: bool,
    toggle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    import: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .w_full()
        .mb(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(rgba(0x00000000))
        .bg(rgba(0x00000000))
        .p(px(12.0))
        .opacity(if disabled { 0.5 } else { 1.0 })
        .hover(|style| {
            if disabled {
                style
            } else {
                style
                    .bg(rgb(tokens.ui.bg_hover))
                    .border_color(rgb(tokens.ui.border))
            }
        })
        .child(
            div()
                .cursor_pointer()
                .min_w(px(0.0))
                .flex_1()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(check(tokens, selected))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(tokens.metrics.ui_text_sm))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text))
                                        .child(alias),
                                )
                                .when(disabled, |row| row.child(imported_badge(tokens, i18n))),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(detail),
                        ),
                )
                .when(!disabled, |left| {
                    left.on_mouse_down(MouseButton::Left, toggle)
                }),
        )
        .child(import_button(tokens, i18n, disabled, import))
        .into_any_element()
}
fn import_button(
    tokens: &ThemeTokens,
    i18n: &I18n,
    disabled: bool,
    import: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    // Host-row import uses the shared outline action path but preserves
    // Tauri's pill shape with a post-primitive radius override.
    toolbar_action_button(
        tokens,
        i18n.t("settings_view.connections.ssh_config.import"),
        Some(render_icon(
            "lucide/folder-input.svg",
            16.0,
            rgb(tokens.ui.text),
        )),
        ToolbarButtonOptions {
            button: ButtonOptions {
                variant: ButtonVariant::Outline,
                size: ButtonSize::Sm,
                radius: ButtonRadius::Md,
                disabled,
            },
            background: Some(rgba(0x00000000)),
            border: Some(rgb(tokens.ui.border)),
            text_color: Some(rgb(tokens.ui.text)),
            hover_background: Some(rgb(tokens.ui.bg_hover)),
            height: Some(34.0),
            padding_x: Some(14.0),
            font_size: Some(tokens.metrics.ui_text_sm),
            ..ToolbarButtonOptions::default()
        },
        import,
    )
    .rounded_full()
    .into_any_element()
}

pub(crate) fn check(tokens: &ThemeTokens, checked: bool) -> AnyElement {
    div()
        .size(px(20.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(tokens.radii.sm))
        .border_1()
        .border_color(rgb(if checked {
            tokens.ui.accent
        } else {
            tokens.ui.text_muted
        }))
        .bg(if checked {
            rgb(tokens.ui.accent)
        } else {
            rgba(0x00000000)
        })
        .text_size(px(12.0))
        .text_color(rgb(tokens.ui.accent_text))
        .child(if checked { "✓" } else { "" })
        .into_any_element()
}

fn imported_badge(tokens: &ThemeTokens, i18n: &I18n) -> AnyElement {
    div()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(tokens.radii.sm))
        .bg(rgba((tokens.ui.accent << 8) | 0x20))
        .text_size(px(tokens.metrics.ui_text_2xs))
        .text_color(rgb(tokens.ui.accent_secondary))
        .child(i18n.t("settings_view.connections.ssh_config.already_imported"))
        .into_any_element()
}
