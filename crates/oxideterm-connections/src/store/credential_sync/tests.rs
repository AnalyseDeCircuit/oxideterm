use super::*;

#[test]
fn oxide_round_trip_restores_et_credentials_to_their_distinct_slots() {
    use crate::oxide_file::{
        ImportConflictStrategy, OxideExportOptions, OxideImportOptions,
        apply_oxide_import_with_options, export_connections_to_oxide, preview_oxide_import,
    };
    let mut source = store();
    let mut profile = SavedEtProfile::new(
        "Shell",
        "shell.test",
        222,
        "ops",
        password_auth(&source, "et-primary-fixture"),
    );
    profile.et_port = 2500;
    profile.proxy_chain.push(SavedProxyHop {
        saved_connection_id: None,
        totp_credential_id: None,
        host: "proxy.test".into(),
        port: 22,
        username: "proxy-user".into(),
        auth: password_auth(&source, "et-proxy-fixture"),
        agent_forwarding: false,
        identity_agent: None,
        agent_forwarding_socket: None,
        legacy_ssh_compatibility: false,
        ssh_algorithms: Default::default(),
    });
    profile.jumphost = Some(SavedEtJumphost {
        host: "jump.test".into(),
        ssh_port: 2201,
        et_port: 2501,
        username: "jump-user".into(),
        auth: password_auth(&source, "et-jump-fixture"),
        server_executable: "etterminal".into(),
        server_fifo: Some("/run/et.fifo".into()),
    });
    let id = profile.id.clone();
    source.data.et_profiles.push(profile);
    source.save().unwrap();

    let bytes = export_connections_to_oxide(
        &source,
        std::slice::from_ref(&id),
        "archive-passphrase",
        OxideExportOptions {
            include_passwords: true,
            ..Default::default()
        },
    )
    .unwrap();
    let mut target = store();
    let preview = preview_oxide_import(
        &target,
        &bytes,
        "archive-passphrase",
        ImportConflictStrategy::Merge,
    )
    .unwrap();
    assert_eq!(preview.et_profiles_count, 1);
    let result = apply_oxide_import_with_options(
        &mut target,
        &bytes,
        "archive-passphrase",
        OxideImportOptions {
            import_portable_secrets: true,
            ..Default::default()
        },
    )
    .unwrap();
    let profile = target.get_et_profile(&id).unwrap();
    assert_eq!(profile.et_port, 2500);
    let jump = profile.jumphost.as_ref().unwrap();
    assert_eq!(
        (jump.host.as_str(), jump.ssh_port, jump.et_port),
        ("jump.test", 2201, 2501)
    );
    assert_ne!(
        collect_et_keychain_ids(profile),
        collect_et_keychain_ids(source.get_et_profile(&id).unwrap())
    );
    assert_eq!(result.restored_profile_credentials, 3);
    let secrets = target.load_et_profile_runtime_secrets(&id).unwrap();
    let debug = format!("{secrets:?}");
    let persisted = fs::read_to_string(target.path()).unwrap();
    for (secret, expected) in [
        (secrets.auth.as_ref(), "et-primary-fixture"),
        (secrets.proxy_chain[0].as_ref(), "et-proxy-fixture"),
        (secrets.jumphost_auth.as_ref(), "et-jump-fixture"),
    ] {
        assert_eq!(secret.unwrap().expose_secret(), expected);
        assert!(!debug.contains(expected));
        assert!(!persisted.contains(expected));
    }
    for path in [source.path(), target.path()] {
        fs::remove_file(path).unwrap();
    }
}

fn store() -> ConnectionStore {
    ConnectionStore::load(
        std::env::temp_dir().join(format!("credential-sync-{}.json", Uuid::new_v4())),
    )
    .unwrap()
}

