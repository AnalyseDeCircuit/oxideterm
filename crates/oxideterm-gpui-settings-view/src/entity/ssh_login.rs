use super::*;
use oxideterm_connections::{
    AuthType, ConnectionCredentialSlot, ConnectionStore, LoginProfileKind, SavedAuth,
    SavedSshIdentity, SecretString, SshLoginCredential,
};

pub(crate) struct SshLoginDraft {
    pub original: Option<SshLoginCredential>,
    pub promotion: Option<(
        LoginProfileKind,
        String,
        ConnectionCredentialSlot,
        SavedSshIdentity,
    )>,
    pub picking_source: bool,
    pub kind: AuthType,
    pub default_key: bool,
    pub key_picker: Option<Task<()>>,
    pub name: String,
    pub key: String,
    pub certificate: String,
    pub managed: String,
    pub identity_agent: String,
    pub agent_available: Option<bool>,
    pub secret: Zeroizing<String>,
    pub empty_password: bool,
    pub forget: bool,
}

impl SshLoginDraft {
    pub fn new(original: Option<&SshLoginCredential>) -> Self {
        let auth = original.map(|entry| &entry.auth);
        let kind = auth.map(SavedAuth::auth_type).unwrap_or(AuthType::Password);
        let endpoint = original.and_then(|c| c.identity_agent.as_deref());
        let mut draft = Self {
            kind,
            identity_agent: endpoint.unwrap_or_default().into(),
            agent_available: None,
            default_key: false,
            key_picker: None,
            name: original.map(|entry| entry.name.clone()).unwrap_or_default(),
            key: auth
                .and_then(SavedAuth::key_path)
                .unwrap_or_default()
                .into(),
            certificate: auth
                .and_then(SavedAuth::cert_path)
                .unwrap_or_default()
                .into(),
            managed: auth
                .and_then(SavedAuth::managed_key_id)
                .unwrap_or_default()
                .into(),
            empty_password: auth.is_some_and(SavedAuth::uses_empty_password),
            original: original.cloned(),
            secret: Zeroizing::new(String::new()),
            forget: false,
            picking_source: false,
            promotion: None,
        };
        draft.refresh_agent_status();
        draft
    }

    pub fn kind(&mut self, kind: AuthType) {
        if self.kind != kind {
            self.kind = kind;
            self.refresh_agent_status();
            self.default_key = false;
            self.key_picker = None;
            self.secret = Zeroizing::new(String::new());
            self.empty_password = false;
            self.forget = false;
        }
    }

    pub(crate) fn clear_key_secret(&mut self) {
        self.secret = Default::default();
    }

    fn agent_endpoint(&self) -> Option<&str> {
        let value = self.identity_agent.trim();
        (self.kind == AuthType::Agent && !value.is_empty()).then_some(value)
    }

    pub(super) fn refresh_agent_status(&mut self) {
        self.agent_available = if self.kind == AuthType::Agent {
            oxideterm_ssh::ssh_agent_available(self.agent_endpoint())
        } else {
            None
        };
    }

    pub(crate) fn saved_secret_ref(&self) -> Option<&str> {
        let auth = &self.original.as_ref()?.auth;
        if self.default_key
            || auth.auth_type() != self.kind
            || auth.key_path().is_some_and(|key| key != self.key.trim())
            || auth
                .cert_path()
                .is_some_and(|cert| cert != self.certificate.trim())
            || auth.managed_key_id().is_some_and(|id| id != self.managed)
        {
            return None;
        }
        match auth {
            SavedAuth::Password { keychain_id, .. } => keychain_id.as_deref(),
            SavedAuth::Key {
                passphrase_keychain_id,
                ..
            }
            | SavedAuth::ManagedKey {
                passphrase_keychain_id,
                ..
            }
            | SavedAuth::Certificate {
                passphrase_keychain_id,
                ..
            } => passphrase_keychain_id.as_deref(),
            _ => None,
        }
    }

