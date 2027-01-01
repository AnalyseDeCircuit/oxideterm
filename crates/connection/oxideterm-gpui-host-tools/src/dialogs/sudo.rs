use super::*;
use crate::entity::mux_user_view::mux_sudo_failure_text;

impl HostToolsDialogs {
    pub(super) fn render_mux_sudo_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let host = self.host_tools.read(cx);
        let dialog = host.ui.host_mux_sudo_dialog.as_ref()?;
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let divider = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(theme.border).into()
        };
        let target_user = dialog.target_user.clone();
        let selected_credential = dialog.selected_credential;
        let credentials = dialog.credentials.clone();
        let submitting = dialog.submitting;
        let submit_disabled =
            submitting || (selected_credential.is_none() && dialog.password.is_empty());
        let error = dialog
            .error
            .map(|kind| mux_sudo_failure_text(&self.i18n, kind));
        let input = self.window.input(
            HostToolsTextInput::MuxSudoPassword,
            dialog.password.as_str(),
            self.i18n.t("sidebar.host_tmux.users.password_placeholder"),
            34.0,
            cx,
        );
        let cancel_label = self.i18n.t("sidebar.host_tmux.confirm.cancel");

        let cancel = self.footer_button(
            cancel_label,
            ButtonVariant::Secondary,
            ConfirmDialogAction::Cancel,
            false,
            self.focus,
            |this, _, _, cx| this.dismiss_mux_sudo_dialog(cx),
            cx,
        );
        let submit = toolbar_action_button(
            &self.tokens,
            self.i18n.t("sidebar.host_tmux.users.submit"),
            submitting.then(|| {
                render_lucide_icon("lucide/loader-circle.svg", 12.0, rgb(theme.text_muted))
                    .into_any_element()
            }),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Default,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: submit_disabled,
                },
                focus_visible: self.focus == Some(ConfirmDialogAction::Confirm),
                ..Default::default()
            },
            cx.listener(|this, _, _, cx| {
                this.submit_mux_sudo_password(cx);
            }),
        );

        let chip_bg = oxideterm_gpui_ui::control_soft_fill_color(&self.tokens);
        let chip_hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&self.tokens);
        let chip_border = oxideterm_gpui_ui::control_border_color(&self.tokens);
        let chip_radius = if modern {
            self.tokens.radii.modern_capsule(26.0)
        } else {
            self.tokens.radii.md
        };

        let mut body = div().p_4().flex().flex_col().gap_3();
        if !credentials.is_empty() {
            let chips = credentials
                .iter()
                .enumerate()
                .map(|(index, choice)| {
                    let active = selected_credential == Some(index);
                    let next_selection = if active { None } else { Some(index) };
                    let label = match &choice.username_hint {
                        Some(hint) if !hint.is_empty() => format!("{} ({hint})", choice.label),
                        _ => choice.label.clone(),
                    };
                    div()
                        .id(("host-mux-sudo-cred", index))
                        .max_w_full()
                        .overflow_hidden()
                        .clip_rounded()
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(chip_radius))
                        .border_1()
                        .border_color(if active {
                            rgb(theme.accent).into()
                        } else {
                            chip_border
                        })
                        .bg(if active {
                            rgba((theme.accent << 8) | 0x1f)
                        } else {
                            chip_bg
                        })
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text)
                        })
                        .when(!submitting, |chip| {
                            chip.cursor_pointer()
                                .hover(move |chip| {
                                    chip.bg(if active {
                                        rgba((theme.accent << 8) | 0x29)
                                    } else {
                                        chip_hover_bg
                                    })
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.host_tools.update(cx, |host, cx| {
                                            host.select_mux_sudo_credential(next_selection, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                        })
                        .when(active, |chip| {
                            chip.child(div().flex_none().child(render_lucide_icon(
                                "lucide/check.svg",
                                11.0,
                                rgb(theme.accent),
                            )))
                        })
                        .child(div().min_w_0().truncate().child(label))
                })
                .collect::<Vec<_>>();
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("sidebar.host_tmux.users.saved_credentials")),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(chips),
                    ),
            );
        }

        // Visually soften the manual password field while a saved credential is
        // selected; typing into it still clears the chip selection automatically.
        body = body.child(
            div()
                .w_full()
                .when(selected_credential.is_some(), |field| field.opacity(0.65))
                .child(input),
        );
        if let Some(error) = error {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(5.0))
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.error))
                    .child(div().flex_none().pt(px(1.0)).child(render_lucide_icon(
                        "lucide/alert-circle.svg",
                        12.0,
                        rgb(theme.error),
                    )))
                    .child(div().flex_1().min_w_0().child(error)),
            );
        }

        let shell = oxideterm_gpui_ui::modal::dialog_content(&self.tokens)
            .w(px(460.0))
            .max_w_full()
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(divider)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t_with(
                                "sidebar.host_tmux.users.sudo_title",
                                &[("user", target_user.as_str())],
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("sidebar.host_tmux.users.sudo_desc")),
                    ),
            )
            .child(body)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(divider)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(cancel)
                    .child(submit),
            );

        Some(
            oxideterm_gpui_ui::modal::dismissible_dialog_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.dismiss_mux_sudo_dialog(cx);
                        cx.stop_propagation();
                    }),
                )
                .child(oxideterm_gpui_ui::modal::dialog_enter(
                    &self.tokens,
                    "host-mux-sudo-dialog",
                    oxideterm_gpui_ui::modal::overlay_content_boundary(shell),
                ))
                .into_any_element(),
        )
    }

    fn dismiss_mux_sudo_dialog(&self, cx: &mut Context<Self>) {
        self.host_tools
            .update(cx, |host, cx| host.dismiss_mux_sudo_dialog(cx));
        self.window.clear_composition(cx);
    }

    fn submit_mux_sudo_password(&self, cx: &mut Context<Self>) {
        self.host_tools
            .update(cx, |host, cx| host.submit_mux_sudo_password(cx));
        self.window.clear_composition(cx);
    }
}