#[test]
fn ftp_credentials_follow_selection_and_endpoint_identity() {
    let mut source = store();
    let profile = source
        .upsert_ftp_profile(SaveFtpProfileRequest {
            profile: FtpProfile::new(
                "Files".into(),
                "files.test".into(),
                "backup".into(),
                FtpSecurity::ExplicitTls,
            ),
            password: Some(SecretString::from("ftp-sync-secret")),
            clear_password: false,
        })
        .unwrap();
    let selection = CredentialSyncSelection {
        ftp_ids: BTreeSet::from([profile.id.clone()]),
        ..Default::default()
    };
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    let metadata = source.export_ftp_profiles_snapshot().unwrap();
    let mut target = store();
    target
        .apply_ftp_profiles_snapshot(metadata.clone())
        .unwrap();
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &CredentialSyncSelection::default(), &mut None)
        .unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    assert!(target.get_ftp_password(&profile.id).unwrap().is_none());
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    assert_eq!(
        target.get_ftp_password(&profile.id).unwrap().unwrap(),
        "ftp-sync-secret"
    );
    let mut altered = store();
    altered.apply_ftp_profiles_snapshot(metadata).unwrap();
    altered.data.ftp_profiles[0].security = FtpSecurity::Plain;
    let mut prepared = altered
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    altered.commit_profile_credentials(&mut prepared).unwrap();
    assert!(altered.get_ftp_password(&profile.id).unwrap().is_none());
}

#[test]
fn telnet_proxy_preserves_legacy_direct_routes_and_restores_selected_credentials() {
    let mut legacy = serde_json::to_value(TelnetProfile::new("router", "router.test", 23)).unwrap();
    legacy.as_object_mut().unwrap().remove("upstream_proxy");
    let restored: TelnetProfile = serde_json::from_value(legacy).unwrap();
    assert_eq!(restored.upstream_proxy, SavedUpstreamProxyPolicy::Direct);

    let mut source = store();
    let mut request = SaveTelnetProfileRequest {
        pre_connect_command: None,
        name: "router".into(),
        host: "router.test".into(),
        port: 23,
        upstream_proxy: Some(SavedUpstreamProxyPolicy::Custom {
            proxy: SavedUpstreamProxyConfig {
                protocol: SavedUpstreamProxyProtocol::Socks5,
                host: "proxy.test".into(),
                port: 1080,
                remote_dns: true,
                no_proxy: "*.internal".into(),
                auth: SavedUpstreamProxyAuth::Password {
                    username: "proxy-user".into(),
                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("telnet-proxy-secret")),
                },
            },
        }),
        ..Default::default()
    };
    let saved = source.upsert_telnet_profile(request.clone()).unwrap();
    let SavedUpstreamProxyPolicy::Custom { proxy } = &saved.upstream_proxy else {
        panic!("proxy missing")
    };
    assert_eq!(
        source
            .get_saved_upstream_proxy_password(&proxy.auth)
            .unwrap(),
        "telnet-proxy-secret"
    );
    assert!(
        !fs::read_to_string(source.path())
            .unwrap()
            .contains("telnet-proxy-secret")
    );
    request.id = Some(saved.id.clone());
    request.upstream_proxy = None;
    assert_eq!(
        source
            .upsert_telnet_profile(request)
            .unwrap()
            .upstream_proxy,
        saved.upstream_proxy
    );

    let selection = CredentialSyncSelection {
        telnet_ids: BTreeSet::from([saved.id.clone()]),
        ..Default::default()
    };
    let snapshot = source.export_telnet_profiles_snapshot().unwrap();
    let json = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(
        json["records"][0]["upstream_proxy"]["proxy"]["auth"],
        serde_json::json!({"type":"password", "username":"proxy-user"})
    );
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    let mut target = store();
    target
        .apply_telnet_profiles_snapshot(snapshot.clone())
        .unwrap();
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    // Metadata-only updates must retain this device's restored credential reference.
    target.apply_telnet_profiles_snapshot(snapshot).unwrap();
    let SavedUpstreamProxyPolicy::Custom { proxy } = &target.telnet_profiles()[0].upstream_proxy
    else {
        panic!("restored proxy missing")
    };
    assert_eq!(
        (&proxy.host, proxy.port, proxy.remote_dns, &proxy.no_proxy),
        (
            &"proxy.test".to_string(),
            1080,
            true,
            &"*.internal".to_string()
        )
    );
    assert_eq!(
        target
            .get_saved_upstream_proxy_password(&proxy.auth)
            .unwrap(),
        "telnet-proxy-secret"
    );
    let auth = proxy.auth.clone();
    target.delete_telnet_profile(&saved.id).unwrap();
    assert!(target.get_saved_upstream_proxy_password(&auth).is_err());
}

fn password_auth(store: &ConnectionStore, value: &str) -> SavedAuth {
    let reference = Uuid::new_v4().to_string();
    store
        .keychain
        .store(&reference, &SecretString::from(value))
        .unwrap();
    SavedAuth::Password {
        empty_password: false,

        keychain_id: Some(reference),
        plaintext_password: None,
    }
}

