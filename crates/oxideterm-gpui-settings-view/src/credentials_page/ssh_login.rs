use super::*;
mod keys;
use crate::components::ssh_auth::{ssh_agent_status, ssh_two_factor_hints};
pub(crate) use keys::LOGIN_KEY_SOURCES;
use oxideterm_connections::{
    AuthType, ConnectionCredentialSlot, LoginProfileKind, SavedSshIdentity, SshLoginEndpoint,
};
use oxideterm_gpui_ui::{
    SegmentedControlOptions, segmented_control, segmented_control::sunken_segmented_item, switch,
};

#[derive(Clone)]
pub enum SshLoginAction {
    Edit(Option<String>),
    ToggleSecretVisibility,
    PickSource,
    Promote(
        LoginProfileKind,
        String,
        ConnectionCredentialSlot,
        SavedSshIdentity,
        String,
    ),
    Cancel,
    Save,
    Delete(String, String),
}

fn kind_label(kind: AuthType) -> &'static str {
    match kind {
        AuthType::Password => "ssh.auth.password",
        AuthType::Key => "ssh.auth.ssh_key",
        AuthType::Certificate => "ssh.auth.certificate",
        AuthType::ManagedKey => "ssh.auth.managed_key",
        AuthType::Agent => "ssh.auth.agent",
        AuthType::KeyboardInteractive => "ssh.auth.two_factor",
        AuthType::Shared => "settings_view.ssh_login.shared",
    }
}

