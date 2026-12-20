use crate::{SettingsInput, credentials_page::SshLoginAction, entity::SettingsWorkspaceEntity};
use gpui::AppContext;
use oxideterm_connections::{ConnectionStore, SavedAuth};

#[gpui::test]
fn ssh_login_form_replacing_certificate_paths_discards_the_previous_passphrase(
    cx: &mut gpui::TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
    let settings =
        oxideterm_settings::SettingsStore::load_from_path(dir.path().join("settings.json"))
            .unwrap();
    let certificate = |key: &str, cert: &str| SavedAuth::Certificate {
        key_path: key.into(),
        cert_path: cert.into(),
        has_passphrase: false,
        passphrase_keychain_id: None,
        plaintext_passphrase: None,
    };
    let entry = store
        .save_ssh_login_credential(
            None,
            "Deployment",
            certificate("旧🔑.key", "old.cert"),
            None,
        )
        .unwrap();
    let entity = cx.new(SettingsWorkspaceEntity::new);
    entity.update(cx, |state, cx| {
        state.apply_ssh_login_request(
            SshLoginAction::Edit(Some(entry.id.clone())),
            &mut store,
            &settings,
            cx,
        );
        for (input, old, new) in [
            (SettingsInput::LoginKey, "旧🔑.key", "new.key"),
            (SettingsInput::LoginCertificate, "old.cert", "new.cert"),
        ] {
            state.focus_settings_entity_input(SettingsInput::LoginSecret, cx);
            state.replace_settings_entity_input(
                SettingsInput::LoginSecret,
                None,
                "fixture-passphrase",
                cx,
            );
            state.focus_settings_entity_input(input, cx);
            let range = 0..old.encode_utf16().count();
            state.replace_settings_entity_input(input, Some(range.clone()), old, cx);
            assert_eq!(
                state.settings_entity_input_value(SettingsInput::LoginSecret),
                Some("fixture-passphrase"),
                "{input:?}"
            );
            state.replace_settings_entity_input(input, Some(range), new, cx);
            assert_eq!(
                state.settings_entity_input_value(SettingsInput::LoginSecret),
                Some(""),
                "{input:?}"
            );
        }
        state.apply_ssh_login_request(SshLoginAction::Save, &mut store, &settings, cx);
    });
    assert_eq!(
        store.ssh_login_credential(&entry.id).unwrap().auth,
        certificate("new.key", "new.cert")
    );
}