fn proxy(store: &ConnectionStore, value: &str) -> SavedUpstreamProxyConfig {
    let SavedAuth::Password { keychain_id, .. } = password_auth(store, value) else {
        unreachable!()
    };
    SavedUpstreamProxyConfig {
        protocol: SavedUpstreamProxyProtocol::Socks5,
        host: "proxy.test".into(),
        port: 1080,
        auth: SavedUpstreamProxyAuth::Password {
            username: "proxy-user".into(),
            keychain_id,
            plaintext_password: None,
        },
        remote_dns: true,
        no_proxy: String::new(),
    }
}

fn fixture(store: &mut ConnectionStore) -> CredentialSyncSelection {
    let mut sftp = StandaloneSftpProfile::new(
        "files",
        "files.test",
        22,
        "file-user",
        password_auth(store, "sftp-secret"),
    );
    sftp.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
        proxy: proxy(store, "sftp-proxy-secret"),
    };
    sftp.transfer_mode = StandaloneSftpTransferMode::RemoteRemote;
    sftp.secondary_endpoint = Some(StandaloneSftpEndpoint::new(
        "backup.test",
        22,
        "backup-user",
        password_auth(store, "secondary-secret"),
    ));
    let mosh = MoshProfile::new(
        "shell",
        "shell.test",
        22,
        "shell-user",
        password_auth(store, "mosh-secret"),
    );
    let rdp = store
        .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            pre_connect_command: None,
            name: "desktop".into(),
            protocol: RemoteDesktopProtocol::Rdp,
            host: "desktop.test".into(),
            port: 3389,
            username: Some("desktop-user".into()),
            credential: Some(SecretString::from("rdp-secret")),
            ..Default::default()
        })
        .unwrap();
    let vnc = store
        .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            pre_connect_command: None,
            name: "screen".into(),
            protocol: RemoteDesktopProtocol::Vnc,
            host: "screen.test".into(),
            port: 5900,
            credential: Some(SecretString::from("vnc-secret")),
            ..Default::default()
        })
        .unwrap();
    let selection = CredentialSyncSelection {
        sftp_ids: BTreeSet::from([sftp.id.clone()]),
        mosh_ids: BTreeSet::from([mosh.id.clone()]),
        remote_desktop_ids: BTreeSet::from([rdp.id, vnc.id]),
        ..Default::default()
    };
    store.data.standalone_sftp_profiles.push(sftp);
    store.data.mosh_profiles.push(mosh);
    store.save().unwrap();
    selection
}

fn copy_metadata(source: &ConnectionStore, target: &mut ConnectionStore) {
    target
        .apply_standalone_sftp_profiles_snapshot(
            source.export_standalone_sftp_profiles_snapshot().unwrap(),
        )
        .unwrap();
    target
        .apply_mosh_profiles_snapshot(source.export_mosh_profiles_snapshot().unwrap())
        .unwrap();
    target
        .apply_remote_desktop_profiles_snapshot(
            source.export_remote_desktop_profiles_snapshot().unwrap(),
        )
        .unwrap();
}

#[test]
fn profile_credentials_round_trip_without_device_references_in_metadata() {
    let mut source = store();
    let selection = fixture(&mut source);
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    assert_eq!(secrets.len(), 6);
    assert!(!format!("{secrets:?}").contains("rdp-secret"));
    let mut target = store();
    copy_metadata(&source, &mut target);
    assert!(
        target
            .export_profile_credentials(&selection, None)
            .unwrap()
            .is_empty()
    );
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    assert_eq!(prepared.summary.restored, 6);
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    let restored = target.export_profile_credentials(&selection, None).unwrap();
    for before in &secrets {
        let after = restored
            .iter()
            .find(|secret| secret.id == before.id)
            .unwrap();
        assert_eq!(after.secret, before.secret);
    }
    let mut restored_values = restored
        .iter()
        .map(|secret| secret.secret.as_str())
        .collect::<Vec<_>>();
    restored_values.sort_unstable();
    assert_eq!(
        restored_values,
        [
            "mosh-secret",
            "rdp-secret",
            "secondary-secret",
            "sftp-proxy-secret",
            "sftp-secret",
            "vnc-secret",
        ]
    );
    let saved = fs::read_to_string(target.path()).unwrap();
    assert!(!saved.contains("rdp-secret"));
    assert_ne!(
        source.data.remote_desktop_profiles[0].credential_ref,
        target.data.remote_desktop_profiles[0].credential_ref
    );
}

