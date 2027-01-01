use super::*;

#[cfg(not(target_family = "wasm"))]
use crate::login_actions::{LoginEditor, empty_step};

impl ConnectionFormView {
    #[cfg(target_family = "wasm")]
    pub(super) fn render_login_actions(&self, _: &mut Context<Self>) -> AnyElement {
        self.render_connection_hint(self.i18n.t("ssh.login_actions.desktop"))
    }

    #[cfg(not(target_family = "wasm"))]
    fn mutate_login_editor(
        &self,
        change: impl Fn(&mut LoginEditor) + 'static,
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, _, cx| {
            this.update_connection_form_state(cx, |state| {
                if let Some(form) = state.form.as_mut() {
                    form.blur_login_input();
                    change(&mut form.login_editor);
                    form.error = None;
                }
            });
            this.close_new_connection_select(cx);
            cx.stop_propagation();
            cx.notify();
        })
    }

    #[cfg(not(target_family = "wasm"))]
    fn login_step_icon_button(
        &self,
        id: SharedString,
        icon: LucideIcon,
        color: u32,
        tooltip: Option<String>,
        change: impl Fn(&mut LoginEditor) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let tokens = self.tokens;
        let options = oxideterm_gpui_ui::button::IconButtonOptions {
            hover_background: Some(rgb(theme.bg_hover)),
            ..oxideterm_gpui_ui::button::IconButtonOptions::opaque_toolbar(
                22.0,
                oxideterm_gpui_ui::button::ButtonRadius::Sm,
            )
        };
        let on_click = self.mutate_login_editor(change, cx);
        oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(icon, 12.0, rgb(color)),
            options,
        )
        .id(id)
        .flex_none()
        .role(gpui::Role::Button)
        .when_some(tooltip, |button, label| {
            let tip = label.clone();
            button.aria_label(label).tooltip(move |_, cx| {
                oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tip.clone(), None, cx)
            })
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .into_any_element()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn render_login_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        use NewConnectionField::{LoginExpect, LoginText, LoginTimeout};
        use oxideterm_gpui_settings_view::terminal_triggers::{
            uses_regex, variable_input_field, variable_options,
        };
        let Some(editor) = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| form.login_editor.clone())
        else {
            return div().into_any_element();
        };
        let theme = self.tokens.ui;
        let radius = self.tokens.radii.md;

        let enable_card =
            div()
                .flex_shrink_0()
                .w_full()
                .min_w_0()
                .rounded(px(radius))
                .border_1()
                .border_color(rgba((theme.border << 8) | 0xb3))
                .bg(rgb(theme.bg_card))
                .px(px(12.0))
                .py(px(6.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(self.render_connection_switch_row(
                    "",
                    "ssh-login-actions",
                    self.i18n.t("ssh.login_actions.title"),
                    editor.enabled,
                    false,
                    |form| {
                        form.login_editor.enabled = !form.login_editor.enabled;
                        form.blur_login_input();
                    },
                    cx,
                ))
                .when(editor.enabled, |card| {
                    card.child(self.form_hairline()).child(
                        div()
                            .w_full()
                            .min_w_0()
                            .py(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .text_color(rgb(theme.text))
                                    .child(self.i18n.t("ssh.login_actions.wait")),
                            )
                            .child(div().w(px(108.0)).flex_none().child(
                                self.render_connection_input(
                                    &editor.timeout,
                                    "30".into(),
                                    LoginTimeout,
                                    false,
                                    cx,
                                ),
                            )),
                    )
                });

        let body = div()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(enable_card);
        if !editor.enabled {
            return body.into_any_element();
        }

        let selected_index = editor.selected;
        let step_count = editor.steps.len();
        let can_add = step_count < oxideterm_terminal::login::MAX_STEPS;

        let modern = self.tokens.is_modern_shell();
        let header_radius = oxideterm_gpui_ui::modal::rounded_shell_child_radius(radius);
        let mut steps_header = div()
            .w_full()
            .min_w_0()
            .px(px(12.0))
            .py(px(8.0))
            .when(!modern, |header| header.rounded_t(px(header_radius)))
            .bg(rgba((theme.bg_panel << 8) | 0x80))
            .border_b_1()
            .border_color(rgba((theme.border << 8) | 0x99))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_secondary))
                    .child(
                        self.i18n
                            .t_count("ssh.login_actions.summary_enabled", step_count as u64),
                    ),
            );
        if can_add {
            let add_button = oxideterm_gpui_ui::button::button_with(
                &self.tokens,
                format!("+ {}", self.i18n.t("ssh.login_actions.add")),
                oxideterm_gpui_ui::button::ButtonOptions {
                    variant: oxideterm_gpui_ui::button::ButtonVariant::Secondary,
                    size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                    radius: oxideterm_gpui_ui::button::ButtonRadius::Sm,
                    disabled: false,
                },
            )
            .flex_none()
            .on_mouse_down(
                MouseButton::Left,
                self.mutate_login_editor(
                    |e| {
                        e.steps.push(empty_step());
                        e.selected = e.steps.len() - 1;
                    },
                    cx,
                ),
            );
            steps_header = steps_header.child(add_button);
        }

        let mut step_rows = div()
            .w_full()
            .min_w_0()
            .p(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        for (index, row) in editor.steps.iter().enumerate() {
            let active = index == selected_index;
            let is_credential = row.credential_id.is_some();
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
            let expect_empty = row.expect.is_empty();
            let reply_empty = reply.is_empty();
            let expect_display = if expect_empty {
                "—".to_string()
            } else {
                row.expect.clone()
            };
            let reply_display = if reply_empty {
                "—".to_string()
            } else {
                reply
            };

            let mut row_actions = div().flex_none().flex().items_center().gap(px(2.0));
            if index > 0 {
                row_actions = row_actions.child(self.login_step_icon_button(
                    SharedString::from(format!("login-step-up-{index}")),
                    LucideIcon::ArrowUp,
                    theme.text_muted,
                    None,
                    move |e| {
                        if index > 0 && index < e.steps.len() {
                            e.steps.swap(index, index - 1);
                            if e.selected == index {
                                e.selected = index - 1;
                            } else if e.selected == index - 1 {
                                e.selected = index;
                            }
                        }
                    },
                    cx,
                ));
            }
            if index + 1 < step_count {
                row_actions = row_actions.child(self.login_step_icon_button(
                    SharedString::from(format!("login-step-down-{index}")),
                    LucideIcon::ArrowDown,
                    theme.text_muted,
                    None,
                    move |e| {
                        if index + 1 < e.steps.len() {
                            e.steps.swap(index, index + 1);
                            if e.selected == index {
                                e.selected = index + 1;
                            } else if e.selected == index + 1 {
                                e.selected = index;
                            }
                        }
                    },
                    cx,
                ));
            }
            row_actions = row_actions.child(self.login_step_icon_button(
                SharedString::from(format!("login-step-remove-{index}")),
                LucideIcon::Trash2,
                theme.text_muted,
                Some(self.i18n.t("ssh.login_actions.remove")),
                move |e| {
                    if index < e.steps.len() {
                        e.steps.remove(index);
                        if e.steps.is_empty() {
                            e.steps.push(empty_step());
                        }
                        if e.selected >= e.steps.len() {
                            e.selected = e.steps.len() - 1;
                        } else if index < e.selected {
                            e.selected -= 1;
                        }
                    }
                },
                cx,
            ));

            step_rows = step_rows.child(
                div()
                    .id(("login-step", index))
                    .w_full()
                    .min_w_0()
                    .h(px(34.0))
                    .px(px(8.0))
                    .rounded(px(self.tokens.radii.sm))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .when(active, |el| el.bg(rgba((theme.accent << 8) | 0x1a)))
                    .when(!active, |el| {
                        el.hover(move |style| style.bg(rgb(theme.bg_hover)))
                    })
                    .child(
                        div()
                            .flex_none()
                            .size(px(20.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .bg(rgb(if active {
                                theme.accent
                            } else {
                                theme.bg_sunken
                            }))
                            .text_color(rgb(if active {
                                theme.accent_text
                            } else {
                                theme.text_muted
                            }))
                            .child((index + 1).to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(if active && !expect_empty {
                                        gpui::FontWeight::MEDIUM
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if expect_empty {
                                        theme.text_muted
                                    } else if active {
                                        theme.text_heading
                                    } else {
                                        theme.text
                                    }))
                                    .child(expect_display),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(rgb(theme.text_muted))
                                    .child("→"),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .when(is_credential, |el| {
                                        el.child(Self::render_lucide_icon(
                                            LucideIcon::Key,
                                            11.0,
                                            rgb(theme.accent),
                                        ))
                                    })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .text_color(rgb(if reply_empty {
                                                theme.text_muted
                                            } else if is_credential {
                                                theme.accent
                                            } else {
                                                theme.text_secondary
                                            }))
                                            .child(reply_display),
                                    ),
                            ),
                    )
                    .when(row.regex, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .px(px(4.0))
                                .py(px(1.0))
                                .rounded(px(self.tokens.radii.sm))
                                .bg(rgba((theme.text_muted << 8) | 0x1a))
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child(".*"),
                        )
                    })
                    .when(row.enter, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child("↵"),
                        )
                    })
                    .child(row_actions)
                    .on_mouse_down(
                        MouseButton::Left,
                        self.mutate_login_editor(
                            move |editor| {
                                if index < editor.steps.len() {
                                    editor.selected = index;
                                }
                            },
                            cx,
                        ),
                    ),
            );
        }

        let steps_card = div()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .rounded(px(radius))
            .border_1()
            .border_color(rgba((theme.border << 8) | 0xb3))
            .bg(rgb(theme.bg_card))
            .overflow_hidden()
            .when(modern, |card| card.clip_rounded())
            .flex()
            .flex_col()
            .child(steps_header)
            .child(step_rows);

        let step = editor.current();
        use oxideterm_terminal_triggers::{
            TerminalTriggerMatch, TerminalTriggerMatchMode as Mode, compile_login_previous_pattern,
            compile_output_pattern,
        };
        let show_errors = editor.variable_menu
            || self
                .connection_form_state(cx)
                .form
                .as_ref()
                .is_some_and(|f| f.error.is_some());
        let current = TerminalTriggerMatch {
            pattern: step.expect.clone(),
            mode: if step.regex {
                Mode::Regex
            } else {
                Mode::Literal
            },
            case_sensitive: true,
            whole_word: false,
        };
        let error_hint = |key: &'static str| {
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.error))
                .child(self.i18n.t(key))
        };
        let step_progress = self
            .i18n
            .t("ssh.login_actions.progress")
            .replace("{{step}}", &(selected_index + 1).to_string())
            .replace("{{total}}", &step_count.to_string());
        let text_label = self.i18n.t("ssh.login_actions.text");
        let cred_label = self.i18n.t("ssh.login_actions.credential");
        let mode_width = oxideterm_gpui_ui::tabs::spring_tabs_width(
            &self.tokens,
            132.0,
            220.0,
            [text_label.as_str(), cred_label.as_str()],
        );
        let mode_tabs = oxideterm_gpui_ui::tabs::spring_tabs_list(
            &self.tokens,
            ("ssh-login-action-mode-tabs", selected_index),
            Some(usize::from(step.credential_id.is_some())),
            mode_width,
            vec![
                oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                    &self.tokens,
                    text_label,
                    step.credential_id.is_none(),
                )
                .px(px(10.0))
                .py(px(3.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .on_mouse_down(
                    MouseButton::Left,
                    self.mutate_login_editor(
                        |e| {
                            e.current_mut().credential_id = None;
                            e.current_mut().batch_credentials.clear();
                        },
                        cx,
                    ),
                )
                .into_any_element(),
                oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                    &self.tokens,
                    cred_label,
                    step.credential_id.is_some(),
                )
                .px(px(10.0))
                .py(px(3.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .on_mouse_down(
                    MouseButton::Left,
                    self.mutate_login_editor(
                        |e| {
                            if e.current().credential_id.is_none() {
                                e.current_mut().text.zeroize();
                                e.current_mut().credential_id = Some(String::new());
                            }
                        },
                        cx,
                    ),
                )
                .into_any_element(),
            ],
        )
        .flex_none();

        let mut editor_card = div()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .rounded(px(radius))
            .border_1()
            .border_color(rgba((theme.border << 8) | 0xb3))
            .bg(rgb(theme.bg_card))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(step_progress),
                    )
                    .child(mode_tabs),
            )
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
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.0))
                    .child(self.render_connection_checkbox(
                        "login-regex",
                        self.i18n.t("ssh.login_actions.regex"),
                        step.regex,
                        |f| {
                            let step = f.login_editor.current_mut();
                            step.regex = !step.regex;
                            f.login_editor.variable_menu = false;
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
            );

        if show_errors && compile_output_pattern(&current).is_err() {
            editor_card = editor_card.child(error_hint(
                "settings_view.terminal.triggers.invalid_pattern",
            ));
        }
        editor_card = editor_card.child(self.render_connection_checkbox(
            "login-previous",
            self.i18n.t("settings_view.terminal.triggers.also_previous"),
            step.check_history,
            |f| {
                f.blur_login_input();
                let s = f.login_editor.current_mut();
                s.check_history = !s.check_history;
            },
            cx,
        ));
        if step.check_history {
            editor_card = editor_card
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(10.))
                        .child(div().w(px(146.)).child(self.render_connection_field(
                            self.i18n.t("settings_view.terminal.triggers.lookback"),
                            &step.lookback,
                            String::new(),
                            NewConnectionField::LoginPreviousLines,
                            false,
                            cx,
                        )))
                        .child(
                            div().flex_1().min_w_0().child(
                                self.render_connection_field(
                                    self.i18n
                                        .t("settings_view.terminal.triggers.previous_pattern"),
                                    &step.history.matcher.pattern,
                                    String::new(),
                                    NewConnectionField::LoginPreviousPattern,
                                    false,
                                    cx,
                                ),
                            ),
                        ),
                )
                .child(self.render_connection_checkbox(
                    "login-previous-regex",
                    self.i18n.t("ssh.login_actions.regex"),
                    step.history.matcher.mode == Mode::Regex,
                    |f| {
                        f.login_editor.variable_menu = false;
                        let p = &mut f.login_editor.current_mut().history.matcher;
                        p.mode = if p.mode == Mode::Regex {
                            Mode::Literal
                        } else {
                            Mode::Regex
                        };
                    },
                    cx,
                ));
        }

        if step.check_history && show_errors {
            if !step
                .lookback
                .parse::<u8>()
                .is_ok_and(|n| (1..=oxideterm_terminal_triggers::MAX_HISTORY_LINES).contains(&n))
            {
                editor_card =
                    editor_card.child(error_hint("settings_view.terminal.triggers.lookback"));
            }
            if compile_login_previous_pattern(&step.history.matcher).is_err() {
                editor_card = editor_card.child(error_hint(
                    "settings_view.terminal.triggers.invalid_pattern",
                ));
            }
        }
        let send_label = self.i18n.t("ssh.login_actions.send");
        if let Some(selected_cred_id) = &step.credential_id {
            let mut cred_section = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_secondary))
                        .child(send_label),
                );
            let batch = self
                .connection_form_state(cx)
                .form
                .as_ref()
                .and_then(|f| f.batch_edit.as_ref().map(|b| b.credential_rows.clone()));
            let rows = if let Some(batch) = &batch {
                batch
                    .iter()
                    .map(|(id, name, credentials)| (Some(id.clone()), name.as_str(), credentials))
                    .collect::<Vec<_>>()
            } else {
                vec![(None, "", &editor.credentials)]
            };
            for (owner, name, credentials) in rows {
                let mut cred_list = div().w_full().flex().flex_wrap().gap(px(6.0));
                if owner.is_some() {
                    cred_list = cred_list.child(div().w_full().truncate().child(name.to_string()));
                }
                for credential in credentials {
                    let key = credential.id.clone();
                    let owner = owner.clone();
                    let chosen = if let Some(id) = &owner {
                        step.batch_credentials.get(id) == Some(&key)
                    } else {
                        selected_cred_id == &key
                    };
                    cred_list = cred_list.child(
                        div()
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(self.tokens.radii.sm))
                            .border_1()
                            .border_color(if chosen {
                                rgb(theme.accent)
                            } else {
                                rgba((theme.border << 8) | 0xb3)
                            })
                            .bg(if chosen {
                                rgba((theme.accent << 8) | 0x1a)
                            } else {
                                rgb(theme.bg_panel)
                            })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(if chosen {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(rgb(if chosen {
                                theme.text_heading
                            } else {
                                theme.text
                            }))
                            .when(!chosen, |pill| {
                                pill.hover(move |style| style.bg(rgb(theme.bg_hover)))
                            })
                            .child(Self::render_lucide_icon(
                                LucideIcon::Key,
                                12.0,
                                rgb(if chosen {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                            ))
                            .child(credential.label.clone())
                            .when(chosen, |pill| {
                                pill.child(Self::render_lucide_icon(
                                    LucideIcon::Check,
                                    12.0,
                                    rgb(theme.accent),
                                ))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                self.mutate_login_editor(
                                    move |e| {
                                        if let Some(id) = &owner {
                                            e.current_mut()
                                                .batch_credentials
                                                .insert(id.clone(), key.clone());
                                        } else {
                                            e.current_mut().credential_id = Some(key.clone());
                                        }
                                    },
                                    cx,
                                ),
                            ),
                    );
                }
                cred_section = cred_section.child(cred_list);
            }
            cred_section = cred_section.child(
                self.render_connection_hint(self.i18n.t("ssh.login_actions.credential_hint")),
            );
            editor_card = editor_card.child(cred_section);
        } else {
            let control = self.render_connection_input(
                &step.text,
                self.i18n.t("ssh.login_actions.plain"),
                LoginText,
                false,
                cx,
            );
            let previous = step.check_history.then_some(&step.history);
            if uses_regex(&current, previous) {
                let mut field = variable_input_field(
                    &self.tokens,
                    &self.i18n,
                    send_label,
                    control,
                    Some(cx.listener(|this, _, _, cx| {
                        this.update_connection_form_state(cx, |state| {
                            if let Some(form) = state.form.as_mut() {
                                form.toggle_login_variables();
                            }
                        });
                        cx.stop_propagation();
                        cx.notify();
                    })),
                );
                if editor.variable_menu {
                    let view = cx.weak_entity();
                    field = field.child(variable_options(
                        &self.tokens,
                        &self.i18n,
                        &current,
                        previous,
                        true,
                        &[],
                        move |value, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.update_connection_form_state(cx, |state| {
                                    if let Some(f) = state.form.as_mut() {
                                        f.login_editor.variable_menu = false;
                                    }
                                });
                                this.request(
                                    FormAction::InsertLoginVariable(value),
                                    Some(window),
                                    cx,
                                );
                                cx.notify();
                            });
                        },
                    ));
                }
                editor_card = editor_card.child(field);
            } else {
                editor_card = editor_card.child(form_field(&self.tokens, send_label, control));
            }
        }
        body.child(steps_card).child(editor_card).into_any_element()
    }
}
