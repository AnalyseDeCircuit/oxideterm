use super::*;
use crate::entity::SshLoginDraft;

#[cfg(test)]
mod tests;

pub(crate) const LOGIN_KEY_SOURCES: &[(AuthType, bool, &str)] = &[
    (AuthType::Key, true, "ssh.auth.key_source_default"),
    (AuthType::Key, false, "ssh.auth.key_source_file"),
    (AuthType::ManagedKey, false, "ssh.auth.key_source_managed"),
    (
        AuthType::Certificate,
        false,
        "ssh.auth.key_source_certificate",
    ),
];

impl CredentialPage<'_> {
    pub(super) fn login_key_fields(
        &self,
        mut rows: Vec<AnyElement>,
        draft: &SshLoginDraft,
        cx: &App,
    ) -> Vec<AnyElement> {
        let Some((_, _, source_label)) = LOGIN_KEY_SOURCES.iter().find(|(kind, default_key, _)| {
            *kind == draft.kind && *default_key == draft.default_key
        }) else {
            return rows;
        };
        let source_hint = match draft.kind {
            AuthType::Key if draft.default_key => "ssh.form.default_key_desc",
            AuthType::Certificate => "ssh.form.certificate_note",
            _ => "",
        };
        rows.push(self.select_setting_row(
            "ssh.auth.key_source",
            source_hint,
            SettingsSelect::LoginKeySource,
            self.i18n.t(source_label),
            CREDENTIAL_CONTROL_WIDTH,
            cx,
        ));
        match draft.kind {
            AuthType::Key if draft.default_key => rows,
            AuthType::Key | AuthType::Certificate => {
                let certificate = draft.kind == AuthType::Certificate;
                rows.push(self.login_path_row(
                    if certificate {
                        "ssh.form.private_key"
                    } else {
                        "ssh.form.key_file"
                    },
                    SettingsInput::LoginKey,
                    &draft.key,
                    "~/.ssh/id_ed25519",
                    cx,
                ));
                if certificate {
                    rows.push(self.login_path_row(
                        "ssh.form.certificate",
                        SettingsInput::LoginCertificate,
                        &draft.certificate,
                        "~/.ssh/id_ed25519-cert.pub",
                        cx,
                    ));
                }
                rows
            }
            AuthType::ManagedKey => {
                let keys = self.store.managed_ssh_keys();
                let selected = if draft.managed.is_empty() {
                    self.i18n.t("ssh.form.managed_key_placeholder")
                } else {
                    keys.iter()
                        .find(|k| k.id == draft.managed)
                        .map(|k| k.name.clone())
                        .unwrap_or_else(|| draft.managed.clone())
                };
                rows.push(self.setting_row(
                    "ssh.form.managed_key",
                    "ssh.form.managed_key_hint",
                    self.settings_select_control(
                        SettingsSelect::LoginManagedKey,
                        selected,
                        keys.is_empty(),
                        Some(CREDENTIAL_CONTROL_WIDTH),
                        cx,
                    ),
                    cx,
                ));
                rows
            }
            _ => rows,
        }
    }

    fn login_path_row(
        &self,
        label: &str,
        input: SettingsInput,
        value: &str,
        placeholder: &str,
        cx: &App,
    ) -> AnyElement {
        let field = self.settings_text_input_control_fill(input, value, placeholder.to_owned(), cx);
        let browse_label = self.i18n.t("sessionManager.edit_properties.browse");
        let browse = self.workspace_toolbar_action_button(
            browse_label.clone(),
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    ..Default::default()
                },
                ..Default::default()
            },
            self.select(move |state, cx| {
                state.blur_settings_entity_input(cx);
                let Some(draft) = &mut state.ssh_login_draft else {
                    return;
                };
                let pick = crate::entity::picker::pick_path(cx, browse_label.clone(), false);
                // Dropping the draft or changing key source cancels its pending picker result.
                draft.key_picker = Some(cx.spawn(async move |owner, cx| {
                    let Some(path) = pick.await else { return };
                    let _ = owner.update(cx, |state, cx| {
                        let Some(draft) = &mut state.ssh_login_draft else {
                            return;
                        };
                        let field = match input {
                            SettingsInput::LoginKey => &mut draft.key,
                            SettingsInput::LoginCertificate => &mut draft.certificate,
                            _ => return,
                        };
                        let path = path.to_string_lossy();
                        if *field != *path {
                            *field = path.into_owned();
                            draft.clear_key_secret();
                            state.ssh_login_error = None;
                            cx.notify();
                        }
                    });
                }));
            }),
        );
        self.setting_row(
            label,
            "",
            div()
                .w(px(CREDENTIAL_CONTROL_WIDTH))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(div().flex_1().min_w(px(0.0)).child(field))
                .child(browse)
                .into_any_element(),
            cx,
        )
    }
}