    fn save(&self, store: &mut ConnectionStore) -> bool {
        if let Some((kind, id, slot, identity)) = &self.promotion {
            return store
                .promote_ssh_login_credential(*kind, id, *slot, *identity, &self.name)
                .is_ok();
        }
        let key_path = if self.kind == AuthType::Key && self.default_key {
            let Ok(path) = oxideterm_connections::first_available_default_key_path() else {
                return false;
            };
            path
        } else {
            self.key.trim().to_owned()
        };
        let reference = (!self.forget)
            .then(|| self.saved_secret_ref())
            .flatten()
            .map(str::to_owned);
        // A failed save leaves the edit buffer intact for retry. Each write owns a zeroizing copy.
        let secret = (!self.secret.is_empty()).then(|| SecretString::from(self.secret.as_str()));
        let has_passphrase = reference.is_some() || secret.is_some();
        let auth = match self.kind {
            AuthType::Password => SavedAuth::Password {
                empty_password: self.empty_password,
                keychain_id: reference,
                plaintext_password: secret,
            },
            AuthType::Key => SavedAuth::Key {
                key_path,
                has_passphrase,
                passphrase_keychain_id: reference,
                plaintext_passphrase: secret,
            },
            AuthType::Certificate => SavedAuth::Certificate {
                key_path,
                cert_path: self.certificate.trim().into(),
                has_passphrase,
                passphrase_keychain_id: reference,
                plaintext_passphrase: secret,
            },
            AuthType::ManagedKey => SavedAuth::ManagedKey {
                key_id: self.managed.clone(),
                passphrase_keychain_id: reference,
                plaintext_passphrase: secret,
            },
            AuthType::Agent => SavedAuth::Agent,
            AuthType::KeyboardInteractive => SavedAuth::KeyboardInteractive,
            AuthType::Shared => return false,
        };
        store
            .save_ssh_login_credential(
                self.original.as_ref(),
                &self.name,
                auth,
                self.agent_endpoint().map(str::to_owned),
            )
            .is_ok()
    }
}

