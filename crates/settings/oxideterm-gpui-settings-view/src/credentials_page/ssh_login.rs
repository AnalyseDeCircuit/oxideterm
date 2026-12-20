use super::*;
mod keys;
use crate::components::ssh_auth::{ssh_agent_status, ssh_two_factor_hints};
pub(crate) use keys::LOGIN_KEY_SOURCES;
use oxideterm_connections::{
    AuthType, ConnectionCredentialSlot, LoginProfileKind, SavedSshIdentity, SshLoginEndpoint,
};
use oxideterm_gpui_ui::{
    SegmentedControlOptions, StatusPillOptions, StatusTone, segmented_control,
    segmented_control::sunken_segmented_item, status_pill, switch,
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

    fn login_switch_row(
        &self,
        label: &'static str,
        selected: bool,
        toggle: impl Fn(&mut crate::entity::SshLoginDraft) + 'static,
        cx: &App,
    ) -> AnyElement {
        let control = switch(self.tokens, label, "", selected)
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
            .into_any_element();
        self.setting_row(label, "", control, cx)
    }

    fn login_secret_row(&self, draft: &crate::entity::SshLoginDraft, cx: &App) -> AnyElement {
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
            div()
                .w(px(CREDENTIAL_CONTROL_WIDTH))
                .flex_none()
                .opacity(0.5)
                .child(oxideterm_gpui_ui::text_input(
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
                .into_any_element()
        } else {
            self.field(
                SettingsInput::LoginSecret,
                "",
                placeholder,
                Some(CREDENTIAL_CONTROL_WIDTH),
                TextInputContentAlign::Start,
                true,
                cx,
            )
        };
        self.setting_row(label, "", input, cx)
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
        div()
            .w(px(CREDENTIAL_CONTROL_WIDTH))
            .flex_none()
            .child(segmented_control(
                self.tokens,
                "ssh-login-auth-method",
                SegmentedControlOptions::new(index, index, choices.len()).sunken(),
                items,
            ))
    }

    fn promotion_sources(&self) -> AnyElement {
        let theme = self.tokens.ui;
        let mut rows = div().w_full().flex().flex_wrap().gap(px(6.0)).p(px(6.0));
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
                        .flex_1()
                        .min_w(px(0.0))
                        .flex_basis(px(260.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((theme.border << 8) | 0x66))
                        .px(px(10.0))
                        .py(px(8.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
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
                    .w_full()
                    .py(px(12.0))
                    .text_align(gpui::TextAlign::Center)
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
            .max_h(px(220.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((theme.border << 8) | 0x73))
            .bg(rgba((theme.bg_sunken << 8) | 0x38))
            .overflow_hidden()
            .child(
                div()
                    .id("ssh-login-source-scroll")
                    .w_full()
                    .max_h(px(220.0))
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

        let header_actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(self.login_toolbar_button(
                self.i18n.t("settings_view.ssh_login.promote"),
                Some(("lucide/server.svg", rgb(theme.text_muted))),
                ButtonVariant::Outline,
                SshLoginAction::PickSource,
            ))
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
            .into_any_element();

        let mut rows: Vec<AnyElement> = Vec::new();
        for entry in entries {
            rows.push(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .min_h(px(44.0))
                    .py(px(8.0))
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
                    .child(status_pill(
                        self.tokens,
                        self.i18n.t(kind_label(entry.auth.auth_type())),
                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                    ))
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
                    ))
                    .into_any_element(),
            );
        }

        if let Some(d) = &state.ssh_login_draft {
            if d.picking_source {
                rows.push(
                    div()
                        .w_full()
                        .py(px(8.0))
                        .child(self.promotion_sources())
                        .into_any_element(),
                );
            } else {
                rows.push(self.credential_text_row(
                    "settings_view.totp.name",
                    "",
                    SettingsInput::LoginName,
                    &d.name,
                    String::new(),
                    false,
                    CREDENTIAL_CONTROL_WIDTH,
                    cx,
                ));
                if d.promotion.is_none() {
                    let family = match d.kind {
                        AuthType::ManagedKey | AuthType::Certificate => AuthType::Key,
                        kind => kind,
                    };
                    rows.push(
                        self.setting_row(
                            "ssh.form.authentication",
                            "",
                            self.auth_tabs(
                                family,
                                &[
                                    (AuthType::Password, "ssh.auth.password"),
                                    (AuthType::Key, "ssh.auth.key"),
                                    (AuthType::Agent, "ssh.auth.agent"),
                                    (AuthType::KeyboardInteractive, "ssh.auth.two_factor"),
                                ],
                            )
                            .into_any_element(),
                            cx,
                        ),
                    );
                    if d.kind == AuthType::Agent {
                        rows.push(self.credential_text_row(
                            "ssh.form.agent_endpoint",
                            "ssh.form.agent_endpoint_hint",
                            SettingsInput::LoginAgentEndpoint,
                            &d.identity_agent,
                            self.i18n.t("ssh.form.agent_endpoint_placeholder"),
                            false,
                            CREDENTIAL_CONTROL_WIDTH,
                            cx,
                        ));
                        rows.push(
                            div()
                                .w_full()
                                .py(px(8.0))
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(ssh_agent_status(self.tokens, self.i18n, d.agent_available))
                                .child(
                                    self.settings_privilege_hint(
                                        self.i18n.t("ssh.form.agent_desc"),
                                    ),
                                )
                                .child(
                                    self.settings_privilege_hint(
                                        self.i18n.t("ssh.form.agent_hint"),
                                    ),
                                )
                                .into_any_element(),
                        );
                    }
                    if d.kind == AuthType::KeyboardInteractive {
                        rows.push(
                            div()
                                .w_full()
                                .py(px(8.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .children(ssh_two_factor_hints(self.tokens, self.i18n))
                                .into_any_element(),
                        );
                    }
                    if family == AuthType::Key {
                        rows = self.login_key_fields(rows, d, cx);
                    }
                    if family == AuthType::Key || d.kind == AuthType::Password {
                        rows.push(self.login_secret_row(d, cx));
                        if d.kind == AuthType::Password {
                            rows.push(self.login_switch_row(
                                "ssh.form.use_empty_password",
                                d.empty_password,
                                |draft| {
                                    draft.empty_password = !draft.empty_password;
                                    draft.secret = Default::default();
                                },
                                cx,
                            ));
                        }
                        let can_forget = !d.empty_password
                            && d.saved_secret_ref().is_some()
                            && d.secret.is_empty();
                        if can_forget {
                            rows.push(self.login_switch_row(
                                "settings_view.ssh_login.forget",
                                d.forget,
                                |draft| {
                                    draft.forget = !draft.forget;
                                },
                                cx,
                            ));
                        }
                    }
                }
            }
            if let Some(key) = state.ssh_login_error {
                rows.push(
                    div()
                        .w_full()
                        .py(px(8.0))
                        .child(self.credential_error_banner(self.i18n.t(key)))
                        .into_any_element(),
                );
            }
            let mut actions =
                div()
                    .flex()
                    .items_center()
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
            rows.push(self.credential_footer_row(actions));
        } else if let Some(key) = state.ssh_login_error {
            rows.push(
                div()
                    .w_full()
                    .py(px(8.0))
                    .child(self.credential_error_banner(self.i18n.t(key)))
                    .into_any_element(),
            );
        }

        let card_rows = if rows.is_empty() {
            Vec::new()
        } else {
            self.separated_settings_rows(rows)
        };
        self.settings_card_with_header(
            "settings_view.ssh_login.title",
            "settings_view.ssh_login.description",
            None,
            Some(header_actions),
            card_rows,
        )
    }
}
