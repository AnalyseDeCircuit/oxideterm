use super::*;

#[cfg(not(target_family = "wasm"))]
use crate::login_actions::{LoginEditor, empty_step};

impl ConnectionFormView {
    #[cfg(target_family = "wasm")]
    pub(super) fn render_login_actions(&self, _: &mut Context<Self>) -> AnyElement {
        self.render_connection_hint(self.i18n.t("ssh.login_actions.desktop"))
    }

    #[cfg(not(target_family = "wasm"))]
    fn login_button(
        &self,
        label: String,
        selected: bool,
        change: impl Fn(&mut LoginEditor) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use oxideterm_gpui_ui::button::{ButtonTone, button};
        button(
            &self.tokens,
            label,
            if selected {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.update_connection_form_state(cx, |state| {
                    if let Some(form) = state.form.as_mut() {
                        change(&mut form.login_editor);
                        form.field_focused = false;
                        clear_connection_selection(form);
                        form.error = None;
                    }
                });
                this.close_new_connection_select(cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn render_login_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        use NewConnectionField::{LoginExpect, LoginText, LoginTimeout};
        let Some(editor) = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| form.login_editor.clone())
        else {
            return div().into_any_element();
        };
        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(self.form_hairline())
            .child(self.render_connection_switch_row(
                "ssh-login-actions",
                self.i18n.t("ssh.login_actions.title"),
                editor.enabled,
                false,
                |form| {
                    form.login_editor.enabled = !form.login_editor.enabled;
                    form.field_focused = false;
                    clear_connection_selection(form);
                },
                cx,
            ));
        if !editor.enabled {
            return body.into_any_element();
        }

        body = body.child(self.render_connection_field(
            self.i18n.t("ssh.login_actions.wait"),
            &editor.timeout,
            "30".into(),
            LoginTimeout,
            false,
            cx,
        ));
        let i = editor.selected;
        let theme = self.tokens.ui;
        let mut order = div().flex().flex_col().gap_1().min_w_0();
        for (index, row) in editor.steps.iter().enumerate() {
            let reply = match &row.credential_id {
                Some(id) => editor
                    .credentials
                    .iter()
                    .find(|c| &c.id == id)
                    .map(|c| c.label.clone())
                    .unwrap_or_else(|| self.i18n.t("ssh.login_actions.credential")),
                None if oxideterm_terminal::detect_terminal_privilege_prompt(&row.expect)
                    .is_some() =>
                {
                    "••••".into()
                }
                None => row.text.clone(),
            };
            order = order.child(
                div()
                    .id(("login-step", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .rounded(px(self.tokens.radii.sm))
                    .py_1()
                    .px_2()
                    .cursor_pointer()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(if index == i { theme.accent } else { theme.text }))
                    .when(index == i, |row| row.bg(rgb(theme.bg_hover)))
                    .hover(|row| row.bg(rgb(theme.bg_hover)))
                    .child((index + 1).to_string())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(row.expect.clone()),
                    )
                    .child("→")
                    .child(div().flex_1().min_w_0().truncate().child(reply))
                    .when(row.enter, |row| row.child("↵"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.update_connection_form_state(cx, |state| {
                                if let Some(form) = state.form.as_mut()
                                    && index < form.login_editor.steps.len()
                                {
                                    form.login_editor.selected = index;
                                    form.field_focused = false;
                                    clear_connection_selection(form);
                                }
                            });
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
        }
        if editor.steps.len() < oxideterm_terminal::login::MAX_STEPS {
            order = order.child(self.login_button(
                self.i18n.t("ssh.login_actions.add"),
                false,
                |e| {
                    e.steps.push(empty_step());
                    e.selected = e.steps.len() - 1;
                },
                cx,
            ));
        }
        let step = editor.current();
        let mut actions = div().flex().flex_wrap().items_center().gap_2();
        if i > 0 {
            actions = actions.child(self.login_button(
                "↑".into(),
                false,
                |e| {
                    if e.selected > 0 {
                        e.steps.swap(e.selected, e.selected - 1);
                        e.selected -= 1;
                    }
                },
                cx,
            ));
        }
        if i + 1 < editor.steps.len() {
            actions = actions.child(self.login_button(
                "↓".into(),
                false,
                |e| {
                    if e.selected + 1 < e.steps.len() {
                        e.steps.swap(e.selected, e.selected + 1);
                        e.selected += 1;
                    }
                },
                cx,
            ));
        }
        actions = actions.child(self.login_button(
            self.i18n.t("ssh.login_actions.remove"),
            false,
            |e| {
                e.steps.remove(e.selected);
                if e.steps.is_empty() {
                    e.steps.push(empty_step());
                }
                e.selected = e.selected.min(e.steps.len() - 1);
            },
            cx,
        ));
        let mut kinds = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(self.login_button(
                self.i18n.t("ssh.login_actions.text"),
                step.credential_id.is_none(),
                |e| {
                    e.current_mut().credential_id = None;
                },
                cx,
            ))
            .child(self.login_button(
                self.i18n.t("ssh.login_actions.credential"),
                step.credential_id.is_some(),
                |e| {
                    if e.current().credential_id.is_none() {
                        e.current_mut().text.zeroize();
                        e.current_mut().credential_id = Some(String::new());
                    }
                },
                cx,
            ));
        if let Some(id) = &step.credential_id {
            for credential in &editor.credentials {
                let key = credential.id.clone();
                kinds = kinds.child(self.login_button(
                    credential.label.clone(),
                    id == &key,
                    move |e| {
                        e.current_mut().credential_id = Some(key.clone());
                    },
                    cx,
                ));
            }
        }
        body = body
            .child(order)
            .child(self.render_connection_field(
                self.i18n.t("ssh.login_actions.expect"),
                &step.expect,
                String::new(),
                LoginExpect,
                false,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(self.render_connection_checkbox(
                        "login-regex",
                        self.i18n.t("ssh.login_actions.regex"),
                        step.regex,
                        |f| {
                            let step = f.login_editor.current_mut();
                            step.regex = !step.regex;
                        },
                        cx,
                    ))
                    .child(self.render_connection_checkbox(
                        "login-enter",
                        self.i18n.t("ssh.login_actions.enter"),
                        step.enter,
                        |f| {
                            let step = f.login_editor.current_mut();
                            step.enter = !step.enter;
                        },
                        cx,
                    )),
            )
            .child(kinds);
        if step.credential_id.is_some() {
            body = body.child(
                self.render_connection_hint(self.i18n.t("ssh.login_actions.credential_hint")),
            );
        } else {
            body = body.child(self.render_connection_field(
                self.i18n.t("ssh.login_actions.send"),
                &step.text,
                self.i18n.t("ssh.login_actions.plain"),
                LoginText,
                false,
                cx,
            ));
        }
        body.child(actions).into_any_element()
    }
}
