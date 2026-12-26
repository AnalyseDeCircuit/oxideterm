use super::*;

impl HostToolsDialogs {
    pub(super) fn render_multiplexer_input(
        &self,
        modal: HostToolsWindowModalSnapshot,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use HostToolsWindowModalSnapshot::{MuxInput, TmuxInput};
        let host = self.host_tools.read(cx);
        // The input adapter paints synchronously; it never retains these zeroizing drafts.
        let (input, cancel_label, submit_label, submit_disabled) = match modal {
            TmuxInput => {
                let dialog = host.ui.host_tmux_input_dialog.as_ref()?;
                (
                    self.window.input(
                        HostToolsTextInput::TmuxDialog,
                        dialog.value.as_str(),
                        self.i18n.t(host_tmux_input_placeholder_key(&dialog.kind)),
                        34.0,
                        cx,
                    ),
                    self.i18n.t("sidebar.host_tmux.confirm.cancel"),
                    self.i18n.t(host_tmux_input_submit_key(&dialog.kind)),
                    dialog.value.trim().is_empty() || host.tmux_action_running(),
                )
            }
            MuxInput => {
                let dialog = host.ui.host_mux_input_dialog.as_ref()?;
                (
                    self.window.input(
                        HostToolsTextInput::MuxDialog,
                        dialog.value.as_str(),
                        self.i18n.t(mux_input_placeholder_key(&dialog.kind)),
                        34.0,
                        cx,
                    ),
                    self.i18n.t("sidebar.multiplexer.confirm.cancel"),
                    match dialog.kind {
                        MuxInputDialogKind::RunPane { .. } => {
                            self.i18n.t("sidebar.multiplexer.actions.send")
                        }
                        _ => self.i18n.t("sidebar.multiplexer.confirm.run"),
                    },
                    dialog.value.trim().is_empty() || host.mux_action_running(),
                )
            }
            _ => unreachable!(),
        };
        let cancel = self.footer_button(
            cancel_label,
            ButtonVariant::Secondary,
            ConfirmDialogAction::Cancel,
            false,
            None,
            move |this, _, _, cx| this.dismiss_multiplexer_input(modal, cx),
            cx,
        );
        let submit = self.footer_button(
            submit_label,
            ButtonVariant::Default,
            ConfirmDialogAction::Confirm,
            submit_disabled,
            None,
            move |this, _, window, cx| this.submit_input(modal, window, cx),
            cx,
        );
        let host = self.host_tools.read(cx);
        let dialog = match modal {
            TmuxInput => {
                let dialog = host.ui.host_tmux_input_dialog.as_ref()?;
                host.render_host_tmux_input_dialog_shell(
                    dialog.kind.clone(),
                    dialog.session_name.clone(),
                    dialog.target_label.clone(),
                    input,
                    cancel,
                    submit,
                    &self.tokens,
                    &self.i18n,
                )
            }
            MuxInput => {
                let dialog = host.ui.host_mux_input_dialog.as_ref()?;
                self.render_mux_input_shell(&dialog.kind, dialog.error, input, cancel, submit)
            }
            _ => unreachable!(),
        };
        Some(
            oxideterm_gpui_ui::modal::dismissible_dialog_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.dismiss_multiplexer_input(modal, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(oxideterm_gpui_ui::modal::dialog_enter(
                    &self.tokens,
                    "host-mux-input-dialog",
                    oxideterm_gpui_ui::modal::overlay_content_boundary(dialog),
                ))
                .into_any_element(),
        )
    }

    fn dismiss_multiplexer_input(
        &self,
        modal: HostToolsWindowModalSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.host_tools.update(cx, |host, cx| match modal {
            HostToolsWindowModalSnapshot::TmuxInput => host.dismiss_tmux_input_dialog(cx),
            HostToolsWindowModalSnapshot::MuxInput => host.dismiss_mux_input_dialog(cx),
            _ => unreachable!(),
        });
        self.window.clear_composition(cx);
    }

    fn render_mux_input_shell(
        &self,
        kind: &MuxInputDialogKind,
        error: Option<&'static str>,
        input: AnyElement,
        cancel: gpui::Div,
        submit: gpui::Div,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        div()
            .w(px(560.0))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t(mux_input_title_key(kind))),
                    ),
            )
            .child(
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(input)
                    // Keep a rejected value next to the reason it could not be submitted.
                    .when_some(error, |body, key| {
                        body.child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.error))
                                .child(self.i18n.t(key)),
                        )
                    }),
            )
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(cancel)
                    .child(submit),
            )
    }
}