impl SettingsWorkspaceEntity {
    pub fn dismiss_ssh_login_editor(&mut self, cx: &mut Context<Self>) {
        let editing = self.ssh_login_draft.take().is_some();
        if self.ssh_login_error.take().is_some() || editing {
            if matches!(
                self.settings_focused_input,
                Some(
                    SettingsInput::LoginName
                        | SettingsInput::LoginKey
                        | SettingsInput::LoginCertificate
                        | SettingsInput::LoginAgentEndpoint
                        | SettingsInput::LoginSecret
                )
            ) {
                self.blur_settings_entity_input(cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn apply_ssh_login_request(
        &mut self,
        action: crate::credentials_page::SshLoginAction,
        store: &mut ConnectionStore,
        settings: &oxideterm_settings::SettingsStore,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::credentials_page::SshLoginAction::*;
        self.ssh_login_error = None;
        self.settings_focused_input = None;
        let mut changed = false;
        match action {
            Edit(id) => {
                let entry = id.as_deref().and_then(|id| store.ssh_login_credential(id));
                if id.is_none() || entry.is_some() {
                    self.ssh_login_draft = Some(SshLoginDraft::new(entry));
                }
            }
            PickSource => {
                let mut draft = SshLoginDraft::new(None);
                draft.picking_source = true;
                self.ssh_login_draft = Some(draft);
            }
            Promote(kind, id, slot, identity, name) => {
                let mut draft = SshLoginDraft::new(None);
                draft.name = name;
                draft.promotion = Some((kind, id, slot, identity));
                self.ssh_login_draft = Some(draft);
            }
            Cancel => self.ssh_login_draft = None,
            Save => {
                if let Some(d) = &self.ssh_login_draft {
                    if d.original
                        .as_ref()
                        .is_some_and(|old| store.ssh_login_credential(&old.id) != Some(old))
                    {
                        self.ssh_login_error = Some("settings_view.ssh_login.stale");
                    } else if d.save(store) {
                        self.ssh_login_draft = None;
                        changed = true;
                    } else {
                        self.ssh_login_error = Some("settings_view.ssh_login.save_failed");
                    }
                }
            }
            Delete(id, revision) => {
                let bound = settings.discovery_uses_login_credential(&id);
                if bound.is_err() {
                    self.ssh_login_error = Some("settings_view.ssh_login.delete_failed");
                } else if matches!(bound, Ok(true))
                    || !store.ssh_login_credential_usage(&id).is_empty()
                {
                    self.ssh_login_error = Some("settings_view.ssh_login.in_use");
                } else if store.delete_ssh_login_credential(&id, &revision).is_ok() {
                    if self
                        .ssh_login_draft
                        .as_ref()
                        .and_then(|d| d.original.as_ref())
                        .is_some_and(|entry| entry.id == id)
                    {
                        self.ssh_login_draft = None;
                    }
                    changed = true;
                } else {
                    self.ssh_login_error = Some("settings_view.ssh_login.delete_failed");
                }
            }
        }
        cx.notify();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials_page::SshLoginAction;

    #[test]
    fn ssh_login_form_rename_preserves_the_protected_reference_without_loading_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        std::fs::write(&path, r#"{"ssh_login_credentials":[{"id":"fleet","name":"Team","revision":"v1","auth":{"type":"password","keychain_id":"existing-item"}}]}"#).unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        let mut draft = SshLoginDraft::new(store.ssh_login_credential("fleet"));
        assert!(draft.secret.is_empty());
        draft.name = "Renamed".into();
        assert!(draft.save(&mut store));
        let reloaded = ConnectionStore::load_read_only(&path).unwrap();
        let saved = reloaded.ssh_login_credential("fleet").unwrap();
        assert_eq!((&*saved.name, &*saved.revision), ("Renamed", "v1"));
        assert!(
            matches!(&saved.auth, SavedAuth::Password { keychain_id: Some(id), .. } if id == "existing-item")
        );
    }

    #[gpui::test]
    fn ssh_login_form_failed_save_preserves_the_entered_password(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        let settings =
            oxideterm_settings::SettingsStore::load_from_path(dir.path().join("settings.json"))
                .unwrap();
        let entity = cx.new(SettingsWorkspaceEntity::new);
        entity.update(cx, |state, cx| {
            state.apply_ssh_login_request(SshLoginAction::Edit(None), &mut store, &settings, cx);
            let input = SettingsInput::LoginSecret;
            state.focus_settings_entity_input(input, cx);
            state.replace_settings_entity_input(input, None, "fixture-password", cx);
            state.apply_ssh_login_request(SshLoginAction::Save, &mut store, &settings, cx);
            assert_eq!(
                state.ssh_login_error,
                Some("settings_view.ssh_login.save_failed")
            );
            state.focus_settings_entity_input(SettingsInput::LoginName, cx);
            state.replace_settings_entity_input(SettingsInput::LoginName, None, "Team", cx);
            assert_eq!(
                state.settings_entity_input_value(input),
                Some("fixture-password")
            );
        });
    }

    #[gpui::test]
    fn ssh_login_form_edits_and_reloads_agent_endpoint(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        let settings =
            oxideterm_settings::SettingsStore::load_from_path(dir.path().join("settings.json"))
                .unwrap();
        #[cfg(unix)]
        let endpoint = dir.path().join("agent.sock").to_string_lossy().into_owned();
        #[cfg(unix)]
        let _socket = std::os::unix::net::UnixListener::bind(&endpoint).unwrap();
        #[cfg(not(unix))]
        let endpoint = String::from("$OLD_AGENT");
        let credential = store
            .save_ssh_login_credential(None, "Team agent", SavedAuth::Agent, Some(endpoint.clone()))
            .unwrap();
        let entity = cx.new(SettingsWorkspaceEntity::new);
        entity.update(cx, |state, cx| {
            let input = SettingsInput::LoginAgentEndpoint;
            state.apply_ssh_login_request(
                SshLoginAction::Edit(Some(credential.id.clone())),
                &mut store,
                &settings,
                cx,
            );
            assert_eq!(
                state.settings_entity_input_value(input),
                Some(endpoint.as_str())
            );
            #[cfg(unix)]
            assert_eq!(
                state.ssh_login_draft.as_ref().unwrap().agent_available,
                Some(true)
            );
            state.focus_settings_entity_input(input, cx);
            state.replace_settings_entity_input(
                input,
                Some(0..endpoint.encode_utf16().count()),
                "none",
                cx,
            );
            assert_eq!(
                state.ssh_login_draft.as_ref().unwrap().agent_available,
                Some(false)
            );
            state.apply_ssh_login_request(SshLoginAction::Save, &mut store, &settings, cx);
            state.apply_ssh_login_request(
                SshLoginAction::Edit(Some(credential.id.clone())),
                &mut store,
                &settings,
                cx,
            );
            assert_eq!(state.settings_entity_input_value(input), Some("none"));
            state
                .ssh_login_draft
                .as_mut()
                .unwrap()
                .kind(AuthType::KeyboardInteractive);
            state.apply_ssh_login_request(SshLoginAction::Save, &mut store, &settings, cx);
            state.apply_ssh_login_request(
                SshLoginAction::Delete(credential.id.clone(), credential.revision.clone()),
                &mut store,
                &settings,
                cx,
            );
            assert_eq!(
                state.ssh_login_error,
                Some("settings_view.ssh_login.delete_failed")
            );
        });
        let saved = store.ssh_login_credential(&credential.id).unwrap();
        assert_eq!(saved.auth, SavedAuth::KeyboardInteractive);
        assert_eq!(saved.identity_agent, None);
    }
}
