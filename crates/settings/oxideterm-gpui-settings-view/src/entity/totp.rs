use oxideterm_connections::{
    ConnectionStore, SecretString,
    totp::{TotpError, TotpParameters},
};

use super::*;
use oxideterm_connections::totp::{DEFAULT_TOTP_PROMPT, TotpAlgorithm, TotpCredential};

pub struct TotpDraft {
    pub id: Option<String>,
    pub name: String,
    pub secret: Zeroizing<String>,
    pub pattern: String,
    pub period: String,
    pub algorithm: TotpAlgorithm,
    pub digits: u8,
    pub prevent_reuse: bool,
    pub enabled: bool,
    pub connection_ids: HashSet<String>,
}

impl TotpDraft {
    pub fn new(credential: Option<&TotpCredential>) -> Self {
        Self {
            id: credential.map(|entry| entry.id.clone()),
            name: credential
                .map(|entry| entry.name.clone())
                .unwrap_or_default(),
            secret: Zeroizing::new(String::new()),
            pattern: credential
                .map(|entry| entry.prompt_pattern.clone())
                .unwrap_or_else(|| DEFAULT_TOTP_PROMPT.into()),
            period: credential
                .map(|entry| entry.parameters.period)
                .unwrap_or(30)
                .to_string(),
            algorithm: credential
                .map(|entry| entry.parameters.algorithm)
                .unwrap_or_default(),
            digits: credential.map(|entry| entry.parameters.digits).unwrap_or(6),
            prevent_reuse: credential.is_none_or(|entry| entry.prevent_reuse),
            enabled: credential.is_none_or(|entry| entry.enabled),
            connection_ids: HashSet::new(),
        }
    }
}

impl SettingsWorkspaceEntity {
    pub(crate) fn edit_totp_credential(
        &mut self,
        credential: Option<&TotpCredential>,
        store: &ConnectionStore,
        cx: &mut Context<Self>,
    ) {
        let mut draft = TotpDraft::new(credential);
        if let Some(credential) = credential {
            draft.connection_ids = store
                .connections()
                .iter()
                .filter(|connection| {
                    connection.options.totp_credential_id.as_deref() == Some(&credential.id)
                })
                .map(|connection| connection.id.clone())
                .collect();
        }
        self.totp_draft = Some(draft);
        self.totp_error = None;
        self.settings_focused_input = None;
        cx.notify();
    }

    pub(crate) fn save_totp_draft(
        &mut self,
        store: &mut ConnectionStore,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut draft) = self.totp_draft.take() else {
            return false;
        };
        let secret = SecretString::from(std::mem::take(&mut *draft.secret));
        let result = draft
            .period
            .parse()
            .map_err(|_| TotpError::InvalidParameters)
            .and_then(|period| {
                store.save_totp_credential_with_connections(
                    draft.id.as_deref(),
                    &draft.name,
                    (!secret.is_empty()).then_some(&secret),
                    TotpParameters {
                        algorithm: draft.algorithm,
                        digits: draft.digits,
                        period,
                    },
                    &draft.pattern,
                    draft.enabled,
                    draft.prevent_reuse,
                    Some(&draft.connection_ids),
                )
            });
        let changed = result.is_ok();
        self.settings_focused_input = None;
        self.totp_error = result.err();
        if self.totp_error.is_some() {
            draft.secret = secret.into_zeroizing();
            self.totp_draft = Some(draft);
        }
        cx.notify();
        changed
    }

    pub(crate) fn delete_totp_credential_from_settings(
        &mut self,
        id: String,
        store: &mut ConnectionStore,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = store.delete_totp_credential(&id);
        let changed = result.is_ok();
        self.totp_error = result.err();
        cx.notify();
        changed
    }

    pub(crate) fn cancel_totp_draft(&mut self, cx: &mut Context<Self>) {
        self.totp_draft = None;
        self.totp_error = None;
        self.settings_focused_input = None;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SettingsInput, SettingsTab, entity::SettingsWorkspaceEntity};
    use gpui::AppContext;

    #[gpui::test]
    fn totp_editor_saves_reuse_policy_without_replacing_the_seed(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let original = serde_json::json!({"totp_credentials": [{
            "id":"jump", "name":"Jump", "enabled":true, "prompt_pattern":"OTP",
            "parameters":{"algorithm":"Sha1","digits":6,"period":30},
            "updated_at":"2026-01-01T00:00:00Z","secret_revision":"unchanged"
        }]});
        std::fs::write(&path, original.to_string()).unwrap();
        let entity = cx.new(SettingsWorkspaceEntity::new);
        entity.update(cx, |settings, cx| {
            let mut store = ConnectionStore::load(&path).unwrap();
            settings.edit_totp_credential(store.totp_credentials().first(), &store, cx);
            let draft = settings.totp_draft.as_mut().unwrap();
            assert!(draft.prevent_reuse);
            draft.prevent_reuse = false;
            assert!(settings.save_totp_draft(&mut store, cx));
            let reopened = ConnectionStore::load(&path).unwrap();
            settings.edit_totp_credential(reopened.totp_credentials().first(), &reopened, cx);
            assert!(!settings.totp_draft.as_ref().unwrap().prevent_reuse);
            assert_eq!(reopened.totp_credentials()[0].secret_revision, "unchanged");
        });
    }

    #[gpui::test]
    fn totp_editor_accepts_shared_input_and_clears_seed_on_page_change(
        cx: &mut gpui::TestAppContext,
    ) {
        let entity = cx.new(SettingsWorkspaceEntity::new);
        entity.update(cx, |settings, cx| {
            settings.set_active_tab(SettingsTab::Privilege, cx);
            settings.totp_draft = Some(TotpDraft::new(None));
            assert!(settings.focus_settings_entity_input(SettingsInput::TotpName, cx));
            assert!(settings.replace_settings_entity_input(
                SettingsInput::TotpName,
                None,
                "跳板验证码",
                cx
            ));
            assert_eq!(
                settings.settings_entity_input_value(SettingsInput::TotpName),
                Some("跳板验证码")
            );
            assert!(settings.focus_settings_entity_input(SettingsInput::TotpSecret, cx));
            assert!(settings.replace_settings_entity_input(
                SettingsInput::TotpSecret,
                None,
                "JBSWY3DPEHPK3PXP",
                cx
            ));
            assert_eq!(
                settings.settings_entity_input_value(SettingsInput::TotpSecret),
                Some("JBSWY3DPEHPK3PXP")
            );
            assert!(SettingsInput::TotpSecret.is_secret());
            settings.set_active_tab(SettingsTab::Terminal, cx);
            assert!(
                settings
                    .settings_entity_input_value(SettingsInput::TotpSecret)
                    .is_none()
            );
        });
    }
}
