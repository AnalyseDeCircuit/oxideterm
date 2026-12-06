use super::*;
use oxideterm_portable_runtime::keystore::PortableKeystoreError;

pub(super) enum PasswordPreview {
    Hidden,
    Loading { id: uuid::Uuid, _task: Task<()> },
    Shown(SecretString),
}

impl SshLoginDraft {
    pub(in crate::entity) fn secret_value(&self) -> &str {
        match &self.password_preview {
            PasswordPreview::Shown(value) => value.expose_secret(),
            _ => self.secret.as_str(),
        }
    }

    pub(in crate::entity) fn edit_secret(&mut self) -> &mut String {
        // An edit takes ownership of the preview. A rename or a save without an
        // edit leaves the display buffer separate from the value sent to storage.
        if let PasswordPreview::Shown(value) =
            std::mem::replace(&mut self.password_preview, PasswordPreview::Hidden)
        {
            self.secret = value.into_zeroizing();
        }
        &mut self.secret
    }

    pub(crate) fn password_loading(&self) -> bool {
        matches!(self.password_preview, PasswordPreview::Loading { .. })
    }

    pub(crate) fn hide_password_preview(&mut self) {
        self.password_preview = PasswordPreview::Hidden;
        self.secret_visible = false;
    }

    pub(super) fn toggle_secret_visibility(
        &mut self,
        store: &ConnectionStore,
        cx: &mut Context<SettingsWorkspaceEntity>,
    ) {
        if self.secret_visible || self.password_loading() {
            self.hide_password_preview();
        } else if !self.empty_password
            && self.kind == AuthType::Password
            && self.secret.is_empty()
            && !self.forget
            && self.saved_secret_ref().is_some()
            && let Some(original) = &self.original
        {
            let path = store.path().to_owned();
            let id = original.id.clone();
            let revision = original.revision.clone();
            let load = cx.background_executor().spawn(async move {
                let store = ConnectionStore::load_read_only(path)
                    .map_err(|_| "sessionManager.edit_properties.password_load_failed")?;
                let item = store
                    .ssh_login_credential(&id)
                    .filter(|item| item.revision == revision)
                    .ok_or("settings_view.ssh_login.stale")?;
                store
                    .get_saved_auth_password_optional(&item.auth)
                    .map_err(
                        |error| match error.downcast_ref::<PortableKeystoreError>() {
                            Some(PortableKeystoreError::Locked) => {
                                "sessionManager.edit_properties.password_store_locked"
                            }
                            Some(
                                PortableKeystoreError::Missing | PortableKeystoreError::NotFound(_),
                            ) => "sessionManager.edit_properties.password_not_found",
                            _ => "sessionManager.edit_properties.password_load_failed",
                        },
                    )?
                    .ok_or("sessionManager.edit_properties.password_not_found")
            });
            self.start_password_preview(load, cx);
        } else if !self.empty_password {
            self.secret_visible = true;
        }
    }

    pub(super) fn start_password_preview(
        &mut self,
        load: impl Future<Output = Result<SecretString, &'static str>> + 'static,
        cx: &mut Context<SettingsWorkspaceEntity>,
    ) {
        let id = uuid::Uuid::new_v4();
        // Replacing or editing the draft drops its waiter. Late protected-store reads
        // own a zeroizing result and can never populate a different or modified draft.
        let task = cx.spawn(async move |owner, cx| {
            let result = load.await;
            let _ = owner.update(cx, |state, cx| {
                let Some(draft) = state.ssh_login_draft.as_mut() else {return;};
                if !matches!(draft.password_preview, PasswordPreview::Loading { id: pending, .. } if pending == id) {
                    return;
                }
                match result {
                    Ok(value) => {
                        draft.secret_visible = true;
                        draft.password_preview = PasswordPreview::Shown(value);
                    }
                    Err(key) => {
                        draft.password_preview = PasswordPreview::Hidden;
                        state.ssh_login_error = Some(key);
                    }
                }
                cx.notify();
            });
        });
        self.password_preview = PasswordPreview::Loading { id, _task: task };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn ssh_login_form_preview_preserves_the_saved_reference_and_late_reads_respect_edits(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        std::fs::write(&path, r#"{"ssh_login_credentials":[{"id":"fleet","name":"Team","revision":"v1","auth":{"type":"password","keychain_id":"existing-item"}}]}"#).unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        let entity = cx.new(SettingsWorkspaceEntity::new);
        let input = SettingsInput::LoginSecret;
        entity.update(cx, |state, cx| {
            let mut draft = SshLoginDraft::new(store.ssh_login_credential("fleet"));
            draft.start_password_preview(async { Ok(SecretString::from("fixture-password")) }, cx);
            state.ssh_login_draft = Some(draft);
        });
        cx.run_until_parked();
        entity.update(cx, |state, cx| {
            assert_eq!(
                state.settings_entity_input_value(input),
                Some("fixture-password")
            );
            let draft = state.ssh_login_draft.as_mut().unwrap();
            draft.name = "Renamed".into();
            assert!(draft.save(&mut store));
            draft.toggle_secret_visibility(&store, cx);
            assert_eq!(state.settings_entity_input_value(input), Some(""));
        });
        let reloaded = ConnectionStore::load_read_only(&path).unwrap();
        let saved = reloaded.ssh_login_credential("fleet").unwrap();
        assert_eq!((&*saved.name, &*saved.revision), ("Renamed", "v1"));
        assert!(
            matches!(&saved.auth, SavedAuth::Password { keychain_id: Some(id), .. } if id == "existing-item")
        );
        let (tx, rx) = tokio::sync::oneshot::channel();
        entity.update(cx, |state, cx| {
            state
                .ssh_login_draft
                .as_mut()
                .unwrap()
                .start_password_preview(async { rx.await.unwrap() }, cx);
        });
        cx.run_until_parked();
        entity.update(cx, |state, cx| {
            state.focus_settings_entity_input(input, cx);
            state.replace_settings_entity_input(input, None, "replacement", cx);
        });
        let _ = tx.send(Ok(SecretString::from("stale-password")));
        cx.run_until_parked();
        entity.read_with(cx, |state, _| {
            assert_eq!(
                state.settings_entity_input_value(input),
                Some("replacement")
            );
        });
    }
}