#[test]
fn selected_owners_and_target_identity_bound_credential_restore() {
    let mut source = store();
    let selection = fixture(&mut source);
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    let mut target = store();
    copy_metadata(&source, &mut target);
    target.data.remote_desktop_profiles[0].host = "different.test".into();
    let only_desktops = CredentialSyncSelection {
        remote_desktop_ids: selection.remote_desktop_ids.clone(),
        ..Default::default()
    };
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &only_desktops, &mut None)
        .unwrap();
    assert_eq!(prepared.summary.restored, 1);
    assert_eq!(prepared.summary.skipped, 5);
    assert!(
        target.data.remote_desktop_profiles[0]
            .credential_ref
            .is_none()
    );
    assert!(
        target
            .export_profile_credentials(
                &CredentialSyncSelection {
                    sftp_ids: selection.sftp_ids,
                    ..Default::default()
                },
                None
            )
            .unwrap()
            .is_empty()
    );
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
}

#[test]
fn absent_password_preserves_local_value_but_explicit_clear_propagates() {
    let mut source = store();
    let profile = source
        .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            pre_connect_command: None,
            name: "desktop".into(),
            protocol: RemoteDesktopProtocol::Rdp,
            host: "desktop.test".into(),
            port: 3389,
            username: Some("desktop-user".into()),
            credential: Some(SecretString::from("rdp-secret")),
            ..Default::default()
        })
        .unwrap();
    let selection = CredentialSyncSelection {
        remote_desktop_ids: BTreeSet::from([profile.id.clone()]),
        ..Default::default()
    };
    let mut target = store();
    target
        .apply_remote_desktop_profiles_snapshot(
            source.export_remote_desktop_profiles_snapshot().unwrap(),
        )
        .unwrap();
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    let id = profile.id;
    let revision = source.profile_credentials_revision().unwrap();
    source.delete_remote_desktop_credential(&id).unwrap();
    assert_ne!(source.profile_credentials_revision().unwrap(), revision);
    target
        .apply_remote_desktop_profiles_snapshot(
            source.export_remote_desktop_profiles_snapshot().unwrap(),
        )
        .unwrap();
    assert_eq!(
        target.get_remote_desktop_credential(&id).unwrap().unwrap(),
        "rdp-secret"
    );
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    assert!(
        secrets
            .iter()
            .any(|secret| secret.kind == CLEARED_PROFILE_CREDENTIAL_KIND)
    );
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    assert_eq!(prepared.summary.cleared, 1);
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    assert!(target.get_remote_desktop_credential(&id).unwrap().is_none());
}

#[test]
fn credential_only_updates_change_revision_and_failed_prepare_keeps_old_password() {
    let mut source = store();
    let selection = fixture(&mut source);
    let id = source.data.remote_desktop_profiles[0].id.clone();
    let before = source.profile_credentials_revision().unwrap();
    source
        .save_remote_desktop_credential(&id, &SecretString::from("updated-secret"))
        .unwrap();
    assert_ne!(source.profile_credentials_revision().unwrap(), before);
    let mut secrets = source.export_profile_credentials(&selection, None).unwrap();
    let mut target = store();
    copy_metadata(&source, &mut target);
    target.keychain =
        ConnectionKeychain::with_max_secret_bytes_for_tests("credential-sync-failure", 32);
    target
        .save_remote_desktop_credential(&id, &SecretString::from("existing-secret"))
        .unwrap();
    let old_data = fs::read(target.path()).unwrap();
    secrets.last_mut().unwrap().secret = zeroize::Zeroizing::new("x".repeat(64));
    assert!(
        target
            .prepare_profile_credentials(&secrets, &selection, &mut None)
            .is_err()
    );
    assert_eq!(fs::read(target.path()).unwrap(), old_data);
    assert_eq!(
        target.get_remote_desktop_credential(&id).unwrap().unwrap(),
        "existing-secret"
    );
}

