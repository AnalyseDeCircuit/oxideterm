use super::*;
use crate::entity::mux_user_view::mux_sudo_failure_text;

impl HostToolsDialogs {
    pub(super) fn render_mux_sudo_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let host = self.host_tools.read(cx);
        let dialog = host.ui.host_mux_sudo_dialog.as_ref()?;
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
            None,
            |this, _, _, cx| this.dismiss_mux_sudo_dialog(cx),
            cx,
        );
        let submit = self.footer_button(
            self.i18n.t("sidebar.host_tmux.users.submit"),
            ButtonVariant::Default,
            ConfirmDialogAction::Confirm,
            submit_disabled,
            None,
            |this, _, _, cx| {
                this.submit_mux_sudo_password(cx);
            },
            cx,
        );

        let mut body = div().p_4().flex().flex_col().gap_3();
        body = body.child(
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t("sidebar.host_tmux.users.sudo_desc")),
        );
        if !credentials.is_empty() {
            let chips = credentials
                .iter()
                .enumerate()
                .map(|(index, choice)| {
                    let active = selected_credential == Some(index);
                    let label = match &choice.username_hint {
                        Some(hint) if !hint.is_empty() => format!("{} ({hint})", choice.label),
                        _ => choice.label.clone(),
                    };
                    div()
                        .id(("host-mux-sudo-cred", index))
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(if active {
                            rgb(self.tokens.ui.accent)
                        } else {
                            rgb(self.tokens.ui.border)
                        })
                        .bg(if active {
                            rgba((self.tokens.ui.accent << 8) | 0x1f)
                        } else {
                            rgb(self.tokens.ui.bg_panel)
                        })
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(if active {
                            rgb(self.tokens.ui.accent)
                        } else {
                            rgb(self.tokens.ui.text)
                        })
                        .when(!submitting, |chip| {
                            chip.cursor_pointer()
                                .hover(move |chip| {
                                    chip.bg(if active {
                                        rgba((self.tokens.ui.accent << 8) | 0x29)
                                    } else {
                                        rgb(self.tokens.ui.bg_hover)
                                    })
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.host_tools.update(cx, |host, cx| {
                                            host.select_mux_sudo_credential(Some(index), cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                        })
                        .child(label)
                })
                .collect::<Vec<_>>();
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t("sidebar.host_tmux.users.saved_credentials")),
                    )
                    .child(div().w_full().flex().flex_wrap().gap_2().children(chips)),
            );
        }

        body = body.child(input);
        if let Some(error) = error {
            body = body.child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(self.tokens.ui.error))
                    .child(error),
            );
        }

        let shell = oxideterm_gpui_ui::modal::dialog_content(&self.tokens)
            .w(px(460.0))
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(self.tokens.ui.border))
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.i18n.t_with(
                        "sidebar.host_tmux.users.sudo_title",
                        &[("user", target_user.as_str())],
                    )),
            )
            .child(body)
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(self.tokens.ui.border))
                    .flex()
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
