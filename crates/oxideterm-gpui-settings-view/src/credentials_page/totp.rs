use super::*;
use oxideterm_gpui_ui::{
    SegmentedControlOptions, StatusPillOptions, StatusTone, segmented_control,
    segmented_control::sunken_segmented_item, status_pill, switch,
};

impl CredentialPage<'_> {
    fn totp_algorithm_control(&self, selected: TotpAlgorithm) -> Div {
        let choices = [
            (TotpAlgorithm::Sha1, "SHA-1"),
            (TotpAlgorithm::Sha256, "SHA-256"),
            (TotpAlgorithm::Sha512, "SHA-512"),
        ];
        let index = choices
            .iter()
            .position(|(value, _)| *value == selected)
            .unwrap_or(0);
        let items = choices
            .iter()
            .map(|&(value, label)| {
                let active = value == selected;
                sunken_segmented_item(self.tokens, label.to_string(), active)
                    .on_mouse_down(
                        MouseButton::Left,
                        self.select(move |settings, cx| {
                            if !active && let Some(draft) = &mut settings.totp_draft {
                                draft.algorithm = value;
                                cx.notify();
                            }
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        segmented_control(
            self.tokens,
            "totp-algorithm-segmented",
            SegmentedControlOptions::new(index, index, choices.len()).sunken(),
            items,
        )
    }

    fn totp_digits_control(&self, selected: u8) -> Div {
        let choices = [6u8, 8u8];
        let index = choices
            .iter()
            .position(|&value| value == selected)
            .unwrap_or(0);
        let items = choices
            .iter()
            .map(|&value| {
                let active = value == selected;
                sunken_segmented_item(self.tokens, value.to_string(), active)
                    .on_mouse_down(
                        MouseButton::Left,
                        self.select(move |settings, cx| {
                            if !active && let Some(draft) = &mut settings.totp_draft {
                                draft.digits = value;
                                cx.notify();
                            }
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        segmented_control(
            self.tokens,
            "totp-digits-segmented",
            SegmentedControlOptions::new(index, index, choices.len()).sunken(),
            items,
        )
    }

    fn settings_totp_connection_list(
        &self,
        credential_id: Option<&str>,
        connection_ids: &HashSet<String>,
        _cx: &App,
    ) -> AnyElement {
        let tokens = self.tokens;
        let theme = tokens.ui;
        let scroll = (self.scroll)("settings-totp-connections-scroll");
        let mut list = div().w_full().flex().flex_col().gap(px(2.0)).p(px(6.0));
        if self.store.connections().is_empty() {
            list = list.child(div().px(px(8.0)).py(px(8.0)).child(
                self.settings_privilege_hint(self.i18n.t("sessionManager.table.no_connections")),
            ));
        }
        for connection in self.store.connections() {
            let id = connection.id.clone();
            let selected = connection_ids.contains(&id);
            let other = connection
                .options
                .totp_credential_id
                .as_deref()
                .filter(|id| Some(*id) != credential_id)
                .map(|id| {
                    self.store
                        .totp_credentials()
                        .iter()
                        .find(|credential| credential.id == id)
                        .map(|credential| credential.name.clone())
                        .unwrap_or_else(|| self.i18n.t("settings_view.totp.unavailable"))
                });
            list = list.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(tokens.radii.sm))
                    .when(selected, |row| row.bg(rgba((theme.accent << 8) | 0x14)))
                    .cursor_pointer()
                    .hover(move |row| row.bg(rgba((theme.bg_hover << 8) | 0xcc)))
                    .on_mouse_down(
                        MouseButton::Left,
                        self.select(move |settings, cx| {
                            if let Some(draft) = &mut settings.totp_draft {
                                if !draft.connection_ids.remove(&id) {
                                    draft.connection_ids.insert(id.clone());
                                }
                            }
                            cx.notify();
                        }),
                    )
                    .child(checkbox(
                        tokens,
                        format!("totp-connection-{}", connection.id),
                        String::new(),
                        selected,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text))
                                    .child(connection.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!(
                                        "{}@{}:{}",
                                        connection.username, connection.host, connection.port
                                    )),
                            ),
                    )
                    .when_some(other, |row, name| {
                        row.child(
                            div()
                                .flex_none()
                                .max_w(px(200.0))
                                .truncate()
                                .rounded_full()
                                .px(px(8.0))
                                .py(px(2.0))
                                .bg(rgba((theme.warning << 8) | 0x1f))
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.warning))
                                .child(
                                    self.i18n
                                        .t("settings_view.totp.replace_binding")
                                        .replace("{{name}}", &name),
                                ),
                        )
                    }),
            );
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(form_field(
                tokens,
                self.i18n.t("settings_view.totp.connections"),
                div()
                    .id("settings-totp-connections")
                    .relative()
                    .w_full()
                    .max_h(px(220.0))
                    .rounded(px(tokens.radii.md))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | 0x80))
                    .bg(rgba((theme.bg_sunken << 8) | 0x45))
                    .overflow_hidden()
                    .child(
                        div()
                            .id("settings-totp-connections-scroll")
                            .w_full()
                            .max_h(px(220.0))
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .chain_vertical_scroll(&scroll)
                            .child(list),
                    )
                    .vertical_scrollbar(&scroll),
            ))
            .child(self.settings_privilege_hint(self.i18n.t("settings_view.totp.connections_hint")))
            .into_any_element()
    }

    pub fn totp(&self, cx: &App) -> AnyElement {
        let tokens = self.tokens;
        let theme = tokens.ui;
        let state = self.state.read(cx);
        let editor_open = state.totp_draft.is_some();
        let entries = self.store.totp_credentials().to_vec();
        let mut body = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div().w_full().flex().items_center().gap(px(8.0)).child(
                    self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.totp.add"),
                        Some(
                            render_icon(
                                "lucide/plus.svg",
                                14.0,
                                if editor_open {
                                    rgb(theme.text_secondary)
                                } else {
                                    rgb(theme.bg)
                                },
                            )
                            .into_any_element(),
                        ),
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: if editor_open {
                                    ButtonVariant::Outline
                                } else {
                                    ButtonVariant::Default
                                },
                                size: ButtonSize::Sm,
                                ..ButtonOptions::default()
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        self.press(CredentialRequest::EditTotp(None)),
                    ),
                ),
            );

        if !entries.is_empty() {
            let mut list = div()
                .w_full()
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(rgba((theme.border << 8) | 0x80))
                .bg(rgba((theme.bg_sunken << 8) | 0x40))
                .overflow_hidden()
                .flex()
                .flex_col();
            for (index, credential) in entries.into_iter().enumerate() {
                let edit = credential.id.clone();
                let id = credential.id.clone();
                list = list.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .when(index > 0, |row| {
                            row.border_t_1()
                                .border_color(rgba((theme.border << 8) | 0x66))
                        })
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(render_icon(
                            "lucide/shield-check.svg",
                            15.0,
                            if credential.enabled {
                                rgb(theme.success)
                            } else {
                                rgb(theme.text_muted)
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_sm))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(theme.text))
                                .child(credential.name.clone()),
                        )
                        .child(status_pill(
                            tokens,
                            self.i18n.t(if credential.enabled {
                                "settings_view.totp.enabled"
                            } else {
                                "settings_view.totp.disabled"
                            }),
                            StatusPillOptions::new(if credential.enabled {
                                StatusTone::Success
                            } else {
                                StatusTone::Neutral
                            })
                            .compact(),
                        ))
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("sessionManager.actions.edit"),
                            None,
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    ..ButtonOptions::default()
                                },
                                ..ToolbarButtonOptions::default()
                            },
                            self.press(CredentialRequest::EditTotp(Some(edit))),
                        ))
                        .child(self.workspace_icon_action_button(
                            "lucide/trash-2.svg",
                            14.0,
                            rgb(theme.text_muted),
                            IconButtonOptions {
                                hover_background: Some(rgb(theme.bg_hover)),
                                ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
                            },
                            self.press(CredentialRequest::DeleteTotp(id)),
                            cx,
                        )),
                );
            }
            body = body.child(list);
        }

        let error_message = state.totp_error.map(|error| {
            let key = match error {
                TotpError::InvalidSecret => "settings_view.totp.invalid_secret",
                TotpError::InvalidParameters => "settings_view.totp.invalid_parameters",
                TotpError::InvalidPattern => "settings_view.totp.invalid_pattern",
                TotpError::InUse => "settings_view.totp.in_use",
                TotpError::Unavailable => "settings_view.totp.unavailable",
                TotpError::SaveFailed => "settings_view.totp.save_failed",
            };
            self.i18n.t(key)
        });

        if let Some(draft) = state.totp_draft.as_ref() {
            let id = draft.id.clone();
            let name = draft.name.clone();
            let pattern = draft.pattern.clone();
            let period = draft.period.clone();
            let algorithm = draft.algorithm;
            let digits = draft.digits;
            let enabled = draft.enabled;
            let connection_ids = draft.connection_ids.clone();

            let mut editor = self
                .credential_editor_shell()
                // Pair Name and Secret so wide layouts stay balanced while keeping
                // the otpauth URI hint directly under Secret.
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(12.0))
                        .child(div().flex_1().min_w(px(0.0)).flex_basis(px(220.0)).child(
                            self.settings_privilege_text_field(
                                "settings_view.totp.name",
                                SettingsInput::TotpName,
                                name,
                                String::new(),
                                false,
                                cx,
                            ),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex_basis(px(300.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(self.settings_privilege_text_field(
                                    "settings_view.totp.secret",
                                    SettingsInput::TotpSecret,
                                    "",
                                    self.i18n.t(if id.is_some() {
                                        "settings_view.totp.keep_secret"
                                    } else {
                                        "settings_view.totp.secret_hint"
                                    }),
                                    true,
                                    cx,
                                ))
                                .child(self.settings_privilege_hint(
                                    self.i18n.t("settings_view.totp.uri_hint"),
                                )),
                        ),
                )
                .child(self.settings_privilege_text_field(
                    "settings_view.totp.pattern",
                    SettingsInput::TotpPattern,
                    pattern,
                    String::new(),
                    false,
                    cx,
                ))
                // Group Algorithm, Digits, and Period into one compact parameter strip.
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap(px(12.0))
                        .child(div().w(px(240.0)).flex_none().child(form_field(
                            tokens,
                            self.i18n.t("settings_view.totp.algorithm"),
                            self.totp_algorithm_control(algorithm),
                        )))
                        .child(div().w(px(116.0)).flex_none().child(form_field(
                            tokens,
                            self.i18n.t("settings_view.totp.digits"),
                            self.totp_digits_control(digits),
                        )))
                        .child(div().w(px(128.0)).flex_none().child(
                            self.settings_privilege_text_field(
                                "settings_view.totp.period",
                                SettingsInput::TotpPeriod,
                                period,
                                "30".into(),
                                false,
                                cx,
                            ),
                        )),
                )
                .child(
                    self.credential_toggle_bar(
                        switch(
                            tokens,
                            "totp-enabled",
                            self.i18n.t("settings_view.totp.enabled"),
                            enabled,
                        )
                        .w_full()
                        .flex_row_reverse()
                        .justify_between()
                        .on_mouse_down(
                            MouseButton::Left,
                            self.select(|settings, cx| {
                                if let Some(draft) = &mut settings.totp_draft {
                                    draft.enabled = !draft.enabled;
                                }
                                cx.notify();
                            }),
                        ),
                    ),
                )
                .child(self.settings_totp_connection_list(id.as_deref(), &connection_ids, cx));

            if let Some(message) = error_message {
                editor = editor.child(self.credential_error_banner(message));
            }

            editor = editor.child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(rgba((theme.border << 8) | 0x70))
                    .pt(px(12.0))
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("common.actions.cancel"),
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Sm,
                                ..ButtonOptions::default()
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        self.press(CredentialRequest::CancelTotp),
                    ))
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("sessionManager.privilege_credentials.save"),
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Default,
                                size: ButtonSize::Sm,
                                ..ButtonOptions::default()
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        self.press(CredentialRequest::SaveTotp),
                    )),
            );
            body = body.child(editor);
        } else if let Some(message) = error_message {
            body = body.child(self.credential_error_banner(message));
        }

        self.settings_card(
            "settings_view.totp.title",
            "settings_view.totp.description",
            vec![body.into_any_element()],
        )
    }
}