#[test]
fn global_proxy_restore_uses_new_local_slot_and_clear_is_explicit() {
    let mut source = store();
    let reference = source
        .save_global_upstream_proxy_password(&SecretString::from("global-secret"))
        .unwrap();
    let mut source_proxy = SavedUpstreamProxyConfig {
        protocol: SavedUpstreamProxyProtocol::Socks5,
        host: "proxy.test".into(),
        port: 1080,
        auth: SavedUpstreamProxyAuth::Password {
            username: "proxy-user".into(),
            keychain_id: Some(reference),
            plaintext_password: None,
        },
        remote_dns: true,
        no_proxy: String::new(),
    };
    let selection = CredentialSyncSelection {
        global_proxy: true,
        ..Default::default()
    };
    let secrets = source
        .export_profile_credentials(&selection, Some(&source_proxy))
        .unwrap();
    let mut target = store();
    let mut target_proxy = source_proxy.clone();
    if let SavedUpstreamProxyAuth::Password { keychain_id, .. } = &mut target_proxy.auth {
        *keychain_id = None;
    }
    let mut target_proxy = Some(target_proxy);
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut target_proxy)
        .unwrap();
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    let SavedUpstreamProxyAuth::Password {
        keychain_id: Some(reference),
        ..
    } = &target_proxy.as_ref().unwrap().auth
    else {
        panic!("restored proxy reference");
    };
    assert_ne!(reference, GLOBAL_UPSTREAM_PROXY_PASSWORD_KEYCHAIN_ID);
    assert_eq!(
        target
            .get_global_upstream_proxy_password(reference)
            .unwrap(),
        "global-secret"
    );
    let revision = source.profile_credentials_revision().unwrap();
    source.delete_global_upstream_proxy_password().unwrap();
    if let SavedUpstreamProxyAuth::Password { keychain_id, .. } = &mut source_proxy.auth {
        *keychain_id = None;
    }
    assert_ne!(source.profile_credentials_revision().unwrap(), revision);
    let cleared = source
        .export_profile_credentials(&selection, Some(&source_proxy))
        .unwrap();
    assert_eq!(cleared[0].kind, CLEARED_PROFILE_CREDENTIAL_KIND);
    let mut prepared = target
        .prepare_profile_credentials(&cleared, &selection, &mut target_proxy)
        .unwrap();
    assert_eq!(prepared.summary.cleared, 1);
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
}

#[test]
fn sftp_key_passphrase_and_mosh_hop_password_survive_encrypted_archive() {
    use crate::oxide_file::{
        OxideExportOptions, OxideFile, decrypt_oxide_file, export_connections_to_oxide,
    };
    let mut source = store();
    let selection = fixture(&mut source);
    let auth = password_auth(&source, "key-passphrase");
    let SavedAuth::Password { keychain_id, .. } = auth else {
        unreachable!()
    };
    source.data.standalone_sftp_profiles[0].auth = SavedAuth::Key {
        key_path: "~/.ssh/private-test".into(),
        has_passphrase: true,
        passphrase_keychain_id: keychain_id,
        plaintext_passphrase: None,
    };
    let hop_auth = password_auth(&source, "jump-secret");
    source.data.mosh_profiles[0]
        .proxy_chain
        .push(SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.test".into(),
            port: 22,
            username: "jump-user".into(),
            auth: hop_auth,
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: Default::default(),
        });
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    let bytes = export_connections_to_oxide(
        &source,
        &[],
        "test-sync-passphrase",
        OxideExportOptions {
            portable_secrets: secrets,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !bytes
            .windows(b"jump-secret".len())
            .any(|window| window == b"jump-secret")
    );
    assert!(
        decrypt_oxide_file(
            &OxideFile::from_bytes(&bytes).unwrap(),
            "wrong-sync-password"
        )
        .is_err()
    );
    let preview = crate::oxide_file::preview_oxide_import(
        &source,
        &bytes,
        "test-sync-passphrase",
        crate::oxide_file::ImportConflictStrategy::Merge,
    )
    .unwrap();
    assert_eq!(preview.profile_credentials.len(), 7);
    let preview_json = serde_json::to_string(&preview).unwrap();
    assert!(!preview_json.contains("jump-secret"));
    assert!(!preview_json.contains("key-passphrase"));
    let payload = decrypt_oxide_file(
        &OxideFile::from_bytes(&bytes).unwrap(),
        "test-sync-passphrase",
    )
    .unwrap();
    let mut target = store();
    copy_metadata(&source, &mut target);
    let mut prepared = target
        .prepare_profile_credentials(&payload.portable_secrets, &selection, &mut None)
        .unwrap();
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    assert_eq!(
        target
            .get_saved_auth_passphrase(&target.data.standalone_sftp_profiles[0].auth)
            .unwrap()
            .unwrap(),
        "key-passphrase"
    );
    assert_eq!(
        target
            .get_saved_auth_password(&target.data.mosh_profiles[0].proxy_chain[0].auth)
            .unwrap(),
        "jump-secret"
    );
}