impl CredentialPage<'_> {
    fn endpoint_label(&self, endpoint: &SshLoginEndpoint<'_>) -> String {
        let profile = match endpoint.kind {
            LoginProfileKind::Ssh => format!("SSH · {}", endpoint.name),
            LoginProfileKind::Mosh => format!("Mosh · {}", endpoint.name),
            LoginProfileKind::Sftp | LoginProfileKind::SecondarySftp => {
                let side = if endpoint.kind == LoginProfileKind::Sftp {
                    self.i18n.t("sftp.standalone.remote_host_1")
                } else {
                    self.i18n.t("sftp.standalone.remote_host_2")
                };
                format!("SFTP · {} · {side}", endpoint.name)
            }
        };
        let sep = if matches!(endpoint.slot, ConnectionCredentialSlot::ProxyHop { .. }) {
            " › "
        } else {
            " · "
        };
        format!(
            "{profile}{sep}{}@{}:{}",
            endpoint.username, endpoint.host, endpoint.port
        )
    }

    fn login_action(&self, label: String, action: SshLoginAction) -> Div {
        self.workspace_toolbar_action_button(
            label,
            None,
            ToolbarButtonOptions::default(),
            self.press(CredentialRequest::Login(action)),
        )
    }

    fn login_secret_switch(
        &self,
        label: &'static str,
        selected: bool,
        toggle: impl Fn(&mut crate::entity::SshLoginDraft) + 'static,
    ) -> Div {
        switch(self.tokens, label, self.i18n.t(label), selected)
            .flex_row_reverse()
            .justify_between()
            .on_mouse_down(
                MouseButton::Left,
                self.select(move |state, cx| {
                    state.blur_settings_entity_input(cx);
                    if let Some(draft) = &mut state.ssh_login_draft {
                        toggle(draft);
                        cx.notify();
                    }
                }),
            )
    }

    fn login_secret_field(&self, draft: &crate::entity::SshLoginDraft, cx: &App) -> AnyElement {
        let password = draft.kind == AuthType::Password;
        let retained = !draft.empty_password && draft.saved_secret_ref().is_some() && !draft.forget;
        let label = if password && retained {
            "sessionManager.edit_properties.saved_password"
        } else if password {
            "ssh.form.password"
        } else {
            "ssh.form.passphrase"
        };
        let placeholder = if draft.empty_password {
            String::new()
        } else if password && retained {
            self.i18n
                .t("sessionManager.edit_properties.password_placeholder")
        } else if retained {
            self.i18n.t("plugin.connections.password_unchanged")
        } else if password {
            String::new()
        } else {
            self.i18n.t("ssh.form.passphrase_placeholder")
        };
        let input = if draft.empty_password {
            div().opacity(0.5).child(oxideterm_gpui_ui::text_input(
                self.tokens,
                oxideterm_gpui_ui::TextInputView {
                    value: "",
                    placeholder,
                    focused: false,
                    caret_visible: false,
                    secret: true,
                    selected_all: false,
                    selected_range: None,
                    marked_text: None,
                },
            ))
        } else {
            let input = self.field(
                SettingsInput::LoginSecret,
                "",
                placeholder,
                None,
                TextInputContentAlign::Start,
                !draft.secret_visible,
                cx,
            );
            let show_toggle = password || !retained || !draft.secret.is_empty();
            div().relative().child(input).when(show_toggle, |row| {
                row.child(
                    self.workspace_icon_action_button(
                        if draft.secret_visible {
                            "lucide/eye-off.svg"
                        } else {
                            "lucide/eye.svg"
                        },
                        16.0,
                        rgb(self.tokens.ui.text_muted),
                        IconButtonOptions {
                            loading: draft.password_loading(),
                            hover_background: Some(rgba((self.tokens.ui.bg_hover << 8) | 0x99)),
                            ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
                        },
                        self.press(CredentialRequest::Login(
                            SshLoginAction::ToggleSecretVisibility,
                        )),
                        cx,
                    )
                    .absolute()
                    .right(px(4.0))
                    .top(px(4.0)),
                )
            })
        };
        let field = form_field(self.tokens, self.i18n.t(label), input);
        if password && retained {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(field)
                .child(self.settings_privilege_hint(
                    self.i18n.t("sessionManager.edit_properties.password_hint"),
                ))
                .into_any_element()
        } else {
            field
        }
    }

    fn auth_tabs(&self, selected: AuthType, choices: &[(AuthType, &str)]) -> Div {
        let index = choices
            .iter()
            .position(|(kind, _)| *kind == selected)
            .unwrap_or(0);
        let items = choices
            .iter()
            .map(|&(kind, label)| {
                let active = kind == selected;
                sunken_segmented_item(self.tokens, self.i18n.t(label), active)
                    .on_mouse_down(
                        MouseButton::Left,
                        self.select(move |s, cx| {
                            if !active && let Some(d) = &mut s.ssh_login_draft {
                                d.kind(kind);
                                s.settings_focused_input = None;
                                cx.notify();
                            }
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        segmented_control(
            self.tokens,
            "ssh-login-auth-method",
            SegmentedControlOptions::new(index, index, choices.len()).sunken(),
            items,
        )
    }

    fn promotion_sources(&self) -> AnyElement {
        let mut rows = div().flex().flex_col().gap_1();
        let mut last_owner = None;
        for endpoint in self
            .store
            .ssh_login_endpoints()
            .filter(|e| e.auth.shared_credential_id().is_none())
        {
            let owner = (endpoint.kind, endpoint.id);
            if last_owner
                .as_ref()
                .is_none_or(|(previous, _)| *previous != owner)
            {
                last_owner = Some((
                    owner,
                    self.store
                        .login_promotion_identity(endpoint.kind, endpoint.id),
                ));
            }
            if let Some((_, Some(identity))) = last_owner {
                let label = self.endpoint_label(&endpoint);
                rows = rows.child(self.login_action(
                    label.clone(),
                    SshLoginAction::Promote(
                        endpoint.kind,
                        endpoint.id.to_owned(),
                        endpoint.slot,
                        identity,
                        label,
                    ),
                ));
            }
        }
        let scroll = (self.scroll)("ssh-login-source-scroll");
        div()
            .id("ssh-login-sources")
            .relative()
            .max_h(px(288.0))
            .child(
                div()
                    .id("ssh-login-source-scroll")
                    .max_h(px(288.0))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .chain_vertical_scroll(&scroll)
                    .child(rows),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    pub(super) fn ssh_login(&self, cx: &App) -> AnyElement {
        let mut body = div().flex().flex_col().gap_3();
        body = body.child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(self.login_action(
                    self.i18n.t("settings_view.totp.add"),
                    SshLoginAction::Edit(None),
                ))
                .child(self.login_action(
                    self.i18n.t("settings_view.ssh_login.promote"),
                    SshLoginAction::PickSource,
                )),
        );
        for entry in self.store.ssh_login_credentials() {
            body =
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().truncate().child(entry.name.clone()))
                        .child(self.settings_privilege_hint(
                            self.i18n.t(kind_label(entry.auth.auth_type())),
                        ))
                        .child(self.login_action(
                            self.i18n.t("sessionManager.actions.edit"),
                            SshLoginAction::Edit(Some(entry.id.clone())),
                        ))
                        .child(self.login_action(
                            self.i18n.t("common.actions.delete"),
                            SshLoginAction::Delete(entry.id.clone(), entry.revision.clone()),
                        )),
                );
        }
        if let Some(d) = &self.state.read(cx).ssh_login_draft {
            if d.picking_source {
                body = body.child(self.promotion_sources());
            } else {
                body = body.child(self.settings_privilege_text_field(
                    "settings_view.totp.name",
                    SettingsInput::LoginName,
                    &d.name,
                    String::new(),
                    false,
                    cx,
                ));
                if d.promotion.is_none() {
                    let family = match d.kind {
                        AuthType::ManagedKey | AuthType::Certificate => AuthType::Key,
                        kind => kind,
                    };
                    body = body.child(form_field(
                        self.tokens,
                        self.i18n.t("ssh.form.authentication"),
                        self.auth_tabs(
                            family,
                            &[
                                (AuthType::Password, "ssh.auth.password"),
                                (AuthType::Key, "ssh.auth.key"),
                                (AuthType::Agent, "ssh.auth.agent"),
                                (AuthType::KeyboardInteractive, "ssh.auth.two_factor"),
                            ],
                        ),
                    ));
                    if d.kind == AuthType::Agent {
                        body = body
                            .child(self.settings_privilege_hint(self.i18n.t("ssh.form.agent_desc")))
                            .child(self.settings_privilege_text_field(
                                "ssh.form.agent_endpoint",
                                SettingsInput::LoginAgentEndpoint,
                                &d.identity_agent,
                                self.i18n.t("ssh.form.agent_endpoint_placeholder"),
                                false,
                                cx,
                            ))
                            .child(self.settings_privilege_hint(
                                self.i18n.t("ssh.form.agent_endpoint_hint"),
                            ))
                            .child(ssh_agent_status(self.tokens, self.i18n, d.agent_available))
                            .child(
                                self.settings_privilege_hint(self.i18n.t("ssh.form.agent_hint")),
                            );
                    }
                    if d.kind == AuthType::KeyboardInteractive {
                        body = body.children(ssh_two_factor_hints(self.tokens, self.i18n));
                    }
                    if family == AuthType::Key {
                        body = self.login_key_fields(body, d, cx);
                    }
                    if family == AuthType::Key || d.kind == AuthType::Password {
                        body = body.child(self.login_secret_field(d, cx));
                        if d.kind == AuthType::ManagedKey {
                            body =
                                body.child(self.settings_privilege_hint(
                                    self.i18n.t("ssh.form.managed_key_hint"),
                                ));
                        }
                        let mut switches = div().flex().flex_wrap().items_center().gap_3();
                        if d.kind == AuthType::Password {
                            switches = switches.child(self.login_secret_switch(
                                "ssh.form.use_empty_password",
                                d.empty_password,
                                |draft| {
                                    draft.empty_password = !draft.empty_password;
                                    draft.secret = Default::default();
                                    draft.hide_password_preview();
                                },
                            ));
                        }
                        let can_forget = !d.empty_password
                            && d.saved_secret_ref().is_some()
                            && d.secret.is_empty();
                        if can_forget {
                            switches = switches.child(self.login_secret_switch(
                                "settings_view.ssh_login.forget",
                                d.forget,
                                |draft| {
                                    draft.forget = !draft.forget;
                                    draft.hide_password_preview();
                                },
                            ));
                        }
                        if d.kind == AuthType::Password || can_forget {
                            body = body.child(switches);
                        }
                    }
                }
            }
            let mut actions = div().flex().justify_end().gap_2().child(
                self.login_action(self.i18n.t("common.actions.cancel"), SshLoginAction::Cancel),
            );
            if !d.picking_source {
                actions = actions
                    .child(self.login_action(self.i18n.t("ssh.form.save"), SshLoginAction::Save));
            }
            body = body.child(actions);
        }
        if let Some(key) = self.state.read(cx).ssh_login_error {
            body = body.child(
                div()
                    .text_color(rgb(self.tokens.ui.error))
                    .child(self.i18n.t(key)),
            );
        }
        self.settings_card(
            "settings_view.ssh_login.title",
            "settings_view.ssh_login.description",
            vec![body.into_any_element()],
        )
    }
}
