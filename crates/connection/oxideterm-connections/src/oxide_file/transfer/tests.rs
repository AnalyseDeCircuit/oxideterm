#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use crate::{
        ConnectionTerminalOptions, ConnectionTerminalSessionLogPolicy, MoshIpFamily,
        MoshPredictionMode, MoshUdpPortSelection, PrivilegePromptType, PrivilegeResponseMode,
        SaveMoshProfileRequest, SavePrivilegeCredentialRequest, SaveRemoteDesktopProfileRequest,
        SaveSerialProfileRequest, SaveTelnetProfileRequest, SavedUpstreamProxyProtocol,
        SerialFlowControl, SerialProfile, SerialProfilesSyncSnapshot,
    };
    use oxideterm_remote_desktop::RemoteDesktopProtocol;
    use rand10::{rand_core::UnwrapErr, rngs::SysRng};
    use russh::keys::ssh_key::LineEnding;
    use russh::keys::{Algorithm, PrivateKey};

    fn temp_store(name: &str) -> ConnectionStore {
        let path = std::env::temp_dir().join(format!(
            "oxideterm-oxide-file-{name}-{}.json",
            Uuid::new_v4()
        ));
        ConnectionStore::load(path).unwrap()
    }

    #[test]
    fn plugin_only_archives_keep_unknown_settings_and_opt_in_credentials_without_a_provider() {
        let mut source = temp_store("plugin-source");
        let now = Utc::now();
        for id in ["selected", "excluded"] {
            source
                .save_plugin_profile_credentials(
                    crate::PluginConnectionProfile {
                        id: id.into(),
                        plugin_id: "missing.provider".into(),
                        type_id: "custom".into(),
                        name: id.into(),
                        group: Some("Devices".into()),
                        config: [(
                            "future/setting".into(),
                            serde_json::json!({"values":[1,2,3]}),
                        )]
                        .into(),
                        credential_refs: Default::default(),
                        created_at: now,
                        updated_at: now,
                        last_used_at: None,
                    },
                    [(
                        "auth/token".into(),
                        crate::SecretString::from("archive-plugin-token\nline-two"),
                    )]
                    .into(),
                )
                .unwrap();
        }
        for include_passwords in [false, true] {
            let bytes = export_connections_to_oxide(
                &source,
                &["selected".into()],
                "archive-password",
                OxideExportOptions {
                    include_passwords,
                    ..Default::default()
                },
            )
            .unwrap();
            let mut context = OxideBatchDecryptionContext::new("archive-password").unwrap();
            let file = OxideFile::from_bytes(&bytes).unwrap();
            let payload =
                decrypt_oxide_file_with_context_and_progress(&file, &mut context, |_| {}).unwrap();
            assert_eq!(
                payload
                    .plugin_profiles
                    .iter()
                    .map(|p| p.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["selected"]
            );
            assert_eq!(
                payload.plugin_profiles[0].credential_refs,
                [("auth/token".into(), None)].into()
            );
            assert_eq!(
                payload.portable_secrets.len(),
                usize::from(include_passwords)
            );
            for import_portable_secrets in [false, true] {
                let mut target = temp_store("plugin-target");
                let preview = preview_oxide_import_with_context_and_progress(
                    &target,
                    &bytes,
                    &mut context,
                    ImportConflictStrategy::Rename,
                    |_, _, _| {},
                )
                .unwrap();
                assert_eq!(preview.total_connections, 1);
                assert_eq!(preview.unchanged, vec!["selected"]);
                assert_eq!(preview.records[0].resource, "connection");
                let result = apply_oxide_import_with_options_with_context_and_progress(
                    &mut target,
                    &bytes,
                    &mut context,
                    OxideImportOptions {
                        import_portable_secrets,
                        ..Default::default()
                    },
                    |_, _, _| {},
                )
                .unwrap();
                assert_eq!(result.imported, 1);
                let reloaded = ConnectionStore::load(target.path()).unwrap();
                let profile = &reloaded.plugin_profiles()[0];
                assert_ne!(profile.id, "selected");
                assert_eq!(
                    (
                        &*profile.plugin_id,
                        &*profile.type_id,
                        &*profile.name,
                        profile.group.as_deref()
                    ),
                    ("missing.provider", "custom", "selected", Some("Devices"))
                );
                assert_eq!(
                    profile.config["future/setting"],
                    serde_json::json!({"values":[1,2,3]})
                );
                let credentials = target.plugin_connection_credentials(&profile.id).unwrap();
                if include_passwords && import_portable_secrets {
                    assert_eq!(
                        credentials["auth/token"].expose_secret(),
                        "archive-plugin-token\nline-two"
                    );
                    assert_ne!(
                        profile.credential_refs["auth/token"],
                        source.plugin_profiles()[0].credential_refs["auth/token"]
                    );
                } else {
                    assert!(credentials.is_empty());
                }
            }
        }
    }

    #[test]
    fn plugin_archive_conflicts_and_name_selection_follow_connection_import_rules() {
        let mut source = temp_store("plugin-conflicts-source");
        let now = Utc::now();
        let profile = crate::PluginConnectionProfile {
            id: "source".into(),
            plugin_id: "missing.provider".into(),
            type_id: "custom".into(),
            name: "Device".into(),
            group: None,
            config: [
                ("root/host".into(), serde_json::json!("remote")),
                ("future/options".into(), serde_json::json!([1, 2])),
            ]
            .into(),
            credential_refs: Default::default(),
            created_at: now,
            updated_at: now,
            last_used_at: None,
        };
        source.save_plugin_profile(profile.clone()).unwrap();
        let bytes = export_connections_to_oxide(
            &source,
            &["source".into()],
            "archive-password",
            Default::default(),
        )
        .unwrap();
        let mut context = OxideBatchDecryptionContext::new("archive-password").unwrap();
        for (strategy, action, expected_host) in [
            (ImportConflictStrategy::Skip, "skip", "local"),
            (ImportConflictStrategy::Replace, "replace", "remote"),
            (ImportConflictStrategy::Merge, "merge", "local"),
            (ImportConflictStrategy::Rename, "rename", "local"),
        ] {
            let mut target = temp_store("plugin-conflicts-target");
            let mut local = profile.clone();
            local.id = "target".into();
            local.config = [("root/host".into(), serde_json::json!("local"))].into();
            target.save_plugin_profile(local).unwrap();
            let preview = preview_oxide_import_with_context_and_progress(
                &target,
                &bytes,
                &mut context,
                strategy,
                |_, _, _| {},
            )
            .unwrap();
            assert_eq!(preview.records[0].action, action);
            let result = apply_oxide_import_with_options_with_context_and_progress(
                &mut target,
                &bytes,
                &mut context,
                OxideImportOptions {
                    conflict_strategy: strategy,
                    ..Default::default()
                },
                |_, _, _| {},
            )
            .unwrap();
            assert_eq!(
                target
                    .plugin_profiles()
                    .iter()
                    .find(|p| p.id == "target")
                    .unwrap()
                    .config["root/host"],
                serde_json::json!(expected_host),
                "{action}"
            );
            assert_eq!(result.imported, usize::from(action != "skip"));
            if action == "rename" {
                let renamed = target
                    .plugin_profiles()
                    .iter()
                    .find(|p| p.id != "target")
                    .unwrap();
                assert_eq!(renamed.name, preview.will_rename[0].1);
                assert_eq!(renamed.config["root/host"], "remote");
            } else {
                assert_eq!(
                    target
                        .plugin_profiles()
                        .iter()
                        .map(|p| p.id.as_str())
                        .collect::<Vec<_>>(),
                    vec!["target"]
                );
                if action != "skip" {
                    assert_eq!(
                        target.plugin_profiles()[0].config["future/options"],
                        serde_json::json!([1, 2])
                    );
                }
            }
        }
        let mut target = temp_store("plugin-deselected");
        let result = apply_oxide_import_with_options_with_context_and_progress(
            &mut target,
            &bytes,
            &mut context,
            OxideImportOptions {
                selected_names: Some(vec!["Other".into()]),
                ..Default::default()
            },
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(result.imported, 0);
        assert!(target.plugin_profiles().is_empty());
    }

    #[test]
    fn embedded_certificate_migrates_into_protected_managed_auth() {
        let mut rng = UnwrapErr(SysRng);
        let private = PrivateKey::random(&mut rng, Algorithm::Ed25519).unwrap();
        let ca = PrivateKey::random(&mut rng, Algorithm::Ed25519).unwrap();
        let mut builder = russh::keys::ssh_key::certificate::Builder::new_with_random_nonce(
            &mut rng,
            private.public_key(),
            1,
            u64::MAX,
        )
        .unwrap();
        builder.valid_principal("deploy").unwrap();
        let certificate = builder.sign(&ca).unwrap().to_openssh().unwrap();
        let private_text = private
            .encrypt(&mut rng, "certificate-passphrase")
            .unwrap()
            .to_openssh(LineEnding::LF)
            .unwrap();
        let mut source = temp_store("certificate-source");
        let mut connection = saved_connection("certificate", "Certificate host");
        connection.auth = SavedAuth::Agent;
        connection.proxy_chain.clear();
        source.upsert_imported_connection(connection).unwrap();
        let bytes = export_connections_to_oxide(
            &source,
            &["certificate".into()],
            "secret!",
            Default::default(),
        )
        .unwrap();
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, mut payload) =
            super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
                &file,
                &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
                |_| {},
            )
            .unwrap();
        payload.connections[0].auth = EncryptedAuth::Certificate {
            key_path: "/original/private".into(),
            cert_path: "/original/certificate".into(),
            passphrase: Some(Zeroizing::new("certificate-passphrase".into())),
            embedded_key: Some(Zeroizing::new(BASE64.encode(private_text.as_bytes()))),
            embedded_cert: Some(Zeroizing::new(BASE64.encode(certificate.as_bytes()))),
            managed_key: None,
        };
        let mut decoded = decode_archive_sync_connections(
            &source,
            payload.connections.clone(),
            payload.ssh_login_credentials.clone(),
            payload.mosh_profiles_json.as_deref(),
            payload.standalone_sftp_profiles_json.as_deref(),
        )
        .unwrap();
        let key = decoded.managed_keys.pop().unwrap();
        assert_eq!(
            key.metadata.certificate.as_deref(),
            Some(certificate.as_str())
        );
        assert_eq!(key.private_key.expose_secret(), private_text.as_str());
        assert!(source.managed_ssh_keys().is_empty());
        payload.checksum = compute_checksum(&payload).unwrap();
        let bytes = encrypt_oxide_file(&payload, "secret!", metadata.clone())
            .unwrap()
            .to_bytes()
            .unwrap();
        let mut target = temp_store("certificate-target");
        let ordinary = target
            .create_managed_ssh_key_from_text(
                SecretString::from(private_text.as_str()),
                Some("Ordinary key".into()),
                Some(SecretString::from("certificate-passphrase")),
            )
            .unwrap();
        apply_oxide_import_with_options(&mut target, &bytes, "secret!", Default::default())
            .unwrap();
        let SavedAuth::ManagedKey { key_id, .. } = &target.connections()[0].auth else {
            panic!("certificate must use protected managed auth");
        };
        assert_ne!(key_id, &ordinary.id);
        assert_eq!(
            target
                .managed_ssh_key_metadata(key_id)
                .unwrap()
                .certificate
                .as_deref(),
            Some(certificate.as_str())
        );
        assert_eq!(
            target
                .resolve_managed_ssh_key_private_key(key_id)
                .unwrap()
                .expose_secret(),
            private_text.as_str()
        );
        assert_eq!(
            target
                .get_saved_auth_passphrase(&target.connections()[0].auth)
                .unwrap()
                .unwrap()
                .expose_secret(),
            "certificate-passphrase"
        );
        assert!(
            !fs::read_to_string(target.path())
                .unwrap()
                .contains("BEGIN OPENSSH PRIVATE KEY")
        );
        // PKCS#8 requires the supplied passphrase even to obtain its public key.
        let mut pkcs8 = Zeroizing::new(Vec::new());
        russh::keys::encode_pkcs8_pem_encrypted(
            &private,
            b"certificate-passphrase",
            4096,
            &mut *pkcs8,
        )
        .unwrap();
        let mut auth = std::mem::replace(
            &mut payload.connections[0].auth,
            EncryptedAuth::Shared {
                credential_id: "cert-login".into(),
            },
        );
        let EncryptedAuth::Certificate { embedded_key, .. } = &mut auth else {
            unreachable!()
        };
        *embedded_key = Some(Zeroizing::new(BASE64.encode(&*pkcs8)));
        payload
            .ssh_login_credentials
            .push(EncryptedSshLoginCredential {
                id: "cert-login".into(),
                expects_secret: true,
                name: "Certificate login".into(),
                revision: "revision".into(),
                auth,
                identity_agent: None,
            });
        payload.checksum = compute_checksum(&payload).unwrap();
        let archive = encrypt_oxide_file(&payload, "secret!", metadata)
            .unwrap()
            .to_bytes()
            .unwrap();
        let mut shared = temp_store("shared-pkcs8-certificate");
        apply_oxide_import_with_options(&mut shared, &archive, "secret!", Default::default())
            .unwrap();
        let restored = &shared.ssh_login_credential("cert-login").unwrap().auth;
        let key_id = restored.managed_key_id().unwrap();
        assert_eq!(
            shared
                .managed_ssh_key_metadata(key_id)
                .unwrap()
                .certificate
                .as_deref(),
            Some(certificate.as_str())
        );
        assert_eq!(
            shared
                .resolve_managed_ssh_key_private_key(key_id)
                .unwrap()
                .expose_secret()
                .as_bytes(),
            pkcs8.as_slice()
        );
        assert_eq!(
            shared
                .get_saved_auth_passphrase(restored)
                .unwrap()
                .unwrap()
                .expose_secret(),
            "certificate-passphrase"
        );
    }

    fn generated_private_key_text() -> String {
        let key_path =
            std::env::temp_dir().join(format!("oxideterm-managed-key-{}.key", Uuid::new_v4()));
        let mut rng = UnwrapErr(SysRng);
        let key = PrivateKey::random(&mut rng, Algorithm::Ed25519).unwrap();
        key.write_openssh_file(&key_path, LineEnding::LF).unwrap();
        let private_key = fs::read_to_string(&key_path).unwrap();
        let _ = fs::remove_file(key_path);
        private_key
    }

    fn saved_connection(id: &str, name: &str) -> SavedConnection {
        SavedConnection {
            id: id.to_string(),
            version: CONFIG_VERSION,
            name: name.to_string(),
            group: Some("Ops".to_string()),
            notes: Some("Primary production host\nOwned by Platform".to_string()),
            host: "example.com".to_string(),
            port: 2222,
            username: "deploy".to_string(),
            auth: SavedAuth::Key {
                key_path: "~/.ssh/id_ed25519".to_string(),
                has_passphrase: true,
                passphrase_keychain_id: None,
                plaintext_passphrase: Some(SecretString::from("phrase")),
            },
            proxy_chain: vec![SavedProxyHop {
                saved_connection_id: None,
                totp_credential_id: None,
                host: "jump.example.com".to_string(),
                port: 22,
                username: "jump".to_string(),
                auth: SavedAuth::Agent,
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: SshAlgorithmPreferences::default(),
            }],
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            options: ConnectionOptions {
                ssh_config_auth: None,
                ssh_tools: Default::default(),
                host_tool_overrides: Default::default(),
                totp_credential_id: None,
                connect_timeout_seconds: Some(120),
                keep_alive_interval: 30,
                keep_alive_count_max: Some(5),
                compression: true,
                jump_host: None,
                term_type: Some("xterm-256color".to_string()),
                agent_forwarding: true,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: SshAlgorithmPreferences::default(),
                x11_forwarding: crate::ConnectionX11ForwardingOptions::default(),
                dedicated_new_terminal_connection: false,
                open_sftp_on_connect: false,
                disable_sftp_on_connect: false,
                ssh_channel_strategy: crate::SshChannelStrategy::default(),
                login_actions: Default::default(),
                post_connect_command: None,
                default_project_directory: None,
                pre_connect_command: None,
                disable_remote_env_detection: false,
                terminal: ConnectionTerminalOptions::default(),
            },
            created_at: Utc::now(),
            last_used_at: None,
            updated_at: Some(Utc::now()),
            color: Some("#ff6a00".to_string()),
            icon_background_color: Some("#431407".to_string()),
            icon: Some("server".to_string()),
            tags: vec!["prod".to_string()],
            post_connect_command: None,
            privilege_credentials: Vec::new(),
        }
    }

    #[test]
    fn shared_login_archive_preserves_bindings_and_isolates_local_passwords() {
        let mut source = temp_store("shared-login-archive");
        let credential = source
            .save_ssh_login_credential(
                None,
                "Ops",
                SavedAuth::Password {
                    empty_password: false,
                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("fixture-login")),
                },
                None,
            )
            .unwrap();
        let mut connection = saved_connection("shared-owner", "owner");
        connection.auth = SavedAuth::Shared {
            credential_id: credential.id.clone(),
        };
        connection.proxy_chain[0].auth = connection.auth.clone();
        source.upsert_imported_connection(connection).unwrap();
        for include_passwords in [false, true] {
            let archive = export_connections_to_oxide(
                &source,
                &["shared-owner".into()],
                "archive-pass",
                OxideExportOptions {
                    include_passwords,
                    ..Default::default()
                },
            )
            .unwrap();
            let payload = super::super::crypto::decrypt_oxide_file(
                &OxideFile::from_bytes(&archive).unwrap(),
                "archive-pass",
            )
            .unwrap();
            let decoded = decode_archive_sync_connections(
                &source,
                payload.connections,
                payload.ssh_login_credentials,
                None,
                None,
            )
            .unwrap();
            let login = &decoded.snapshot.ssh_login_credentials[0];
            assert_eq!(login.id, credential.id);
            assert!(
                login.expects_secret,
                "metadata-only archives must protect the receiving device's older password"
            );
            let target = serde_json::to_string(&crate::CredentialTarget {
                owner: crate::CredentialOwner::SshLogin(credential.id.clone()),
                slot: crate::CredentialSlot::Primary,
                identity: credential.revision.clone(),
            })
            .unwrap();
            assert_eq!(
                decoded
                    .credentials
                    .iter()
                    .find(|s| s.id == target)
                    .map(|s| s.secret.as_str()),
                include_passwords.then_some("fixture-login")
            );
            // Reimport into the source so an incorrect id match would reuse its protected password.
            let imported_result = apply_oxide_import(
                &mut source,
                &archive,
                "archive-pass",
                ImportConflictStrategy::Rename,
            )
            .unwrap();
            let imported_name = &imported_result.renames[0].1;
            let imported = source
                .connections()
                .iter()
                .find(|p| &p.name == imported_name)
                .unwrap();
            let id = imported.auth.shared_credential_id().unwrap();
            assert_ne!(id, credential.id);
            assert_eq!(
                imported.proxy_chain[0].auth.shared_credential_id(),
                Some(id)
            );
            let auth = &source.ssh_login_credential(id).unwrap().auth;
            assert_eq!(
                source
                    .get_saved_auth_password_optional(auth)
                    .unwrap()
                    .as_ref()
                    .map(|s| s.expose_secret()),
                include_passwords.then_some("fixture-login")
            );
            assert_eq!(
                source
                    .get_saved_auth_password(
                        &source.ssh_login_credential(&credential.id).unwrap().auth
                    )
                    .unwrap()
                    .expose_secret(),
                "fixture-login"
            );
        }
    }

    #[test]
    fn shared_login_profile_only_archive_remaps_selected_endpoints_and_rejects_missing_dependencies()
     {
        let mut source = temp_store("shared-profile-archive");
        let mut bindings = Vec::new();
        for name in ["primary", "gateway", "secondary", "secondary-gateway"] {
            let credential = source
                .save_ssh_login_credential(
                    None,
                    name,
                    SavedAuth::Password {
                        empty_password: false,
                        keychain_id: None,
                        plaintext_password: Some(SecretString::from(name)),
                    },
                    None,
                )
                .unwrap();
            bindings.push(SavedAuth::Shared {
                credential_id: credential.id,
            });
        }
        let hop = |auth: &SavedAuth| {
            let mut hop = saved_connection("template", "template")
                .proxy_chain
                .remove(0);
            hop.auth = auth.clone();
            hop
        };
        let mut mosh = crate::MoshProfile::new("Mosh", "roam.test", 22, "ops", bindings[0].clone());
        mosh.proxy_chain = vec![hop(&bindings[1])];
        let mut mosh_snapshot = source.export_mosh_profiles_snapshot().unwrap();
        mosh_snapshot.records.push(mosh);
        source.apply_mosh_profiles_snapshot(mosh_snapshot).unwrap();
        let mut sftp = crate::StandaloneSftpProfile::new(
            "Files",
            "source.test",
            22,
            "ops",
            bindings[0].clone(),
        );
        sftp.proxy_chain = vec![hop(&bindings[1])];
        let mut destination =
            crate::StandaloneSftpEndpoint::new("dest.test", 22, "backup", bindings[2].clone());
        destination.proxy_chain = vec![hop(&bindings[3])];
        sftp.transfer_mode = crate::StandaloneSftpTransferMode::RemoteRemote;
        sftp.secondary_endpoint = Some(destination);
        let mut sftp_snapshot = source.export_standalone_sftp_profiles_snapshot().unwrap();
        sftp_snapshot.records.push(sftp);
        source
            .apply_standalone_sftp_profiles_snapshot(sftp_snapshot)
            .unwrap();
        let archive = export_connections_to_oxide(
            &source,
            &[],
            "archive-pass",
            OxideExportOptions {
                mosh_profiles_json: Some(
                    serde_json::to_string(&source.export_mosh_profiles_snapshot().unwrap())
                        .unwrap(),
                ),
                standalone_sftp_profiles_json: Some(
                    serde_json::to_string(
                        &source.export_standalone_sftp_profiles_snapshot().unwrap(),
                    )
                    .unwrap(),
                ),
                include_passwords: true,
                ..Default::default()
            },
        )
        .unwrap();

        let mut mosh_only = temp_store("shared-profile-selection");
        apply_oxide_import_with_options(
            &mut mosh_only,
            &archive,
            "archive-pass",
            OxideImportOptions {
                import_standalone_sftp_profiles: false,
                ..Default::default()
            },
        )
        .unwrap();
        let mut names: Vec<_> = mosh_only
            .ssh_login_credentials()
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["gateway", "primary"]);
        assert!(mosh_only.standalone_sftp_profiles().is_empty());

        let mut newer = temp_store("shared-profile-stale");
        let mut local_mosh = source.export_mosh_profiles_snapshot().unwrap();
        local_mosh.records[0].updated_at += chrono::Duration::seconds(1);
        local_mosh.records[0].auth = SavedAuth::Agent;
        local_mosh.records[0].proxy_chain.clear();
        newer.apply_mosh_profiles_snapshot(local_mosh).unwrap();
        let mut local_sftp = source.export_standalone_sftp_profiles_snapshot().unwrap();
        let deleted = local_sftp.records.pop().unwrap();
        local_sftp
            .tombstones
            .push(crate::DeletedConnectionTombstone {
                id: deleted.id,
                deleted_at: deleted.updated_at,
            });
        newer
            .apply_standalone_sftp_profiles_snapshot(local_sftp)
            .unwrap();
        let stale = apply_oxide_import(
            &mut newer,
            &archive,
            "archive-pass",
            ImportConflictStrategy::Merge,
        )
        .unwrap();
        assert_eq!(
            (
                stale.skipped_mosh_profiles,
                stale.skipped_standalone_sftp_profiles,
                stale.restored_connection_passwords
            ),
            (1, 1, 0)
        );
        assert!(newer.ssh_login_credentials().is_empty());
        assert!(matches!(newer.mosh_profiles()[0].auth, SavedAuth::Agent));
        assert!(newer.standalone_sftp_profiles().is_empty());

        let file = OxideFile::from_bytes(&archive).unwrap();
        let (metadata, mut payload) =
            super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
                &file,
                &mut OxideBatchDecryptionContext::new("archive-pass").unwrap(),
                |_| {},
            )
            .unwrap();
        payload
            .ssh_login_credentials
            .retain(|p| p.id != bindings[3].shared_credential_id().unwrap());
        payload.checksum = compute_checksum(&payload).unwrap();
        let missing = encrypt_oxide_file(&payload, "archive-pass", metadata)
            .unwrap()
            .to_bytes()
            .unwrap();
        for target in [&mut source, &mut newer] {
            assert!(
                apply_oxide_import(
                    target,
                    &missing,
                    "archive-pass",
                    ImportConflictStrategy::Merge
                )
                .unwrap_err()
                .to_string()
                .contains("missing from archive")
            );
        }
        assert_eq!(source.ssh_login_credentials().len(), 4);
        let path = source.path().to_path_buf();
        let mut checked_before_commit = false;
        let imported = apply_oxide_import_with_options_with_progress(
            &mut source,
            &archive,
            "archive-pass",
            OxideImportOptions {
                conflict_strategy: ImportConflictStrategy::Merge,
                ..Default::default()
            },
            |stage, _, _| {
                if stage == "applying_connections" {
                    let durable = ConnectionStore::load_read_only(&path).unwrap();
                    let mosh = &durable.mosh_profiles()[0];
                    let sftp = &durable.standalone_sftp_profiles()[0];
                    let secondary = sftp.secondary_endpoint.as_ref().unwrap();
                    for (auth, expected) in [
                        (&mosh.auth, &bindings[0]),
                        (&mosh.proxy_chain[0].auth, &bindings[1]),
                        (&sftp.auth, &bindings[0]),
                        (&sftp.proxy_chain[0].auth, &bindings[1]),
                        (&secondary.auth, &bindings[2]),
                        (&secondary.proxy_chain[0].auth, &bindings[3]),
                    ] {
                        assert_eq!(auth.shared_credential_id(), expected.shared_credential_id());
                        let id = auth.shared_credential_id().unwrap();
                        assert!(durable.ssh_login_credential(id).is_some());
                    }
                    checked_before_commit = true;
                }
            },
        )
        .unwrap();
        assert!(checked_before_commit);
        assert_eq!(imported.restored_connection_passwords, 4);
        let durable = ConnectionStore::load_read_only(path).unwrap();
        let profile = &durable.standalone_sftp_profiles()[0];
        let destination = profile.secondary_endpoint.as_ref().unwrap();
        for ((auth, original), name) in [
            &profile.auth,
            &profile.proxy_chain[0].auth,
            &destination.auth,
            &destination.proxy_chain[0].auth,
        ]
        .into_iter()
        .zip(&bindings)
        .zip(["primary", "gateway", "secondary", "secondary-gateway"])
        {
            assert_ne!(auth.shared_credential_id(), original.shared_credential_id());
            let item = durable
                .ssh_login_credential(auth.shared_credential_id().unwrap())
                .unwrap();
            assert_eq!(item.name, name);
            // Each test store owns its in-memory keychain. Resolve the persisted
            // reference against the backend that received the import.
            assert_eq!(
                source
                    .get_saved_auth_password(&item.auth)
                    .unwrap()
                    .expose_secret(),
                name
            );
        }
        assert_eq!(
            durable.mosh_profiles()[0].auth.shared_credential_id(),
            profile.auth.shared_credential_id()
        );
        assert_eq!(
            durable.mosh_profiles()[0].proxy_chain[0]
                .auth
                .shared_credential_id(),
            profile.proxy_chain[0].auth.shared_credential_id()
        );
    }

    #[test]
    fn shared_login_embedded_private_key_uses_protected_storage_and_rolls_back_extracted_files() {
        let dir = tempfile::tempdir().unwrap();
        let basename = format!("shared-{}", Uuid::new_v4());
        let key_path = dir.path().join(&basename);
        let mut rng = UnwrapErr(SysRng);
        let private = PrivateKey::random(&mut rng, Algorithm::Ed25519)
            .unwrap()
            .encrypt(&mut rng, "key-passphrase")
            .unwrap();
        private
            .write_openssh_file(&key_path, LineEnding::LF)
            .unwrap();
        let private = private.to_openssh(LineEnding::LF).unwrap();
        let mut source = temp_store("shared-file-source");
        let credential = source
            .save_ssh_login_credential(
                None,
                "Deploy",
                SavedAuth::Key {
                    key_path: key_path.to_string_lossy().into_owned(),
                    has_passphrase: true,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: Some(SecretString::from("key-passphrase")),
                },
                None,
            )
            .unwrap();
        let mut connection = saved_connection("shared-owner", "Host");
        connection.auth = SavedAuth::Shared {
            credential_id: credential.id.clone(),
        };
        connection.proxy_chain.clear();
        source.upsert_imported_connection(connection).unwrap();
        let bytes = export_connections_to_oxide(
            &source,
            &["shared-owner".into()],
            "secret!",
            OxideExportOptions {
                embed_keys: true,
                include_key_passphrases: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut target = temp_store("shared-file-target");
        apply_oxide_import_with_options(&mut target, &bytes, "secret!", Default::default())
            .unwrap();
        let restored = &target.ssh_login_credential(&credential.id).unwrap().auth;
        let key_id = restored
            .managed_key_id()
            .expect("default import protects the embedded key");
        assert_eq!(
            target
                .resolve_managed_ssh_key_private_key(key_id)
                .unwrap()
                .expose_secret(),
            private.as_str()
        );
        assert_eq!(
            target
                .get_saved_auth_passphrase(restored)
                .unwrap()
                .unwrap()
                .expose_secret(),
            "key-passphrase"
        );

        let file_options = OxideImportOptions {
            restore_managed_keys: false,
            ..Default::default()
        };
        let mut target = temp_store("shared-file-extraction");
        apply_oxide_import_with_options(&mut target, &bytes, "secret!", file_options.clone())
            .unwrap();
        let SavedAuth::Key { key_path, .. } =
            &target.ssh_login_credential(&credential.id).unwrap().auth
        else {
            panic!("explicit file import must retain file authentication");
        };
        let committed_path = Path::new(key_path);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(committed_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, mut payload) =
            super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
                &file,
                &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
                |_| {},
            )
            .unwrap();
        // Force a connection-store failure after extraction and protected-slot preparation.
        payload.connections[0].group = Some("invalid//group".into());
        payload.checksum = compute_checksum(&payload).unwrap();
        let invalid = encrypt_oxide_file(&payload, "secret!", metadata)
            .unwrap()
            .to_bytes()
            .unwrap();
        let mut failed = temp_store("shared-file-failed");
        let error = apply_oxide_import_with_options(&mut failed, &invalid, "secret!", file_options)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("group path cannot contain empty segments")
        );
        let remaining: Vec<_> = fs::read_dir(committed_path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().contains(&basename))
            .collect();
        assert_eq!(remaining, [committed_path.to_path_buf()]);
        assert_eq!(
            fs::read_to_string(committed_path).unwrap(),
            private.as_str()
        );
        fs::remove_file(committed_path).unwrap();
    }

    #[test]
    fn explicit_empty_password_survives_oxide_without_password_export() {
        let store = temp_store("empty-password-export");
        for empty in [false, true] {
            let auth = SavedAuth::Password {
                empty_password: empty,
                keychain_id: None,
                plaintext_password: None,
            };
            let exported = export_auth(&store, &auth, &OxideExportOptions::default()).unwrap();
            let bytes = serde_json::to_vec(&exported).unwrap();
            let decoded = serde_json::from_slice(&bytes).unwrap();
            let restored = import_auth(
                &store,
                decoded,
                &mut HashMap::new(),
                &mut Vec::new(),
                &mut ExtractedKeyFiles::default(),
                &OxideImportOptions::default(),
            )
            .unwrap();
            assert_eq!(restored.uses_empty_password(), empty);
            assert!(matches!(
                restored,
                SavedAuth::Password {
                    plaintext_password: None,
                    keychain_id: None,
                    ..
                }
            ));
        }
    }

    #[test]
    fn export_import_roundtrip_preserves_connections_and_payload_sections() {
        let mut source = temp_store("source");
        source
            .upsert_imported_connection(saved_connection("conn-1", "Prod"))
            .unwrap();

        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions {
                description: Some("backup".to_string()),
                app_settings_json: Some(
                    r#"{"format":"oxide-settings-sections-v1","sectionIds":["ai","localTerminal"],"settings":{"ai":{"enabled":true},"localTerminal":{"customEnvVars":{"FOO":"bar"}}}}"#
                        .to_string(),
                ),
                quick_commands_json: Some(
                    r#"{"commands":[{"id":"1"}],"categories":[{}]}"#.to_string(),
                ),
                forwards: vec![OxideForwardRecord {
                    id: Some("forward-1".to_string()),
                    connection_id: "conn-1".to_string(),
                    forward_type: "local".to_string(),
                    bind_address: "127.0.0.1".to_string(),
                    bind_port: 8080,
                    target_host: "127.0.0.1".to_string(),
                    target_port: 80,
                    description: Some("web".to_string()),
                    auto_start: true,
                    tunnel: Some(super::super::format::OxideTunnelProfile {
                        name: "Web tunnel".into(), group: Some("Services".into()), connect_on_startup: true,
                    }),
                }],
                ..OxideExportOptions::default()
            },
        )
        .unwrap();

        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, _) = super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
            |_| {},
        )
        .unwrap();
        assert_eq!(metadata.num_connections, 1);
        assert_eq!(metadata.quick_commands_count, Some(1));
        assert_eq!(metadata.quick_command_categories_count, Some(1));

        let preview = preview_oxide_import(
            &temp_store("preview"),
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(preview.total_connections, 1);
        assert_eq!(preview.unchanged, vec!["Prod".to_string()]);
        assert_eq!(preview.total_forwards, 1);
        assert_eq!(preview.forward_details.len(), 1);
        assert_eq!(
            preview.forward_details[0].description,
            "web (L:8080 -> 127.0.0.1:80)"
        );
        assert_eq!(preview.records.len(), 1);
        assert_eq!(preview.records[0].action, "import");
        assert_eq!(preview.records[0].reason_code, "new-connection");
        assert!(preview.has_quick_commands);
        assert_eq!(
            preview.app_settings_section_ids,
            vec!["localTerminal".to_string()]
        );
        assert!(preview.app_settings_contains_local_terminal_env_vars);

        let mut target = temp_store("target");
        let result = apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(result.imported, 1);
        assert_eq!(result.imported_forwards, 1);
        assert_eq!(result.forward_records.len(), 1);
        assert_eq!(result.forward_records[0].forward_type, "local");
        let tunnel = result.forward_records[0].tunnel.as_ref().unwrap();
        assert_eq!(
            (
                &*tunnel.name,
                tunnel.group.as_deref(),
                tunnel.connect_on_startup
            ),
            ("Web tunnel", Some("Services"), true)
        );
        assert!(result.quick_commands_json.is_some());

        let imported = target.connections().first().unwrap();
        assert_eq!(imported.name, "Prod");
        assert_eq!(
            imported.notes.as_deref(),
            Some("Primary production host\nOwned by Platform")
        );
        assert_eq!(imported.host, "example.com");
        assert_eq!(imported.port, 2222);
        assert_eq!(imported.options.keep_alive_interval, 30);
        assert_eq!(imported.options.connect_timeout_seconds, Some(120));
        assert!(imported.options.compression);
        assert_eq!(imported.proxy_chain.len(), 1);
        assert!(
            target
                .get_connection_passphrase(&imported.id)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn import_validates_late_profile_resources_before_committing_connections() {
        let mut source = temp_store("late-invalid-profile-source");
        source
            .upsert_imported_connection(saved_connection("conn-1", "Prod"))
            .unwrap();
        let mut invalid_profile = SerialProfile::new("Invalid", "/dev/cu.invalid");
        invalid_profile.port_path.clear();
        let serial_snapshot = SerialProfilesSyncSnapshot {
            revision: "invalid".to_string(),
            exported_at: Utc::now().to_rfc3339(),
            records: vec![invalid_profile],
            tombstones: Vec::new(),
        };
        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions {
                serial_profiles_json: Some(serde_json::to_string(&serial_snapshot).unwrap()),
                ..OxideExportOptions::default()
            },
        )
        .unwrap();
        let mut target = temp_store("late-invalid-profile-target");
        let target_path = target.path().to_path_buf();

        let result = apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        );

        assert!(result.is_err());
        assert!(target.connections().is_empty());
        assert!(
            ConnectionStore::load(target_path)
                .unwrap()
                .connections()
                .is_empty()
        );
    }

    #[test]
    fn failed_connection_upsert_restores_profiles_and_store_file() {
        const IMPORT_PASSWORD: &str = "secret!";
        const CONNECTION_SECRET: &str = "oxide-rollback-secret";

        let mut source = temp_store("transaction-source");
        let mut imported_connection = saved_connection("conn-import", "Imported");
        imported_connection.auth = SavedAuth::Password {
            empty_password: false,

            keychain_id: None,
            plaintext_password: Some(SecretString::from(CONNECTION_SECRET)),
        };
        source
            .upsert_imported_connection(imported_connection)
            .unwrap();
        source
            .upsert_serial_profile(SaveSerialProfileRequest {
                pre_connect_command: None,
                id: Some("serial-import".to_string()),
                name: "Imported Serial".to_string(),
                port_path: "/dev/cu.imported".to_string(),
                ..SaveSerialProfileRequest::default()
            })
            .unwrap();
        let serial_profiles_json =
            serde_json::to_string_pretty(&source.export_serial_profiles_snapshot().unwrap())
                .unwrap();
        let now = Utc::now();
        source
            .save_plugin_profile(crate::PluginConnectionProfile {
                id: "plugin-import".into(),
                plugin_id: "missing.provider".into(),
                type_id: "custom".into(),
                name: "Imported plugin".into(),
                group: None,
                config: [("root/host".into(), serde_json::json!("remote.device"))].into(),
                credential_refs: Default::default(),
                created_at: now,
                updated_at: now,
                last_used_at: None,
            })
            .unwrap();
        let exported = export_connections_to_oxide(
            &source,
            &["conn-import".to_string(), "plugin-import".into()],
            IMPORT_PASSWORD,
            OxideExportOptions {
                include_passwords: true,
                serial_profiles_json: Some(serial_profiles_json),
                ..OxideExportOptions::default()
            },
        )
        .unwrap();

        // Re-encrypt a checksum-valid archive whose connection fails only in
        // the final store upsert, after the profile stage has been persisted.
        let exported_file = OxideFile::from_bytes(&exported).unwrap();
        let (metadata, _) = super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &exported_file,
            &mut OxideBatchDecryptionContext::new(IMPORT_PASSWORD).unwrap(),
            |_| {},
        )
        .unwrap();
        let mut payload = decrypt_payload(&exported, IMPORT_PASSWORD).unwrap();
        payload.connections[0].host.clear();
        payload.checksum = compute_checksum(&payload).unwrap();
        let bytes = encrypt_oxide_file(&payload, IMPORT_PASSWORD, metadata)
            .unwrap()
            .to_bytes()
            .unwrap();

        let mut target = temp_store("transaction-target");
        target
            .upsert_imported_connection(saved_connection("conn-local", "Local"))
            .unwrap();
        target
            .upsert_serial_profile(SaveSerialProfileRequest {
                pre_connect_command: None,
                id: Some("serial-local".to_string()),
                name: "Local Serial".to_string(),
                port_path: "/dev/cu.local".to_string(),
                ..SaveSerialProfileRequest::default()
            })
            .unwrap();
        let target_path = target.path().to_path_buf();
        let original_file = fs::read(&target_path).unwrap();
        let original_connections = target
            .connections()
            .iter()
            .map(|connection| connection.id.clone())
            .collect::<Vec<_>>();
        let original_serial_profiles = target.serial_profiles().to_vec();

        let error = apply_oxide_import(
            &mut target,
            &bytes,
            IMPORT_PASSWORD,
            ImportConflictStrategy::Rename,
        )
        .unwrap_err();

        assert!(!error.to_string().contains(CONNECTION_SECRET));
        assert_eq!(
            target
                .connections()
                .iter()
                .map(|connection| connection.id.clone())
                .collect::<Vec<_>>(),
            original_connections
        );
        assert_eq!(target.serial_profiles(), original_serial_profiles);
        assert!(target.plugin_profiles().is_empty());
        assert_eq!(fs::read(&target_path).unwrap(), original_file);

        let reloaded = ConnectionStore::load(target_path).unwrap();
        assert_eq!(
            reloaded
                .connections()
                .iter()
                .map(|connection| connection.id.clone())
                .collect::<Vec<_>>(),
            original_connections
        );
        assert_eq!(reloaded.serial_profiles(), original_serial_profiles);
    }

    #[test]
    fn export_import_roundtrip_preserves_serial_and_telnet_profiles() {
        let mut source = temp_store("serial-profile-source");
        source
            .upsert_imported_connection(saved_connection("conn-1", "Prod"))
            .unwrap();
        let profile = source
            .upsert_serial_profile(SaveSerialProfileRequest {
                pre_connect_command: None,
                id: Some("serial-1".to_string()),
                name: "Lab console".to_string(),
                port_path: "/dev/cu.usbserial-1".to_string(),
                flow_control: Some(SerialFlowControl::Hardware),
                terminal: ConnectionTerminalOptions {
                    session_log_policy: ConnectionTerminalSessionLogPolicy::Manual,
                    ..ConnectionTerminalOptions::default()
                },
                ..SaveSerialProfileRequest::default()
            })
            .unwrap();
        let serial_profiles_json =
            serde_json::to_string_pretty(&source.export_serial_profiles_snapshot().unwrap())
                .unwrap();
        let telnet_profile = source
            .upsert_telnet_profile(SaveTelnetProfileRequest {
                pre_connect_command: None,
                id: Some("telnet-1".to_string()),
                upstream_proxy: Some(SavedUpstreamProxyPolicy::Custom {
                    proxy: SavedUpstreamProxyConfig {
                        protocol: SavedUpstreamProxyProtocol::Socks5,
                        host: "proxy.example.test".into(),
                        port: 1080,
                        auth: SavedUpstreamProxyAuth::None,
                        remote_dns: true,
                        no_proxy: "*.internal".into(),
                    },
                }),
                name: "Router console".to_string(),
                host: "router.example.test".to_string(),
                port: 2323,
                terminal: ConnectionTerminalOptions {
                    session_log_policy: ConnectionTerminalSessionLogPolicy::Disabled,
                    ..ConnectionTerminalOptions::default()
                },
                ..SaveTelnetProfileRequest::default()
            })
            .unwrap();
        let telnet_profiles_json =
            serde_json::to_string_pretty(&source.export_telnet_profiles_snapshot().unwrap())
                .unwrap();

        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions {
                serial_profiles_json: Some(serial_profiles_json),
                telnet_profiles_json: Some(telnet_profiles_json),
                ..OxideExportOptions::default()
            },
        )
        .unwrap();
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, _) = super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
            |_| {},
        )
        .unwrap();
        assert_eq!(metadata.serial_profiles_count, Some(1));
        assert_eq!(metadata.telnet_profiles_count, Some(1));

        let preview = preview_oxide_import(
            &temp_store("serial-profile-preview"),
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(preview.serial_profiles_count, 1);
        assert_eq!(preview.telnet_profiles_count, 1);

        let mut target = temp_store("serial-profile-target");
        let imported = apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(imported.imported_serial_profiles, 1);
        assert_eq!(imported.imported_telnet_profiles, 1);
        assert_eq!(target.serial_profiles(), &[profile]);
        assert_eq!(target.telnet_profiles(), &[telnet_profile]);

        let mut skipped_target = temp_store("serial-profile-skip-target");
        let skipped = apply_oxide_import_with_options(
            &mut skipped_target,
            &bytes,
            "secret!",
            OxideImportOptions {
                import_serial_profiles: false,
                import_telnet_profiles: false,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(skipped.imported_serial_profiles, 0);
        assert_eq!(skipped.skipped_serial_profiles, 1);
        assert_eq!(skipped.imported_telnet_profiles, 0);
        assert_eq!(skipped.skipped_telnet_profiles, 1);
        assert!(skipped_target.serial_profiles().is_empty());
        assert!(skipped_target.telnet_profiles().is_empty());
    }

    #[test]
    fn export_import_roundtrip_preserves_mosh_profiles_without_credentials() {
        let mut source = temp_store("mosh-profile-source");
        let profile = source
            .upsert_mosh_profile(SaveMoshProfileRequest {
                pre_connect_command: None,
                default_project_directory: Some("  ~/field notes  ".into()),
                id: Some("mosh-1".to_string()),
                name: "Roaming shell".to_string(),
                group: Some("Mobile".to_string()),
                notes: Some("Intermittent link".to_string()),
                icon: None,
                color: None,
                icon_background_color: None,
                host: "example.test".to_string(),
                ssh_port: 22,
                username: "alice".to_string(),
                auth: SavedAuth::Agent,
                proxy_chain: Vec::new(),
                server_executable: "mosh-server".to_string(),
                udp_host_override: None,
                udp_port: MoshUdpPortSelection::Automatic,
                ip_family: MoshIpFamily::Auto,
                prediction: MoshPredictionMode::Adaptive,
                locale: Some("en_US.UTF-8".to_string()),
                terminal: ConnectionTerminalOptions {
                    session_log_policy: ConnectionTerminalSessionLogPolicy::Automatic,
                    ..ConnectionTerminalOptions::default()
                },
                identity_agent: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: SshAlgorithmPreferences::default(),
            })
            .unwrap();
        let mosh_profiles_json =
            serde_json::to_string_pretty(&source.export_mosh_profiles_snapshot().unwrap()).unwrap();

        let bytes = export_connections_to_oxide(
            &source,
            &[],
            "secret!",
            OxideExportOptions {
                mosh_profiles_json: Some(mosh_profiles_json),
                ..OxideExportOptions::default()
            },
        )
        .unwrap();
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, _) = super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
            |_| {},
        )
        .unwrap();
        assert_eq!(metadata.mosh_profiles_count, Some(1));
        let preview = preview_oxide_import(
            &temp_store("mosh-profile-preview"),
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(preview.mosh_profiles_count, 1);

        let mut target = temp_store("mosh-profile-target");
        let imported = apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(imported.imported_mosh_profiles, 1);
        assert_eq!(target.mosh_profiles()[0].id, profile.id);
        assert_eq!(
            target.mosh_profiles()[0]
                .default_project_directory
                .as_deref(),
            Some("~/field notes")
        );
        assert_eq!(
            target.mosh_profiles()[0].notes.as_deref(),
            Some("Intermittent link")
        );
        assert!(matches!(target.mosh_profiles()[0].auth, SavedAuth::Agent));
        assert_eq!(
            target.mosh_profiles()[0].terminal.session_log_policy,
            ConnectionTerminalSessionLogPolicy::Automatic
        );
    }

    #[test]
    fn export_import_preserves_file_transfer_profiles_without_credentials() {
        const PASSWORD: &str = "standalone-sftp-archive-secret";
        let mut source = temp_store("standalone-sftp-profile-source");
        let mut request = crate::SaveStandaloneSftpProfileRequest {
            pre_connect_command: None,
            id: Some("sftp-archive".to_string()),
            name: "Archive endpoint".to_string(),
            group: Some("Storage".to_string()),
            notes: Some("Separate SFTP port".to_string()),
            icon: Some("server".to_string()),
            color: None,
            icon_background_color: None,
            host: "archive.example.test".to_string(),
            port: 2222,
            username: "backup".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from(PASSWORD)),
            },
            connect_timeout_seconds: 45,
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::Direct,
            proxy_command: None,
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            initial_remote_path: Some("/srv/archive".to_string()),
            transfer_mode: crate::StandaloneSftpTransferMode::LocalRemote,
            secondary_endpoint: None,
        };
        request.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.test".to_string(),
            port: 22,
            username: "jump".to_string(),
            auth: SavedAuth::Agent,
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        });
        source.upsert_standalone_sftp_profile(request).unwrap();
        let mut ftp = crate::FtpProfile::new(
            "TLS files".into(),
            "files.example.test".into(),
            "backup".into(),
            crate::FtpSecurity::ExplicitTls,
        );
        ftp.initial_path = "/archive".into();
        ftp.upstream_proxy = SavedUpstreamProxyPolicy::UseGlobal;
        source
            .upsert_ftp_profile(crate::SaveFtpProfileRequest {
                profile: ftp,
                password: Some(SecretString::from("ftp-archive-secret")),
                clear_password: false,
            })
            .unwrap();

        let snapshot_json = serde_json::to_string_pretty(
            &source.export_standalone_sftp_profiles_snapshot().unwrap(),
        )
        .unwrap();
        assert!(!snapshot_json.contains(PASSWORD));
        assert!(!snapshot_json.contains("oxide_conn_password_"));
        assert!(!snapshot_json.contains("ftp-archive-secret"));
        assert!(
            !snapshot_json.contains(
                source.ftp_profiles()[0]
                    .password_keychain_id
                    .as_deref()
                    .unwrap()
            )
        );

        let bytes = export_connections_to_oxide(
            &source,
            &[],
            "secret!",
            OxideExportOptions {
                standalone_sftp_profiles_json: Some(snapshot_json),
                ..OxideExportOptions::default()
            },
        )
        .unwrap();
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, _) = super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
            |_| {},
        )
        .unwrap();
        assert_eq!(metadata.standalone_sftp_profiles_count, Some(2));
        let preview = preview_oxide_import(
            &temp_store("standalone-sftp-profile-preview"),
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(preview.standalone_sftp_profiles_count, 2);

        let mut target = temp_store("standalone-sftp-profile-target");
        let imported = apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(imported.imported_standalone_sftp_profiles, 2);
        let ftp = &target.ftp_profiles()[0];
        assert_eq!(
            (
                &*ftp.host,
                &*ftp.username,
                &*ftp.initial_path,
                ftp.port,
                ftp.security
            ),
            (
                "files.example.test",
                "backup",
                "/archive",
                21,
                crate::FtpSecurity::ExplicitTls
            )
        );
        assert_eq!(ftp.upstream_proxy, SavedUpstreamProxyPolicy::UseGlobal);
        assert!(ftp.password_keychain_id.is_none());
        let imported_profile = &target.standalone_sftp_profiles()[0];
        assert_eq!(imported_profile.id, "sftp-archive");
        assert_eq!(imported_profile.port, 2222);
        assert_eq!(imported_profile.connect_timeout_seconds, 45);
        assert_eq!(
            imported_profile.initial_remote_path.as_deref(),
            Some("/srv/archive")
        );
        assert_eq!(imported_profile.proxy_chain.len(), 1);
        assert!(matches!(
            imported_profile.auth,
            SavedAuth::Password {
                keychain_id: None,
                ..
            }
        ));
    }

    #[test]
    fn export_import_roundtrip_preserves_remote_desktop_assets_without_credentials() {
        const CREDENTIAL: &str = "oxide-remote-desktop-secret";
        let mut source = temp_store("remote-desktop-profile-source");
        source
            .upsert_imported_connection(saved_connection("gateway-source", "SSH gateway"))
            .unwrap();
        source
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                id: Some("remote-1".to_string()),
                name: "Lab desktop".to_string(),
                group: Some("Lab".to_string()),
                notes: Some("Shared display".to_string()),
                protocol: RemoteDesktopProtocol::Vnc,
                host: "vnc.example.com".to_string(),
                port: 5900,
                username: Some("operator".to_string()),
                credential: Some(SecretString::from(CREDENTIAL)),
                ssh_gateway_connection_id: Some("gateway-source".to_string()),
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();
        let mut snapshot = source.export_remote_desktop_profiles_snapshot().unwrap();
        snapshot.tombstones.push(crate::DeletedConnectionTombstone {
            id: "removed-desktop".into(),
            deleted_at: Utc::now(),
        });
        let snapshot_json = serde_json::to_string_pretty(&snapshot).unwrap();
        assert!(!snapshot_json.contains(CREDENTIAL));
        assert!(!snapshot_json.contains("remote-desktop:remote-1"));

        let bytes = export_connections_to_oxide(
            &source,
            &["gateway-source".to_string()],
            "secret!",
            OxideExportOptions {
                remote_desktop_profiles_json: Some(snapshot_json),
                ..OxideExportOptions::default()
            },
        )
        .unwrap();
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, _) = super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
            |_| {},
        )
        .unwrap();
        assert_eq!(metadata.remote_desktop_profiles_count, Some(2));
        assert!(
            !serde_json::to_string(&metadata)
                .unwrap()
                .contains(CREDENTIAL)
        );
        let payload = decrypt_payload(&bytes, "secret!").unwrap();
        assert!(
            !payload
                .remote_desktop_profiles_json
                .as_deref()
                .unwrap()
                .contains(CREDENTIAL)
        );

        let preview = preview_oxide_import(
            &temp_store("remote-desktop-profile-preview"),
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(preview.remote_desktop_profiles_count, 2);

        let mut target = temp_store("remote-desktop-profile-target");
        let imported = apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(imported.imported_remote_desktop_profiles, 1);
        let imported_profile = &target.remote_desktop_profiles()[0];
        assert_eq!(imported_profile.id, "remote-1");
        assert_eq!(imported_profile.protocol, RemoteDesktopProtocol::Vnc);
        assert_eq!(imported_profile.host, "vnc.example.com");
        assert_eq!(imported_profile.notes.as_deref(), Some("Shared display"));
        assert!(imported_profile.credential_ref.is_none());
        assert_eq!(
            imported_profile.ssh_gateway_connection_id.as_deref(),
            Some(target.connections()[0].id.as_str())
        );

        let mut skipped_target = temp_store("remote-desktop-profile-skip-target");
        let skipped = apply_oxide_import_with_options(
            &mut skipped_target,
            &bytes,
            "secret!",
            OxideImportOptions {
                import_remote_desktop_profiles: false,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(skipped.imported_remote_desktop_profiles, 0);
        // Import counters describe live profiles; preview counts include deletions.
        assert_eq!(skipped.skipped_remote_desktop_profiles, 1);
        assert!(skipped_target.remote_desktop_profiles().is_empty());
    }

    #[test]
    fn legacy_oxide_payload_ignores_removed_raw_profile_sections() {
        // Older archives remain readable because removed sections deserialize as unknown fields.
        let payload: EncryptedPayload = serde_json::from_value(serde_json::json!({
            "version": 2,
            "connections": [],
            "raw_tcp_profiles_json": "{\"records\":[]}",
            "raw_udp_profiles_json": "{\"records\":[]}",
            "checksum": "legacy-checksum"
        }))
        .unwrap();

        let serialized = serde_json::to_value(payload).unwrap();
        assert_eq!(serialized["version"], 2);
        assert!(serialized.get("raw_tcp_profiles_json").is_none());
        assert!(serialized.get("raw_udp_profiles_json").is_none());
    }

    #[test]
    fn legacy_archive_privilege_credential_maps_kind_to_current_modes() {
        for (kind, expected_prompt_type, expected_response_mode) in [
            (
                "sudo_password",
                PrivilegePromptType::Sudo,
                PrivilegeResponseMode::PasswordOnly,
            ),
            (
                "two_stage_separate_input",
                PrivilegePromptType::Custom,
                PrivilegeResponseMode::PasswordThenTotp,
            ),
        ] {
            let credential: crate::oxide_file::EncryptedPrivilegeCredential =
                serde_json::from_value(serde_json::json!({
                    "id": "legacy",
                    "connectionId": "conn-1",
                    "label": "Legacy sudo",
                    "kind": kind,
                    "promptPatterns": ["[sudo]"],
                    "secret": "archive-secret",
                    "createdAt": "2026-01-01T00:00:00Z",
                    "updatedAt": "2026-01-01T00:00:00Z",
                }))
                .unwrap();
            assert_eq!(credential.prompt_type, expected_prompt_type, "{kind}");
            assert_eq!(credential.response_mode, expected_response_mode, "{kind}");
            assert_eq!(credential.prompt_patterns, vec!["[sudo]".to_string()]);
            assert!(credential.host_patterns.is_empty(), "{kind}");
            assert!(credential.second_factor_patterns.is_empty(), "{kind}");
            assert!(credential.totp_credential_id.is_none(), "{kind}");
            assert_eq!(
                credential.secret.as_deref().map(String::as_str),
                Some("archive-secret"),
                "{kind}"
            );
        }
    }

    #[test]
    fn encrypted_export_import_restores_privilege_credential_secret() {
        let mut source = temp_store("privilege-source");
        source
            .upsert_imported_connection(saved_connection("conn-1", "Prod"))
            .unwrap();
        source
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".to_string(),
                credential_id: Some("sudo-prod".to_string()),
                label: "sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: Some("deploy".to_string()),
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: Some(SecretString::from("sudo-secret")),
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap();

        source
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: crate::SSH_COMMON_PRIVILEGE_SCOPE_ID.into(),
                credential_id: Some("shared-sudo".into()),
                label: "Shared sudo".into(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: Some(SecretString::from("common-secret")),
                enabled: false,
                require_click_to_send: true,
            })
            .unwrap();
        assert!(
            export_privilege_credentials(
                &source,
                source.get("conn-1").unwrap(),
                &OxideExportOptions::default()
            )
            .unwrap()
            .is_empty()
        );

        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions {
                include_passwords: true,
                ..OxideExportOptions::default()
            },
        )
        .unwrap();
        let mut target = temp_store("privilege-target");
        apply_oxide_import_with_options(
            &mut target,
            &bytes,
            "secret!",
            OxideImportOptions {
                conflict_strategy: ImportConflictStrategy::Replace,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();
        let imported = target
            .connections()
            .into_iter()
            .find(|connection| connection.name == "Prod")
            .unwrap();

        assert_eq!(
            imported
                .privilege_credentials
                .iter()
                .map(|credential| credential.id.as_str())
                .collect::<Vec<_>>(),
            ["sudo-prod", "ssh-common:shared-sudo"]
        );
        let owners = [imported.id.clone()].into_iter().collect();
        let common = target
            .export_privilege_sync_records(&owners)
            .unwrap()
            .into_iter()
            .find(|record| record.metadata.id == "ssh-common:shared-sudo")
            .unwrap();
        assert!(!common.metadata.enabled);
        assert_eq!(common.secret.unwrap(), "common-secret");
        assert!(
            target
                .list_privilege_credentials(crate::SSH_COMMON_PRIVILEGE_SCOPE_ID)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            target
                .get_privilege_credential_secret(&imported.id, "sudo-prod")
                .unwrap(),
            "sudo-secret"
        );
    }

    #[test]
    fn privilege_export_respects_host_scope_and_only_referenced_totp() {
        let mut source = temp_store("privilege-host-export");
        source
            .upsert_imported_connection(saved_connection("conn-1", "Dev"))
            .unwrap();
        let save_totp = |store: &mut ConnectionStore, name: &str| {
            store
                .save_totp_credential(
                    None,
                    name,
                    Some(&SecretString::from("JBSWY3DPEHPK3PXP")),
                    Default::default(),
                    crate::totp::DEFAULT_TOTP_PROMPT,
                    true,
                )
                .unwrap()
        };
        let prod_totp = save_totp(&mut source, "prod otp");
        let shared_totp = save_totp(&mut source, "shared otp");
        let save_shared = |store: &mut ConnectionStore,
                           id: &str,
                           host_patterns: Vec<String>,
                           require_click_to_send: bool,
                           totp_credential_id: String| {
            store
                .save_privilege_credential(SavePrivilegeCredentialRequest {
                    connection_id: crate::SSH_COMMON_PRIVILEGE_SCOPE_ID.into(),
                    credential_id: Some(id.into()),
                    label: id.into(),
                    prompt_type: PrivilegePromptType::Sudo,
                    response_mode: PrivilegeResponseMode::PasswordThenTotp,
                    username_hint: None,
                    prompt_patterns: Vec::new(),
                    host_patterns,
                    second_factor_patterns: vec!["Verification code:".into()],
                    second_factor_user_hint: None,
                    totp_credential_id: Some(totp_credential_id),
                    secret: Some(SecretString::from("first-factor")),
                    enabled: true,
                    require_click_to_send,
                })
                .unwrap();
        };
        save_shared(
            &mut source,
            "prod-only",
            vec!["prod-*".into()],
            false,
            prod_totp.clone(),
        );
        save_shared(
            &mut source,
            "shared",
            vec!["example.*".into()],
            false,
            shared_totp.clone(),
        );

        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions {
                include_passwords: true,
                ..OxideExportOptions::default()
            },
        )
        .unwrap();
        let payload = decrypt_payload(&bytes, "secret!").unwrap();
        let exported = payload
            .connections
            .iter()
            .flat_map(|connection| &connection.privilege_credentials)
            .collect::<Vec<_>>();
        assert_eq!(
            exported
                .iter()
                .map(|credential| credential.id.as_str())
                .collect::<Vec<_>>(),
            ["ssh-common:shared"]
        );
        assert_eq!(
            payload
                .totp_credentials
                .iter()
                .map(|credential| credential.id.as_str())
                .collect::<Vec<_>>(),
            [shared_totp.as_str()]
        );
        assert_eq!(
            payload
                .portable_secrets
                .iter()
                .filter_map(|secret| {
                    serde_json::from_str::<crate::CredentialTarget>(&secret.id).ok()
                })
                .filter_map(|target| match target.owner {
                    crate::CredentialOwner::Totp(id) => Some(id),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            std::slice::from_ref(&shared_totp)
        );

        let mut target = temp_store("privilege-host-export-target");
        apply_oxide_import_with_options(
            &mut target,
            &bytes,
            "secret!",
            OxideImportOptions {
                conflict_strategy: ImportConflictStrategy::Replace,
                import_portable_secrets: true,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();
        let imported = target
            .connections()
            .into_iter()
            .find(|connection| connection.name == "Dev")
            .unwrap();
        let shared = imported
            .privilege_credentials
            .iter()
            .find(|credential| credential.id == "ssh-common:shared")
            .expect("host-compatible shared credential");
        assert_eq!(
            shared.totp_credential_id.as_deref(),
            Some(shared_totp.as_str())
        );
        assert!(!shared.require_click_to_send);
        assert!(
            target
                .totp_binding(Some(&shared_totp))
                .unwrap()
                .resolve()
                .is_ok()
        );
        assert!(
            target
                .totp_credentials()
                .iter()
                .all(|credential| credential.id != prod_totp)
        );
    }

    #[test]
    fn managed_key_archive_supports_store_restore_and_file_extraction() {
        let mut source = temp_store("managed-source");
        let private_key = generated_private_key_text();
        let managed_key = source
            .create_managed_ssh_key_from_text(
                SecretString::from(private_key.clone()),
                Some("Deploy key".to_string()),
                None,
            )
            .unwrap();
        let mut connection = saved_connection("conn-1", "Prod");
        connection.auth = SavedAuth::ManagedKey {
            key_id: managed_key.id,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        };
        connection.proxy_chain.clear();
        source.upsert_imported_connection(connection).unwrap();

        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions::default(),
        )
        .unwrap();
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let (metadata, _) = super::super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            &mut OxideBatchDecryptionContext::new("secret!").unwrap(),
            |_| {},
        )
        .unwrap();
        assert_eq!(metadata.managed_key_count, Some(1));
        let payload = decrypt_payload(&bytes, "secret!").unwrap();
        assert!(matches!(
            payload.connections[0].auth,
            EncryptedAuth::Key {
                managed_key: Some(_),
                embedded_key: Some(_),
                ..
            }
        ));

        let mut target = temp_store("managed-target");
        let result = apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();

        assert_eq!(result.imported, 1);
        let keys = target.managed_ssh_keys();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].name, "Deploy key");
        let imported = target.connections().first().unwrap();
        assert!(matches!(
            &imported.auth,
            SavedAuth::ManagedKey { key_id, .. } if key_id == &keys[0].id
        ));
        let restored_key = target
            .resolve_managed_ssh_key_private_key(&keys[0].id)
            .unwrap();
        assert_eq!(restored_key.expose_secret(), private_key);
        let mut target = temp_store("managed-fallback-target");
        let result = apply_oxide_import_with_options(
            &mut target,
            &bytes,
            "secret!",
            OxideImportOptions {
                restore_managed_keys: false,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();

        assert_eq!(result.imported, 1);
        assert!(target.managed_ssh_keys().is_empty());
        let imported = target.connections().first().unwrap();
        let SavedAuth::Key { key_path, .. } = &imported.auth else {
            panic!("disabled managed key restore should extract a key file");
        };
        assert_eq!(
            Path::new(key_path).parent().unwrap(),
            crate::ssh_paths::default_ssh_dir().join("imported")
        );
        assert_eq!(fs::read_to_string(key_path).unwrap(), private_key);
        fs::remove_file(key_path).unwrap();
    }

    #[test]
    fn batch_encryption_context_keeps_files_independent_and_compatible() {
        let source = temp_store("batch-encryption-source");
        let context = OxideBatchEncryptionContext::new("secret!").unwrap();
        let mut first_progress = Vec::new();
        let first = export_connections_to_oxide_with_context_and_progress(
            &source,
            &[],
            OxideExportOptions {
                description: Some("first".to_string()),
                app_settings_json: Some(r#"{"general":{"language":"en"}}"#.to_string()),
                ..OxideExportOptions::default()
            },
            &context,
            |stage, _, _| first_progress.push(stage.to_string()),
        )
        .unwrap();
        let second = export_connections_to_oxide_with_context_and_progress(
            &source,
            &[],
            OxideExportOptions {
                description: Some("second".to_string()),
                app_settings_json: Some(r#"{"general":{"language":"zh-CN"}}"#.to_string()),
                ..OxideExportOptions::default()
            },
            &context,
            |_, _, _| {},
        )
        .unwrap();

        let first_file = OxideFile::from_bytes(&first).unwrap();
        let second_file = OxideFile::from_bytes(&second).unwrap();
        assert_eq!(first_file.salt, second_file.salt);
        assert_ne!(first_file.nonce, second_file.nonce);
        assert!(
            first_progress
                .iter()
                .any(|stage| stage == "reusing_derived_key")
        );
        assert!(!first_progress.iter().any(|stage| stage == "deriving_key"));

        let payload = decrypt_payload(&first, "secret!").unwrap();
        assert_eq!(
            payload.app_settings_json.as_deref(),
            Some(r#"{"general":{"language":"en"}}"#)
        );
    }

    #[test]
    fn batch_encryption_context_rejects_short_passwords_before_derivation() {
        assert!(matches!(
            OxideBatchEncryptionContext::new("short"),
            Err(OxideFileError::PasswordTooShort)
        ));
    }

    #[test]
    fn batch_decryption_context_reuses_matching_salt_and_supports_legacy_salts() {
        let source = temp_store("batch-decryption-source");
        let encryption_context = OxideBatchEncryptionContext::new("secret!").unwrap();
        let first = export_connections_to_oxide_with_context_and_progress(
            &source,
            &[],
            OxideExportOptions {
                app_settings_json: Some(r#"{"general":{"language":"en"}}"#.to_string()),
                ..OxideExportOptions::default()
            },
            &encryption_context,
            |_, _, _| {},
        )
        .unwrap();
        let second = export_connections_to_oxide_with_context_and_progress(
            &source,
            &[],
            OxideExportOptions {
                app_settings_json: Some(r#"{"general":{"language":"zh-CN"}}"#.to_string()),
                ..OxideExportOptions::default()
            },
            &encryption_context,
            |_, _, _| {},
        )
        .unwrap();
        let legacy = export_connections_to_oxide(
            &source,
            &[],
            "secret!",
            OxideExportOptions {
                app_settings_json: Some(r#"{"general":{"language":"fr"}}"#.to_string()),
                ..OxideExportOptions::default()
            },
        )
        .unwrap();

        let mut decryption_context = OxideBatchDecryptionContext::new("secret!").unwrap();
        let mut first_stages = Vec::new();
        preview_oxide_import_with_context_and_progress(
            &source,
            &first,
            &mut decryption_context,
            ImportConflictStrategy::Replace,
            |stage, _, _| first_stages.push(stage.to_string()),
        )
        .unwrap();
        let mut second_stages = Vec::new();
        preview_oxide_import_with_context_and_progress(
            &source,
            &second,
            &mut decryption_context,
            ImportConflictStrategy::Replace,
            |stage, _, _| second_stages.push(stage.to_string()),
        )
        .unwrap();
        let mut legacy_stages = Vec::new();
        preview_oxide_import_with_context_and_progress(
            &source,
            &legacy,
            &mut decryption_context,
            ImportConflictStrategy::Replace,
            |stage, _, _| legacy_stages.push(stage.to_string()),
        )
        .unwrap();

        assert!(first_stages.iter().any(|stage| stage == "deriving_key"));
        assert!(
            second_stages
                .iter()
                .any(|stage| stage == "reusing_derived_key")
        );
        assert!(legacy_stages.iter().any(|stage| stage == "deriving_key"));
    }

    #[test]
    fn import_planning_renames_collisions_and_replaces_only_first_duplicate() {
        let mut store = temp_store("replace-duplicate");
        store
            .upsert_imported_connection(grouped_saved_connection("conn-1", "Prod", None))
            .unwrap();

        let payload = vec![
            encrypted_agent_connection("Prod", "one.example.com"),
            encrypted_agent_connection("Prod", "two.example.com"),
        ];

        let renamed = plan_import(&store, &payload[..1], ImportConflictStrategy::Rename);
        assert!(matches!(
            renamed.first(),
            Some(PlannedImportAction::Rename(name)) if name == "Prod (Copy)"
        ));
        let plans = plan_import(&store, &payload, ImportConflictStrategy::Replace);
        assert!(matches!(
            plans.first(),
            Some(PlannedImportAction::Replace(id)) if id == "conn-1"
        ));
        assert!(matches!(
            plans.get(1),
            Some(PlannedImportAction::Rename(name)) if name == "Prod (Copy)"
        ));
        let merges = plan_import(&store, &payload, ImportConflictStrategy::Merge);
        assert!(matches!(
            merges.as_slice(),
            [
                PlannedImportAction::Merge(id),
                PlannedImportAction::Rename(name),
            ] if id == "conn-1" && name == "Prod (Copy)"
        ));
    }

    fn grouped_saved_connection(id: &str, name: &str, group: Option<&str>) -> SavedConnection {
        let mut connection = saved_connection(id, name);
        connection.group = group.map(str::to_string);
        connection
    }

    fn grouped_payload_connection(
        name: &str,
        group: Option<&str>,
        source_id: Option<&str>,
    ) -> EncryptedConnection {
        let mut connection = encrypted_agent_connection(name, "new.example.com");
        connection.group = group.map(str::to_string);
        connection.source_connection_id = source_id.map(str::to_string);
        connection
    }

    #[test]
    fn import_planning_treats_a_name_in_another_group_as_a_new_connection() {
        let mut store = temp_store("same-name-other-group");
        store
            .upsert_imported_connection(grouped_saved_connection("conn-1", "master", Some("Spark")))
            .unwrap();
        let payload = [grouped_payload_connection("master", Some("Trino"), None)];

        for strategy in [
            ImportConflictStrategy::Rename,
            ImportConflictStrategy::Skip,
            ImportConflictStrategy::Replace,
            ImportConflictStrategy::Merge,
        ] {
            let plans = plan_import(&store, &payload, strategy);
            assert!(
                matches!(plans.as_slice(), [PlannedImportAction::Import]),
                "{strategy:?}"
            );
        }
    }

    #[test]
    fn import_planning_keeps_same_group_conflicts_and_ungrouped_equivalence() {
        let mut store = temp_store("same-name-same-group");
        store
            .upsert_imported_connection(grouped_saved_connection("spark", "master", Some("Spark")))
            .unwrap();
        store
            .upsert_imported_connection(grouped_saved_connection("plain", "edge", None))
            .unwrap();
        for group in [None, Some("  "), Some("Ungrouped"), Some("未分组")] {
            let payload = [
                grouped_payload_connection("master", Some("Spark"), None),
                grouped_payload_connection("edge", group, None),
            ];
            let plans = plan_import(&store, &payload, ImportConflictStrategy::Merge);

            assert!(
                matches!(
                    plans.as_slice(),
                    [PlannedImportAction::Merge(first), PlannedImportAction::Merge(second)]
                        if first == "spark" && second == "plain"
                ),
                "group={group:?}: {plans:?}"
            );
        }
    }

    #[test]
    fn import_planning_follows_a_connection_moved_to_another_group() {
        let mut store = temp_store("moved-group");
        store
            .upsert_imported_connection(grouped_saved_connection("conn-1", "master", Some("Old")))
            .unwrap();
        let moved = [grouped_payload_connection(
            "master",
            Some("New"),
            Some("conn-1"),
        )];
        let renamed = [grouped_payload_connection(
            "worker",
            Some("New"),
            Some("conn-1"),
        )];

        assert!(matches!(
            plan_import(&store, &moved, ImportConflictStrategy::Merge).as_slice(),
            [PlannedImportAction::Merge(id)] if id == "conn-1"
        ));
        assert!(
            matches!(
                plan_import(&store, &renamed, ImportConflictStrategy::Merge).as_slice(),
                [PlannedImportAction::Import]
            ),
            "the source id alone must not retarget a differently named connection"
        );

        for strategy in [
            ImportConflictStrategy::Merge,
            ImportConflictStrategy::Replace,
        ] {
            let mut payload = [
                grouped_payload_connection("master", Some("New"), Some("conn-1")),
                grouped_payload_connection("master", Some("New"), Some("other")),
            ];
            let plans = plan_import(&store, &payload, strategy);
            let updates_existing = match strategy {
                ImportConflictStrategy::Merge => {
                    matches!(plans.first(), Some(PlannedImportAction::Merge(id)) if id == "conn-1")
                }
                ImportConflictStrategy::Replace => {
                    matches!(plans.first(), Some(PlannedImportAction::Replace(id)) if id == "conn-1")
                }
                _ => unreachable!(),
            };
            assert!(updates_existing, "{strategy:?}: {plans:?}");
            assert!(
                matches!(plans.get(1), Some(PlannedImportAction::Rename(name)) if name == "master (Copy)"),
                "{strategy:?}: {plans:?}"
            );

            payload.swap(0, 1);
            let plans = plan_import(&store, &payload, strategy);
            assert!(
                matches!(plans.as_slice(), [PlannedImportAction::Import, PlannedImportAction::Rename(name)] if name == "master (Copy)"),
                "{strategy:?}, reversed archive: {plans:?}"
            );
        }
    }

    #[test]
    fn import_planning_allows_one_name_across_groups_inside_an_archive() {
        let store = temp_store("archive-same-name");
        let payload = [
            grouped_payload_connection("master", Some("Spark"), None),
            grouped_payload_connection("master", Some("Trino"), None),
            grouped_payload_connection("master", Some("Trino"), None),
        ];

        let plans = plan_import(&store, &payload, ImportConflictStrategy::Merge);

        assert!(matches!(
            plans.as_slice(),
            [
                PlannedImportAction::Import,
                PlannedImportAction::Import,
                PlannedImportAction::Rename(name),
            ] if name == "master (Copy)"
        ));
    }

    #[test]
    fn import_keeps_same_named_connections_from_different_groups_visible() {
        let mut source = temp_store("same-name-source");
        for (id, group) in [("spark", "Spark"), ("trino", "Trino")] {
            source
                .upsert_imported_connection(grouped_saved_connection(id, "master", Some(group)))
                .unwrap();
        }
        let bytes = export_connections_to_oxide(
            &source,
            &["spark".to_string(), "trino".to_string()],
            "secret!",
            OxideExportOptions::default(),
        )
        .unwrap();
        let mut target = temp_store("same-name-target");
        target
            .upsert_imported_connection(grouped_saved_connection(
                "local-spark",
                "master",
                Some("Spark"),
            ))
            .unwrap();

        let result = apply_oxide_import_with_options(
            &mut target,
            &bytes,
            "secret!",
            OxideImportOptions {
                conflict_strategy: ImportConflictStrategy::Merge,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();

        assert_eq!(result.merged, 1);
        assert_eq!(result.imported, 2);
        let mut placed: Vec<_> = target
            .connections()
            .iter()
            .map(|connection| (connection.name.as_str(), connection.group.as_deref()))
            .collect();
        placed.sort();
        assert_eq!(
            placed,
            [("master", Some("Spark")), ("master", Some("Trino"))]
        );
    }

    #[test]
    fn export_converts_legacy_jump_host_to_proxy_chain() {
        let mut source = temp_store("legacy-jump-export");
        let mut jump = saved_connection("jump-1", "Jump");
        jump.host = "jump.example.com".to_string();
        jump.username = "jump".to_string();
        jump.proxy_chain.clear();
        source.upsert_imported_connection(jump).unwrap();

        let mut target = saved_connection("target-1", "Target");
        target.proxy_chain.clear();
        target.options.jump_host = Some("jump-1".to_string());
        source.upsert_imported_connection(target).unwrap();

        let bytes = export_connections_to_oxide(
            &source,
            &["target-1".to_string()],
            "secret!",
            OxideExportOptions::default(),
        )
        .unwrap();
        let payload = decrypt_payload(&bytes, "secret!").unwrap();
        let exported = payload.connections.first().unwrap();

        assert_eq!(exported.proxy_chain.len(), 1);
        assert_eq!(exported.proxy_chain[0].host, "jump.example.com");
        assert_eq!(exported.proxy_chain[0].username, "jump");
        assert_eq!(exported.options.jump_host.as_deref(), Some("jump-1"));
    }

    #[test]
    fn upstream_proxy_export_import_preserves_metadata_without_secret() {
        let mut source = temp_store("upstream-proxy-source");
        let mut connection = saved_connection("conn-1", "Prod");
        connection.proxy_chain.clear();
        connection.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
            proxy: SavedUpstreamProxyConfig {
                protocol: SavedUpstreamProxyProtocol::Socks5,
                host: "proxy.example.com".to_string(),
                port: 1080,
                auth: SavedUpstreamProxyAuth::Password {
                    username: "proxy-user".to_string(),
                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("proxy-secret")),
                },
                remote_dns: true,
                no_proxy: "localhost,*.internal".to_string(),
            },
        };
        source.upsert_imported_connection(connection).unwrap();

        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions::default(),
        )
        .unwrap();
        let payload = decrypt_payload(&bytes, "secret!").unwrap();
        let exported = payload.connections.first().unwrap();

        match &exported.upstream_proxy {
            EncryptedUpstreamProxyPolicy::Custom { proxy } => {
                assert_eq!(proxy.host, "proxy.example.com");
                assert!(matches!(
                    proxy.auth,
                    EncryptedUpstreamProxyAuth::Password { ref username }
                        if username == "proxy-user"
                ));
            }
            other => panic!("unexpected upstream proxy policy: {other:?}"),
        }
        let payload_json = serde_json::to_string(&payload).unwrap();
        assert!(!payload_json.contains("proxy-secret"));
        assert!(!payload_json.contains("keychain_id"));

        let mut target = temp_store("upstream-proxy-target");
        apply_oxide_import(
            &mut target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        let imported = target.connections().first().unwrap();
        match &imported.upstream_proxy {
            SavedUpstreamProxyPolicy::Custom { proxy } => {
                assert_eq!(proxy.host, "proxy.example.com");
                assert!(matches!(
                    &proxy.auth,
                    SavedUpstreamProxyAuth::Password {
                        username,
                        keychain_id: None,
                        plaintext_password: None,
                    } if username == "proxy-user"
                ));
            }
            other => panic!("unexpected imported upstream proxy policy: {other:?}"),
        }
    }

    #[test]
    fn shared_login_archive_without_managed_keys_preserves_only_shared_references() {
        let mut source = temp_store("preflight-managed-key-excluded");
        let managed_key = source
            .create_managed_ssh_key_from_text(
                SecretString::from(generated_private_key_text()),
                Some("Deploy key".to_string()),
                None,
            )
            .unwrap();
        let mut connection = saved_connection("conn-1", "Prod");
        connection.auth = SavedAuth::ManagedKey {
            key_id: managed_key.id,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        };
        connection.proxy_chain.clear();
        source.upsert_imported_connection(connection).unwrap();

        let result = preflight_export(&source, &["conn-1".to_string()], false, false, 0);

        assert!(!result.can_export);
        assert_eq!(result.managed_key_count, 1);
        assert_eq!(result.blocked_managed_key_connections, vec!["Prod"]);
        let result = preflight_export(&source, &["conn-1".to_string()], false, true, 0);

        assert!(result.can_export);
        assert_eq!(result.managed_key_count, 1);
        assert!(result.blocked_managed_key_connections.is_empty());

        let login = source
            .save_ssh_login_credential(
                None,
                "Reusable key",
                source.get("conn-1").unwrap().auth.clone(),
                None,
            )
            .unwrap();
        source
            .set_connection_auth(
                "conn-1",
                SavedAuth::Shared {
                    credential_id: login.id.clone(),
                },
            )
            .unwrap();
        let ids = ["conn-1".to_string()];
        assert!(preflight_export(&source, &ids, false, false, 0).can_export);
        let plugin_archive = export_connections_to_oxide_for_plugin(
            &source,
            &ids,
            "archive-pass",
            OxideExportOptions {
                embed_keys: true,
                include_managed_keys: true,
                include_managed_key_passphrases: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        let payload = decrypt_payload(&plugin_archive, "archive-pass").unwrap();
        assert!(
            matches!(&payload.ssh_login_credentials[..], [item] if item.id == login.id &&
            matches!(&item.auth, EncryptedAuth::ManagedKeyReference { fingerprint: Some(fingerprint), .. }
                if fingerprint == &managed_key.fingerprint))
        );
        let mut via_jump = saved_connection("via-jump", "Via jump");
        via_jump.auth = SavedAuth::Agent;
        via_jump.options.jump_host = Some(ids[0].clone());
        let via_ids = [via_jump.id.clone()];
        for (embedded_route, expected_keys) in [(true, 0), (false, 1)] {
            if !embedded_route {
                via_jump.proxy_chain.clear();
            }
            source.upsert_imported_connection(via_jump.clone()).unwrap();
            assert_eq!(
                preflight_export(&source, &via_ids, false, false, 0).managed_key_count,
                expected_keys,
                "embedded route: {embedded_route}"
            );
        }
        let archive = export_connections_to_oxide(
            &source,
            &ids,
            "archive-pass",
            OxideExportOptions {
                include_managed_keys: false,
                ..Default::default()
            },
        )
        .unwrap();
        let mut target = temp_store("metadata-only-shared-managed");
        apply_oxide_import(
            &mut target,
            &archive,
            "archive-pass",
            ImportConflictStrategy::Rename,
        )
        .unwrap();
        let key_id = target
            .ssh_login_credential(&login.id)
            .unwrap()
            .auth
            .managed_key_id()
            .unwrap();
        assert!(target.managed_ssh_key_metadata(key_id).is_err());
        assert!(target.managed_ssh_keys().is_empty());
        assert_eq!(
            target.connections()[0].auth.shared_credential_id(),
            Some(login.id.as_str())
        );
    }

    #[test]
    fn import_options_filter_selection_and_skip_forward_persistence() {
        let mut source = temp_store("selected-source");
        source
            .upsert_imported_connection(saved_connection("conn-1", "Prod"))
            .unwrap();
        source
            .upsert_imported_connection(saved_connection("conn-2", "Staging"))
            .unwrap();
        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string(), "conn-2".to_string()],
            "secret!",
            OxideExportOptions {
                forwards: vec![
                    OxideForwardRecord {
                        id: Some("forward-prod".to_string()),
                        connection_id: "conn-1".to_string(),
                        forward_type: "local".to_string(),
                        bind_address: "127.0.0.1".to_string(),
                        bind_port: 8080,
                        target_host: "127.0.0.1".to_string(),
                        target_port: 80,
                        description: Some("prod".to_string()),
                        auto_start: true,
                        tunnel: None,
                    },
                    OxideForwardRecord {
                        id: Some("forward-staging".to_string()),
                        connection_id: "conn-2".to_string(),
                        forward_type: "remote".to_string(),
                        bind_address: "127.0.0.1".to_string(),
                        bind_port: 9090,
                        target_host: "127.0.0.1".to_string(),
                        target_port: 90,
                        description: Some("staging".to_string()),
                        auto_start: false,
                        tunnel: None,
                    },
                ],
                ..OxideExportOptions::default()
            },
        )
        .unwrap();

        let mut target = temp_store("selected-target");
        let result = apply_oxide_import_with_options(
            &mut target,
            &bytes,
            "secret!",
            OxideImportOptions {
                selected_names: Some(vec!["Prod".to_string()]),
                import_forwards: false,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();

        assert_eq!(result.imported, 1);
        assert_eq!(target.connections().len(), 1);
        assert_eq!(target.connections()[0].name, "Prod");
        assert_eq!(result.imported_forwards, 0);
        assert_eq!(result.skipped_forwards, 1);
        assert!(result.forward_records.is_empty());
    }

    #[test]
    fn replace_and_merge_import_report_forward_owner_operations_and_keep_local_host_tool_overrides()
    {
        use oxideterm_settings::{HostToolChange::Enabled, HostToolId::Gpu};
        let imported_connect_timeout_seconds = 120;
        let existing_connect_timeout_seconds = 60;
        let mut source = temp_store("forward-op-source");
        let mut source_connection = saved_connection("conn-1", "Prod");
        source_connection.options.connect_timeout_seconds = Some(imported_connect_timeout_seconds);
        source_connection.options.ssh_tools.ide = false;
        source_connection.options.ssh_tools.host_tools = false;
        source_connection
            .options
            .host_tool_overrides
            .set(Gpu, Enabled(Some(true)))
            .unwrap();
        let portable =
            export_connection(&source, &source_connection, &Default::default(), Vec::new())
                .unwrap();
        assert!(portable.options.host_tool_overrides.is_empty());
        source
            .upsert_imported_connection(source_connection)
            .unwrap();
        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions {
                forwards: vec![OxideForwardRecord {
                    id: Some("forward-1".to_string()),
                    connection_id: "conn-1".to_string(),
                    forward_type: "local".to_string(),
                    bind_address: "127.0.0.1".to_string(),
                    bind_port: 8080,
                    target_host: "127.0.0.1".to_string(),
                    target_port: 80,
                    description: None,
                    auto_start: true,
                    tunnel: None,
                }],
                ..OxideExportOptions::default()
            },
        )
        .unwrap();

        let mut existing_connection = saved_connection("existing", "Prod");
        existing_connection.options.ssh_tools.sftp = false;
        existing_connection
            .options
            .host_tool_overrides
            .set(Gpu, Enabled(Some(false)))
            .unwrap();
        let mut replace_target = temp_store("forward-op-replace");
        replace_target
            .upsert_imported_connection(existing_connection.clone())
            .unwrap();
        let replaced = apply_oxide_import(
            &mut replace_target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Replace,
        )
        .unwrap();
        assert_eq!(
            replaced.forward_replace_owner_ids,
            vec!["existing".to_string()]
        );
        assert!(replaced.forward_merge_owner_ids.is_empty());
        assert_eq!(
            replace_target.get("existing").unwrap().options.ssh_tools,
            crate::ConnectionSshTools {
                ide: false,
                host_tools: false,
                ..Default::default()
            }
        );

        let mut merge_target = temp_store("forward-op-merge");
        existing_connection.options.connect_timeout_seconds =
            Some(existing_connect_timeout_seconds);
        merge_target
            .upsert_imported_connection(existing_connection)
            .unwrap();
        let merged = apply_oxide_import(
            &mut merge_target,
            &bytes,
            "secret!",
            ImportConflictStrategy::Merge,
        )
        .unwrap();
        assert_eq!(merged.forward_merge_owner_ids, vec!["existing".to_string()]);
        assert!(merged.forward_replace_owner_ids.is_empty());
        for store in [&replace_target, &merge_target] {
            assert_eq!(
                store
                    .get("existing")
                    .unwrap()
                    .options
                    .host_tool_overrides
                    .get(Gpu)
                    .enabled,
                Some(false)
            );
        }
        assert_eq!(
            merge_target.get("existing").unwrap().options.ssh_tools,
            crate::ConnectionSshTools {
                sftp: false,
                ide: false,
                host_tools: false,
                ..Default::default()
            }
        );
        assert_eq!(
            merge_target
                .get("existing")
                .unwrap()
                .options
                .connect_timeout_seconds,
            Some(imported_connect_timeout_seconds)
        );
    }

    #[test]
    fn import_portable_secrets_default_skip_and_opt_in_import() {
        let mut source = temp_store("portable-source");
        source
            .upsert_imported_connection(saved_connection("conn-1", "Prod"))
            .unwrap();
        let bytes = export_connections_to_oxide(
            &source,
            &["conn-1".to_string()],
            "secret!",
            OxideExportOptions {
                portable_secrets: vec![EncryptedPortableSecret {
                    kind: "ai_provider_key".to_string(),
                    id: "deepseek".to_string(),
                    secret: Zeroizing::new("sk-test".to_string()),
                }],
                ..OxideExportOptions::default()
            },
        )
        .unwrap();

        let mut default_target = temp_store("portable-default-target");
        let skipped = apply_oxide_import_with_options(
            &mut default_target,
            &bytes,
            "secret!",
            OxideImportOptions::default(),
        )
        .unwrap();
        assert_eq!(skipped.imported_portable_secrets, 0);
        assert_eq!(skipped.skipped_portable_secrets, 1);
        assert!(skipped.portable_secrets.is_empty());

        let mut opt_in_target = temp_store("portable-opt-in-target");
        let imported = apply_oxide_import_with_options(
            &mut opt_in_target,
            &bytes,
            "secret!",
            OxideImportOptions {
                import_portable_secrets: true,
                ..OxideImportOptions::default()
            },
        )
        .unwrap();
        assert_eq!(imported.imported_portable_secrets, 1);
        assert_eq!(imported.skipped_portable_secrets, 0);
        assert_eq!(imported.portable_secrets.len(), 1);
    }

    fn encrypted_agent_connection(name: &str, host: &str) -> EncryptedConnection {
        EncryptedConnection {
            source_connection_id: None,
            name: name.to_string(),
            group: None,
            notes: None,
            host: host.to_string(),
            port: 22,
            username: "me".to_string(),
            auth: EncryptedAuth::Agent,
            color: None,
            icon_background_color: None,
            icon: None,
            tags: Vec::new(),
            options: ConnectionOptions::default(),
            upstream_proxy: EncryptedUpstreamProxyPolicy::UseGlobal,
            proxy_chain: Vec::new(),
            forwards: Vec::new(),
            privilege_credentials: Vec::new(),
        }
    }

    #[test]
    fn merge_options_preserves_sftp_policy_and_project_directory() {
        let imported = ConnectionOptions {
            open_sftp_on_connect: true,
            ..Default::default()
        };
        assert!(merge_options(ConnectionOptions::default(), imported, false).open_sftp_on_connect);

        let existing = ConnectionOptions {
            open_sftp_on_connect: true,
            default_project_directory: Some("/old".into()),
            ..Default::default()
        };
        assert!(
            merge_options(existing.clone(), ConnectionOptions::default(), false)
                .open_sftp_on_connect
        );

        let disabled = ConnectionOptions {
            disable_sftp_on_connect: true,
            default_project_directory: Some("/new".into()),
            ..Default::default()
        };
        let merged = merge_options(existing, disabled, false);
        let merged = merge_options(merged, ConnectionOptions::default(), false);
        assert_eq!(merged.default_project_directory.as_deref(), Some("/new"));
        assert_eq!(
            merged.sftp_on_connect_policy(),
            crate::ConnectionSftpOnConnectPolicy::Disabled
        );
    }
}
