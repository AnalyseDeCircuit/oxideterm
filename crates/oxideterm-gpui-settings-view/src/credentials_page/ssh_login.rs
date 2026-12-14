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

    fn login_toolbar_button(
        &self,
        label: String,
        icon: Option<(&'static str, Rgba)>,
        variant: ButtonVariant,
        action: SshLoginAction,
    ) -> Div {
        self.workspace_toolbar_action_button(
            label,
            icon.map(|(path, color)| render_icon(path, 14.0, color).into_any_element()),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    ..ButtonOptions::default()
                },
                ..ToolbarButtonOptions::default()
            },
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
            .w_full()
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
            div().child(self.field(
                SettingsInput::LoginSecret,
                "",
                placeholder,
                None,
                TextInputContentAlign::Start,
                true,
                cx,
            ))
        };
        form_field(self.tokens, self.i18n.t(label), input)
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
        let theme = self.tokens.ui;
        let mut rows = div().w_full().flex().flex_col().gap(px(2.0)).p(px(6.0));
        let mut last_owner = None;
        let mut has_sources = false;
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
                has_sources = true;
                let label = self.endpoint_label(&endpoint);
                let endpoint_kind = endpoint.kind;
                let endpoint_id = endpoint.id.to_owned();
                let endpoint_slot = endpoint.slot;
                rows = rows.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .rounded(px(self.tokens.radii.sm))
                        .px(px(10.0))
                        .py(px(8.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(move |row| row.bg(rgba((theme.bg_hover << 8) | 0xcc)))
                        .on_mouse_down(
                            MouseButton::Left,
                            self.press(CredentialRequest::Login(SshLoginAction::Promote(
                                endpoint_kind,
                                endpoint_id,
                                endpoint_slot,
                                identity,
                                label.clone(),
                            ))),
                        )
                        .child(render_icon(
                            "lucide/server.svg",
                            14.0,
                            rgb(theme.text_muted),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .text_color(rgb(theme.text))
                                .child(label),
                        ),
                );
            }
        }
        if !has_sources {
            rows = rows.child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("sessionManager.table.no_connections")),
            );
        }
        let scroll = (self.scroll)("ssh-login-source-scroll");
        div()
            .id("ssh-login-sources")
            .relative()
            .w_full()
            .max_h(px(240.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((theme.border << 8) | 0x80))
            .bg(rgba((theme.bg_sunken << 8) | 0x45))
            .overflow_hidden()
            .child(
                div()
                    .id("ssh-login-source-scroll")
                    .w_full()
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .chain_vertical_scroll(&scroll)
                    .child(rows),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    pub(super) fn ssh_login(&self, cx: &App) -> AnyElement {
        let theme = self.tokens.ui;
        let state = self.state.read(cx);
        let editor_open = state.ssh_login_draft.is_some();
        let entries = self.store.ssh_login_credentials();
        let mut body = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0));

        // Card toolbar: keep primary emphasis on Add only while no inline editor is open.
        body = body.child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(self.login_toolbar_button(
                    self.i18n.t("settings_view.totp.add"),
                    Some((
                        "lucide/plus.svg",
                        if editor_open {
                            rgb(theme.text_secondary)
                        } else {
                            rgb(theme.bg)
                        },
                    )),
                    if editor_open {
                        ButtonVariant::Outline
                    } else {
                        ButtonVariant::Default
                    },
                    SshLoginAction::Edit(None),
                ))
                .child(self.login_toolbar_button(
                    self.i18n.t("settings_view.ssh_login.promote"),
                    Some(("lucide/server.svg", rgb(theme.text_muted))),
                    ButtonVariant::Outline,
                    SshLoginAction::PickSource,
                )),
        );

        if !entries.is_empty() {
            let mut list = div()
                .w_full()
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgba((theme.border << 8) | 0x80))
                .bg(rgba((theme.bg_sunken << 8) | 0x40))
                .overflow_hidden()
                .flex()
                .flex_col();
            for (index, entry) in entries.iter().enumerate() {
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
                        .child(render_icon("lucide/key-round.svg", 15.0, rgb(theme.accent)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(theme.text))
                                .child(entry.name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .rounded_full()
                                .px(px(8.0))
                                .py(px(2.0))
                                .bg(rgba((theme.bg_hover << 8) | 0x99))
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(self.i18n.t(kind_label(entry.auth.auth_type()))),
                        )
                        .child(self.login_toolbar_button(
                            self.i18n.t("sessionManager.actions.edit"),
                            None,
                            ButtonVariant::Ghost,
                            SshLoginAction::Edit(Some(entry.id.clone())),
                        ))
                        .child(self.workspace_icon_action_button(
                            "lucide/trash-2.svg",
                            14.0,
                            rgb(theme.text_muted),
                            IconButtonOptions {
                                hover_background: Some(rgb(theme.bg_hover)),
                                ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
                            },
                            self.press(CredentialRequest::Login(SshLoginAction::Delete(
                                entry.id.clone(),
                                entry.revision.clone(),
                            ))),
                            cx,
                        )),
                );
            }
            body = body.child(list);
        }

        if let Some(d) = &state.ssh_login_draft {
            let mut editor = self.credential_editor_shell();
            if d.picking_source {
                editor = editor.child(self.promotion_sources());
            } else {
                let name_field = self.settings_privilege_text_field(
                    "settings_view.totp.name",
                    SettingsInput::LoginName,
                    &d.name,
                    String::new(),
                    false,
                    cx,
                );
                if d.promotion.is_none() {
                    let family = match d.kind {
                        AuthType::ManagedKey | AuthType::Certificate => AuthType::Key,
                        kind => kind,
                    };
                    // Pair Name with an intrinsic-width Auth segmented control so
                    // neither stretches awkwardly across wide settings layouts.
                    editor =
                        editor.child(
                            div()
                                .w_full()
                                .min_w(px(0.0))
                                .flex()
                                .flex_wrap()
                                .items_end()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex_basis(px(240.0))
                                        .child(name_field),
                                )
                                .child(div().flex_none().w_full().max_w(px(360.0)).child(
                                    form_field(
                                        self.tokens,
                                        self.i18n.t("ssh.form.authentication"),
                                        self.auth_tabs(
                                            family,
                                            &[
                                                (AuthType::Password, "ssh.auth.password"),
                                                (AuthType::Key, "ssh.auth.key"),
                                                (AuthType::Agent, "ssh.auth.agent"),
                                                (
                                                    AuthType::KeyboardInteractive,
                                                    "ssh.auth.two_factor",
                                                ),
                                            ],
                                        ),
                                    ),
                                )),
                        );
                    if d.kind == AuthType::Agent {
                        editor = editor
                            .child(self.settings_privilege_hint(self.i18n.t("ssh.form.agent_desc")))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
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
                                    )),
                            )
                            .child(ssh_agent_status(self.tokens, self.i18n, d.agent_available))
                            .child(
                                self.settings_privilege_hint(self.i18n.t("ssh.form.agent_hint")),
                            );
                    }
                    if d.kind == AuthType::KeyboardInteractive {
                        editor = editor.children(ssh_two_factor_hints(self.tokens, self.i18n));
                    }
                    if family == AuthType::Key {
                        editor = self.login_key_fields(editor, d, cx);
                    }
                    if family == AuthType::Key || d.kind == AuthType::Password {
                        editor = editor.child(self.login_secret_field(d, cx));
                        if d.kind == AuthType::ManagedKey {
                            editor =
                                editor.child(self.settings_privilege_hint(
                                    self.i18n.t("ssh.form.managed_key_hint"),
                                ));
                        }
                        let can_forget = !d.empty_password
                            && d.saved_secret_ref().is_some()
                            && d.secret.is_empty();
                        if d.kind == AuthType::Password || can_forget {
                            let mut toggles = div().w_full().flex().flex_col().gap(px(8.0));
                            if d.kind == AuthType::Password {
                                toggles = toggles.child(self.login_secret_switch(
                                    "ssh.form.use_empty_password",
                                    d.empty_password,
                                    |draft| {
                                        draft.empty_password = !draft.empty_password;
                                        draft.secret = Default::default();
                                    },
                                ));
                            }
                            if can_forget {
                                toggles = toggles.child(self.login_secret_switch(
                                    "settings_view.ssh_login.forget",
                                    d.forget,
                                    |draft| {
                                        draft.forget = !draft.forget;
                                    },
                                ));
                            }
                            editor = editor.child(self.credential_toggle_bar(toggles));
                        }
                    }
                } else {
                    editor = editor.child(name_field);
                }
            }
            if let Some(key) = state.ssh_login_error {
                editor = editor.child(self.credential_error_banner(self.i18n.t(key)));
            }
            let mut actions = div()
                .w_full()
                .border_t_1()
                .border_color(rgba((theme.border << 8) | 0x70))
                .pt(px(12.0))
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(self.login_toolbar_button(
                    self.i18n.t("common.actions.cancel"),
                    None,
                    ButtonVariant::Ghost,
                    SshLoginAction::Cancel,
                ));
            if !d.picking_source {
                actions = actions.child(self.login_toolbar_button(
                    self.i18n.t("ssh.form.save"),
                    None,
                    ButtonVariant::Default,
                    SshLoginAction::Save,
                ));
            }
            editor = editor.child(actions);
            body = body.child(editor);
        } else if let Some(key) = state.ssh_login_error {
            body = body.child(self.credential_error_banner(self.i18n.t(key)));
        }

        self.settings_card(
            "settings_view.ssh_login.title",
            "settings_view.ssh_login.description",
            vec![body.into_any_element()],
        )
    }
}