#[test]
fn failed_metadata_commit_rolls_back_staged_slots_and_keeps_original_password() {
    let mut source = store();
    let selection = fixture(&mut source);
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    let mut target = store();
    copy_metadata(&source, &mut target);
    let id = target.data.remote_desktop_profiles[0].id.clone();
    target
        .save_remote_desktop_credential(&id, &SecretString::from("original-secret"))
        .unwrap();
    let original_file = fs::read(target.path()).unwrap();
    let checkpoint = target.create_checkpoint().unwrap();
    let prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    let staged_references = target
        .credential_bindings(None)
        .iter()
        .filter_map(|binding| binding.reference.map(str::to_string))
        .collect::<Vec<_>>();
    inject_atomic_replace_failure();
    assert!(target.save().is_err());
    target.restore_checkpoint(&checkpoint).unwrap();
    target.rollback_profile_credentials(prepared).unwrap();
    assert_eq!(fs::read(target.path()).unwrap(), original_file);
    assert_eq!(
        target.get_remote_desktop_credential(&id).unwrap().unwrap(),
        "original-secret"
    );
    assert!(
        staged_references.iter().all(|reference| target
            .keychain
            .get_optional(reference)
            .unwrap()
            .is_none())
    );
}

#[test]
fn http_proxy_password_and_explicit_forget_are_exported_for_selected_ssh_owner() {
    let mut source = store();
    let mut connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"ssh-proxy", "name":"ssh", "host":"ssh.test", "username":"ssh-user", "auth":{"type":"agent"}, "created_at":Utc::now()
    })).unwrap();
    let mut config = proxy(&source, "http-secret");
    config.protocol = SavedUpstreamProxyProtocol::HttpConnect;
    connection.upstream_proxy = SavedUpstreamProxyPolicy::Custom { proxy: config };
    source.data.connections.push(connection);
    source.save().unwrap();
    let selection = CredentialSyncSelection {
        connection_ids: BTreeSet::from(["ssh-proxy".into()]),
        ..Default::default()
    };
    assert_eq!(
        source.export_profile_credentials(&selection, None).unwrap()[0]
            .secret
            .as_str(),
        "http-secret"
    );
    let revision = source.profile_credentials_revision().unwrap();
    source
        .forget_connection_credential("ssh-proxy", ConnectionCredentialSlot::UpstreamProxy)
        .unwrap();
    assert_ne!(source.profile_credentials_revision().unwrap(), revision);
    assert_eq!(
        source.export_profile_credentials(&selection, None).unwrap()[0].kind,
        CLEARED_PROFILE_CREDENTIAL_KIND
    );
    assert!(
        source
            .export_profile_credentials(&CredentialSyncSelection::default(), None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn rdp_proxy_save_edit_and_cloud_credentials_round_trip() {
    let legacy =
        RemoteDesktopProfile::new("desktop", RemoteDesktopProtocol::Rdp, "desktop.test", 3389);
    let mut metadata = serde_json::to_value(legacy).unwrap();
    metadata.as_object_mut().unwrap().remove("upstreamProxy");
    let restored: RemoteDesktopProfile = serde_json::from_value(metadata).unwrap();
    assert_eq!(restored.upstream_proxy, SavedUpstreamProxyPolicy::Direct);
    let mut source = store();
    let policy = SavedUpstreamProxyPolicy::Custom {
        proxy: SavedUpstreamProxyConfig {
            protocol: SavedUpstreamProxyProtocol::Socks5,
            host: "rdp-proxy.test".into(),
            port: 1080,
            auth: SavedUpstreamProxyAuth::Password {
                username: "proxy-user".into(),
                keychain_id: None,
                plaintext_password: Some(SecretString::from("rdp-proxy-secret")),
            },
            remote_dns: true,
            no_proxy: "*.internal".into(),
        },
    };
    let mut request = SaveRemoteDesktopProfileRequest {
        pre_connect_command: None,
        name: "desktop".into(),
        protocol: RemoteDesktopProtocol::Rdp,
        host: "desktop.test".into(),
        port: 3389,
        upstream_proxy: Some(policy),
        ..Default::default()
    };
    let saved = source
        .upsert_remote_desktop_profile(request.clone())
        .unwrap();
    let SavedUpstreamProxyPolicy::Custom { proxy } = &saved.upstream_proxy else {
        panic!("saved proxy")
    };
    assert_eq!(
        source
            .get_saved_upstream_proxy_password(&proxy.auth)
            .unwrap(),
        "rdp-proxy-secret"
    );
    assert!(
        !fs::read_to_string(source.path())
            .unwrap()
            .contains("rdp-proxy-secret")
    );
    request.id = Some(saved.id.clone());
    request.upstream_proxy = None;
    request.name = "renamed".into();
    let edited = source
        .upsert_remote_desktop_profile(request.clone())
        .unwrap();
    assert_eq!(edited.upstream_proxy, saved.upstream_proxy);
    let selection = CredentialSyncSelection {
        remote_desktop_ids: BTreeSet::from([saved.id.clone()]),
        ..Default::default()
    };
    let metadata = source.export_remote_desktop_profiles_snapshot().unwrap();
    let metadata_json = serde_json::to_string(&metadata).unwrap();
    let SavedUpstreamProxyAuth::Password {
        keychain_id: Some(reference),
        ..
    } = &proxy.auth
    else {
        panic!("protected reference")
    };
    assert!(!metadata_json.contains(reference));
    assert!(!metadata_json.contains("rdp-proxy-secret"));
    let secrets = source.export_profile_credentials(&selection, None).unwrap();
    assert_eq!(secrets.len(), 1);
    let mut target = store();
    target
        .apply_remote_desktop_profiles_snapshot(metadata)
        .unwrap();
    assert!(
        target
            .export_profile_credentials(&selection, None)
            .unwrap()
            .is_empty()
    );
    let mut prepared = target
        .prepare_profile_credentials(&secrets, &selection, &mut None)
        .unwrap();
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    copy_metadata(&source, &mut target);
    let restored = target.get_remote_desktop_profile(&saved.id).unwrap();
    let SavedUpstreamProxyPolicy::Custom {
        proxy: restored_proxy,
    } = &restored.upstream_proxy
    else {
        panic!("restored proxy")
    };
    assert_eq!(restored_proxy.host, proxy.host);
    assert_eq!(restored_proxy.no_proxy, proxy.no_proxy);
    assert_ne!(restored_proxy.auth, proxy.auth);
    assert_eq!(
        target
            .get_saved_upstream_proxy_password(&restored_proxy.auth)
            .unwrap(),
        "rdp-proxy-secret"
    );
    request.upstream_proxy = Some(SavedUpstreamProxyPolicy::Custom {
        proxy: SavedUpstreamProxyConfig {
            auth: SavedUpstreamProxyAuth::Password {
                username: "proxy-user".into(),
                keychain_id: None,
                plaintext_password: None,
            },
            ..proxy.clone()
        },
    });
    source.upsert_remote_desktop_profile(request).unwrap();
    assert!(
        source
            .get_saved_upstream_proxy_password(&proxy.auth)
            .is_err()
    );
    copy_metadata(&source, &mut target);
    let cleared = source.export_profile_credentials(&selection, None).unwrap();
    assert_eq!(cleared[0].kind, CLEARED_PROFILE_CREDENTIAL_KIND);
    let mut prepared = target
        .prepare_profile_credentials(&cleared, &selection, &mut None)
        .unwrap();
    target.save().unwrap();
    target.commit_profile_credentials(&mut prepared).unwrap();
    assert_eq!(prepared.summary.cleared, 1);
    let SavedUpstreamProxyPolicy::Custom { proxy } = &target
        .get_remote_desktop_profile(&saved.id)
        .unwrap()
        .upstream_proxy
    else {
        panic!("proxy metadata")
    };
    assert!(
        target
            .get_saved_upstream_proxy_password(&proxy.auth)
            .is_err()
    );
}

#[test]
fn shared_login_sync_waits_for_matching_password_or_passphrase_before_retiring_local_material() {
    for use_key in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut source = ConnectionStore::load(dir.path().join("source.json")).unwrap();
        let mut target = ConnectionStore::load(dir.path().join("target.json")).unwrap();
        let auth = |value: Option<&str>| {
            let draft = value.map(|s| SecretString::from(s.to_owned()));
            if use_key {
                SavedAuth::Key {
                    key_path: "/fixtures/key".into(),
                    has_passphrase: draft.is_some(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: draft,
                }
            } else {
                SavedAuth::Password {
                    empty_password: false,
                    keychain_id: None,
                    plaintext_password: draft,
                }
            }
        };
        let read = |store: &ConnectionStore, auth: &SavedAuth| {
            if use_key {
                store.get_saved_auth_passphrase(auth).unwrap()
            } else {
                store.get_saved_auth_password_optional(auth).unwrap()
            }
        };
        let original = source
            .save_ssh_login_credential(None, "Deployment", auth(Some("old-fixture-secret")), None)
            .unwrap();
        let selection = CredentialSyncSelection {
            ssh_login_ids: [original.id.clone()].into_iter().collect(),
            ..Default::default()
        };
        let old_secrets = source.export_sync_credentials(&selection, None).unwrap();
        target
            .apply_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Replace,
            )
            .unwrap();
        let mut seeded = target
            .prepare_profile_credentials(&old_secrets, &selection, &mut None)
            .unwrap();
        target.save().unwrap();
        target.commit_profile_credentials(&mut seeded).unwrap();
        let newer = source
            .save_ssh_login_credential(
                Some(&original),
                "Deployment",
                auth(Some("new-fixture-secret")),
                None,
            )
            .unwrap();
        let snapshot = source.export_saved_connections_snapshot().unwrap();
        let metadata = serde_json::to_string(&snapshot).unwrap();
        let local_refs = collect_keychain_ids_for_auth(&newer.auth);
        assert!(!metadata.contains("new-fixture-secret") && !metadata.contains(&local_refs[0]));
        let current = source.export_sync_credentials(&selection, None).unwrap();
        let mismatched = |owner, slot| {
            let mut entry = current[0].clone();
            entry.id = serde_json::to_string(&CredentialTarget {
                owner,
                slot,
                identity: newer.revision.clone(),
            })
            .unwrap();
            vec![entry]
        };
        let wrong_slot = mismatched(
            CredentialOwner::SshLogin(newer.id.clone()),
            CredentialSlot::Hop(0),
        );
        let wrong_owner = mismatched(
            CredentialOwner::Connection(newer.id.clone()),
            CredentialSlot::Primary,
        );
        let mut empty = current.clone();
        zeroize::Zeroize::zeroize(&mut empty[0].secret);
        for secrets in [
            &[][..],
            old_secrets.as_slice(),
            &wrong_slot,
            &wrong_owner,
            &empty,
        ] {
            let error = target
                .prepare_saved_connections_snapshot_with_credentials(
                    snapshot.clone(),
                    SavedConnectionsConflictStrategy::Replace,
                    secrets,
                )
                .unwrap_err();
            assert_eq!(error.to_string(), "sync_ssh_login_material_pending");
            let kept = target.ssh_login_credential(&original.id).unwrap();
            assert_eq!(kept.revision, original.revision);
            assert_eq!(
                read(&target, &kept.auth).unwrap().expose_secret(),
                "old-fixture-secret"
            );
        }
        let update = target
            .prepare_saved_connections_snapshot_with_credentials(
                snapshot,
                SavedConnectionsConflictStrategy::Replace,
                &current,
            )
            .unwrap();
        let old = target
            .prepare_profile_credentials(&old_secrets, &selection, &mut None)
            .unwrap();
        assert_eq!(old.summary.skipped, 1);
        let imported = target.ssh_login_credential(&original.id).unwrap();
        assert_eq!(imported.revision, newer.revision);
        assert!(read(&target, &imported.auth).is_none());
        let mut prepared = target
            .prepare_profile_credentials(&current, &selection, &mut None)
            .unwrap();
        target.save().unwrap();
        target.commit_profile_credentials(&mut prepared).unwrap();
        let mut cleanup = target
            .commit_prepared_saved_connections_snapshot(update)
            .unwrap();

        target
            .finalize_saved_connections_sync_cleanup(&mut cleanup)
            .unwrap();
        assert_eq!(
            read(
                &target,
                &target.ssh_login_credential(&original.id).unwrap().auth
            )
            .unwrap()
            .expose_secret(),
            "new-fixture-secret"
        );
        source
            .save_ssh_login_credential(Some(&newer), "Deployment", auth(None), None)
            .unwrap();
        target
            .apply_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Replace,
            )
            .unwrap();
        let cleared = target.ssh_login_credential(&original.id).unwrap();
        assert!(read(&target, &cleared.auth).is_none());
    }
}
