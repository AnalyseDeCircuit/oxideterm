mod tests {
    use std::{fs, path::PathBuf};

    use rand10::{rand_core::UnwrapErr, rngs::SysRng};
    use russh::keys::ssh_key::{HashAlg, LineEnding};
    use russh::keys::{Algorithm, PrivateKey, PublicKeyBase64};

    use super::*;

    #[test]
    fn sftp_on_connect_policy_preserves_legacy_json_and_resolves_global_default() {
        use ConnectionSftpOnConnectPolicy::{Disabled, Enabled, Inherit};

        for (json, policy, expected) in [
            (r#"{}"#, Inherit, [false, true]),
            (r#"{"open_sftp_on_connect":false}"#, Inherit, [false, true]),
            (r#"{"open_sftp_on_connect":true}"#, Enabled, [true, true]),
            (
                r#"{"disable_sftp_on_connect":true}"#,
                Disabled,
                [false, false],
            ),
            (
                r#"{"open_sftp_on_connect":true,"disable_sftp_on_connect":true}"#,
                Enabled,
                [true, true],
            ),
        ] {
            let mut options: ConnectionOptions = serde_json::from_str(json).unwrap();
            assert_eq!(options.sftp_on_connect_policy(), policy, "{json}");
            assert_eq!(
                [false, true].map(|global| options.resolves_open_sftp_on_connect(global)),
                expected,
                "{json}",
            );

            options.set_sftp_on_connect_policy(policy);
            let saved = serde_json::to_value(options).unwrap();
            assert_eq!(
                saved.get("open_sftp_on_connect"),
                (policy == Enabled).then_some(&serde_json::Value::Bool(true))
            );
            assert_eq!(
                saved.get("disable_sftp_on_connect"),
                (policy == Disabled).then_some(&serde_json::Value::Bool(true))
            );
            let restored: ConnectionOptions = serde_json::from_value(saved).unwrap();
            assert_eq!(restored.sftp_on_connect_policy(), policy, "{json}");
        }
    }

    #[test]
    fn legacy_store_loads_without_et_and_reopens_saved_et_transport_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        fs::write(
            &path,
            br#"{"version":1,"connections":[],"groups":[],"recent":[]}"#,
        )
        .unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        assert!(store.et_profiles().is_empty());

        store
            .upsert_et_profile(SaveEtProfileRequest {
                id: Some("shell-et".into()),
                name: "Persistent shell".into(),
                group: Some("Servers".into()),
                notes: None,
                icon: None,
                color: None,
                icon_background_color: None,
                host: "shell.example.test".into(),
                ssh_port: 222,
                username: "ops".into(),
                auth: SavedAuth::Agent,
                proxy_chain: Vec::new(),
                et_port: 2100,
                et_host_override: Some("edge.example.test".into()),
                server_executable: "etterminal".into(),
                server_fifo: None,
                ip_family: EtIpFamily::Ipv6,
                disconnect_timeout_secs: Some(120),
                jumphost: None,
                tunnels: Vec::new(),
                reverse_tunnels: vec![SavedEtTunnel {
                    id: "service".into(),
                    source: SavedEtTunnelEndpoint::Tcp {
                        host: None,
                        port: 9000,
                    },
                    destination: SavedEtTunnelEndpoint::Unix {
                        path: "/tmp/service.sock".into(),
                    },
                    environment_variable: None,
                }],
                identity_agent: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: Default::default(),
                terminal: Default::default(),
                pre_connect_command: None,
                post_connect_command: Some("cd /srv".into()),
                default_project_directory: Some("  /srv/project  ".into()),
            })
            .unwrap();
        assert!(store.mark_et_profile_used("shell-et").unwrap());
        drop(store);

        let mut reloaded = ConnectionStore::load(&path).unwrap();
        let profile = reloaded.get_et_profile("shell-et").unwrap();
        assert_eq!(
            (profile.ssh_port, profile.et_port, profile.ip_family),
            (222, 2100, EtIpFamily::Ipv6)
        );
        assert_eq!(
            profile.et_host_override.as_deref(),
            Some("edge.example.test")
        );
        assert_eq!(profile.group.as_deref(), Some("Servers"));
        assert_eq!(profile.post_connect_command.as_deref(), Some("cd /srv"));
        assert_eq!(
            profile.default_project_directory.as_deref(),
            Some("/srv/project")
        );
        assert_eq!(
            profile.reverse_tunnels[0].destination,
            SavedEtTunnelEndpoint::Unix {
                path: "/tmp/service.sock".into(),
            }
        );
        assert!(profile.last_used_at.is_some());

        let mut update = reloaded.export_et_profiles_snapshot().unwrap();
        update.records[0].default_project_directory = None;
        reloaded.apply_et_profiles_snapshot(update).unwrap();
        let updated = reloaded.get_et_profile("shell-et").unwrap();
        assert_eq!(updated.default_project_directory, None);
        assert_eq!(updated.post_connect_command.as_deref(), Some("cd /srv"));

        assert!(reloaded.delete_et_profile("shell-et").unwrap());
        let snapshot = reloaded.export_et_profiles_snapshot().unwrap();
        assert_eq!(snapshot.tombstones[0].id, "shell-et");
    }

    fn temp_store_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "oxideterm-connection-store-{name}-{}.json",
            Uuid::new_v4()
        ))
    }

    fn request(id: &str, auth: SavedAuth) -> SaveConnectionRequest {
        SaveConnectionRequest {
            pre_connect_command: None,
            totp_credential_id: None,
            id: Some(id.to_string()),
            name: "Home".to_string(),
            group: None,
            notes: None,
            host: "192.168.1.2".to_string(),
            port: 22,
            username: "me".to_string(),
            auth,
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            color: None,
            icon_background_color: None,
            icon: None,
            tags: Vec::new(),
            connect_timeout_seconds: DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
            keep_alive_interval_seconds: DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS,
            keep_alive_count_max: DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX,
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            x11_forwarding: ConnectionX11ForwardingOptions::default(),
            dedicated_new_terminal_connection: false,
            open_sftp_on_connect: false,
            ssh_channel_strategy: SshChannelStrategy::default(),
            post_connect_command: None,
            default_project_directory: None,
            disable_remote_env_detection: false,
            terminal: ConnectionTerminalOptions::default(),
        }
    }

    #[test]
    fn shared_login_promotion_rotation_and_deletion_preserve_other_endpoint_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        let password = |value: &str| SavedAuth::Password {
            empty_password: false,
            keychain_id: None,
            plaintext_password: Some(SecretString::from(value.to_string())),
        };
        store
            .upsert(request(
                "origin",
                SavedAuth::with_kerberos_preferred(
                    password("first-test-value"),
                    Some("host/origin".into()),
                    false,
                ),
            ))
            .unwrap();
        let identity = store.saved_ssh_identity("origin").unwrap();
        let c = store
            .promote_ssh_login_credential(
                LoginProfileKind::Ssh,
                "origin",
                ConnectionCredentialSlot::Primary,
                identity,
                "Fleet",
            )
            .unwrap();
        let binding = SavedAuth::Shared {
            credential_id: c.id.clone(),
        };
        let mut second = request("second", binding.clone());
        second.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            host: "jump.internal".into(),
            port: 22,
            username: "ops".into(),
            auth: binding,
            totp_credential_id: None,
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: Default::default(),
        });
        store.upsert(second).unwrap();
        let origin = store.get("origin").unwrap();
        assert_eq!(
            origin.auth.gssapi_options(),
            Some((Some("host/origin"), false))
        );
        assert_eq!(origin.auth.shared_credential_id(), Some(c.id.as_str()));
        assert_eq!(
            store
                .get_saved_auth_password(&c.auth)
                .unwrap()
                .expose_secret(),
            "first-test-value"
        );
        let renamed = store
            .save_ssh_login_credential(Some(&c), "Fleet renamed", c.auth.clone(), None)
            .unwrap();
        assert_eq!(renamed.revision, c.revision);
        let current = store
            .save_ssh_login_credential(
                Some(&renamed),
                "Fleet renamed",
                password("rotated-test-value"),
                None,
            )
            .unwrap();
        assert!(
            store
                .save_ssh_login_credential(
                    Some(&renamed),
                    "Stale",
                    password("obsolete-test-value"),
                    None
                )
                .is_err()
        );
        store.delete("origin").unwrap();
        let usage = store
            .ssh_login_credential_usage(&c.id)
            .into_iter()
            .map(|e| (e.id, e.slot))
            .collect::<Vec<_>>();
        assert_eq!(
            usage,
            [
                ("second", ConnectionCredentialSlot::Primary),
                ("second", ConnectionCredentialSlot::ProxyHop { index: 0 })
            ]
        );
        assert!(
            store
                .delete_ssh_login_credential(&c.id, &current.revision)
                .is_err()
        );
        let reloaded = ConnectionStore::load_read_only(store.path()).unwrap();
        let restored = reloaded.ssh_login_credential(&c.id).unwrap();
        assert_eq!(restored.revision, current.revision);
        let auth = restored.auth.clone();
        assert_eq!(
            store
                .get_saved_auth_password(&auth)
                .unwrap()
                .expose_secret(),
            "rotated-test-value"
        );
        assert!(
            store
                .get_saved_auth_password_optional(&c.auth)
                .unwrap()
                .is_none()
        );
        store.delete("second").unwrap();
        store.keychain.fail_next_delete_for_tests();
        store
            .delete_ssh_login_credential(&c.id, &current.revision)
            .unwrap();
        let committed = ConnectionStore::load_read_only(store.path()).unwrap();
        assert!(committed.ssh_login_credential(&c.id).is_none());
        assert_eq!(
            committed.data.pending_keychain_cleanup,
            collect_keychain_ids_for_auth(&auth)
        );
        assert_eq!(
            store
                .get_saved_auth_password(&auth)
                .unwrap()
                .expose_secret(),
            "rotated-test-value"
        );
        store.retry_persisted_keychain_cleanup().unwrap();
        assert!(
            store
                .get_saved_auth_password_optional(&auth)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn stale_ssh_edit_cannot_reenable_remote_env_detection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut editor = ConnectionStore::load(&path).unwrap();
        let mut edit = request("target", SavedAuth::Agent);
        editor.upsert(edit.clone()).unwrap();
        let revision = editor.get("target").unwrap().profile_revision();

        // CLI and MCP build a full request before the other window saves.
        let mut other = ConnectionStore::load(&path).unwrap();
        let mut settings = edit.clone();
        settings.disable_remote_env_detection = true;
        other.upsert(settings).unwrap();
        edit.name = "Renamed".into();
        assert!(
            editor
                .update_ssh_at_revision(edit.clone(), revision)
                .is_err()
        );
        let saved = ConnectionStore::load_read_only(&path).unwrap();
        let current = saved.get("target").unwrap();
        assert_eq!(current.name, "Home");
        assert!(current.options.disable_remote_env_detection);

        edit.disable_remote_env_detection = true;
        editor
            .update_ssh_at_revision(edit, current.profile_revision())
            .unwrap();
        let saved = ConnectionStore::load_read_only(&path).unwrap();
        let current = saved.get("target").unwrap();
        assert_eq!(current.name, "Renamed");
        assert!(current.options.disable_remote_env_detection);
    }

    #[test]
    fn ssh_launch_reader_keeps_only_the_effective_route_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        let shared = |id: &str| SavedAuth::Shared {
            credential_id: id.into(),
        };
        for id in ["unused", "target", "gateway", "embedded"] {
            store.data.ssh_login_credentials.push(SshLoginCredential {
                id: id.into(),
                name: id.into(),
                revision: format!("{id}-v1"),
                auth: SavedAuth::Agent,
                identity_agent: None,
                expects_secret: false,
            });
            store
                .data
                .totp_credentials
                .push(crate::totp::TotpCredential {
                    id: id.into(),
                    name: id.into(),
                    parameters: Default::default(),
                    prompt_pattern: "OTP".into(),
                    prevent_reuse: true,
                    enabled: true,
                    updated_at: Utc::now(),
                    secret_revision: format!("{id}-v1"),
                    secret_reference: format!("totp:{id}"),
                });
        }
        for id in ["target", "gateway"] {
            let mut profile = request(id, shared(id));
            profile.totp_credential_id = Some(id.into());
            store.upsert(profile).unwrap();
        }
        let target = store
            .data
            .connections
            .iter_mut()
            .find(|c| c.id == "target")
            .unwrap();
        target.options.jump_host = Some("gateway".into());
        target.auth = SavedAuth::KerberosPreferred {
            fallback: Box::new(shared("target")),
            server_identity: None,
            delegate_credentials: false,
        };
        let check = |store: &ConnectionStore, via: &str| {
            let reader = store.launch_reader(LaunchProfile::Ssh("target"));
            assert_eq!(
                reader
                    .ssh_login_credentials()
                    .iter()
                    .map(|c| c.id.as_str())
                    .collect::<Vec<_>>(),
                ["target", via]
            );
            assert_eq!(
                reader
                    .totp_credentials()
                    .iter()
                    .map(|c| c.id.as_str())
                    .collect::<Vec<_>>(),
                ["target", via]
            );
            assert_eq!(
                reader.saved_ssh_identity("target").unwrap(),
                store.saved_ssh_identity("target").unwrap()
            );
        };
        check(&store, "gateway");
        let target = store
            .data
            .connections
            .iter_mut()
            .find(|c| c.id == "target")
            .unwrap();
        let hop: SavedProxyHop = serde_json::from_value(serde_json::json!({
            "host": "proxy.example", "username": "relay", "auth": shared("embedded"),
            "totp_credential_id": "embedded"
        }))
        .unwrap();
        target.proxy_chain = vec![hop.clone(), hop];
        check(&store, "embedded");
    }

    #[test]
    fn saved_ssh_identity_rejects_stale_edits_after_a_gateway_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut editor = ConnectionStore::load(&path).unwrap();
        editor.upsert(request("gateway", SavedAuth::Agent)).unwrap();
        editor.upsert(request("target", SavedAuth::Agent)).unwrap();
        let mut target = editor.get("target").unwrap().clone();
        target.options.jump_host = Some("gateway".into());
        editor.upsert_imported_connection(target).unwrap();
        let original = editor.saved_ssh_identity("target").unwrap();
        let mut other = ConnectionStore::load(&path).unwrap();
        let mut gateway = request("gateway", SavedAuth::Agent);
        gateway.host = "replacement.example".into();
        other.upsert(gateway).unwrap();

        let mut stale = request("target", SavedAuth::Agent);
        stale.host = "stale.example".into();
        assert!(
            editor
                .upsert_confirmed_profile_edit(stale, Some(original))
                .is_err()
        );
        assert!(
            editor
                .with_confirmed_ssh_identity::<()>("target", original, |_| {
                    panic!("stale SSH identity reached the credential writer");
                })
                .is_err()
        );
        let persisted = ConnectionStore::load_read_only(&path).unwrap();
        let actual = persisted.get("target").unwrap();
        assert_eq!(actual.host, "192.168.1.2");
        assert_eq!(actual.options.jump_host.as_deref(), Some("gateway"));
        assert_eq!(editor.get("gateway").unwrap().host, "replacement.example");
    }

    #[test]
    fn explicit_empty_password_survives_sync_without_credentials() {
        let mut source = load_empty_store("empty-password-sync-source");
        let mut target = load_empty_store("empty-password-sync-target");
        let mut old = request(
            "empty",
            SavedAuth::Password {
                empty_password: false,
                keychain_id: None,
                plaintext_password: Some(SecretString::from("old-test-password")),
            },
        );
        old.name = "empty".into();
        target.upsert(old).unwrap();
        for empty in [false, true] {
            let id = if empty { "empty" } else { "missing" };
            let mut entry = request(
                id,
                SavedAuth::Password {
                    empty_password: empty,
                    keychain_id: None,
                    plaintext_password: None,
                },
            );
            entry.name = id.into();
            entry.proxy_chain.push(
                serde_json::from_value(serde_json::json!({
                    "host": "jump.example.test", "username": "jump",
                    "auth": { "type": "password", "empty_password": empty }
                }))
                .unwrap(),
            );
            source.upsert(entry).unwrap();
        }
        let snapshot = source.export_saved_connections_snapshot().unwrap();
        let snapshot = serde_json::from_slice(&serde_json::to_vec(&snapshot).unwrap()).unwrap();
        target
            .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Merge)
            .unwrap();
        assert!(target.get("empty").unwrap().auth.uses_empty_password());
        assert!(!target.get("missing").unwrap().auth.uses_empty_password());
        assert!(
            target.get("empty").unwrap().proxy_chain[0]
                .auth
                .uses_empty_password()
        );
        assert!(
            !target.get("missing").unwrap().proxy_chain[0]
                .auth
                .uses_empty_password()
        );
        assert!(matches!(
            target.get("empty").unwrap().auth,
            SavedAuth::Password {
                keychain_id: None,
                plaintext_password: None,
                ..
            }
        ));
        assert_eq!(
            target
                .get_saved_auth_password(&target.get("empty").unwrap().auth)
                .unwrap()
                .expose_secret(),
            ""
        );
        assert!(
            target
                .get_saved_auth_password(&target.get("missing").unwrap().auth)
                .is_err()
        );
    }

    #[test]
    fn connection_notes_are_optional_multiline_metadata_and_not_searchable() {
        let mut store = load_empty_store("connection-notes");
        let mut with_notes = request("conn-notes", SavedAuth::Agent);
        with_notes.notes = Some("  Rack B\nOwned by Network Operations  ".to_string());
        let info = store.upsert(with_notes).unwrap();

        assert_eq!(
            info.notes.as_deref(),
            Some("Rack B\nOwned by Network Operations")
        );
        assert!(!info.matches_search_query("Network Operations"));

        let saved = store.get("conn-notes").unwrap();
        let mut legacy_value = serde_json::to_value(saved).unwrap();
        legacy_value.as_object_mut().unwrap().remove("notes");
        let legacy: SavedConnection = serde_json::from_value(legacy_value).unwrap();
        assert!(legacy.notes.is_none());
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("notes")
                .is_none()
        );
        assert!(
            serde_json::to_value(ConnectionInfo::from(&legacy))
                .unwrap()
                .get("notes")
                .is_none()
        );
    }

    fn mosh_request(id: &str, auth: SavedAuth) -> SaveMoshProfileRequest {
        SaveMoshProfileRequest {
            pre_connect_command: None,
            default_project_directory: None,
            id: Some(id.to_string()),
            name: "Mobile shell".to_string(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            host: "mosh.example.test".to_string(),
            ssh_port: 22,
            username: "me".to_string(),
            auth,
            proxy_chain: Vec::new(),
            server_executable: "mosh-server".to_string(),
            udp_host_override: None,
            udp_port: MoshUdpPortSelection::Automatic,
            ip_family: MoshIpFamily::Auto,
            prediction: MoshPredictionMode::Adaptive,
            locale: None,
            terminal: ConnectionTerminalOptions::default(),
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        }
    }

    fn standalone_sftp_request(id: &str, auth: SavedAuth) -> SaveStandaloneSftpProfileRequest {
        SaveStandaloneSftpProfileRequest {
            pre_connect_command: None,
            id: Some(id.to_string()),
            name: "Archive SFTP".to_string(),
            group: Some("Storage".to_string()),
            notes: Some("  Separate file endpoint  ".to_string()),
            icon: Some("server".to_string()),
            color: None,
            icon_background_color: None,
            host: "sftp.example.test".to_string(),
            port: 2222,
            username: "archive".to_string(),
            auth,
            connect_timeout_seconds: 45,
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            initial_remote_path: Some(" /srv/archive ".to_string()),
            transfer_mode: StandaloneSftpTransferMode::LocalRemote,
            secondary_endpoint: None,
        }
    }

    #[test]
    fn shared_login_agent_rotation_exports_the_new_endpoint_for_targets_and_hops() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(directory.path().join("connections.json")).unwrap();
        let mut source = request("source", SavedAuth::Agent);
        source.identity_agent = Some("$SOURCE_AGENT".into());
        source.agent_forwarding = true;
        store.upsert(source).unwrap();
        let login = store
            .promote_ssh_login_credential(
                LoginProfileKind::Ssh,
                "source",
                ConnectionCredentialSlot::Primary,
                store.saved_ssh_identity("source").unwrap(),
                "Operators",
            )
            .unwrap();
        assert_eq!(login.identity_agent.as_deref(), Some("$SOURCE_AGENT"));

        let mut consumer = request("consumer", SavedAuth::KeyboardInteractive);
        consumer.proxy_chain.push(serde_json::from_value(serde_json::json!({
            "host": "hop.test", "username": "ops", "auth": { "type": "shared", "credential_id": login.id },
            "identity_agent": "$OLD_HOP_AGENT", "agent_forwarding": true,
            "agent_forwarding_socket": "$HOP_FORWARD_AGENT"
        })).unwrap());
        store.upsert(consumer).unwrap();
        let changed = store
            .save_ssh_login_credential(
                Some(&login),
                "Operators",
                SavedAuth::Agent,
                Some("$NEW_AGENT".into()),
            )
            .unwrap();
        assert_ne!(login.revision, changed.revision);
        let saved = ConnectionStore::load_read_only(store.path()).unwrap();
        let exported = crate::export_connections_to_ssh_config(
            saved.connections(),
            saved.ssh_login_credentials(),
        );
        let selectors: Vec<_> = exported
            .content
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("IdentityAgent "))
            .collect();
        assert_eq!(selectors, ["$NEW_AGENT", "$NEW_AGENT"]);
        let mut forwarded: Vec<_> = exported
            .content
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("ForwardAgent "))
            .collect();
        forwarded.sort_unstable();
        assert_eq!(forwarded, ["$HOP_FORWARD_AGENT", "$SOURCE_AGENT"]);
    }

    #[test]
    fn shared_login_sftp_secondary_promotion_and_mosh_usage_protect_the_same_credential() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(directory.path().join("connections.json")).unwrap();
        let mut sftp = standalone_sftp_request("files", SavedAuth::Agent);
        sftp.transfer_mode = StandaloneSftpTransferMode::RemoteRemote;
        sftp.secondary_endpoint = Some(StandaloneSftpEndpoint::new(
            "mirror.example",
            2222,
            "mirror",
            SavedAuth::KeyboardInteractive,
        ));
        store.upsert_standalone_sftp_profile(sftp).unwrap();
        let kind = LoginProfileKind::SecondarySftp;
        let credential = store
            .promote_ssh_login_credential(
                kind,
                "files",
                ConnectionCredentialSlot::Primary,
                store.login_promotion_identity(kind, "files").unwrap(),
                "Mirror login",
            )
            .unwrap();
        assert_eq!(credential.auth, SavedAuth::KeyboardInteractive);
        let profile = store.get_standalone_sftp_profile("files").unwrap();
        assert_eq!(profile.auth, SavedAuth::Agent);
        let shared = profile.secondary_endpoint.as_ref().unwrap().auth.clone();
        assert_eq!(shared.shared_credential_id(), Some(credential.id.as_str()));
        store
            .upsert_mosh_profile(mosh_request("mobile", shared))
            .unwrap();
        let uses = store
            .ssh_login_credential_usage(&credential.id)
            .into_iter()
            .map(|e| (e.kind, e.host))
            .collect::<Vec<_>>();
        assert_eq!(
            uses,
            [
                (LoginProfileKind::Mosh, "mosh.example.test"),
                (kind, "mirror.example")
            ]
        );
        store.delete_standalone_sftp_profile("files").unwrap();
        assert!(
            store
                .delete_ssh_login_credential(&credential.id, &credential.revision)
                .is_err()
        );
        store.delete_mosh_profile("mobile").unwrap();
        store
            .delete_ssh_login_credential(&credential.id, &credential.revision)
            .unwrap();
        assert!(
            ConnectionStore::load_read_only(store.path())
                .unwrap()
                .ssh_login_credential(&credential.id)
                .is_none()
        );
    }

    fn load_empty_store(name: &str) -> ConnectionStore {
        ConnectionStore::load(temp_store_path(name)).expect("store should load")
    }

    #[test]
    fn plugin_sync_preserves_unknown_config_and_restores_only_local_credentials() {
        let mut source = load_empty_store("plugin-sync-source");
        let now = Utc::now();
        source
            .save_plugin_profile_credentials(
                PluginConnectionProfile {
                    id: "custom".into(),
                    plugin_id: "uninstalled.provider".into(),
                    type_id: "future-device".into(),
                    name: "Custom device".into(),
                    group: Some("Lab".into()),
                    config: [(
                        "future/settings".into(),
                        serde_json::json!({"nested":[1,true,"keep"]}),
                    )]
                    .into(),
                    credential_refs: Default::default(),
                    created_at: now,
                    updated_at: now,
                    last_used_at: None,
                },
                [(
                    "auth/token".into(),
                    SecretString::from("plugin-sync-secret\nsecond-line"),
                )]
                .into(),
            )
            .unwrap();
        let snapshot = source.export_saved_connections_snapshot().unwrap();
        assert_eq!(
            snapshot.plugin_profiles[0].credential_refs,
            [("auth/token".into(), None)].into()
        );
        source.mark_plugin_profile_used("custom").unwrap();
        assert_eq!(
            source.export_saved_connections_snapshot().unwrap().revision,
            snapshot.revision
        );
        let selection = CredentialSyncSelection {
            plugin_connection_ids: ["custom".into()].into(),
            ..Default::default()
        };
        let secrets = source.export_sync_credentials(&selection, None).unwrap();
        let mut target = load_empty_store("plugin-sync-target");
        let mut incoming = snapshot.clone();
        incoming.plugin_profiles[0]
            .credential_refs
            .insert("auth/token".into(), Some("foreign-device-reference".into()));
        target
            .apply_saved_connections_snapshot(incoming, SavedConnectionsConflictStrategy::Merge)
            .unwrap();
        assert_eq!(
            target.plugin_profiles()[0].credential_refs["auth/token"],
            None
        );
        let mut staged = target
            .prepare_profile_credentials(&secrets, &selection, &mut None)
            .unwrap();
        target.save().unwrap();
        target.commit_profile_credentials(&mut staged).unwrap();
        let reference = target.plugin_profiles()[0].credential_refs["auth/token"]
            .clone()
            .unwrap();
        assert_ne!(
            Some(&reference),
            source.plugin_profiles()[0].credential_refs["auth/token"].as_ref()
        );
        assert_eq!(
            target.plugin_connection_credentials("custom").unwrap()["auth/token"].expose_secret(),
            "plugin-sync-secret\nsecond-line"
        );
        target
            .apply_saved_connections_snapshot(
                snapshot.clone(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        let saved = ConnectionStore::load(target.path()).unwrap();
        assert_eq!(
            saved.plugin_profiles()[0].config["future/settings"],
            serde_json::json!({"nested":[1,true,"keep"]})
        );
        assert_eq!(
            saved.plugin_profiles()[0].credential_refs["auth/token"].as_ref(),
            Some(&reference)
        );

        // An obsolete credential slot is preserved without being read by an older provider.
        target.data.plugin_profiles[0].credential_refs.insert(
            "future/token".into(),
            Some("missing-obsolete-reference".into()),
        );
        let known = target
            .plugin_connection_credentials_for_fields("custom", |field| field == "auth/token")
            .unwrap();
        assert_eq!(
            known.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["auth/token"]
        );
        assert_eq!(
            known["auth/token"].expose_secret(),
            "plugin-sync-secret\nsecond-line"
        );

        let mut cleared = source.plugin_profiles()[0].clone();
        cleared.credential_refs.insert("auth/token".into(), None);
        source.save_plugin_profile(cleared).unwrap();
        let clears = source.export_sync_credentials(&selection, None).unwrap();
        let mut staged = target
            .prepare_profile_credentials(&clears, &selection, &mut None)
            .unwrap();
        assert_eq!(staged.summary.cleared, 1);
        target.save().unwrap();
        target.commit_profile_credentials(&mut staged).unwrap();
        assert!(target.keychain.get_optional(&reference).unwrap().is_none());
        source.delete_plugin_profile("custom").unwrap();
        target
            .apply_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        target
            .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Merge)
            .unwrap();
        assert!(target.plugin_profiles().is_empty());
        assert_eq!(
            target
                .export_saved_connections_snapshot()
                .unwrap()
                .plugin_tombstones[0]
                .id,
            "custom"
        );
    }

    #[test]
    fn plugin_connections_persist_edit_group_and_delete_with_isolated_credentials() {
        let mut store = load_empty_store("plugin-connections");
        let now = Utc::now();
        let profile = PluginConnectionProfile {
            id: "plugin-one".into(),
            plugin_id: "example.provider".into(),
            type_id: "device".into(),
            name: "Device one".into(),
            group: Some("Lab".into()),
            config: [
                ("root/host".into(), serde_json::json!("localhost")),
                (
                    "root/password".into(),
                    serde_json::json!("must-not-persist"),
                ),
            ]
            .into(),
            credential_refs: Default::default(),
            created_at: now,
            updated_at: now,
            last_used_at: None,
        };
        store
            .save_plugin_profile_credentials(
                profile,
                [(
                    "root/password".into(),
                    SecretString::from("private-token\nsecond-line"),
                )]
                .into(),
            )
            .unwrap();
        let first_ref = store.plugin_profiles()[0].credential_refs["root/password"]
            .clone()
            .unwrap();
        assert_eq!(
            store.plugin_connection_credentials("plugin-one").unwrap()["root/password"]
                .expose_secret(),
            "private-token\nsecond-line"
        );
        let metadata = serde_json::to_value(&store.data).unwrap();
        assert_eq!(
            metadata["plugin_profiles"][0]["config"],
            serde_json::json!({"root/host":"localhost"})
        );
        assert!(!metadata.to_string().contains("private-token"));
        let mut second = store.plugin_profiles()[0].clone();
        second.id = "plugin-two".into();
        second.name = "Device two".into();
        second.credential_refs.clear();
        store
            .save_plugin_profile_credentials(
                second,
                [("root/password".into(), SecretString::from("second-token"))].into(),
            )
            .unwrap();
        let mut first = store.plugin_profiles()[0].clone();
        first.name = "Renamed device".into();
        first
            .config
            .insert("root/host".into(), serde_json::json!("device.local"));
        store
            .save_plugin_profile_credentials(
                first,
                [(
                    "root/password".into(),
                    SecretString::from("replacement-token"),
                )]
                .into(),
            )
            .unwrap();
        assert!(store.keychain.get_optional(&first_ref).unwrap().is_none());
        store
            .move_session_assets_to_group(
                &[],
                &[],
                &[],
                &[],
                &[],
                &[],
                &[],
                &[],
                &[],
                &["plugin-one".into()],
                Some("Lab/Devices"),
            )
            .unwrap();
        let reloaded = ConnectionStore::load(&store.path).unwrap();
        let saved = reloaded
            .plugin_profiles()
            .iter()
            .find(|p| p.id == "plugin-one")
            .unwrap();
        assert_eq!(
            (
                &saved.name,
                saved.group.as_deref(),
                &saved.config["root/host"]
            ),
            (
                &"Renamed device".to_string(),
                Some("Lab/Devices"),
                &serde_json::json!("device.local")
            )
        );
        let replacement_ref = saved.credential_refs["root/password"].clone().unwrap();
        store.delete_plugin_profile("plugin-one").unwrap();
        assert_eq!(
            store
                .plugin_profiles()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["plugin-two"]
        );
        assert!(
            store
                .keychain
                .get_optional(&replacement_ref)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store.plugin_connection_credentials("plugin-two").unwrap()["root/password"]
                .expose_secret(),
            "second-token"
        );
    }

    #[test]
    fn standalone_sftp_persists_references_and_loads_redacted_runtime_secrets() {
        const PRIMARY_SECRET: &str = "standalone-primary-secret";
        const HOP_SECRET: &str = "standalone-hop-secret";
        const PROXY_SECRET: &str = "standalone-proxy-secret";
        const COMMAND_SECRET: &str = "standalone-command-secret";
        const SECONDARY_SECRET: &str = "standalone-secondary-secret";

        let mut store = load_empty_store("standalone-sftp-secrets");
        let mut invalid = standalone_sftp_request(
            "sftp-invalid",
            SavedAuth::Password {
                empty_password: false,

                keychain_id: Some("standalone-invalid-keychain-id".to_string()),
                plaintext_password: Some(SecretString::from(PRIMARY_SECRET)),
            },
        );
        invalid.connect_timeout_seconds = 0;
        assert!(store.upsert_standalone_sftp_profile(invalid).is_err());
        assert!(
            store
                .keychain
                .get("standalone-invalid-keychain-id")
                .is_err()
        );

        let mut request = standalone_sftp_request(
            "sftp-1",
            SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from(PRIMARY_SECRET)),
            },
        );
        request.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.test".to_string(),
            port: 22,
            username: "jump".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from(HOP_SECRET)),
            },
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        });
        request.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
            proxy: SavedUpstreamProxyConfig {
                protocol: SavedUpstreamProxyProtocol::Socks5,
                host: "proxy.example.test".to_string(),
                port: 1080,
                auth: SavedUpstreamProxyAuth::Password {
                    username: "proxy-user".to_string(),
                    keychain_id: None,
                    plaintext_password: Some(SecretString::from(PROXY_SECRET)),
                },
                remote_dns: true,
                no_proxy: String::new(),
            },
        };
        request.proxy_command = Some(SavedProxyCommand {
            keychain_id: None,
            plaintext_command: Some(SecretString::from(COMMAND_SECRET)),
        });
        request.transfer_mode = StandaloneSftpTransferMode::RemoteRemote;
        request.secondary_endpoint = Some(StandaloneSftpEndpoint {
            host: "mirror.example.test".to_string(),
            port: 2200,
            username: "mirror".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from(SECONDARY_SECRET)),
            },
            connect_timeout_seconds: 50,
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::Direct,
            proxy_command: None,
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            initial_remote_path: Some(" /srv/mirror ".to_string()),
        });

        let request_debug = format!("{request:?}");
        for secret in [
            PRIMARY_SECRET,
            HOP_SECRET,
            PROXY_SECRET,
            COMMAND_SECRET,
            SECONDARY_SECRET,
        ] {
            assert!(!request_debug.contains(secret));
        }
        let (profile, immediate_secrets) = store
            .upsert_standalone_sftp_profile_with_runtime_secrets(request)
            .unwrap();
        assert_eq!(profile.notes.as_deref(), Some("Separate file endpoint"));
        assert_eq!(profile.initial_remote_path.as_deref(), Some("/srv/archive"));
        assert_eq!(profile.connect_timeout_seconds, 45);
        assert_eq!(
            profile
                .secondary_endpoint
                .as_ref()
                .and_then(|endpoint| endpoint.initial_remote_path.as_deref()),
            Some("/srv/mirror")
        );

        let serialized = serde_json::to_string(&profile).unwrap();
        let immediate_debug = format!("{immediate_secrets:?}");
        for secret in [
            PRIMARY_SECRET,
            HOP_SECRET,
            PROXY_SECRET,
            COMMAND_SECRET,
            SECONDARY_SECRET,
        ] {
            assert!(!serialized.contains(secret));
            assert!(!immediate_debug.contains(secret));
        }

        let loaded = store
            .load_standalone_sftp_profile_runtime_secrets("sftp-1")
            .unwrap();
        assert_eq!(loaded.auth.as_ref().unwrap(), PRIMARY_SECRET);
        assert_eq!(loaded.proxy_chain[0].as_ref().unwrap(), HOP_SECRET);
        assert_eq!(loaded.upstream_proxy.as_ref().unwrap(), PROXY_SECRET);
        assert_eq!(loaded.proxy_command.as_ref().unwrap(), COMMAND_SECRET);
        assert_eq!(
            loaded
                .secondary_endpoint
                .as_ref()
                .and_then(|endpoint| endpoint.auth.as_ref())
                .unwrap(),
            SECONDARY_SECRET
        );

        let mut snapshot = store.export_standalone_sftp_profiles_snapshot().unwrap();
        let portable_json = serde_json::to_string(&snapshot).unwrap();
        for secret in [
            PRIMARY_SECRET,
            HOP_SECRET,
            PROXY_SECRET,
            COMMAND_SECRET,
            SECONDARY_SECRET,
        ] {
            assert!(!portable_json.contains(secret));
        }
        snapshot.records[0].auth = SavedAuth::with_kerberos_preferred(
            snapshot.records[0].auth.clone(),
            Some("host/sftp.example.test".to_string()),
            true,
        );
        snapshot.records[0].notes = Some("Synced metadata".to_string());
        snapshot.records[0].updated_at += Duration::seconds(1);
        assert_eq!(
            store
                .apply_standalone_sftp_profiles_snapshot(snapshot)
                .unwrap(),
            1
        );
        let loaded_after_sync = store
            .load_standalone_sftp_profile_runtime_secrets("sftp-1")
            .unwrap();
        assert_eq!(loaded_after_sync.auth.as_ref().unwrap(), PRIMARY_SECRET);
        assert_eq!(
            store.standalone_sftp_profiles()[0].auth.gssapi_options(),
            Some((Some("host/sftp.example.test"), true))
        );
        assert_eq!(
            loaded_after_sync.proxy_chain[0].as_ref().unwrap(),
            HOP_SECRET
        );
        assert_eq!(
            loaded_after_sync.upstream_proxy.as_ref().unwrap(),
            PROXY_SECRET
        );
        assert_eq!(
            loaded_after_sync.proxy_command.as_ref().unwrap(),
            COMMAND_SECRET
        );
        assert_eq!(
            loaded_after_sync
                .secondary_endpoint
                .as_ref()
                .and_then(|endpoint| endpoint.auth.as_ref())
                .unwrap(),
            SECONDARY_SECRET
        );
        let profile = store.get_standalone_sftp_profile("sftp-1").unwrap();
        let keychain_ids = collect_standalone_sftp_keychain_ids(profile);

        let mut legacy_value = serde_json::to_value(profile).unwrap();
        legacy_value.as_object_mut().unwrap().remove("version");
        legacy_value
            .as_object_mut()
            .unwrap()
            .remove("connect_timeout_seconds");
        legacy_value
            .as_object_mut()
            .unwrap()
            .remove("transfer_mode");
        legacy_value
            .as_object_mut()
            .unwrap()
            .remove("secondary_endpoint");
        let legacy: StandaloneSftpProfile = serde_json::from_value(legacy_value).unwrap();
        assert_eq!(legacy.version, CONFIG_VERSION);
        assert_eq!(
            legacy.transfer_mode,
            StandaloneSftpTransferMode::LocalRemote
        );
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("transfer_mode")
                .is_none()
        );
        assert_eq!(
            legacy.connect_timeout_seconds,
            DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS
        );
        let mut default_timeout = profile.clone();
        default_timeout.connect_timeout_seconds = DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS;
        assert!(
            serde_json::to_value(default_timeout)
                .unwrap()
                .get("connect_timeout_seconds")
                .is_none()
        );

        assert!(store.delete_standalone_sftp_profile("sftp-1").unwrap());
        assert!(store.get_standalone_sftp_profile("sftp-1").is_none());
        for keychain_id in keychain_ids {
            assert!(store.keychain.get(&keychain_id).is_err());
        }
    }

    #[test]
    fn ssh_tools_omit_defaults_and_deserialize_partial_settings() {
        use crate::ConnectionSshTools;

        let legacy: ConnectionOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.ssh_tools.disabled_count(), 0);
        assert!(legacy.ssh_tools.host_tools);
        let restricted: ConnectionSshTools =
            serde_json::from_str(r#"{"host_tools":false}"#).unwrap();
        assert_eq!(restricted.disabled_count(), 1);
        assert_eq!(
            serde_json::to_value(restricted).unwrap(),
            serde_json::json!({"host_tools": false})
        );
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("ssh_tools")
                .is_none()
        );

        let options: ConnectionOptions = serde_json::from_str(
            r#"{"ssh_tools":{"sftp":false,"port_forwarding":false},"open_sftp_on_connect":true}"#,
        )
        .unwrap();
        assert_eq!(
            options.ssh_tools,
            ConnectionSshTools {
                sftp: false,
                ide: true,
                port_forwarding: false,
                drill_down: true,
                host_tools: true,
            }
        );
        assert_eq!(options.ssh_tools.disabled_count(), 2);
        assert_eq!(
            options.sftp_on_connect_policy(),
            ConnectionSftpOnConnectPolicy::Enabled
        );
        assert!(!options.resolves_open_sftp_on_connect(true));
        assert_eq!(
            serde_json::to_value(options).unwrap()["ssh_tools"],
            serde_json::json!({"sftp": false, "port_forwarding": false})
        );
    }

    #[test]
    fn terminal_options_round_trip_without_changing_legacy_defaults() {
        let default_options = serde_json::to_value(ConnectionOptions::default()).unwrap();
        assert!(default_options.get("terminal").is_none());
        assert!(default_options.get("x11_forwarding").is_none());
        assert!(default_options.get("connect_timeout_seconds").is_none());
        assert!(
            default_options
                .get("dedicated_new_terminal_connection")
                .is_none()
        );
        assert!(default_options.get("ssh_channel_strategy").is_none());
        assert!(
            default_options
                .get("disable_remote_env_detection")
                .is_none()
        );

        let options = ConnectionOptions {
            dedicated_new_terminal_connection: true,
            disable_remote_env_detection: true,
            ssh_channel_strategy: SshChannelStrategy::DedicatedPerConsumer,
            terminal: ConnectionTerminalOptions {
                encoding: Some(ConnectionTerminalEncoding::Utf8),
                backspace_sequence: Some(ConnectionTerminalBackspaceSequence::ControlH),
                delete_sequence: Some(ConnectionTerminalDeleteSequence::Delete),
                semantic_scheme: Some("conservative".to_string()),
                highlight_rule_set: Some("network-devices".to_string()),
                session_log_policy: ConnectionTerminalSessionLogPolicy::Automatic,
                ..ConnectionTerminalOptions::default()
            },
            ..ConnectionOptions::default()
        };
        let serialized = serde_json::to_value(&options).unwrap();
        assert_eq!(serialized["terminal"]["encoding"], "utf-8");
        assert_eq!(serialized["terminal"]["backspaceSequence"], "controlH");
        assert_eq!(serialized["terminal"]["deleteSequence"], "delete");
        assert_eq!(serialized["terminal"]["semanticScheme"], "conservative");
        assert_eq!(
            serialized["terminal"]["highlightRuleSet"],
            "network-devices"
        );
        assert_eq!(serialized["terminal"]["sessionLogPolicy"], "automatic");
        assert_eq!(serialized["dedicated_new_terminal_connection"], true);
        assert_eq!(serialized["disable_remote_env_detection"], true);
        assert_eq!(serialized["ssh_channel_strategy"], "dedicated_per_consumer");
        assert_eq!(
            serde_json::to_value(ConnectionTerminalEncoding::EucJp).unwrap(),
            "euc-jp"
        );
        assert_eq!(
            serde_json::to_value(ConnectionTerminalEncoding::Windows1252).unwrap(),
            "windows-1252"
        );

        let decoded: ConnectionOptions = serde_json::from_value(serialized).unwrap();
        assert_eq!(decoded.terminal, options.terminal);
        assert!(decoded.dedicated_new_terminal_connection);
        assert!(decoded.disable_remote_env_detection);
        assert_eq!(
            decoded.ssh_channel_strategy,
            SshChannelStrategy::DedicatedPerConsumer
        );

        let legacy: ConnectionOptions = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(
            legacy.effective_connect_timeout_seconds(),
            DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS
        );
        assert!(legacy.terminal.inherits_application_defaults());
        assert!(!legacy.dedicated_new_terminal_connection);
        assert!(!legacy.disable_remote_env_detection);
        assert_eq!(legacy.ssh_channel_strategy, SshChannelStrategy::Multiplexed);
        assert_eq!(
            legacy.x11_forwarding,
            ConnectionX11ForwardingOptions::default()
        );

        let custom_timeout: ConnectionOptions = serde_json::from_value(serde_json::json!({
            "connect_timeout_seconds": 120
        }))
        .unwrap();
        assert_eq!(custom_timeout.effective_connect_timeout_seconds(), 120);
    }

    #[test]
    fn single_channel_strategy_disables_shared_forwarding_policies() {
        let mut store = load_empty_store("single-channel-policy");
        let mut request = request("single-channel", SavedAuth::Agent);
        request.ssh_channel_strategy = SshChannelStrategy::DedicatedPerConsumer;
        request.agent_forwarding = true;
        request.dedicated_new_terminal_connection = false;
        request.x11_forwarding.enabled = true;

        store.upsert(request).unwrap();
        let saved = store.get("single-channel").unwrap();

        assert!(!saved.options.agent_forwarding);
        assert!(!saved.options.dedicated_new_terminal_connection);
        assert!(!saved.options.x11_forwarding.enabled);
    }

    #[test]
    fn terminal_highlight_rule_set_update_persists_without_touching_connection_identity() {
        let path = temp_store_path("highlight-rule-set");
        let mut store = ConnectionStore::load(&path).unwrap();
        store
            .upsert(request("conn-1", SavedAuth::Agent))
            .expect("connection saved");

        assert!(
            store
                .set_terminal_highlight_rule_set("conn-1", Some(" network-devices ".to_string()))
                .unwrap()
        );
        assert_eq!(
            store.get("conn-1").and_then(|connection| connection
                .options
                .terminal
                .highlight_rule_set
                .as_deref()),
            Some("network-devices")
        );

        let reloaded = ConnectionStore::load(&path).unwrap();
        assert_eq!(
            reloaded.get("conn-1").and_then(|connection| connection
                .options
                .terminal
                .highlight_rule_set
                .as_deref()),
            Some("network-devices")
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn x11_policy_round_trips_without_runtime_authority_material() {
        let options = ConnectionOptions {
            x11_forwarding: ConnectionX11ForwardingOptions {
                enabled: true,
                mode: ConnectionX11ForwardingMode::Trusted,
                untrusted_timeout_seconds: 900,
            },
            ..ConnectionOptions::default()
        };

        let serialized = serde_json::to_value(&options).unwrap();
        assert_eq!(serialized["x11_forwarding"]["enabled"], true);
        assert_eq!(serialized["x11_forwarding"]["mode"], "trusted");
        assert_eq!(
            serialized["x11_forwarding"]["untrusted_timeout_seconds"],
            900
        );
        let text = serialized.to_string();
        assert!(!text.contains("DISPLAY"));
        assert!(!text.contains("MIT-MAGIC-COOKIE-1"));

        let decoded: ConnectionOptions = serde_json::from_value(serialized).unwrap();
        assert_eq!(decoded.x11_forwarding, options.x11_forwarding);
    }

    #[test]
    fn host_tool_writes_rebase_on_renames_and_never_publish_failed_or_deleted_edits() {
        use oxideterm_settings::{HostToolChange::IntervalSecs, HostToolId::Monitor};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        let mut first = ConnectionStore::load(&path).unwrap();
        first.upsert(request("profile", SavedAuth::Agent)).unwrap();
        let mut second = ConnectionStore::load(&path).unwrap();
        first
            .rename_connection("profile", "Renamed".into())
            .unwrap();
        second
            .set_host_tool_override("profile", Monitor, IntervalSecs(Some(30)))
            .unwrap();
        let saved_at = second.get("profile").unwrap().updated_at;
        assert!(
            !second
                .set_host_tool_override("profile", Monitor, IntervalSecs(Some(30)))
                .unwrap()
        );

        // Force the atomic file replacement to fail even when running with elevated privileges.
        second.path = directory.path().to_owned();
        assert!(
            second
                .set_host_tool_override("profile", Monitor, IntervalSecs(Some(15)))
                .is_err()
        );
        second.path = path.clone();
        let profile = second.get("profile").unwrap();
        assert_eq!(profile.updated_at, saved_at);
        assert_eq!(
            profile
                .options
                .host_tool_overrides
                .get(Monitor)
                .interval_secs,
            Some(30)
        );
        second.create_group("Other".into()).unwrap();
        let persisted = ConnectionStore::load_read_only(&path).unwrap();
        let profile = persisted.get("profile").unwrap();
        assert_eq!(profile.name, "Renamed");
        assert_eq!(
            profile
                .options
                .host_tool_overrides
                .get(Monitor)
                .interval_secs,
            Some(30)
        );

        second
            .set_host_tool_override("profile", Monitor, IntervalSecs(None))
            .unwrap();
        let inherited = ConnectionStore::load_read_only(&path).unwrap();
        let options = &inherited.get("profile").unwrap().options;
        assert!(
            serde_json::to_value(options)
                .unwrap()
                .get("host_tool_overrides")
                .is_none()
        );
        first.refresh_if_changed().unwrap();
        first.delete("profile").unwrap();
        assert!(
            second
                .set_host_tool_override("profile", Monitor, IntervalSecs(Some(10)))
                .is_err()
        );
        assert!(
            ConnectionStore::load_read_only(&path)
                .unwrap()
                .get("profile")
                .is_none()
        );
    }

    #[test]
    fn batch_edit_rolls_back_fresh_slots_and_defers_failed_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut store = ConnectionStore::load(&path).unwrap();
        store.keychain = ConnectionKeychain::with_max_secret_bytes_for_tests("batch", 8);
        let row = |id: &str, value: &str| {
            request(
                id,
                SavedAuth::Password {
                    empty_password: false,
                    keychain_id: None,
                    plaintext_password: Some(SecretString::from(value.to_owned())),
                },
            )
        };
        for id in ["a", "b"] {
            store.upsert(row(id, "original")).unwrap();
        }
        let reference = |store: &ConnectionStore, id: &str| {
            existing_password_keychain_id(Some(&store.get(id).unwrap().auth)).unwrap()
        };
        let old = reference(&store, "a");
        let bytes = fs::read(&path).unwrap();
        for (second, commit, fail_write) in [
            ("next", false, false),
            ("too-long-for-store", true, false),
            ("next", true, true),
        ] {
            let mut fresh = String::new();
            if fail_write {
                inject_atomic_replace_failure();
            }
            let result = store.edit_profiles(|candidate| {
                candidate.upsert(row("a", "first"))?;
                fresh = reference(candidate, "a");
                candidate.upsert(row("b", second))?;
                Ok(commit)
            });
            if commit {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap(), ProfileEdit::Unchanged);
            }
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert_eq!(reference(&store, "a"), old);
            assert_eq!(store.keychain.get(&old).unwrap(), "original");
            assert_ne!(fresh, old);
            assert!(store.keychain.get_optional(&fresh).unwrap().is_none());
        }
        // Model a vault that published the slot before reporting a write error.
        let mut attempted = String::new();
        store.keychain.fail_next_delete_for_tests();
        let result = store.edit_profiles(|candidate| {
            candidate.upsert(row("a", "too-long-for-store"))?;
            attempted = reference(candidate, "a");
            candidate
                .keychain
                .store(&attempted, &SecretString::from("partial".to_owned()))?;
            Ok(true)
        });
        assert!(result.is_err());
        let persisted = ConnectionStore::load_read_only(&path).unwrap();
        assert_eq!(reference(&persisted, "a"), old);
        assert!(persisted.data.pending_keychain_cleanup.contains(&attempted));
        store.retry_persisted_keychain_cleanup().unwrap();
        assert!(store.keychain.get_optional(&attempted).unwrap().is_none());
        assert_eq!(store.keychain.get(&old).unwrap(), "original");

        store.keychain.fail_next_delete_for_tests();
        store
            .edit_profiles(|candidate| {
                candidate.upsert(row("a", "updated"))?;
                Ok(true)
            })
            .unwrap();
        let persisted = ConnectionStore::load_read_only(&path).unwrap();
        let current = reference(&persisted, "a");
        assert_ne!(current, old);
        assert_eq!(store.keychain.get(&current).unwrap(), "updated");
        assert!(persisted.data.pending_keychain_cleanup.contains(&old));
        store.retry_persisted_keychain_cleanup().unwrap();
        assert!(store.keychain.get_optional(&old).unwrap().is_none());
        assert_eq!(
            store.keychain.get(&reference(&store, "b")).unwrap(),
            "original"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            // Allow rename but deny opening the parent for fsync on unprivileged runs.
            let permissions = fs::metadata(dir.path()).unwrap().permissions();
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
            let sync_denied = fs::File::open(dir.path()).is_err();
            let result = store.edit_profiles(|candidate| {
                candidate.upsert(row("a", "latest"))?;
                Ok(true)
            });
            fs::set_permissions(dir.path(), permissions).unwrap();
            assert_eq!(
                result.unwrap(),
                if sync_denied {
                    ProfileEdit::DirectorySyncFailed
                } else {
                    ProfileEdit::Saved
                }
            );
            let persisted = ConnectionStore::load_read_only(&path).unwrap();
            let published = reference(&persisted, "a");
            assert_ne!(published, current);
            assert_eq!(reference(&store, "a"), published);
            assert_eq!(store.keychain.get(&published).unwrap(), "latest");
            if sync_denied {
                assert!(persisted.data.pending_keychain_cleanup.contains(&current));
                assert_eq!(store.keychain.get(&current).unwrap(), "updated");
                store.retry_persisted_keychain_cleanup().unwrap();
            }
            assert!(store.keychain.get_optional(&current).unwrap().is_none());
        }
    }

    #[test]
    fn recent_batch_preserves_open_order_and_rolls_back_failed_repeated_touches() {
        let mut store = load_empty_store("recent-batch");
        for id in ["a", "b"] {
            store.upsert(request(id, SavedAuth::Agent)).unwrap();
        }
        store.mark_used_batch(["b", "missing", "a", "b"]).unwrap();
        let saved = ConnectionStore::load_read_only(store.path()).unwrap();
        assert_eq!(saved.data.recent, ["b", "a"]);
        inject_atomic_replace_failure();
        assert!(store.mark_used_batch(["b", "a", "a"]).is_err());
        assert_eq!(store.data.recent, ["b", "a"]);
        for id in ["a", "b"] {
            let profile = store.get(id).unwrap();
            let original = saved.get(id).unwrap();
            assert_eq!(profile.last_used_at, original.last_used_at);
            assert_eq!(profile.updated_at, original.updated_at);
        }

        let writer = UsageWriter::default();
        let original_identity = store
            .terminal_open_identity(store.get("a").unwrap(), ())
            .unwrap();
        store.queue_usage(["a"], &HashSet::new(), &writer).unwrap();
        // Handing off a write must share the catalog, not copy all hosts and credentials.
        assert_eq!(std::sync::Arc::strong_count(&store.data.0), 2);
        assert_eq!(
            store.terminal_open_identity(store.get("a").unwrap(), ()),
            Some(original_identity)
        );
        inject_atomic_replace_failure();
        assert!(writer.flush().is_err());
        assert_eq!(
            ConnectionStore::load_read_only(store.path())
                .unwrap()
                .data
                .recent,
            ["b", "a"]
        );
        writer.flush().unwrap();
        assert_eq!(
            ConnectionStore::load_read_only(store.path())
                .unwrap()
                .data
                .recent,
            ["a", "b"]
        );
        store.queue_usage(["b"], &HashSet::new(), &writer).unwrap();
        store.create_group("later edit".into()).unwrap();
        writer.flush().unwrap();
        let persisted = ConnectionStore::load_read_only(store.path()).unwrap();
        assert_eq!(persisted.groups(), ["later edit"]);
        assert_eq!(persisted.data.recent, ["b", "a"]);
        let mut edited = store.get("a").unwrap().clone();
        edited.port = 2222;
        assert_ne!(
            store.terminal_open_identity(&edited, ()),
            Some(original_identity)
        );
    }

    #[test]
    fn duplicate_store_notifications_allow_group_edits_but_stale_windows_cannot_overwrite() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        let mut first = ConnectionStore::load(&path).unwrap();
        first.create_group("Original".into()).unwrap();
        let mut second = ConnectionStore::load(&path).unwrap();

        // An external writer bypasses both windows' in-process writer gate.
        fs::write(&path, br#"{"groups":["External"]}"#).unwrap();
        first = first.reload_after_external_change().unwrap();
        assert!(second.create_group("Stale".into()).is_err());
        second = second.reload_after_external_change().unwrap();

        first.create_group("First".into()).unwrap();
        first = first.reload_after_external_change().unwrap();
        second = second.reload_after_external_change().unwrap();
        first.create_group("Second".into()).unwrap();
        assert!(second.create_group("Would overwrite".into()).is_err());
        let persisted = ConnectionStore::load_read_only(&path).unwrap();
        assert_eq!(persisted.groups(), ["External", "First", "Second"]);
    }

    #[test]
    fn group_rename_and_delete_apply_to_the_entire_saved_session_subtree() {
        let store_path = temp_store_path("group-subtree-maintenance");
        let mut store = ConnectionStore::load(&store_path).unwrap();

        let mut connection_request = request("ssh-in-subtree", SavedAuth::Agent);
        connection_request.group = Some("Production/Core".to_string());
        store.upsert(connection_request).unwrap();

        let mut serial = SerialProfile::new("Console", "/dev/tty.test");
        serial.group = Some("Production/Core/Serial".to_string());
        let serial_id = serial.id.clone();
        store.data.serial_profiles.push(serial);

        let mut telnet = TelnetProfile::new("Router", "router.example.com", 23);
        telnet.group = Some("Production/Network".to_string());
        let telnet_id = telnet.id.clone();
        store.data.telnet_profiles.push(telnet);

        let mut standalone_sftp = standalone_sftp_request("sftp-in-subtree", SavedAuth::Agent);
        standalone_sftp.group = Some("Production/Core/SFTP".to_string());
        let standalone_sftp_id = store
            .upsert_standalone_sftp_profile(standalone_sftp)
            .unwrap()
            .id;

        let mut remote = RemoteDesktopProfile::new(
            "Desktop",
            RemoteDesktopProtocol::Rdp,
            "desktop.example.com",
            3389,
        );
        remote.group = Some("Production/Core".to_string());
        let remote_id = remote.id.clone();
        store.data.remote_desktop_profiles.push(remote);
        store.data.groups.push("Unrelated".to_string());
        store.data.groups.push("Production-Backup".to_string());
        store.normalize();
        store.save().unwrap();

        let updated = store
            .rename_group("Production", "Live".to_string())
            .unwrap();

        assert!(updated >= 5);
        assert!(
            store
                .groups()
                .iter()
                .all(|group| !group_path_is_within(group, "Production"))
        );
        assert!(store.groups().contains(&"Live/Core".to_string()));
        assert_eq!(
            store.get("ssh-in-subtree").unwrap().group.as_deref(),
            Some("Live/Core")
        );
        assert_eq!(
            store
                .serial_profiles()
                .iter()
                .find(|profile| profile.id == serial_id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Live/Core/Serial")
        );
        assert_eq!(
            store
                .telnet_profiles()
                .iter()
                .find(|profile| profile.id == telnet_id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Live/Network")
        );
        assert_eq!(
            store
                .remote_desktop_profiles()
                .iter()
                .find(|profile| profile.id == remote_id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Live/Core")
        );
        assert_eq!(
            store
                .get_standalone_sftp_profile(&standalone_sftp_id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Live/Core/SFTP")
        );
        assert!(store.groups().contains(&"Unrelated".to_string()));
        assert!(store.groups().contains(&"Production-Backup".to_string()));

        store.delete_group("Live").unwrap();
        let reloaded = ConnectionStore::load(&store_path).unwrap();
        assert!(
            reloaded
                .groups()
                .iter()
                .all(|group| !group_path_is_within(group, "Live"))
        );
        assert!(reloaded.get("ssh-in-subtree").unwrap().group.is_none());
        assert!(reloaded.serial_profiles()[0].group.is_none());
        assert!(reloaded.telnet_profiles()[0].group.is_none());
        assert!(reloaded.standalone_sftp_profiles()[0].group.is_none());
        assert!(reloaded.remote_desktop_profiles()[0].group.is_none());
        assert!(reloaded.groups().contains(&"Unrelated".to_string()));
        assert!(reloaded.groups().contains(&"Production-Backup".to_string()));
        let _ = fs::remove_file(store_path);
    }

    #[test]
    fn group_rename_rejects_existing_destinations_and_own_descendants() {
        let mut store = load_empty_store("group-rename-conflicts");
        store.create_group("Source/Child".to_string()).unwrap();
        store.create_group("Destination".to_string()).unwrap();

        assert!(
            store
                .rename_group("Source", "Destination".to_string())
                .is_err()
        );
        assert!(
            store
                .rename_group("Source", "Source/Child/New".to_string())
                .is_err()
        );
        assert!(store.groups().contains(&"Source/Child".to_string()));
        assert!(store.groups().contains(&"Destination".to_string()));
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn upsert_runtime_handoff_preserves_secret_allocations_and_persists_no_plaintext() {
        let store_path = temp_store_path("runtime-secret-handoff");
        let mut store = ConnectionStore::load(&store_path).expect("store should load");
        let target_secret = SecretString::from("target-secret-marker");
        let target_pointer = target_secret.expose_secret().as_ptr();
        let proxy_secret = SecretString::from("proxy-secret-marker");
        let proxy_pointer = proxy_secret.expose_secret().as_ptr();
        let upstream_secret = SecretString::from("upstream-secret-marker");
        let upstream_pointer = upstream_secret.expose_secret().as_ptr();
        let mut request = request(
            "conn-runtime-handoff",
            SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(target_secret),
            },
        );
        request.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.com".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(proxy_secret),
            },
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        });
        request.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
            proxy: SavedUpstreamProxyConfig {
                protocol: SavedUpstreamProxyProtocol::Socks5,
                host: "proxy.example.com".to_string(),
                port: 1080,
                auth: SavedUpstreamProxyAuth::Password {
                    username: "proxy-user".to_string(),
                    keychain_id: None,
                    plaintext_password: Some(upstream_secret),
                },
                remote_dns: true,
                no_proxy: String::new(),
            },
        };

        let (_connection, handoff) = store
            .upsert_with_runtime_secrets(request)
            .expect("connection should save");

        assert_eq!(
            handoff
                .auth
                .as_ref()
                .expect("target runtime secret")
                .expose_secret()
                .as_ptr(),
            target_pointer
        );
        assert_eq!(
            handoff.proxy_chain[0]
                .as_ref()
                .expect("proxy runtime secret")
                .expose_secret()
                .as_ptr(),
            proxy_pointer
        );
        assert_eq!(
            handoff
                .upstream_proxy
                .as_ref()
                .expect("upstream runtime secret")
                .expose_secret()
                .as_ptr(),
            upstream_pointer
        );
        let persisted = fs::read_to_string(store_path).expect("persisted connection store");
        for secret in [
            "target-secret-marker",
            "proxy-secret-marker",
            "upstream-secret-marker",
        ] {
            assert!(!persisted.contains(secret));
            assert!(!format!("{handoff:?}").contains(secret));
        }
    }

    fn generated_private_key_text(passphrase: Option<&str>) -> String {
        let key_path = temp_store_path("managed-key-source").with_extension("key");
        let mut rng = UnwrapErr(SysRng);
        let key = PrivateKey::random(&mut rng, Algorithm::Ed25519).unwrap();
        let key = match passphrase {
            Some(passphrase) => key.encrypt(&mut rng, passphrase).unwrap(),
            None => key,
        };
        key.write_openssh_file(&key_path, LineEnding::LF).unwrap();
        let private_key = fs::read_to_string(&key_path).unwrap();
        let _ = fs::remove_file(key_path);
        private_key
    }

    fn generated_large_rsa_private_key_text() -> String {
        let key_path = temp_store_path("managed-key-large-rsa-source").with_extension("key");
        let mut rng = UnwrapErr(SysRng);
        let key = PrivateKey::random(
            &mut rng,
            Algorithm::Rsa {
                hash: Some(HashAlg::Sha256),
            },
        )
        .unwrap();
        key.write_openssh_file(&key_path, LineEnding::LF).unwrap();
        let private_key = fs::read_to_string(&key_path).unwrap();
        let _ = fs::remove_file(key_path);
        private_key
    }

    #[test]
    fn password_credentials_distinguish_missing_empty_and_unloaded_values() {
        for (scenario, password) in [
            ("missing", None),
            ("empty", Some("")),
            ("nonempty", Some("secret")),
        ] {
            let mut store = load_empty_store(scenario);
            store
                .upsert(request(
                    "conn-1",
                    SavedAuth::Password {
                        empty_password: false,
                        keychain_id: None,
                        plaintext_password: password.map(SecretString::from),
                    },
                ))
                .unwrap();
            let saved_auth = store.get("conn-1").unwrap().auth.clone();
            let SavedAuth::Password {
                keychain_id,
                plaintext_password,
                ..
            } = &saved_auth
            else {
                panic!("unexpected auth: {saved_auth:?}");
            };
            assert!(plaintext_password.is_none(), "{scenario}");
            let Some(expected_password) = password else {
                assert!(keychain_id.is_none());
                assert!(store.get_connection_password("conn-1").is_err());
                continue;
            };
            let keychain_id = keychain_id
                .as_ref()
                .expect("protected password reference")
                .clone();
            assert_eq!(
                store.get_connection_password("conn-1").unwrap(),
                expected_password,
                "{scenario}"
            );

            store.upsert(request("conn-1", saved_auth)).unwrap();
            assert_eq!(
                store.get_connection_password("conn-1").unwrap(),
                expected_password,
                "unloaded {scenario} password must survive metadata edits"
            );
            store
                .upsert(request(
                    "conn-1",
                    SavedAuth::Password {
                        empty_password: false,
                        keychain_id: Some(keychain_id.clone()),
                        plaintext_password: Some(SecretString::default()),
                    },
                ))
                .unwrap();
            assert!(matches!(
                &store.get("conn-1").unwrap().auth,
                SavedAuth::Password {
                    keychain_id: Some(current),
                    plaintext_password: None,
                    ..
                } if current == &keychain_id
            ));
            assert_eq!(store.get_connection_password("conn-1").unwrap(), "");

            store
                .store_connection_credential(
                    "conn-1",
                    ConnectionCredentialSlot::Primary,
                    &SecretString::from("replacement"),
                )
                .unwrap();
            assert_eq!(
                store.get_connection_password("conn-1").unwrap(),
                "replacement"
            );
            assert!(store.get("conn-1").unwrap().last_used_at.is_none());
            let retained_auth = store.get("conn-1").unwrap().auth.clone();
            assert!(
                store
                    .forget_connection_credential("conn-1", ConnectionCredentialSlot::Primary)
                    .unwrap()
            );
            assert!(store.get_connection_password("conn-1").is_err());
            assert_eq!(
                store
                    .get_saved_auth_password_optional(&retained_auth)
                    .unwrap(),
                None
            );
        }
    }

    #[test]
    fn authentication_replacement_preserves_the_saved_route_and_protects_key_passphrases() {
        let mut store = load_empty_store("auth-replacement");
        let mut entry = request(
            "conn-1",
            SavedAuth::Password {
                empty_password: false,
                keychain_id: None,
                plaintext_password: Some("old-password-marker".into()),
            },
        );
        entry.tags = vec!["production".into()];
        entry.notes = Some("Keep this note".into());
        entry.proxy_chain = serde_json::from_value(serde_json::json!([
            {"host": "jump.test", "username": "jump-user", "auth": {"type": "agent"}}
        ]))
        .unwrap();
        store.upsert(entry).unwrap();
        let old_auth = store.get("conn-1").unwrap().auth.clone();
        store
            .set_connection_auth(
                "conn-1",
                SavedAuth::Key {
                    key_path: "fixture-key-path".into(),
                    has_passphrase: true,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: Some("key-passphrase-marker".into()),
                },
            )
            .unwrap();
        let restored = ConnectionStore::load_read_only(store.path()).unwrap();
        let connection = restored.get("conn-1").unwrap();
        assert_eq!(
            (
                &connection.name[..],
                &connection.host[..],
                connection.port,
                &connection.username[..],
                connection.notes.as_deref(),
                connection.tags.as_slice()
            ),
            (
                "Home",
                "192.168.1.2",
                22,
                "me",
                Some("Keep this note"),
                ["production".to_string()].as_slice()
            )
        );
        assert_eq!(connection.auth.key_path(), Some("fixture-key-path"));
        let hop = &connection.proxy_chain[0];
        assert_eq!(
            (
                hop.host.as_str(),
                hop.port,
                hop.username.as_str(),
                hop.auth.auth_type()
            ),
            ("jump.test", 22, "jump-user", AuthType::Agent)
        );
        assert_eq!(
            // The test keystore belongs to this store; the reloaded record supplies the persisted reference.
            store
                .get_saved_auth_passphrase(&connection.auth)
                .unwrap()
                .unwrap()
                .expose_secret(),
            "key-passphrase-marker"
        );
        let persisted = fs::read_to_string(store.path()).unwrap();
        assert!(!persisted.contains("key-passphrase-marker"));
        assert!(!persisted.contains("old-password-marker"));
        assert_eq!(
            store.get_saved_auth_password_optional(&old_auth).unwrap(),
            None
        );
        assert!(connection.last_used_at.is_none());
    }

    #[test]
    fn proxy_command_is_protected_and_returned_for_one_runtime_handoff() {
        let mut store = load_empty_store("proxy-command-save");
        let store_path = store.path().to_path_buf();
        let mut save_request = request("conn-1", SavedAuth::Agent);
        save_request.proxy_command = Some(SavedProxyCommand {
            keychain_id: None,
            plaintext_command: Some(SecretString::from("helper --token proxy-command-secret")),
        });

        let (_, runtime_secrets) = store.upsert_with_runtime_secrets(save_request).unwrap();
        let connection = store.get("conn-1").unwrap();
        let saved_command = connection.proxy_command.as_ref().unwrap();
        let keychain_id = saved_command.keychain_id.clone().unwrap();

        assert_eq!(
            runtime_secrets.proxy_command.as_ref().unwrap(),
            "helper --token proxy-command-secret"
        );
        assert_eq!(
            store.get_saved_proxy_command(saved_command).unwrap(),
            "helper --token proxy-command-secret"
        );
        let persisted = fs::read_to_string(store_path).unwrap();
        assert!(persisted.contains(&keychain_id));
        assert!(!persisted.contains("proxy-command-secret"));
        assert!(!format!("{saved_command:?}").contains("proxy-command-secret"));
        let decoded: SavedProxyCommand =
            serde_json::from_str(r#"{"keychain_id":"reference","command":"proxy-command-secret"}"#)
                .unwrap();
        assert!(decoded.plaintext_command.is_none());

        store.delete("conn-1").unwrap();
        assert!(store.keychain.get(&keychain_id).is_err());
    }

    #[test]
    fn mosh_password_is_saved_to_keychain_reference() {
        let mut store = load_empty_store("mosh-password-save");
        let secret = "mosh-secret";

        store
            .upsert_mosh_profile(mosh_request(
                "mosh-1",
                SavedAuth::Password {
                    empty_password: false,

                    keychain_id: None,
                    plaintext_password: Some(SecretString::from(secret)),
                },
            ))
            .unwrap();

        let profile = store.get_mosh_profile("mosh-1").unwrap();
        assert!(matches!(
            profile.auth,
            SavedAuth::Password {
                empty_password: false,

                keychain_id: Some(_),
                plaintext_password: None,
            }
        ));
        assert_eq!(
            store.get_saved_auth_password(&profile.auth).unwrap(),
            secret
        );
        store
            .store_mosh_profile_credential("mosh-1", &SecretString::from("replacement"))
            .unwrap();
        let profile = store.get_mosh_profile("mosh-1").unwrap();
        assert_eq!(
            store.get_saved_auth_password(&profile.auth).unwrap(),
            "replacement"
        );
        assert!(profile.last_used_at.is_none());
        assert!(store.forget_mosh_profile_credential("mosh-1").unwrap());
        let saved = fs::read_to_string(store.path()).unwrap();
        assert!(!saved.contains(secret));
    }

    #[test]
    fn legacy_plaintext_password_and_passphrase_are_migrated() {
        let path = temp_store_path("legacy-migration");
        fs::write(
            &path,
            r##"{
              "connections": [
                {
                  "id": "conn-1",
                  "name": "Home",
                  "host": "192.168.1.2",
                  "port": 22,
                  "username": "me",
                  "auth": { "type": "password", "password": "secret" },
                  "created_at": "2026-01-01T00:00:00Z"
                },
                {
                  "id": "conn-2",
                  "name": "Key",
                  "host": "192.168.1.3",
                  "port": 22,
                  "username": "me",
                  "auth": { "type": "key", "key_path": "/tmp/id", "passphrase": "key-secret" },
                  "created_at": "2026-01-01T00:00:00Z"
                }
              ],
              "groups": []
            }"##,
        )
        .unwrap();

        let store = ConnectionStore::load(&path).unwrap();

        assert_eq!(store.get_connection_password("conn-1").unwrap(), "secret");
        assert_eq!(
            store.get_connection_passphrase("conn-2").unwrap(),
            Some(SecretString::from("key-secret"))
        );
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("\"keychain_id\""));
        assert!(saved.contains("\"passphrase_keychain_id\""));
        assert!(!saved.contains("\"password\": \"secret\""));
        assert!(!saved.contains("\"passphrase\": \"key-secret\""));
    }

    #[test]
    fn key_passphrase_survives_metadata_edits_and_is_removed_when_path_changes() {
        let mut store = load_empty_store("key-preserve");
        store
            .upsert(request(
                "conn-1",
                SavedAuth::Key {
                    key_path: "/tmp/id".to_string(),
                    has_passphrase: true,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: Some(SecretString::from("key-secret")),
                },
            ))
            .unwrap();
        let previous_keychain_id = match &store.get("conn-1").unwrap().auth {
            SavedAuth::Key {
                passphrase_keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected auth: {other:?}"),
        };

        store
            .upsert(request(
                "conn-1",
                SavedAuth::Key {
                    key_path: "/tmp/id".to_string(),
                    has_passphrase: false,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: None,
                },
            ))
            .unwrap();

        match &store.get("conn-1").unwrap().auth {
            SavedAuth::Key {
                has_passphrase,
                passphrase_keychain_id: Some(keychain_id),
                plaintext_passphrase: None,
                ..
            } => {
                assert!(*has_passphrase);
                assert_eq!(keychain_id, &previous_keychain_id);
            }
            other => panic!("unexpected auth: {other:?}"),
        }
        assert_eq!(
            store.get_connection_passphrase("conn-1").unwrap(),
            Some(SecretString::from("key-secret"))
        );

        store
            .upsert(request(
                "conn-1",
                SavedAuth::Key {
                    key_path: "/tmp/id-new".to_string(),
                    has_passphrase: false,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: None,
                },
            ))
            .unwrap();

        match &store.get("conn-1").unwrap().auth {
            SavedAuth::Key {
                key_path,
                has_passphrase,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            } => {
                assert_eq!(key_path, "/tmp/id-new");
                assert!(!*has_passphrase);
            }
            other => panic!("unexpected auth: {other:?}"),
        }
        assert_eq!(store.get_connection_passphrase("conn-1").unwrap(), None);
        assert!(store.keychain.get(&previous_keychain_id).is_err());
    }

    #[test]
    fn unchanged_certificate_paths_preserve_passphrase_keychain_entry() {
        let mut store = load_empty_store("cert-preserve");
        store
            .upsert(request(
                "conn-1",
                SavedAuth::Certificate {
                    key_path: "/tmp/id".to_string(),
                    cert_path: "/tmp/id-cert.pub".to_string(),
                    has_passphrase: true,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: Some(SecretString::from("cert-secret")),
                },
            ))
            .unwrap();

        store
            .upsert(request(
                "conn-1",
                SavedAuth::Certificate {
                    key_path: "/tmp/id".to_string(),
                    cert_path: "/tmp/id-cert.pub".to_string(),
                    has_passphrase: false,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: None,
                },
            ))
            .unwrap();

        match &store.get("conn-1").unwrap().auth {
            SavedAuth::Certificate {
                has_passphrase,
                passphrase_keychain_id: Some(_),
                plaintext_passphrase: None,
                ..
            } => assert!(*has_passphrase),
            other => panic!("unexpected auth: {other:?}"),
        }
        assert_eq!(
            store.get_connection_passphrase("conn-1").unwrap(),
            Some(SecretString::from("cert-secret"))
        );
    }

    #[test]
    fn proxy_hop_password_is_saved_to_keychain_reference() {
        let mut store = load_empty_store("proxy-hop-password");
        let mut req = request("conn-1", SavedAuth::Agent);
        req.proxy_chain = vec![SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.com".to_string(),
            port: 2222,
            username: "ops".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from("jump-secret")),
            },
            agent_forwarding: true,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: true,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        }];

        store.upsert(req).unwrap();

        let hop = &store.get("conn-1").unwrap().proxy_chain[0];
        assert!(hop.agent_forwarding);
        assert!(hop.legacy_ssh_compatibility);
        match &hop.auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                plaintext_password: None,
                ..
            } => assert_eq!(store.keychain.get(keychain_id).unwrap(), "jump-secret"),
            other => panic!("unexpected proxy auth: {other:?}"),
        }
    }

    #[test]
    fn copied_saved_password_uses_an_independent_proxy_keychain_owner() {
        let mut store = load_empty_store("copy-saved-password-for-proxy-hop");
        store
            .upsert(request(
                "source-hop",
                SavedAuth::Password {
                    empty_password: false,

                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("source-hop-secret")),
                },
            ))
            .unwrap();

        let source_keychain_id = match &store.get("source-hop").unwrap().auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected source auth: {other:?}"),
        };
        let copied_auth = store
            .copy_saved_auth_for_new_owner(&store.get("source-hop").unwrap().auth)
            .unwrap();
        assert!(matches!(
            &copied_auth,
            SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(_),
            }
        ));

        let mut destination = request("target-with-hop", SavedAuth::Agent);
        destination.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.com".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth: copied_auth,
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        });
        let (_connection, runtime_secrets) = store
            .upsert_with_runtime_secrets(destination)
            .expect("destination should save");

        assert_eq!(
            runtime_secrets.proxy_chain[0]
                .as_ref()
                .expect("copied proxy runtime secret"),
            &SecretString::from("source-hop-secret")
        );
        let destination_keychain_id =
            match &store.get("target-with-hop").unwrap().proxy_chain[0].auth {
                SavedAuth::Password {
                    keychain_id: Some(keychain_id),
                    plaintext_password: None,
                    ..
                } => keychain_id.clone(),
                other => panic!("unexpected destination auth: {other:?}"),
            };
        assert_ne!(source_keychain_id, destination_keychain_id);

        assert!(store.delete("source-hop").unwrap());
        assert_eq!(
            store.keychain.get(&destination_keychain_id).unwrap(),
            "source-hop-secret"
        );
        let persisted = fs::read_to_string(store.path()).unwrap();
        assert!(!persisted.contains("source-hop-secret"));
    }

    #[test]
    fn upstream_proxy_password_is_saved_to_keychain_reference() {
        let mut store = load_empty_store("upstream-proxy-password");
        let path = store.path().to_path_buf();
        let mut req = request("conn-1", SavedAuth::Agent);
        req.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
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
                no_proxy: "localhost,127.0.0.1".to_string(),
            },
        };

        store.upsert(req).unwrap();

        let conn = store.get("conn-1").unwrap();
        let SavedUpstreamProxyPolicy::Custom { proxy } = &conn.upstream_proxy else {
            panic!("expected custom upstream proxy policy");
        };
        match &proxy.auth {
            SavedUpstreamProxyAuth::Password {
                username,
                keychain_id: Some(keychain_id),
                plaintext_password: None,
            } => {
                assert_eq!(username, "proxy-user");
                assert_eq!(store.keychain.get(keychain_id).unwrap(), "proxy-secret");
            }
            other => panic!("unexpected upstream proxy auth: {other:?}"),
        }

        let saved = fs::read_to_string(path).unwrap();
        assert!(saved.contains("proxy.example.com"));
        assert!(saved.contains("proxy-user"));
        assert!(saved.contains("keychain_id"));
        assert!(!saved.contains("proxy-secret"));
        assert!(!saved.contains("Proxy-Authorization"));
    }

    #[test]
    fn deleting_connection_removes_main_and_proxy_keychain_entries() {
        let mut store = load_empty_store("delete-cleans-secrets");
        let mut req = request(
            "conn-1",
            SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from("target-secret")),
            },
        );
        req.proxy_chain = vec![SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.com".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from("jump-secret")),
            },
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        }];
        store.upsert(req).unwrap();

        let conn = store.get("conn-1").unwrap();
        let target_keychain_id = match &conn.auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected target auth: {other:?}"),
        };
        let proxy_keychain_id = match &conn.proxy_chain[0].auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected proxy auth: {other:?}"),
        };

        assert!(store.delete("conn-1").unwrap());

        assert!(store.keychain.get(&target_keychain_id).is_err());
        assert!(store.keychain.get(&proxy_keychain_id).is_err());
    }

    #[test]
    fn privilege_credential_secret_is_protected_through_save_duplicate_and_delete() {
        let mut store = load_empty_store("privilege-save");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();

        let credential_request = SavePrivilegeCredentialRequest {
            connection_id: "conn-1".to_string(),
            credential_id: None,
            label: "sudo".to_string(),
            prompt_type: PrivilegePromptType::Sudo,
            response_mode: PrivilegeResponseMode::PasswordOnly,
            username_hint: Some("root".to_string()),
            prompt_patterns: Vec::new(),
            host_patterns: Vec::new(),
            second_factor_patterns: Vec::new(),
            second_factor_user_hint: None,
            totp_credential_id: None,
            secret: Some(SecretString::from("sudo-secret")),
            enabled: true,
            require_click_to_send: true,
        };
        let debug = format!("{credential_request:?}");
        assert!(debug.contains("[redacted secret]"));
        assert!(!debug.contains("sudo-secret"));
        let credential = store.save_privilege_credential(credential_request).unwrap();

        assert_eq!(
            store
                .get_privilege_credential_secret("conn-1", &credential.id)
                .unwrap(),
            SecretString::from("sudo-secret")
        );
        let saved = fs::read_to_string(store.path()).unwrap();
        assert!(saved.contains("\"privilege_credentials\""));
        assert!(!saved.contains("sudo-secret"));
        let duplicate = store.duplicate("conn-1").unwrap().unwrap();
        assert!(
            store
                .get(&duplicate.id)
                .unwrap()
                .privilege_credentials
                .is_empty()
        );
        let keychain_id = credential.keychain_id.unwrap();
        assert_eq!(
            store.privilege_keychain.get(&keychain_id).unwrap(),
            "sudo-secret"
        );
        assert!(store.delete("conn-1").unwrap());
        assert!(store.privilege_keychain.get(&keychain_id).is_err());
    }

    #[test]
    fn privilege_save_preserves_metadata_error_when_staged_secret_cleanup_fails() {
        let mut store = load_empty_store("privilege-save-cleanup-error");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let original_path = store.path.clone();

        let failed_save_path = temp_store_path("privilege-save-metadata-error");
        fs::create_dir(&failed_save_path).unwrap();
        let expected_path = failed_save_path.display().to_string();
        store.path = failed_save_path.clone();
        store.privilege_keychain.fail_next_delete_for_tests();

        let error = store
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".to_string(),
                credential_id: Some("cred-1".to_string()),
                label: "sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: Some(SecretString::from("new-secret")),
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap_err();

        let message = format!("{error:#}");
        assert!(message.contains(&expected_path), "{message}");
        assert!(
            !message.contains("test keychain delete failure"),
            "{message}"
        );
        assert!(
            message.find(&expected_path).unwrap()
                < message
                    .find("cleanup remains in memory")
                    .expect("secondary cleanup error"),
            "{message}"
        );
        assert!(!message.contains("new-secret"));
        assert!(
            store
                .list_privilege_credentials("conn-1")
                .unwrap()
                .is_empty()
        );
        let [staged_reference] = store.data.pending_privilege_keychain_cleanup.as_slice() else {
            panic!("the staged secret must have exactly one cleanup request");
        };
        let staged_reference = staged_reference.clone();
        assert_eq!(
            store.privilege_keychain.get(&staged_reference).unwrap(),
            "new-secret"
        );

        store.path = original_path;
        store.save().unwrap();
        let persisted: ConnectionStoreData =
            serde_json::from_slice(&fs::read(&store.path).unwrap()).unwrap();
        assert_eq!(
            persisted.pending_privilege_keychain_cleanup,
            vec![staged_reference.clone()]
        );
        store.retry_persisted_keychain_cleanup().unwrap();
        assert!(store.privilege_keychain.get(&staged_reference).is_err());
        let persisted: ConnectionStoreData =
            serde_json::from_slice(&fs::read(&store.path).unwrap()).unwrap();
        assert!(persisted.pending_privilege_keychain_cleanup.is_empty());
        fs::remove_dir(failed_save_path).unwrap();
    }

    #[test]
    fn imported_privilege_replacement_removes_random_reference_secret() {
        let mut store = load_empty_store("privilege-import-random-cleanup");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let original = store
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".to_string(),
                credential_id: Some("cred-1".to_string()),
                label: "sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: Some(SecretString::from("original-secret")),
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap();
        let original_keychain_id = original.keychain_id.unwrap();
        assert!(original_keychain_id.starts_with("privilege-"));

        let mut imported = store.get("conn-1").unwrap().clone();
        imported.privilege_credentials[0].keychain_id = None;
        imported.privilege_credentials[0].plaintext_secret =
            Some(SecretString::from("replacement-secret"));
        store
            .upsert_imported_connections_transaction(vec![imported])
            .unwrap();

        assert!(store.privilege_keychain.get(&original_keychain_id).is_err());
        assert_eq!(
            store
                .get_privilege_credential_secret("conn-1", "cred-1")
                .unwrap(),
            SecretString::from("replacement-secret")
        );
    }

    #[test]
    fn privilege_host_patterns_match_case_insensitively_with_globs() {
        for (host, pattern, expected) in [
            ("hktkosl1102", "hktkosl*", true),
            ("HKTKOSL1102", "hktkosl*", true),
            ("i-0123456789abcdef0", "i-*", true),
            ("hktkosl1102.example.com", "hktkosl*", true),
            ("hktkosl1102", "i-*", false),
            ("prod-db-01", "prod-??-0?", true),
            ("prod-db-01", "prod-*-0", false),
            ("anything", "*", true),
            ("anything", "", false),
        ] {
            assert_eq!(
                privilege_host_pattern_matches(host, pattern),
                expected,
                "host={host} pattern={pattern}"
            );
        }
        assert_eq!(
            normalize_privilege_host_patterns(vec![
                " hktkosl* ".into(),
                "HKTKOSL*".into(),
                String::new(),
                " i-* ".into(),
            ]),
            vec!["hktkosl*".to_string(), "i-*".to_string()]
        );
    }

    #[test]
    fn archive_export_skips_unreadable_privilege_secrets_outside_the_host_scope() {
        use crate::oxide_file::*;
        let mut store = load_empty_store("privilege-export-filter-before-read");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let mut references = Vec::new();
        for (id, host, secret) in [
            ("excluded", "prod-*", "prod-secret"),
            ("included", "192.168.1.2", "dev-secret"),
        ] {
            let saved = store
                .save_privilege_credential(SavePrivilegeCredentialRequest {
                    connection_id: SSH_COMMON_PRIVILEGE_SCOPE_ID.into(),
                    credential_id: Some(id.into()),
                    label: id.into(),
                    prompt_type: PrivilegePromptType::Sudo,
                    response_mode: PrivilegeResponseMode::PasswordOnly,
                    username_hint: None,
                    prompt_patterns: Vec::new(),
                    host_patterns: vec![host.into()],
                    second_factor_patterns: Vec::new(),
                    second_factor_user_hint: None,
                    totp_credential_id: None,
                    secret: Some(SecretString::from(secret)),
                    enabled: true,
                    require_click_to_send: true,
                })
                .unwrap();
            references.push(saved.keychain_id.unwrap());
        }
        store.privilege_keychain.delete(&references[0]).unwrap();
        let export = |store: &ConnectionStore| {
            export_connections_to_oxide(
                store,
                &["conn-1".into()],
                "archive-password",
                OxideExportOptions {
                    include_passwords: true,
                    ..Default::default()
                },
            )
        };
        let bytes = export(&store).expect("an excluded credential must never block this archive");
        let file = OxideFile::from_bytes(&bytes).unwrap();
        let payload = decrypt_oxide_file(&file, "archive-password").unwrap();
        let credentials = &payload.connections[0].privilege_credentials;
        assert_eq!(
            credentials
                .iter()
                .map(|credential| credential.id.as_str())
                .collect::<Vec<_>>(),
            ["ssh-common:included"]
        );
        assert_eq!(
            credentials[0].secret.as_deref().map(String::as_str),
            Some("dev-secret")
        );
        // A missing included secret must still fail rather than silently disappear.
        store.privilege_keychain.delete(&references[1]).unwrap();
        assert!(export(&store).is_err());
    }

    #[test]
    fn legacy_privilege_kind_deserializes_into_prompt_type_and_response_mode() {
        for (kind, expected_prompt_type, expected_response_mode) in [
            (
                "sudo_password",
                PrivilegePromptType::Sudo,
                PrivilegeResponseMode::PasswordOnly,
            ),
            (
                "su_password",
                PrivilegePromptType::Su,
                PrivilegeResponseMode::PasswordOnly,
            ),
            (
                "custom_prompt",
                PrivilegePromptType::Custom,
                PrivilegeResponseMode::PasswordOnly,
            ),
            (
                "two_stage_separate_input",
                PrivilegePromptType::Custom,
                PrivilegeResponseMode::PasswordThenTotp,
            ),
            (
                "two_stage_combined_input",
                PrivilegePromptType::Custom,
                PrivilegeResponseMode::PasswordWithTotp,
            ),
        ] {
            let credential: SavedPrivilegeCredential = serde_json::from_value(serde_json::json!({
                "id": "legacy",
                "connection_id": SSH_COMMON_PRIVILEGE_SCOPE_ID,
                "label": "Legacy",
                "kind": kind,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z",
            }))
            .unwrap();
            assert_eq!(credential.prompt_type, expected_prompt_type, "{kind}");
            assert_eq!(credential.response_mode, expected_response_mode, "{kind}");
            assert_eq!(credential.host_patterns, vec!["*".to_string()], "{kind}");
        }
    }

    #[test]
    fn missing_response_mode_defaults_to_password_only() {
        let credential: SavedPrivilegeCredential = serde_json::from_value(serde_json::json!({
            "id": "legacy",
            "connection_id": "conn-1",
            "label": "Legacy",
            "prompt_type": "sudo",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
        }))
        .unwrap();

        assert_eq!(
            credential.response_mode,
            PrivilegeResponseMode::PasswordOnly
        );
        assert!(credential.host_patterns.is_empty());
    }

    #[test]
    fn two_stage_privilege_requires_totp_and_keeps_second_stage_patterns() {
        let mut store = load_empty_store("privilege-two-stage");
        let request = |totp_credential_id: Option<String>| SavePrivilegeCredentialRequest {
            connection_id: SSH_COMMON_PRIVILEGE_SCOPE_ID.into(),
            credential_id: Some("two-stage".into()),
            label: "Two stage".into(),
            prompt_type: PrivilegePromptType::Sudo,
            response_mode: PrivilegeResponseMode::PasswordThenTotp,
            username_hint: None,
            prompt_patterns: vec!["First Factor:".into()],
            host_patterns: vec!["hktkosl*".into()],
            second_factor_patterns: vec!["Second Factor:".into()],
            second_factor_user_hint: Some("deploy".into()),
            totp_credential_id,
            secret: Some(SecretString::from("first-factor-secret")),
            enabled: true,
            require_click_to_send: true,
        };
        assert!(store.save_privilege_credential(request(None)).is_err());
        let totp_credential_id = store
            .save_totp_credential(
                None,
                "otp",
                Some(&SecretString::from("JBSWY3DPEHPK3PXP")),
                Default::default(),
                crate::totp::DEFAULT_TOTP_PROMPT,
                true,
            )
            .unwrap();
        let saved = store
            .save_privilege_credential(request(Some(totp_credential_id.clone())))
            .unwrap();
        assert_eq!(saved.prompt_type, PrivilegePromptType::Sudo);
        assert_eq!(saved.response_mode, PrivilegeResponseMode::PasswordThenTotp);
        assert_eq!(saved.prompt_patterns, vec!["First Factor:".to_string()]);
        assert_eq!(
            saved.second_factor_patterns,
            vec!["Second Factor:".to_string()]
        );
        assert_eq!(saved.second_factor_user_hint.as_deref(), Some("deploy"));
        assert_eq!(
            saved.totp_credential_id.as_deref(),
            Some(totp_credential_id.as_str())
        );
        assert_eq!(
            store.delete_totp_credential(&totp_credential_id),
            Err(crate::totp::TotpError::InUse)
        );
    }

    #[test]
    fn ssh_common_automatic_fill_requires_host_pattern() {
        let mut store = load_empty_store("privilege-auto-host-pattern");
        let request = |host_patterns: Vec<String>| SavePrivilegeCredentialRequest {
            connection_id: SSH_COMMON_PRIVILEGE_SCOPE_ID.into(),
            credential_id: Some("group-sudo".into()),
            label: "Group sudo".into(),
            prompt_type: PrivilegePromptType::Sudo,
            response_mode: PrivilegeResponseMode::PasswordOnly,
            username_hint: None,
            prompt_patterns: Vec::new(),
            host_patterns,
            second_factor_patterns: Vec::new(),
            second_factor_user_hint: None,
            totp_credential_id: None,
            secret: Some(SecretString::from("group-secret")),
            enabled: true,
            require_click_to_send: false,
        };
        assert!(
            store
                .save_privilege_credential(request(Vec::new()))
                .is_err()
        );
        assert!(
            store
                .list_privilege_credentials(SSH_COMMON_PRIVILEGE_SCOPE_ID)
                .unwrap()
                .is_empty()
        );
        let saved = store
            .save_privilege_credential(request(vec!["hktkosl*".into()]))
            .unwrap();
        assert_eq!(saved.host_patterns, vec!["hktkosl*".to_string()]);
        assert!(!saved.require_click_to_send);
    }

    #[test]
    fn legacy_sudo_privilege_prompt_fragments_are_displayed_as_current_defaults() {
        let mut store = load_empty_store("privilege-legacy-sudo-patterns");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let now = Utc::now();
        store
            .privilege_credentials_for_scope_mut("conn-1")
            .unwrap()
            .push(SavedPrivilegeCredential {
                id: "cred-legacy".to_string(),
                connection_id: "conn-1".to_string(),
                label: "sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: vec![
                    "[sudo] password for".to_string(),
                    "sudo password".to_string(),
                ],
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                keychain_id: None,
                plaintext_secret: None,
                enabled: true,
                require_click_to_send: true,
                created_at: now,
                updated_at: now,
            });

        let credentials = store.list_privilege_credentials("conn-1").unwrap();
        assert_eq!(
            credentials[0].prompt_patterns,
            vec![
                "[sudo]".to_string(),
                "password for".to_string(),
                "的密码".to_string(),
                "sudo password".to_string()
            ]
        );
    }

    #[test]
    fn local_shell_privilege_credential_uses_dedicated_scope() {
        let mut store = load_empty_store("privilege-local-shell");

        let credential = store
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: LOCAL_SHELL_PRIVILEGE_CONNECTION_ID.to_string(),
                credential_id: Some("local-sudo".to_string()),
                label: "local sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: Some("deploy".to_string()),
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: Some(SecretString::from("local-secret")),
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap();

        assert_eq!(
            credential.connection_id,
            LOCAL_SHELL_PRIVILEGE_CONNECTION_ID
        );
        assert_eq!(
            store
                .list_privilege_credentials(LOCAL_SHELL_PRIVILEGE_CONNECTION_ID)
                .unwrap(),
            vec![credential]
        );
        assert_eq!(
            store
                .get_privilege_credential_secret(LOCAL_SHELL_PRIVILEGE_CONNECTION_ID, "local-sudo")
                .unwrap(),
            SecretString::from("local-secret")
        );
        assert!(store.get("local-shell:default").is_none());
    }

    #[test]
    fn ssh_common_privilege_storage_preserves_password_and_metadata_on_failure() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        let mut store = ConnectionStore::load(&path).unwrap();
        let make_request = |secret: &str| SavePrivilegeCredentialRequest {
            connection_id: SSH_COMMON_PRIVILEGE_SCOPE_ID.into(),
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
            secret: Some(SecretString::from(secret)),
            enabled: true,
            require_click_to_send: true,
        };
        let original = store
            .save_privilege_credential(make_request("original-secret"))
            .unwrap();
        assert_eq!(
            ConnectionStore::load(&path)
                .unwrap()
                .list_privilege_credentials(SSH_COMMON_PRIVILEGE_SCOPE_ID)
                .unwrap(),
            vec![original.clone()]
        );
        assert_eq!(
            store
                .list_privilege_credentials(LOCAL_SHELL_PRIVILEGE_CONNECTION_ID)
                .unwrap(),
            vec![]
        );
        let metadata = fs::read_to_string(&path).unwrap();
        assert!(!metadata.contains("original-secret"));
        store.path = directory.path().to_path_buf();
        assert!(
            store
                .save_privilege_credential(make_request("replacement-secret"))
                .is_err()
        );
        assert!(
            store
                .delete_privilege_credential(SSH_COMMON_PRIVILEGE_SCOPE_ID, &original.id)
                .is_err()
        );
        assert_eq!(
            store
                .list_privilege_credentials(SSH_COMMON_PRIVILEGE_SCOPE_ID)
                .unwrap(),
            vec![original.clone()]
        );
        assert_eq!(
            store
                .get_privilege_credential_secret(SSH_COMMON_PRIVILEGE_SCOPE_ID, &original.id)
                .unwrap(),
            "original-secret"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), metadata);
        store.path = path;
        let updated = store
            .save_privilege_credential(make_request("replacement-secret"))
            .unwrap();
        assert_eq!(
            store
                .get_privilege_credential_secret(SSH_COMMON_PRIVILEGE_SCOPE_ID, &updated.id)
                .unwrap(),
            "replacement-secret"
        );
        assert!(
            store
                .privilege_keychain
                .get(original.keychain_id.as_ref().unwrap())
                .is_err()
        );
        assert!(
            store
                .delete_privilege_credential(SSH_COMMON_PRIVILEGE_SCOPE_ID, &updated.id)
                .unwrap()
        );
        assert!(
            store
                .privilege_keychain
                .get(updated.keychain_id.as_ref().unwrap())
                .is_err()
        );
    }

    #[test]
    fn ssh_common_privilege_sync_requires_explicit_scope_and_cleans_actual_secret_slot() {
        let mut source = load_empty_store("common-privilege-source");
        source
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: SSH_COMMON_PRIVILEGE_SCOPE_ID.into(),
                credential_id: Some("shared".into()),
                label: "Shared sudo".into(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: Some(SecretString::from("shared-secret")),
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap();
        let owners = [SSH_COMMON_PRIVILEGE_SCOPE_ID.to_string()]
            .into_iter()
            .collect();
        assert!(
            source
                .export_privilege_sync_records(&Default::default())
                .unwrap()
                .is_empty()
        );
        let mut target = load_empty_store("common-privilege-target");
        target
            .prepare_privilege_sync(
                source.export_privilege_sync_records(&owners).unwrap(),
                &owners,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(
            target
                .get_privilege_credential_secret(SSH_COMMON_PRIVILEGE_SCOPE_ID, "shared")
                .unwrap(),
            "shared-secret"
        );
        let saved = target
            .list_privilege_credentials(SSH_COMMON_PRIVILEGE_SCOPE_ID)
            .unwrap();
        target
            .prepare_privilege_sync(Vec::new(), &Default::default(), |_| Ok(()))
            .unwrap();
        assert_eq!(
            target
                .list_privilege_credentials(SSH_COMMON_PRIVILEGE_SCOPE_ID)
                .unwrap(),
            saved
        );
        assert!(
            target
                .list_privilege_credentials(LOCAL_SHELL_PRIVILEGE_CONNECTION_ID)
                .unwrap()
                .is_empty()
        );
        target
            .delete_privilege_credential(SSH_COMMON_PRIVILEGE_SCOPE_ID, "shared")
            .unwrap();
        assert!(
            target
                .privilege_keychain
                .get(saved[0].keychain_id.as_ref().unwrap())
                .is_err()
        );
    }

    #[test]
    fn privilege_credential_metadata_update_preserves_existing_secret() {
        let mut store = load_empty_store("privilege-metadata-update");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();

        let credential = store
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".to_string(),
                credential_id: Some("cred-1".to_string()),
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
        let keychain_id = credential.keychain_id;

        let updated = store
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".to_string(),
                credential_id: Some("cred-1".to_string()),
                label: "renamed sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: Some("deploy".to_string()),
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: None,
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap();

        assert_eq!(updated.keychain_id, keychain_id);
        assert_eq!(
            store
                .get_privilege_credential_secret("conn-1", "cred-1")
                .unwrap(),
            SecretString::from("sudo-secret")
        );
    }

    #[test]
    fn imported_privilege_secret_survives_a_reused_pending_cleanup_reference() {
        let mut store = load_empty_store("privilege-import-pending-cleanup");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        store
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".into(),
                credential_id: Some("cred-1".into()),
                label: "sudo".into(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: None,
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap();
        // A prior import retired this slot while the credential backend was
        // temporarily unable to delete it. The next import reuses that slot.
        let reference = privilege_keychain_id("conn-1", "cred-1");
        store
            .privilege_keychain
            .store(&reference, &SecretString::from("retired-fixture"))
            .unwrap();
        store
            .data
            .pending_privilege_keychain_cleanup
            .push(reference);
        store.save().unwrap();
        let mut imported = store.get("conn-1").unwrap().clone();
        imported.privilege_credentials[0].plaintext_secret =
            Some(SecretString::from("replacement-fixture"));
        store
            .upsert_imported_connections_transaction(vec![imported])
            .unwrap();
        assert_eq!(
            store
                .get_privilege_credential_secret("conn-1", "cred-1")
                .unwrap(),
            SecretString::from("replacement-fixture")
        );
        let persisted: ConnectionStoreData =
            serde_json::from_slice(&fs::read(&store.path).unwrap()).unwrap();
        assert!(persisted.pending_privilege_keychain_cleanup.is_empty());
    }

    #[test]
    fn imported_privilege_metadata_preserves_existing_secret() {
        let mut store = load_empty_store("privilege-import-metadata");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let original = store
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".to_string(),
                credential_id: Some("cred-1".to_string()),
                label: "sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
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
        let original_keychain_id = original.keychain_id.unwrap();

        let mut imported = store.get("conn-1").unwrap().clone();
        imported.privilege_credentials[0].label = "renamed sudo".to_string();
        imported.privilege_credentials[0].connection_id.clear();
        imported.privilege_credentials[0].keychain_id = None;
        imported.privilege_credentials[0].plaintext_secret = None;
        store
            .upsert_imported_connections_transaction(vec![imported])
            .unwrap();

        let credential = &store.get("conn-1").unwrap().privilege_credentials[0];
        assert_eq!(credential.connection_id, "conn-1");
        assert_eq!(credential.label, "renamed sudo");
        assert_eq!(
            credential.keychain_id.as_deref(),
            Some(original_keychain_id.as_str())
        );
        assert_eq!(
            store
                .get_privilege_credential_secret("conn-1", "cred-1")
                .unwrap(),
            SecretString::from("sudo-secret")
        );
    }

    #[test]
    fn imported_privilege_metadata_does_not_inherit_secret_for_mismatched_type_or_scope() {
        for (label, expected_type, expected_scope) in [
            (
                "privilege-import-kind-mismatch",
                PrivilegePromptType::Su,
                "conn-1",
            ),
            (
                "privilege-import-scope-mismatch",
                PrivilegePromptType::Sudo,
                "other-scope",
            ),
        ] {
            let mut store = load_empty_store(label);
            store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
            let original = store
                .save_privilege_credential(SavePrivilegeCredentialRequest {
                    connection_id: "conn-1".to_string(),
                    credential_id: Some("cred-1".to_string()),
                    label: "sudo".to_string(),
                    prompt_type: PrivilegePromptType::Sudo,
                    response_mode: PrivilegeResponseMode::PasswordOnly,
                    username_hint: None,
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
            let original_keychain_id = original.keychain_id.unwrap();

            let mut imported = store.get("conn-1").unwrap().clone();
            imported.privilege_credentials[0].prompt_type = expected_type;
            imported.privilege_credentials[0].connection_id = expected_scope.to_string();
            imported.privilege_credentials[0].keychain_id = None;
            imported.privilege_credentials[0].plaintext_secret = None;
            store
                .upsert_imported_connections_transaction(vec![imported])
                .unwrap();

            let credential = &store.get("conn-1").unwrap().privilege_credentials[0];
            assert_eq!(credential.prompt_type, expected_type, "{label}");
            assert_eq!(credential.connection_id, expected_scope, "{label}");
            assert_eq!(credential.keychain_id, None, "{label}");
            assert!(
                store.privilege_keychain.get(&original_keychain_id).is_err(),
                "{label}"
            );
        }
    }

    #[test]
    fn proxy_hop_key_passphrase_survives_copy_and_is_removed_by_explicit_clear() {
        let mut store = load_empty_store("proxy-hop-passphrase-preserve");
        let mut req = request("conn-1", SavedAuth::Agent);
        req.proxy_chain = vec![SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.com".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth: SavedAuth::Key {
                key_path: "/tmp/jump-key".to_string(),
                has_passphrase: true,
                passphrase_keychain_id: None,
                plaintext_passphrase: Some(SecretString::from("jump-key-secret")),
            },
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        }];
        store.upsert(req).unwrap();
        let existing_hop = store.get("conn-1").unwrap().proxy_chain[0].clone();
        let previous_keychain_id = match &existing_hop.auth {
            SavedAuth::Key {
                passphrase_keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected proxy auth: {other:?}"),
        };

        let mut update = request("conn-1", SavedAuth::Agent);
        update.proxy_chain = vec![existing_hop];
        store.upsert(update).unwrap();

        match &store.get("conn-1").unwrap().proxy_chain[0].auth {
            SavedAuth::Key {
                has_passphrase,
                passphrase_keychain_id: Some(keychain_id),
                plaintext_passphrase: None,
                ..
            } => {
                assert!(*has_passphrase);
                assert_eq!(keychain_id, &previous_keychain_id);
            }
            other => panic!("unexpected proxy auth: {other:?}"),
        }
        assert_eq!(
            store.keychain.get(&previous_keychain_id).unwrap(),
            SecretString::from("jump-key-secret")
        );

        let mut update = request("conn-1", SavedAuth::Agent);
        update.proxy_chain = vec![SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.com".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth: SavedAuth::Key {
                key_path: "/tmp/jump-key".to_string(),
                has_passphrase: false,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            },
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        }];
        store.upsert(update).unwrap();

        match &store.get("conn-1").unwrap().proxy_chain[0].auth {
            SavedAuth::Key {
                has_passphrase,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
                ..
            } => assert!(!*has_passphrase),
            other => panic!("unexpected proxy auth: {other:?}"),
        }
        assert!(store.keychain.get(&previous_keychain_id).is_err());
    }

    #[test]
    fn imported_connection_transaction_rolls_back_staged_config_on_later_error() {
        let mut store = load_empty_store("import-transaction-rollback");
        let good = SavedConnection {
            id: "good".to_string(),
            version: CONFIG_VERSION,
            name: "Good".to_string(),
            group: None,
            notes: None,
            host: "good.example.com".to_string(),
            port: 22,
            username: "me".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from("secret")),
            },
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            options: ConnectionOptions::default(),
            created_at: chrono::Utc::now(),
            last_used_at: None,
            updated_at: None,
            color: None,
            icon_background_color: None,
            icon: None,
            tags: Vec::new(),
            post_connect_command: None,
            privilege_credentials: Vec::new(),
        };
        let mut bad = good.clone();
        bad.id = "bad".to_string();
        bad.name = "Bad".to_string();
        bad.host.clear();

        let result = store.upsert_imported_connections_transaction(vec![good, bad]);

        assert!(result.is_err());
        assert!(store.connections().is_empty());
    }

    #[test]
    fn imported_privilege_targets_only_include_secrets_that_will_be_written() {
        let mut store = load_empty_store("import-privilege-snapshot-scope");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let mut imported = store.get("conn-1").unwrap().clone();
        let now = Utc::now();
        imported.privilege_credentials = vec![
            SavedPrivilegeCredential {
                id: "preserved".to_string(),
                connection_id: imported.id.clone(),
                label: "Preserved".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                keychain_id: Some(privilege_keychain_id(&imported.id, "preserved")),
                plaintext_secret: None,
                enabled: true,
                require_click_to_send: true,
                created_at: now,
                updated_at: now,
            },
            SavedPrivilegeCredential {
                id: "replaced".to_string(),
                connection_id: imported.id.clone(),
                label: "Replaced".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                keychain_id: None,
                plaintext_secret: Some(SecretString::from("replacement")),
                enabled: true,
                require_click_to_send: true,
                created_at: now,
                updated_at: now,
            },
        ];

        let ids = collect_imported_privilege_keychain_ids(&[imported]);

        assert_eq!(
            ids,
            HashSet::from([privilege_keychain_id("conn-1", "replaced")])
        );
    }

    #[test]
    fn saved_connection_sync_snapshot_revision_tracks_record_updated_at() {
        let mut store = load_empty_store("sync-updated-at-revision");
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let first = store.export_saved_connections_snapshot().unwrap();
        let first_record_revision = first.records[0].revision.clone();

        store.data.connections[0].updated_at = Some(Utc::now() + chrono::Duration::seconds(1));
        let second = store.export_saved_connections_snapshot().unwrap();

        assert_eq!(second.records[0].revision, first_record_revision);
        assert_ne!(second.revision, first.revision);
    }

    #[test]
    fn batch_delete_rolls_back_both_catalogs_and_reloads_newer_disk_edits() {
        let mut store = load_empty_store("batch-delete");
        store.upsert(request("shared", SavedAuth::Agent)).unwrap();
        store.upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
            id: Some("shared".into()),
            name: "Shell".into(),
            ..Default::default()
        }).unwrap();
        let mut peer = ConnectionStore::load(store.path.clone()).unwrap();
        let targets = [
            (ProfileKind::LocalTerminal, "shared"),
            (ProfileKind::Connection, "shared"),
            (ProfileKind::Connection, "shared"),
        ];
        inject_atomic_replace_failure();
        assert!(store.delete_profiles(&targets).is_err());
        assert_eq!(store.get("shared").unwrap().id, "shared");
        assert_eq!(store.local_terminal_profiles()[0].name, "Shell");
        assert!(store.data.connection_tombstones.is_empty());
        assert!(store.data.local_terminal_tombstones.is_empty());
        peer.upsert(request("newer", SavedAuth::Agent)).unwrap();
        assert_eq!(store.delete_profiles(&targets).unwrap(), [true, true, false]);
        let disk = ConnectionStore::load_read_only(store.path()).unwrap();
        assert!(disk.get("shared").is_none());
        assert!(disk.local_terminal_profiles().is_empty());
        assert_eq!(disk.get("newer").unwrap().id, "newer");
        assert_eq!(disk.data.connection_tombstones[0].id,"shared");
        assert_eq!(disk.data.local_terminal_tombstones[0].id,"shared");
    }

    #[test]
    fn saved_connection_sync_exports_tombstone_and_applies_remote_delete() {
        let mut target = load_empty_store("sync-delete-target");
        target.upsert(request("conn-1", SavedAuth::Agent)).unwrap();

        let mut source = load_empty_store("sync-delete-source");
        source.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        source.delete("conn-1").unwrap();
        let snapshot = source.export_saved_connections_snapshot().unwrap();
        assert_eq!(snapshot.records.len(), 1);
        let record = &snapshot.records[0];
        assert_eq!(record.id, "conn-1");
        assert!(record.deleted);
        assert!(record.payload.is_none());
        assert!(!record.revision.is_empty());

        let outcome = target
            .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Merge)
            .unwrap();

        assert_eq!(outcome.result.applied, 1);
        assert_eq!(outcome.deleted_connection_ids, vec!["conn-1".to_string()]);
        assert!(target.get("conn-1").is_none());
    }

    #[test]
    fn saved_connection_sync_merge_applies_kerberos_policy_and_keeps_local_fallback_secret() {
        let mut target = load_empty_store("sync-kerberos-target");
        target
            .upsert(request(
                "conn-1",
                SavedAuth::Password {
                    empty_password: false,

                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("local-fallback-secret")),
                },
            ))
            .unwrap();
        let local_keychain_id = match &target.get("conn-1").unwrap().auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected auth: {other:?}"),
        };

        let mut source = load_empty_store("sync-kerberos-source");
        source
            .upsert(request(
                "conn-1",
                SavedAuth::with_kerberos_preferred(
                    SavedAuth::Password {
                        empty_password: false,

                        keychain_id: None,
                        plaintext_password: None,
                    },
                    Some("host/server.example.test".to_string()),
                    true,
                ),
            ))
            .unwrap();

        target
            .apply_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();

        assert!(matches!(
                    &target.get("conn-1").unwrap().auth,
                    SavedAuth::KerberosPreferred {
                        server_identity: Some(identity),
                        delegate_credentials: true,
                        fallback,
                    } if identity == "host/server.example.test"
                        && matches!(fallback.as_ref(), SavedAuth::Password {
                            keychain_id: Some(keychain_id),
                            plaintext_password: None,

                    ..
        } if keychain_id == &local_keychain_id)
                ));
        assert_eq!(
            target.keychain.get(&local_keychain_id).unwrap(),
            "local-fallback-secret"
        );
    }

    #[test]
    fn prepared_saved_connection_sync_rollback_preserves_file_and_keychain_secret() {
        let path = temp_store_path("sync-prepare-rollback");
        let mut target = ConnectionStore::load(&path).unwrap();
        target
            .upsert(request(
                "conn-1",
                SavedAuth::Password {
                    empty_password: false,

                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("rollback-secret-marker")),
                },
            ))
            .unwrap();
        let keychain_id = match &target.get("conn-1").unwrap().auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected auth: {other:?}"),
        };
        let original_file = fs::read(&path).unwrap();

        let mut source = load_empty_store("sync-prepare-rollback-source");
        source.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        source.delete("conn-1").unwrap();
        let prepared = target
            .prepare_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();

        assert!(target.get("conn-1").is_none());
        assert_eq!(
            target.keychain.get(&keychain_id).unwrap(),
            "rollback-secret-marker"
        );
        assert!(!format!("{prepared:?}").contains("rollback-secret-marker"));

        target
            .rollback_prepared_saved_connections_snapshot(&prepared)
            .unwrap();

        assert!(target.get("conn-1").is_some());
        assert_eq!(fs::read(&path).unwrap(), original_file);
        assert_eq!(
            target.keychain.get(&keychain_id).unwrap(),
            "rollback-secret-marker"
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn connection_store_checkpoint_restores_complete_data_and_exact_file() {
        let path = temp_store_path("complete-checkpoint");
        let mut store = ConnectionStore::load(&path).unwrap();
        store.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let now = Utc::now();
        store
            .data
            .groups
            .push("checkpoint-group-marker".to_string());
        store.data.recent.push("conn-1".to_string());
        store
            .data
            .connection_tombstones
            .push(DeletedConnectionTombstone {
                id: "deleted-connection-marker".to_string(),
                deleted_at: now,
            });
        store.data.managed_ssh_keys.push(ManagedSshKey {
            certificate: None,
            id: "managed-key-marker".to_string(),
            secret_id: "managed-secret-reference".to_string(),
            name: "Managed checkpoint key".to_string(),
            fingerprint: "SHA256:checkpoint".to_string(),
            public_key: "ssh-ed25519 checkpoint".to_string(),
            requires_passphrase: false,
            origin: ManagedSshKeyOrigin::OxideImport,
            created_at: now,
            updated_at: now,
        });
        store
            .data
            .serial_profiles
            .push(SerialProfile::new("Serial checkpoint", "/dev/tty-test"));
        store
            .data
            .telnet_profiles
            .push(TelnetProfile::new("Telnet checkpoint", "telnet.test", 23));
        store.save().unwrap();
        let original_data = serde_json::to_value(&store.data).unwrap();
        let original_file = fs::read(&path).unwrap();
        let checkpoint = store.create_checkpoint().unwrap();

        store.data = StoreSnapshot::default();
        store.data.groups.push("replacement".to_string());
        store.save().unwrap();
        store.restore_checkpoint(&checkpoint).unwrap();

        assert_eq!(serde_json::to_value(&store.data).unwrap(), original_data);
        assert_eq!(fs::read(&path).unwrap(), original_file);
        assert_eq!(
            serde_json::to_value(ConnectionStore::load(&path).unwrap().data).unwrap(),
            original_data
        );
        let checkpoint_debug = format!("{checkpoint:?}");
        assert!(!checkpoint_debug.contains("checkpoint-group-marker"));
        assert!(!checkpoint_debug.contains("managed-secret-reference"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn connection_store_checkpoint_preserves_unknown_raw_fields() {
        let path = temp_store_path("checkpoint-unknown-fields");
        let original_file = serde_json::to_vec_pretty(&serde_json::json!({
            "version": CONFIG_VERSION,
            "groups": ["original"],
            "futureCompatibleMarker": {
                "nested": "must-survive-rollback"
            }
        }))
        .unwrap();
        fs::write(&path, &original_file).unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        let checkpoint = store.create_checkpoint().unwrap();

        store.data.groups.push("prepared".to_string());
        store.save().unwrap();
        assert!(
            !fs::read_to_string(&path)
                .unwrap()
                .contains("futureCompatibleMarker")
        );

        store.restore_checkpoint(&checkpoint).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original_file);
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("must-survive-rollback")
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn committed_saved_connection_sync_defers_secret_cleanup_until_finalize() {
        let mut target = load_empty_store("sync-deferred-cleanup");
        target
            .upsert(request(
                "conn-1",
                SavedAuth::Password {
                    empty_password: false,

                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("deferred-secret")),
                },
            ))
            .unwrap();
        let keychain_id = match &target.get("conn-1").unwrap().auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected auth: {other:?}"),
        };
        let privilege = target
            .save_privilege_credential(SavePrivilegeCredentialRequest {
                connection_id: "conn-1".to_string(),
                credential_id: None,
                label: "Sudo".to_string(),
                prompt_type: PrivilegePromptType::Sudo,
                response_mode: PrivilegeResponseMode::PasswordOnly,
                username_hint: None,
                prompt_patterns: Vec::new(),
                host_patterns: Vec::new(),
                second_factor_patterns: Vec::new(),
                second_factor_user_hint: None,
                totp_credential_id: None,
                secret: Some(SecretString::from("deferred-privilege-secret")),
                enabled: true,
                require_click_to_send: true,
            })
            .unwrap();
        let privilege_keychain_id = privilege.keychain_id.unwrap();

        let mut source = load_empty_store("sync-deferred-cleanup-source");
        source.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        source.delete("conn-1").unwrap();
        let prepared = target
            .prepare_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        let mut cleanup = target
            .commit_prepared_saved_connections_snapshot(prepared)
            .unwrap();

        assert_eq!(cleanup.pending_keychain_entries(), 2);
        assert_eq!(
            target.keychain.get(&keychain_id).unwrap(),
            "deferred-secret"
        );

        target
            .upsert(request("conn-live", SavedAuth::Agent))
            .unwrap();
        let live_scopes = [
            "conn-live",
            LOCAL_SHELL_PRIVILEGE_CONNECTION_ID,
            SSH_COMMON_PRIVILEGE_SCOPE_ID,
        ];
        let live_references = live_scopes
            .iter()
            .map(|scope| {
                target
                    .save_privilege_credential(SavePrivilegeCredentialRequest {
                        connection_id: (*scope).into(),
                        credential_id: Some("live-credential".into()),
                        label: "sudo".into(),
                        prompt_type: PrivilegePromptType::Sudo,
                        response_mode: PrivilegeResponseMode::PasswordOnly,
                        username_hint: None,
                        prompt_patterns: Vec::new(),
                        host_patterns: Vec::new(),
                        second_factor_patterns: Vec::new(),
                        second_factor_user_hint: None,
                        totp_credential_id: None,
                        secret: Some(SecretString::from("live-privilege-fixture")),
                        enabled: true,
                        require_click_to_send: true,
                    })
                    .unwrap()
                    .keychain_id
                    .unwrap()
            })
            .collect::<Vec<_>>();
        target
            .data
            .pending_privilege_keychain_cleanup
            .extend(live_references);
        target
            .finalize_saved_connections_sync_cleanup(&mut cleanup)
            .unwrap();

        assert_eq!(cleanup.pending_keychain_entries(), 0);
        assert!(target.keychain.get(&keychain_id).is_err());
        assert!(
            target
                .privilege_keychain
                .get(&privilege_keychain_id)
                .is_err()
        );
        for scope in live_scopes {
            assert_eq!(
                target
                    .get_privilege_credential_secret(scope, "live-credential")
                    .unwrap(),
                SecretString::from("live-privilege-fixture"),
                "{scope}"
            );
        }
        assert!(target.data.pending_privilege_keychain_cleanup.is_empty());
    }

    #[test]
    fn dropping_prepared_saved_connection_sync_keeps_data_and_secret_for_explicit_recovery() {
        let path = temp_store_path("sync-prepared-drop");
        let mut target = ConnectionStore::load(&path).unwrap();
        target
            .upsert(request(
                "conn-1",
                SavedAuth::Password {
                    empty_password: false,

                    keychain_id: None,
                    plaintext_password: Some(SecretString::from("prepared-drop-secret")),
                },
            ))
            .unwrap();
        let keychain_id = match &target.get("conn-1").unwrap().auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => keychain_id.clone(),
            other => panic!("unexpected auth: {other:?}"),
        };

        let mut source = load_empty_store("sync-prepared-drop-source");
        source.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        source.delete("conn-1").unwrap();
        let prepared = target
            .prepare_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        drop(prepared);

        assert!(target.get("conn-1").is_none());
        assert!(
            ConnectionStore::load(&path)
                .unwrap()
                .get("conn-1")
                .is_none()
        );
        assert_eq!(
            target.keychain.get(&keychain_id).unwrap(),
            "prepared-drop-secret"
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn failed_saved_connection_sync_prepare_restores_original_state() {
        let path = temp_store_path("sync-prepare-save-failure");
        let mut target = ConnectionStore::load(&path).unwrap();
        target.upsert(request("local", SavedAuth::Agent)).unwrap();
        let original_file = fs::read(&path).unwrap();

        let mut source = load_empty_store("sync-prepare-save-failure-source");
        source.upsert(request("remote", SavedAuth::Agent)).unwrap();
        inject_atomic_replace_failure();

        assert!(
            target
                .prepare_saved_connections_snapshot(
                    source.export_saved_connections_snapshot().unwrap(),
                    SavedConnectionsConflictStrategy::Replace,
                )
                .is_err()
        );
        assert!(target.get("local").is_some());
        assert!(target.get("remote").is_none());
        assert_eq!(fs::read(&path).unwrap(), original_file);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn failed_saved_connection_sync_rollback_can_be_retried() {
        let path = temp_store_path("sync-rollback-retry");
        let mut target = ConnectionStore::load(&path).unwrap();
        target.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        let original_file = fs::read(&path).unwrap();

        let mut source = load_empty_store("sync-rollback-retry-source");
        source.upsert(request("conn-1", SavedAuth::Agent)).unwrap();
        source.delete("conn-1").unwrap();
        let prepared = target
            .prepare_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        let prepared_file = fs::read(&path).unwrap();
        inject_atomic_replace_failure();

        assert!(
            target
                .rollback_prepared_saved_connections_snapshot(&prepared)
                .is_err()
        );
        assert!(target.get("conn-1").is_none());
        assert_eq!(fs::read(&path).unwrap(), prepared_file);

        target
            .rollback_prepared_saved_connections_snapshot(&prepared)
            .unwrap();
        assert!(target.get("conn-1").is_some());
        assert_eq!(fs::read(&path).unwrap(), original_file);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn saved_connection_sync_apply_skip_reports_name_conflict() {
        let mut source = load_empty_store("sync-name-source");
        let mut source_req = request("remote-id", SavedAuth::Agent);
        source_req.name = "Shared".to_string();
        source.upsert(source_req).unwrap();
        let snapshot = source.export_saved_connections_snapshot().unwrap();

        let mut target = load_empty_store("sync-name-target");
        let mut target_req = request("local-id", SavedAuth::Agent);
        target_req.name = "Shared".to_string();
        target.upsert(target_req).unwrap();
        let outcome = target
            .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Skip)
            .unwrap();

        assert_eq!(outcome.result.applied, 0);
        assert_eq!(outcome.result.skipped, 1);
        assert_eq!(outcome.result.conflicts, 1);
        assert!(target.get("local-id").is_some());
        assert!(target.get("remote-id").is_none());
    }

    #[test]
    fn saved_connection_sync_roundtrip_preserves_upstream_proxy_and_all_options() {
        let mut source = load_empty_store("sync-all-fields-source");
        let mut source_request = request("conn-1", SavedAuth::Agent);
        source_request.name = "Production".to_string();
        source_request.group = Some("Operations".to_string());
        source_request.notes = Some("Primary host\nOwner: Platform".to_string());
        source_request.color = Some("#123456".to_string());
        source_request.icon = Some("server".to_string());
        source_request.tags = vec!["prod".to_string(), "critical".to_string()];
        source.upsert(source_request).unwrap();
        let source_connection = source.data.connections.first_mut().unwrap();
        source_connection.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
            proxy: SavedUpstreamProxyConfig {
                protocol: SavedUpstreamProxyProtocol::HttpConnect,
                host: "proxy.example.test".to_string(),
                port: 8443,
                auth: SavedUpstreamProxyAuth::Password {
                    username: "proxy-user".to_string(),
                    keychain_id: Some("proxy-keychain-id".to_string()),
                    plaintext_password: None,
                },
                remote_dns: false,
                no_proxy: "localhost,.internal".to_string(),
            },
        };
        source_connection.options = ConnectionOptions {
            ssh_config_auth: None,
            host_tool_overrides: serde_json::from_str(
                r#"{"gpu":{"enabled":false},"logs":{"interval_secs":0}}"#,
            )
            .unwrap(),
            ssh_tools: crate::ConnectionSshTools {
                ide: false,
                drill_down: false,
                ..Default::default()
            },
            totp_credential_id: None,
            connect_timeout_seconds: Some(180),
            keep_alive_interval: 37,
            keep_alive_count_max: Some(6),
            compression: true,
            jump_host: Some("legacy-jump".to_string()),
            term_type: Some("xterm-direct".to_string()),
            agent_forwarding: true,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: true,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            x11_forwarding: ConnectionX11ForwardingOptions {
                enabled: true,
                mode: ConnectionX11ForwardingMode::Untrusted,
                untrusted_timeout_seconds: 1_800,
            },
            dedicated_new_terminal_connection: true,
            open_sftp_on_connect: false,
            disable_sftp_on_connect: true,
            ssh_channel_strategy: SshChannelStrategy::DedicatedPerConsumer,
            login_actions: Default::default(),
            post_connect_command: Some("uname -a".to_string()),
            default_project_directory: Some("/srv/application".into()),
            pre_connect_command: None,
            disable_remote_env_detection: true,
            terminal: ConnectionTerminalOptions::default(),
        };
        source.save().unwrap();

        let snapshot = source.export_saved_connections_snapshot().unwrap();
        let snapshot_json = serde_json::to_string(&snapshot).unwrap();
        assert!(!snapshot_json.contains("proxy-keychain-id"));
        let mut target = load_empty_store("sync-all-fields-target");
        target
            .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Replace)
            .unwrap();

        let imported = target.get("conn-1").unwrap();
        assert_eq!(imported.name, "Production");
        assert_eq!(imported.group.as_deref(), Some("Operations"));
        assert_eq!(
            imported.notes.as_deref(),
            Some("Primary host\nOwner: Platform")
        );
        assert_eq!(imported.color.as_deref(), Some("#123456"));
        assert_eq!(imported.icon.as_deref(), Some("server"));
        assert_eq!(imported.tags, vec!["prod", "critical"]);
        assert!(imported.options.disable_remote_env_detection);
        assert_eq!(
            imported.options.ssh_tools,
            crate::ConnectionSshTools {
                ide: false,
                drill_down: false,
                ..Default::default()
            }
        );
        assert_eq!(
            serde_json::to_value(&imported.options.host_tool_overrides).unwrap(),
            serde_json::json!({"gpu":{"enabled":false},"logs":{"interval_secs":0}})
        );
        assert_eq!(imported.options.connect_timeout_seconds, Some(180));
        assert_eq!(imported.options.keep_alive_interval, 37);
        assert!(imported.options.compression);
        assert_eq!(imported.options.jump_host.as_deref(), Some("legacy-jump"));
        assert_eq!(imported.options.term_type.as_deref(), Some("xterm-direct"));
        assert!(imported.options.agent_forwarding);
        assert!(imported.options.legacy_ssh_compatibility);
        assert_eq!(
            imported.options.x11_forwarding,
            ConnectionX11ForwardingOptions {
                enabled: true,
                mode: ConnectionX11ForwardingMode::Untrusted,
                untrusted_timeout_seconds: 1_800,
            }
        );
        assert!(imported.options.dedicated_new_terminal_connection);
        assert_eq!(
            imported.options.sftp_on_connect_policy(),
            ConnectionSftpOnConnectPolicy::Disabled
        );
        assert_eq!(
            imported.options.post_connect_command.as_deref(),
            Some("uname -a")
        );
        assert_eq!(
            imported.default_project_directory(),
            Some("/srv/application")
        );
        let SavedUpstreamProxyPolicy::Custom { proxy } = &imported.upstream_proxy else {
            panic!("custom upstream proxy should survive sync");
        };
        assert_eq!(proxy.protocol, SavedUpstreamProxyProtocol::HttpConnect);
        assert_eq!(proxy.host, "proxy.example.test");
        assert_eq!(proxy.port, 8443);
        assert!(!proxy.remote_dns);
        assert_eq!(proxy.no_proxy, "localhost,.internal");
        let SavedUpstreamProxyAuth::Password {
            username,
            keychain_id,
            plaintext_password,
        } = &proxy.auth
        else {
            panic!("proxy password metadata should survive sync");
        };
        assert_eq!(username, "proxy-user");
        assert!(keychain_id.is_none());
        assert!(plaintext_password.is_none());
    }

    #[test]
    fn saved_connection_sync_accepts_legacy_records_without_full_options() {
        let mut source = load_empty_store("sync-legacy-options-source");
        let mut source_request = request("conn-1", SavedAuth::Agent);
        source_request.agent_forwarding = true;
        source_request.legacy_ssh_compatibility = true;
        source_request.post_connect_command = Some("whoami".to_string());
        source.upsert(source_request).unwrap();
        let snapshot = source.export_saved_connections_snapshot().unwrap();
        let mut snapshot_json = serde_json::to_value(snapshot).unwrap();
        snapshot_json["records"][0]
            .as_object_mut()
            .unwrap()
            .remove("options");
        let legacy_snapshot: SavedConnectionsSyncSnapshot =
            serde_json::from_value(snapshot_json).unwrap();

        let mut target = load_empty_store("sync-legacy-options-target");
        target
            .apply_saved_connections_snapshot(
                legacy_snapshot,
                SavedConnectionsConflictStrategy::Replace,
            )
            .unwrap();

        let imported = target.get("conn-1").unwrap();
        assert!(imported.options.agent_forwarding);
        assert!(imported.options.legacy_ssh_compatibility);
        assert_eq!(
            imported.options.post_connect_command.as_deref(),
            Some("whoami")
        );
        assert_eq!(imported.options.keep_alive_interval, 0);
        assert!(!imported.options.compression);
    }

    #[test]
    fn connection_store_data_defaults_missing_keys_and_ignores_removed_profiles() {
        let data: ConnectionStoreData = serde_json::from_value(serde_json::json!({
            "version": CONFIG_VERSION,
            "connections": [],
            "groups": [],
            "recent": [],
            "raw_tcp_profiles": [{"id": "legacy-tcp"}],
            "raw_udp_profiles": [{"id": "legacy-udp"}]
        }))
        .unwrap();

        assert!(data.managed_ssh_keys.is_empty());
        assert!(data.serial_profiles.is_empty());
        assert!(data.telnet_profiles.is_empty());
        assert!(data.connections.is_empty());
    }

    #[test]
    fn serial_profile_metadata_round_trips_without_ssh_fields() {
        let now = Utc::now();
        let profile = SerialProfile {
            id: "serial-1".to_string(),
            name: "Lab console".to_string(),
            group: Some("Lab".to_string()),
            notes: Some("Rack B".to_string()),
            icon: Some("radio".to_string()),
            color: Some("#fcd34d".to_string()),
            icon_background_color: Some("#451a03".to_string()),
            port_path: "/dev/cu.usbserial-1".to_string(),
            baud_rate: 115_200,
            data_bits: 8,
            stop_bits: 1,
            parity: SerialParity::None,
            flow_control: SerialFlowControl::Hardware,
            input_line_ending: SerialLineEnding::CrLf,
            output_line_ending: SerialLineEnding::Lf,
            terminal: ConnectionTerminalOptions::default(),
            pre_connect_command: None,
            connect_on_open: true,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        };
        let data = ConnectionStoreData {
            serial_profiles: vec![profile.clone()],
            ..ConnectionStoreData::default()
        };

        let value = serde_json::to_value(&data).unwrap();

        assert_eq!(value["serial_profiles"][0]["id"], "serial-1");
        assert_eq!(value["serial_profiles"][0]["icon"], "radio");
        assert_eq!(value["serial_profiles"][0]["color"], "#fcd34d");
        assert_eq!(
            value["serial_profiles"][0]["icon_background_color"],
            "#451a03"
        );
        assert_eq!(value["serial_profiles"][0]["flow_control"], "hardware");
        assert_eq!(value["serial_profiles"][0]["input_line_ending"], "crlf");
        assert_eq!(value["serial_profiles"][0]["output_line_ending"], "lf");
        assert!(value["serial_profiles"][0].get("host").is_none());
        assert!(value["serial_profiles"][0].get("username").is_none());
        assert!(value["serial_profiles"][0].get("auth").is_none());

        let mut legacy_value = value.clone();
        legacy_value["serial_profiles"][0]
            .as_object_mut()
            .unwrap()
            .remove("input_line_ending");
        legacy_value["serial_profiles"][0]
            .as_object_mut()
            .unwrap()
            .remove("output_line_ending");
        let legacy_round_trip: ConnectionStoreData = serde_json::from_value(legacy_value).unwrap();
        assert_eq!(
            legacy_round_trip.serial_profiles[0].input_line_ending,
            SerialLineEnding::None
        );
        assert_eq!(
            legacy_round_trip.serial_profiles[0].output_line_ending,
            SerialLineEnding::None
        );

        let round_trip: ConnectionStoreData = serde_json::from_value(value).unwrap();
        assert_eq!(round_trip.serial_profiles, vec![profile]);
        assert!(round_trip.connections.is_empty());
    }

    #[test]
    fn telnet_profile_metadata_round_trips_without_ssh_fields() {
        let now = Utc::now();
        let profile = TelnetProfile {
            input_line_ending: SerialLineEnding::None,
            output_line_ending: SerialLineEnding::None,
            upstream_proxy: SavedUpstreamProxyPolicy::Direct,
            id: "telnet-1".to_string(),
            name: "Router console".to_string(),
            group: Some("Lab".to_string()),
            notes: Some("Legacy management plane".to_string()),
            icon: Some("network".to_string()),
            color: Some("#86efac".to_string()),
            icon_background_color: Some("#052e16".to_string()),
            host: "192.168.1.1".to_string(),
            port: 23,
            terminal: ConnectionTerminalOptions {
                encoding: Some(ConnectionTerminalEncoding::Big5),
                backspace_sequence: None,
                delete_sequence: Some(ConnectionTerminalDeleteSequence::ControlH),
                semantic_scheme: None,
                highlight_rule_set: None,
                session_log_policy: ConnectionTerminalSessionLogPolicy::Disabled,
                ..ConnectionTerminalOptions::default()
            },
            pre_connect_command: None,
            connect_on_open: true,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        };
        let data = ConnectionStoreData {
            telnet_profiles: vec![profile.clone()],
            ..ConnectionStoreData::default()
        };

        let value = serde_json::to_value(&data).unwrap();

        assert_eq!(value["telnet_profiles"][0]["id"], "telnet-1");
        assert_eq!(
            value["telnet_profiles"][0]["terminal"]["sessionLogPolicy"],
            "disabled"
        );
        assert_eq!(value["telnet_profiles"][0]["icon"], "network");
        assert_eq!(value["telnet_profiles"][0]["color"], "#86efac");
        assert_eq!(value["telnet_profiles"][0]["terminal"]["encoding"], "big5");
        assert_eq!(
            value["telnet_profiles"][0]["icon_background_color"],
            "#052e16"
        );
        assert_eq!(value["telnet_profiles"][0]["host"], "192.168.1.1");
        assert!(value["telnet_profiles"][0].get("username").is_none());
        assert!(value["telnet_profiles"][0].get("auth").is_none());
        assert!(value["telnet_profiles"][0].get("proxy_chain").is_none());

        let round_trip: ConnectionStoreData = serde_json::from_value(value).unwrap();
        assert_eq!(round_trip.telnet_profiles, vec![profile]);
        assert!(round_trip.connections.is_empty());
    }

    #[test]
    fn telnet_profile_validation_rejects_missing_identity_or_host() {
        let mut profile = TelnetProfile::new("Router console", "192.168.1.1", 23);
        assert!(profile.validate().is_ok());

        profile.name.clear();
        assert!(profile.validate().is_err());

        profile.name = "Router console".to_string();
        profile.host.clear();
        assert!(profile.validate().is_err());

        profile.host = "192.168.1.1".to_string();
        profile.id.clear();
        assert!(profile.validate().is_err());
    }

    #[test]
    fn serial_profile_validation_rejects_invalid_parameters() {
        let mut profile = SerialProfile::new("Lab console", "/dev/cu.usbserial-1");
        assert!(profile.validate().is_ok());

        profile.data_bits = 9;
        assert!(profile.validate().is_err());

        profile.data_bits = 8;
        profile.stop_bits = 3;
        assert!(profile.validate().is_err());

        profile.stop_bits = 1;
        profile.baud_rate = 0;
        assert!(profile.validate().is_err());

        profile.baud_rate = 115_200;
        profile.port_path.clear();
        assert!(profile.validate().is_err());
    }

    #[test]
    fn pre_connect_commands_are_trimmed_and_survive_reload() {
        let path = temp_store_path("pre-connect-commands");
        let mut store = ConnectionStore::load(path.clone()).expect("store should load");
        let mut ssh = request("pre-connect-ssh", SavedAuth::Agent);
        ssh.pre_connect_command = Some("  ~/.config/vpn/up.sh  ".to_string());
        let login = LoginActions {
            enabled: true,
            timeout_secs: 30,
            steps: vec![
                LoginStep {
                    expect: "Select>".into(),
                    text: "2".into(),
                    enter: true,
                    ..Default::default()
                },
                LoginStep {
                    expect: "Password:".into(),
                    credential_id: Some("portal".into()),
                    enter: true,
                    ..Default::default()
                },
            ],
        };
        let mut guarded = login.clone();
        guarded.steps[0].template = true;
        guarded.steps[0].text = "${match}".into();
        let wire = serde_json::to_value(&guarded).unwrap();
        assert_eq!(wire["enabled"], false);
        assert_eq!(wire["steps"], serde_json::json!([]));
        assert_eq!(
            serde_json::from_value::<LoginActions>(wire).unwrap(),
            guarded
        );
        store
            .upsert_profile_with_login_actions(ssh, None, Some(login.clone()))
            .unwrap();
        let serial = store
            .upsert_serial_profile(SaveSerialProfileRequest {
                pre_connect_command: Some("   ".to_string()),
                name: "Serial".to_string(),
                port_path: "/dev/ttyUSB0".to_string(),
                ..SaveSerialProfileRequest::default()
            })
            .unwrap();
        assert_eq!(serial.pre_connect_command, None);

        let mut reloaded = ConnectionStore::load(path).unwrap();
        let mut snapshot = reloaded.export_saved_connections_snapshot().unwrap();
        let record = snapshot
            .records
            .iter_mut()
            .find(|r| r.id == "pre-connect-ssh")
            .unwrap();
        let options = record.options.as_mut().unwrap();
        assert_eq!(options.pre_connect_command, None);
        assert_eq!(
            reloaded
                .get("pre-connect-ssh")
                .unwrap()
                .options
                .login_actions
                .as_ref(),
            Some(&login)
        );
        assert_eq!(options.login_actions, None);
        options.login_actions = Some(LoginActions {
            enabled: true,
            timeout_secs: 10,
            steps: vec![LoginStep {
                expect: "$".into(),
                text: "remote-supplied text".into(),
                ..Default::default()
            }],
        });
        options.pre_connect_command = Some("remote-supplied text".to_owned());
        reloaded
            .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Replace)
            .unwrap();
        assert_eq!(
            reloaded
                .get("pre-connect-ssh")
                .unwrap()
                .options
                .login_actions
                .as_ref(),
            Some(&login)
        );
        assert_eq!(
            reloaded
                .get("pre-connect-ssh")
                .and_then(|connection| connection.options.pre_connect_command.as_deref()),
            Some("~/.config/vpn/up.sh")
        );
    }

    #[test]
    fn serial_line_endings_persist_in_sync_snapshot() {
        let mut store = load_empty_store("serial-line-endings-sync");
        let profile = store
            .upsert_serial_profile(SaveSerialProfileRequest {
                pre_connect_command: None,
                name: "Serial".to_string(),
                port_path: "/dev/ttyUSB0".to_string(),
                ..SaveSerialProfileRequest::default()
            })
            .unwrap();

        assert!(
            store
                .set_serial_profile_line_endings(&profile.id, Some(SerialLineEnding::CrLf), None,)
                .unwrap()
        );
        assert!(
            store
                .set_serial_profile_line_endings(&profile.id, None, Some(SerialLineEnding::Lf),)
                .unwrap()
        );

        let snapshot = store.export_serial_profiles_snapshot().unwrap();
        assert_eq!(
            snapshot.records[0].input_line_ending,
            SerialLineEnding::CrLf
        );
        assert_eq!(snapshot.records[0].output_line_ending, SerialLineEnding::Lf);

        let reloaded = ConnectionStore::load(store.path()).unwrap();
        assert_eq!(
            reloaded.serial_profiles()[0].input_line_ending,
            SerialLineEnding::CrLf
        );
        assert_eq!(
            reloaded.serial_profiles()[0].output_line_ending,
            SerialLineEnding::Lf
        );
    }

    #[test]
    fn non_ssh_asset_profiles_persist_custom_icons() {
        let mut store = load_empty_store("asset-profile-icons");
        let serial = store
            .upsert_serial_profile(SaveSerialProfileRequest {
                pre_connect_command: None,
                name: "Serial".to_string(),
                icon: Some("radio".to_string()),
                color: Some("#fcd34d".to_string()),
                icon_background_color: Some("#451a03".to_string()),
                port_path: "/dev/ttyUSB0".to_string(),
                ..SaveSerialProfileRequest::default()
            })
            .unwrap();
        let telnet = store
            .upsert_telnet_profile(SaveTelnetProfileRequest {
                pre_connect_command: None,
                name: "Telnet".to_string(),
                icon: Some("network".to_string()),
                color: Some("#86efac".to_string()),
                icon_background_color: Some("#052e16".to_string()),
                host: "telnet.example.com".to_string(),
                port: 23,
                ..SaveTelnetProfileRequest::default()
            })
            .unwrap();
        let rdp = store
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                name: "RDP".to_string(),
                icon: Some("monitor".to_string()),
                color: Some("#7dd3fc".to_string()),
                icon_background_color: Some("#082f49".to_string()),
                protocol: RemoteDesktopProtocol::Rdp,
                host: "rdp.example.com".to_string(),
                port: 3389,
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();
        let vnc = store
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                name: "VNC".to_string(),
                icon: Some("desktop".to_string()),
                color: Some("#c4b5fd".to_string()),
                icon_background_color: Some("#2e1065".to_string()),
                protocol: RemoteDesktopProtocol::Vnc,
                host: "vnc.example.com".to_string(),
                port: 5900,
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();

        let store_path = store.path().to_path_buf();
        let reloaded = ConnectionStore::load(store_path).unwrap();

        assert_eq!(
            reloaded
                .serial_profiles()
                .iter()
                .find(|profile| profile.id == serial.id)
                .and_then(|profile| profile.icon.as_deref()),
            Some("radio")
        );
        assert_eq!(
            reloaded
                .serial_profiles()
                .iter()
                .find(|profile| profile.id == serial.id)
                .and_then(|profile| profile.icon_background_color.as_deref()),
            Some("#451a03")
        );
        assert_eq!(
            reloaded
                .telnet_profiles()
                .iter()
                .find(|profile| profile.id == telnet.id)
                .and_then(|profile| profile.icon.as_deref()),
            Some("network")
        );
        assert_eq!(
            reloaded
                .telnet_profiles()
                .iter()
                .find(|profile| profile.id == telnet.id)
                .and_then(|profile| profile.icon_background_color.as_deref()),
            Some("#052e16")
        );
        assert_eq!(
            reloaded
                .get_remote_desktop_profile(&rdp.id)
                .and_then(|profile| profile.icon.as_deref()),
            Some("monitor")
        );
        assert_eq!(
            reloaded
                .get_remote_desktop_profile(&rdp.id)
                .and_then(|profile| profile.icon_background_color.as_deref()),
            Some("#082f49")
        );
        assert_eq!(
            reloaded
                .get_remote_desktop_profile(&vnc.id)
                .and_then(|profile| profile.icon.as_deref()),
            Some("desktop")
        );
        assert_eq!(
            reloaded
                .get_remote_desktop_profile(&vnc.id)
                .and_then(|profile| profile.icon_background_color.as_deref()),
            Some("#2e1065")
        );
    }

    #[test]
    fn generated_openssh_keys_preserve_algorithm_size_comment_and_public_identity() {
        use SshKeyGenerationAlgorithm::{EcdsaP256, Ed25519, Rsa4096};
        use russh::keys::ssh_key::EcdsaCurve;

        for (algorithm, expected) in [
            (Ed25519, Algorithm::Ed25519),
            (
                EcdsaP256,
                Algorithm::Ecdsa {
                    curve: EcdsaCurve::NistP256,
                },
            ),
            (Rsa4096, Algorithm::Rsa { hash: None }),
        ] {
            let material = generate_openssh_keypair(
                algorithm,
                Some("  laptop user  "),
                Some(&SecretString::default()),
            )
            .unwrap();
            assert!(!material.requires_passphrase);
            let key = PrivateKey::from_openssh(material.private_key.expose_secret()).unwrap();
            assert!(!key.is_encrypted());
            assert_eq!(key.algorithm(), expected);
            if algorithm == Rsa4096 {
                assert_eq!(key.public_key().key_data().rsa().unwrap().key_size(), 4096);
            }
            assert_eq!(key.comment().as_str().unwrap(), "laptop user");
            assert_eq!(material.public_key, key.public_key().to_openssh().unwrap());
            assert_eq!(
                material.fingerprint,
                key.public_key().fingerprint(HashAlg::Sha256).to_string()
            );
        }
        for comment in ["name\r", "\nname", "name\nsecond", "name\0other", "a\tb"] {
            assert!(generate_openssh_keypair(Ed25519, Some(comment), None).is_err());
        }
    }

    #[test]
    fn generated_encrypted_key_requires_the_exact_untrimmed_passphrase() {
        let password = SecretString::from(" test password ");
        let material = generate_openssh_keypair(
            SshKeyGenerationAlgorithm::Ed25519,
            Some("   "),
            Some(&password),
        )
        .unwrap();
        let encrypted = PrivateKey::from_openssh(material.private_key.expose_secret()).unwrap();
        assert!(material.requires_passphrase && encrypted.is_encrypted());
        assert!(encrypted.decrypt(password.expose_secret().trim()).is_err());
        let key = encrypted.decrypt(password.expose_secret()).unwrap();
        assert_eq!(key.comment().as_str().unwrap(), "");
        assert_eq!(material.public_key, key.public_key().to_openssh().unwrap());
    }

    #[test]
    fn generated_key_binding_persists_origin_and_retires_the_replaced_password() {
        let mut store = load_empty_store("generated-key-binding");
        let info = store
            .generate_managed_ssh_key(GenerateManagedSshKeyRequest {
                name: None,
                algorithm: SshKeyGenerationAlgorithm::Ed25519,
                comment: Some("deploy user".into()),
                passphrase: Some(SecretString::default()),
            })
            .unwrap();
        assert!(!info.requires_passphrase);
        assert_eq!(info.name, "Generated SSH Key");
        store
            .upsert(request(
                "conn-1",
                SavedAuth::Password {
                    empty_password: false,
                    keychain_id: None,
                    plaintext_password: Some("replaced-password".into()),
                },
            ))
            .unwrap();
        let old = store.get("conn-1").unwrap().auth.clone();
        assert!(
            store
                .set_connection_managed_ssh_key("conn-1", "missing")
                .is_err()
        );
        assert!(
            store
                .set_connection_managed_ssh_key("missing", &info.id)
                .is_err()
        );
        assert_eq!(
            store.get_connection_password("conn-1").unwrap(),
            "replaced-password"
        );
        let saved = store
            .set_connection_managed_ssh_key("conn-1", &info.id)
            .unwrap();
        assert_eq!(saved.auth.managed_key_id(), Some(info.id.as_str()));
        assert_eq!(store.get_saved_auth_password_optional(&old).unwrap(), None);
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        assert_eq!(json["managed_ssh_keys"][0]["origin"], "generated");
        let restored = ConnectionStore::load_read_only(store.path()).unwrap();
        let metadata = restored.managed_ssh_key_metadata(&info.id).unwrap();
        assert_eq!(metadata.origin, ManagedSshKeyOrigin::Generated);
        assert!(metadata.public_key.ends_with(" deploy user"));
        assert_eq!(
            restored.get("conn-1").unwrap().auth.managed_key_id(),
            Some(info.id.as_str())
        );
    }

    #[test]
    fn managed_key_create_stores_secret_and_returns_metadata_only() {
        let mut store = load_empty_store("managed-key-create");
        let private_key = generated_private_key_text(None);

        let info = store
            .create_managed_ssh_key_from_text(
                SecretString::from(private_key.clone()),
                Some("Deploy Key".to_string()),
                None,
            )
            .unwrap();

        assert_eq!(info.name, "Deploy Key");
        assert_eq!(info.origin, ManagedSshKeyOrigin::PastedText);
        assert!(!info.requires_passphrase);
        assert!(info.public_key.starts_with("ssh-ed25519 "));
        assert_eq!(store.data.managed_ssh_keys.len(), 1);
        assert_eq!(
            store
                .managed_keychain
                .get(&store.data.managed_ssh_keys[0].secret_id)
                .unwrap(),
            private_key.as_str()
        );
        assert!(
            !serde_json::to_string(&info)
                .unwrap()
                .contains("PRIVATE KEY")
        );
        let persisted = fs::read_to_string(store.path()).unwrap();
        assert!(!persisted.contains("PRIVATE KEY"));
        let value: serde_json::Value = serde_json::from_str(&persisted).unwrap();
        assert_eq!(value["managed_ssh_keys"][0]["id"], info.id);
        assert_eq!(value["managed_ssh_keys"][0]["origin"], "pasted_text");
        assert_eq!(value["managed_ssh_keys"][0]["public_key"], info.public_key);
        assert_eq!(
            serde_json::to_value(ManagedSshKeyOrigin::ImportedFile).unwrap(),
            "imported_file"
        );
        let reloaded = ConnectionStore::load(store.path().to_path_buf()).unwrap();
        assert_eq!(reloaded.data.managed_ssh_keys, store.data.managed_ssh_keys);
    }

    #[test]
    fn managed_key_import_repairs_xshell_ed25519_export() {
        let mut store = load_empty_store("managed-key-xshell-ed25519");
        let fixture = crate::ssh_keys::xshell_ed25519_key_fixture();

        let info = store
            .create_managed_ssh_key_from_text(
                SecretString::from(fixture.malformed),
                Some("Xshell Key".to_string()),
                None,
            )
            .unwrap();

        assert_eq!(info.name, "Xshell Key");
        assert!(info.public_key.starts_with("ssh-ed25519 "));
        let stored = store
            .managed_keychain
            .get(&store.data.managed_ssh_keys[0].secret_id)
            .unwrap();
        let key = russh::keys::decode_secret_key(stored.expose_secret(), None)
            .expect("stored managed key should be normalized");
        assert_eq!(key.public_key().public_key_bytes(), fixture.public_key);
    }

    #[test]
    fn managed_key_import_rejects_content_after_xshell_pem_footer() {
        let mut store = load_empty_store("managed-key-xshell-trailing");
        let fixture = crate::ssh_keys::xshell_ed25519_key_fixture();
        let corrupted = format!("{}trailing text\n", fixture.malformed);

        assert!(
            store
                .create_managed_ssh_key_from_text(
                    SecretString::from(corrupted),
                    Some("Xshell Key".to_string()),
                    None,
                )
                .is_err()
        );
        assert!(store.data.managed_ssh_keys.is_empty());
    }

    #[test]
    fn synced_managed_key_journals_before_creation_and_keeps_old_slot_until_commit() {
        let mut source = load_empty_store("sync-key-source");
        let first = SecretString::from(generated_private_key_text(None));
        let info = source
            .create_managed_ssh_key_from_text(first.clone(), Some("Deploy".into()), None)
            .unwrap();
        let mut target = load_empty_store("sync-key-target");
        let mut created = Vec::new();
        target
            .prepare_managed_key_sync(
                source.export_managed_key_for_sync(&info.id).unwrap(),
                |id| {
                    created.push(id.to_owned());
                    Ok(())
                },
            )
            .unwrap();
        target.save().unwrap();
        assert_eq!(
            target
                .resolve_managed_ssh_key_private_key(&info.id)
                .unwrap(),
            first
        );
        let original = target.create_checkpoint().unwrap();
        let old_reference = target.managed_ssh_key_metadata(&info.id).unwrap().secret_id;
        let second = SecretString::from(generated_private_key_text(Some("sync-passphrase")));
        let replacement = ManagedSshKeySyncRecord::from_private_key(
            info.id.clone(),
            "Rotated".into(),
            second.clone(),
        )
        .unwrap();
        let stale = target
            .prepare_managed_key_sync(replacement, |id| {
                created.push(id.to_owned());
                Ok(())
            })
            .unwrap()
            .unwrap();
        assert_eq!(stale, old_reference);
        assert_eq!(target.managed_keychain.get(&old_reference).unwrap(), first);
        assert_eq!(
            target
                .resolve_managed_ssh_key_private_key(&info.id)
                .unwrap(),
            second
        );
        assert_eq!(created.len(), 2);
        let staged_reference = created[1].clone();
        target.restore_checkpoint(&original).unwrap();
        target
            .remove_synced_managed_key_slots(std::slice::from_ref(&staged_reference))
            .unwrap();
        assert!(target.managed_keychain.get(&staged_reference).is_err());
        assert_eq!(
            target
                .resolve_managed_ssh_key_private_key(&info.id)
                .unwrap(),
            first
        );
        let rejected = ManagedSshKeySyncRecord::from_private_key(
            "not-created".into(),
            "Rejected".into(),
            second,
        )
        .unwrap();
        assert!(
            target
                .prepare_managed_key_sync(rejected, |_| bail!("journal failed"))
                .is_err()
        );
        assert!(target.managed_ssh_key_metadata("not-created").is_err());
    }

    #[test]
    fn sync_restores_primary_and_hop_passwords_through_protected_slots() {
        let mut source = load_empty_store("sync-ssh-source");
        let mut input = request(
            "ssh-sync",
            SavedAuth::Password {
                empty_password: false,
                keychain_id: None,
                plaintext_password: Some(SecretString::from("primary-sync-fixture")),
            },
        );
        input.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            host: "jump.example".into(),
            port: 22,
            username: "jump".into(),
            auth: SavedAuth::Password {
                empty_password: false,
                keychain_id: None,
                plaintext_password: Some(SecretString::from("hop-sync-fixture")),
            },
            totp_credential_id: None,
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: Default::default(),
        });
        source.upsert(input).unwrap();
        let selection = CredentialSyncSelection {
            connection_ids: std::collections::BTreeSet::from(["ssh-sync".into()]),
            ..Default::default()
        };
        let secrets = source.export_sync_credentials(&selection, None).unwrap();
        let mut target = load_empty_store("sync-ssh-target");
        let prepared = target
            .prepare_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        let mut cleanup = target
            .commit_prepared_saved_connections_snapshot(prepared)
            .unwrap();
        target
            .finalize_saved_connections_sync_cleanup(&mut cleanup)
            .unwrap();
        let mut credentials = target
            .prepare_profile_credentials(&secrets, &selection, &mut None)
            .unwrap();
        target.save().unwrap();
        target.commit_profile_credentials(&mut credentials).unwrap();
        let record = target.get("ssh-sync").unwrap();
        for (auth, expected) in [
            (&record.auth, "primary-sync-fixture"),
            (&record.proxy_chain[0].auth, "hop-sync-fixture"),
        ] {
            let SavedAuth::Password {
                keychain_id: Some(reference),
                plaintext_password: None,
                ..
            } = auth
            else {
                panic!("restored password must use protected storage");
            };
            assert_eq!(
                target.keychain.get(reference).unwrap().expose_secret(),
                expected
            );
            assert!(
                !fs::read_to_string(target.path())
                    .unwrap()
                    .contains(expected)
            );
        }
    }

    #[test]
    fn managed_key_resolve_repairs_only_fingerprint_verified_legacy_hex() {
        let mut store = load_empty_store("managed-key-legacy-hex");
        let private_key = generated_private_key_text(None);
        let info = store
            .create_managed_ssh_key_from_text(
                SecretString::from(private_key.clone()),
                Some("Legacy Keychain Key".to_string()),
                None,
            )
            .unwrap();
        let secret_id = store.data.managed_ssh_keys[0].secret_id.clone();
        let different_key = generated_private_key_text(None);
        for (candidate, matches_fingerprint) in [
            (different_key.as_str(), false),
            (private_key.as_str(), true),
        ] {
            let legacy_hex = candidate
                .as_bytes()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            store
                .managed_keychain
                .store(&secret_id, &SecretString::from(legacy_hex.clone()))
                .unwrap();
            let restored = store.resolve_managed_ssh_key_private_key(&info.id);
            let expected_stored = if matches_fingerprint {
                assert_eq!(restored.unwrap(), private_key.as_str());
                private_key.as_str()
            } else {
                assert_eq!(
                    restored.unwrap_err().to_string(),
                    "Managed SSH key integrity check failed"
                );
                legacy_hex.as_str()
            };
            assert_eq!(
                store.managed_keychain.get(&secret_id).unwrap(),
                expected_stored
            );
        }
    }

    #[test]
    fn managed_key_resolve_does_not_persist_unverified_encrypted_recovery() {
        let mut store = load_empty_store("managed-key-encrypted-legacy-hex");
        let passphrase = SecretString::from("secret-passphrase");
        let private_key = generated_private_key_text(Some(passphrase.expose_secret()));
        let info = store
            .create_managed_ssh_key_from_text(
                SecretString::from(private_key.clone()),
                Some("Encrypted Legacy Keychain Key".to_string()),
                Some(passphrase.clone()),
            )
            .unwrap();
        let secret_id = store.data.managed_ssh_keys[0].secret_id.clone();
        let legacy_hex = private_key
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        store
            .managed_keychain
            .store(&secret_id, &SecretString::from(legacy_hex.clone()))
            .unwrap();

        let restored = store
            .resolve_managed_ssh_key_private_key(&info.id)
            .expect("encrypted legacy hexadecimal key should be usable for authentication");

        assert_eq!(restored, private_key.as_str());
        decode_managed_private_key(&restored, Some(&passphrase))
            .expect("the caller-provided passphrase should validate the recovered key");
        assert_eq!(
            store.managed_keychain.get(&secret_id).unwrap(),
            legacy_hex.as_str(),
            "encrypted recovery must not be persisted before fingerprint validation"
        );
    }

    #[test]
    fn managed_key_create_falls_back_to_secret_file_for_large_rsa_keychain_failure() {
        let _config_key = with_config_encryption_key_for_tests([43u8; CONFIG_ENCRYPTION_KEY_LEN]);
        let mut store = load_empty_store("managed-key-large-rsa-fallback");
        store.managed_keychain =
            ConnectionKeychain::with_max_secret_bytes_for_tests("com.oxideterm.managed-test", 256);
        let private_key = generated_large_rsa_private_key_text();

        let info = store
            .create_managed_ssh_key_from_text(
                SecretString::from(private_key.clone()),
                Some("Large RSA Key".to_string()),
                None,
            )
            .unwrap();

        assert_eq!(info.name, "Large RSA Key");
        assert!(info.public_key.starts_with("ssh-rsa "));
        assert_eq!(store.data.managed_ssh_keys.len(), 1);

        let secret_id = &store.data.managed_ssh_keys[0].secret_id;
        assert!(store.managed_keychain.get(secret_id).is_err());

        let secret_path = managed_ssh_key_secret_file_path(store.data_dir().unwrap(), secret_id)
            .expect("fallback secret path should be valid");
        let secret_file = fs::read_to_string(secret_path).unwrap();
        assert!(!secret_file.contains(&private_key));

        let restored = store
            .resolve_managed_ssh_key_private_key(&info.id)
            .expect("fallback secret file should restore the managed key");
        assert_eq!(restored, private_key.as_str());

        store.storage_format = ConnectionStoreStorageFormat::Encrypted;
        store.save().unwrap();
        let (resolved, _) =
            ConnectionStore::resolve_current_managed_key(store.path(), &info.id).unwrap();
        assert_eq!(resolved, private_key.as_str());
        // Replacing the catalog must revoke authorization even while the encrypted
        // secret file and the original window are still present.
        fs::write(store.path(), b"{}").unwrap();
        assert_eq!(
            ConnectionStore::resolve_current_managed_key(store.path(), &info.id)
                .unwrap_err()
                .to_string(),
            "Managed SSH key not found"
        );
    }

    #[test]
    fn managed_key_create_rejects_invalid_key_without_echoing_secret() {
        let mut store = load_empty_store("managed-key-invalid");
        let marker = "not-a-private-key-secret-marker";

        let error = store
            .create_managed_ssh_key_from_text(SecretString::from(marker), None, None)
            .unwrap_err()
            .to_string();

        assert_eq!(error, "Invalid SSH private key");
        assert!(!error.contains(marker));
        assert!(store.data.managed_ssh_keys.is_empty());
    }

    #[test]
    fn managed_key_create_detects_passphrase_protected_key() {
        let mut store = load_empty_store("managed-key-passphrase");
        let private_key = generated_private_key_text(Some("secret-passphrase"));

        let info = store
            .create_managed_ssh_key_from_text(
                SecretString::from(private_key),
                None,
                Some(SecretString::from("secret-passphrase")),
            )
            .unwrap();

        assert!(info.requires_passphrase);
        let reloaded = ConnectionStore::load(store.path().to_path_buf()).unwrap();
        assert!(
            reloaded
                .managed_ssh_key_metadata(&info.id)
                .unwrap()
                .requires_passphrase
        );
    }

    #[test]
    fn managed_key_deletion_respects_connection_and_shared_login_ownership() {
        let mut store = load_empty_store("managed-key-delete-blocked");
        let private_key = generated_private_key_text(None);
        let info = store
            .create_managed_ssh_key_from_text(SecretString::from(private_key.clone()), None, None)
            .unwrap();
        store
            .upsert(request(
                "conn-1",
                SavedAuth::ManagedKey {
                    key_id: info.id.clone(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: None,
                },
            ))
            .unwrap();

        let secret_id = store.data.managed_ssh_keys[0].secret_id.clone();
        let usage = store.managed_ssh_key_usage(&info.id).unwrap();
        let error = store.delete_managed_ssh_key(&info.id, false).unwrap_err();

        assert_eq!(usage.count, 1);
        assert!(error.to_string().contains("used by 1 saved connection"));
        assert_eq!(store.managed_ssh_keys().len(), 1);

        let credential = store
            .promote_ssh_login_credential(
                LoginProfileKind::Ssh,
                "conn-1",
                ConnectionCredentialSlot::Primary,
                store.saved_ssh_identity("conn-1").unwrap(),
                "Shared deploy key",
            )
            .unwrap();
        assert!(store.delete("conn-1").unwrap());
        let usage = store.managed_ssh_key_usage(&info.id).unwrap();
        assert_eq!(
            usage
                .items
                .iter()
                .map(|item| item.connection_name.as_str())
                .collect::<Vec<_>>(),
            ["Shared deploy key"]
        );
        assert!(store.delete_managed_ssh_key(&info.id, false).is_err());
        store
            .delete_ssh_login_credential(&credential.id, &credential.revision)
            .unwrap();
        assert_eq!(
            store.managed_keychain.get(&secret_id).unwrap(),
            private_key.as_str()
        );
        assert_eq!(store.managed_ssh_keys().len(), 1);
    }

    #[test]
    fn managed_key_connection_info_exposes_reference_only() {
        let conn = SavedConnection {
            id: "conn-1".to_string(),
            version: CONFIG_VERSION,
            name: "Managed".to_string(),
            group: None,
            notes: None,
            host: "example.com".to_string(),
            port: 22,
            username: "deploy".to_string(),
            auth: SavedAuth::ManagedKey {
                key_id: "managed-key-1".to_string(),
                passphrase_keychain_id: Some("kc-managed-pass".to_string()),
                plaintext_passphrase: None,
            },
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            options: ConnectionOptions::default(),
            created_at: Utc::now(),
            last_used_at: None,
            updated_at: None,
            color: None,
            icon_background_color: None,
            icon: None,
            tags: Vec::new(),
            post_connect_command: None,
            privilege_credentials: Vec::new(),
        };

        let info = ConnectionInfo::from(&conn);

        assert_eq!(info.auth_type, AuthType::ManagedKey);
        assert_eq!(info.managed_key_id.as_deref(), Some("managed-key-1"));
        assert!(info.managed_key_name.is_none());
        assert!(info.key_path.is_none());
        assert!(info.cert_path.is_none());
    }

    #[test]
    fn remote_desktop_profile_persists_only_protected_credential_reference() {
        const CREDENTIAL: &str = "remote-desktop-secret-value";
        let mut store = load_empty_store("remote-desktop-secret-boundary");
        let request = SaveRemoteDesktopProfileRequest {
            pre_connect_command: None,
            id: Some("remote-1".to_string()),
            name: "Lab desktop".to_string(),
            group: Some("Lab".to_string()),
            protocol: RemoteDesktopProtocol::Rdp,
            host: "rdp.example.com".to_string(),
            port: 3389,
            username: Some("operator".to_string()),
            credential: Some(SecretString::from(CREDENTIAL)),
            ..SaveRemoteDesktopProfileRequest::default()
        };

        assert!(!format!("{request:?}").contains(CREDENTIAL));
        let profile = store.upsert_remote_desktop_profile(request).unwrap();
        let reference = profile.credential_ref.clone().unwrap();
        assert_eq!(
            store
                .get_remote_desktop_credential(&profile.id)
                .unwrap()
                .unwrap(),
            CREDENTIAL
        );

        let metadata = fs::read_to_string(store.path()).unwrap();
        assert!(!metadata.contains(CREDENTIAL));
        assert!(metadata.contains(&reference));
        assert!(!metadata.contains("\"credential\""));

        assert!(store.delete_remote_desktop_profile(&profile.id).unwrap());
        assert!(store.keychain.get_optional(&reference).unwrap().is_none());

        let invalid_result = store.upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            pre_connect_command: None,
            id: Some("remote-invalid".to_string()),
            name: String::new(),
            protocol: RemoteDesktopProtocol::Vnc,
            host: "vnc.example.com".to_string(),
            port: 5900,
            credential: Some(SecretString::from("rejected-secret")),
            ..SaveRemoteDesktopProfileRequest::default()
        });
        assert!(invalid_result.is_err());
        assert!(
            store
                .keychain
                .get_optional("remote-desktop:remote-invalid")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn remote_desktop_profile_update_preserves_options_and_controls_credential_lifecycle() {
        let mut store = load_empty_store("remote-desktop-update");
        let initial_options = oxideterm_remote_desktop::RemoteDesktopSessionOptions {
            video_decode: Some(oxideterm_remote_desktop::VideoDecodePreference::PreferHardware),
            clipboard: oxideterm_remote_desktop::RemoteDesktopClipboardOptions {
                text: false,
                images: true,
                files: true,
            },
            audio: oxideterm_remote_desktop::RemoteDesktopAudioOptions {
                playback: false,
                capture: true,
            },
            display: oxideterm_remote_desktop::RemoteDesktopDisplayOptions {
                use_all_monitors: true,
                default_resolution: Some(
                    oxideterm_remote_desktop::REMOTE_DESKTOP_COMMON_RESOLUTIONS[2],
                ),
            },
            keyboard: Default::default(),
            rdp: oxideterm_remote_desktop::RemoteDesktopRdpOptions {
                network_profile:
                    oxideterm_remote_desktop::RemoteDesktopRdpNetworkProfile::Broadband,
                disable_graphics_pipeline: true,
                ..Default::default()
            },
            vnc: oxideterm_remote_desktop::RemoteDesktopVncOptions {
                security_policy:
                    oxideterm_remote_desktop::RemoteDesktopVncSecurityPolicy::AllowLegacy,
                session_mode: oxideterm_remote_desktop::RemoteDesktopVncSessionMode::Exclusive,
                image_quality: oxideterm_remote_desktop::RemoteDesktopVncImageQuality::BestQuality,
                compression: oxideterm_remote_desktop::RemoteDesktopVncCompression::High,
                ..Default::default()
            },
            spice: Default::default(),
        };
        let created = store
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                id: Some("remote-edit".to_string()),
                name: "Original".to_string(),
                protocol: RemoteDesktopProtocol::Rdp,
                host: "old.example.com".to_string(),
                port: 3389,
                username: Some("operator".to_string()),
                domain: Some("EXAMPLE".to_string()),
                credential: Some(SecretString::from("original-secret")),
                read_only: true,
                session_options: initial_options.clone(),
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();
        let credential_ref = created.credential_ref.clone();

        let updated = store
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                id: Some(created.id.clone()),
                name: "Updated".to_string(),
                group: Some("Lab".to_string()),
                protocol: RemoteDesktopProtocol::Rdp,
                host: "new.example.com".to_string(),
                port: 3390,
                username: Some("admin".to_string()),
                domain: created.domain.clone(),
                read_only: created.read_only,
                session_options: created.session_options,
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();

        assert_eq!(updated.created_at, created.created_at);
        assert_eq!(updated.credential_ref, credential_ref);
        assert_eq!(updated.session_options, initial_options);
        assert_eq!(updated.domain.as_deref(), Some("EXAMPLE"));
        assert!(updated.read_only);
        assert_eq!(
            store
                .get_remote_desktop_credential(&updated.id)
                .unwrap()
                .unwrap(),
            "original-secret"
        );

        let store_path = store.path().to_path_buf();
        let mut store = ConnectionStore::load(store_path).unwrap();
        let reloaded = store
            .get_remote_desktop_profile(&updated.id)
            .cloned()
            .expect("updated remote desktop profile should reload");
        assert_eq!(reloaded, updated);

        let cleared = store
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                id: Some(reloaded.id.clone()),
                name: reloaded.name.clone(),
                group: reloaded.group.clone(),
                protocol: reloaded.protocol,
                host: reloaded.host.clone(),
                port: reloaded.port,
                username: reloaded.username.clone(),
                domain: reloaded.domain.clone(),
                clear_credential: true,
                read_only: reloaded.read_only,
                session_options: reloaded.session_options,
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();

        assert!(cleared.credential_ref.is_none());
        assert!(
            store
                .get_remote_desktop_credential(&cleared.id)
                .unwrap()
                .is_none()
        );

        store.upsert(request("ssh-move", SavedAuth::Agent)).unwrap();
        assert_eq!(
            store
                .move_session_assets_to_group(
                    &["ssh-move".to_string()],
                    &[],
                    &[],
                    &[],
                    &[],
                    &[],
                    &[],
                    std::slice::from_ref(&cleared.id),
                    &[],
                    &[],
                    Some("Moved"),
                )
                .unwrap(),
            2
        );
        assert_eq!(
            store
                .get("ssh-move")
                .and_then(|connection| connection.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store
                .get_remote_desktop_profile(&cleared.id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Moved")
        );
    }

    #[test]
    fn move_session_assets_to_group_includes_every_saved_profile_type() {
        let mut store = load_empty_store("move-all-session-assets");
        store.upsert(request("ssh-move", SavedAuth::Agent)).unwrap();
        let local = store
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                pre_connect_command: None,
                id: Some("local-move".into()),
                name: "Local project".into(),
                cwd: Some("~/project".into()),
                ..Default::default()
            })
            .unwrap();
        let serial = store
            .upsert_serial_profile(SaveSerialProfileRequest {
                pre_connect_command: None,
                id: Some("serial-move".to_string()),
                name: "Serial console".to_string(),
                port_path: "/dev/tty.test".to_string(),
                ..SaveSerialProfileRequest::default()
            })
            .unwrap();
        let telnet = store
            .upsert_telnet_profile(SaveTelnetProfileRequest {
                pre_connect_command: None,
                id: Some("telnet-move".to_string()),
                name: "Telnet console".to_string(),
                host: "telnet.example.test".to_string(),
                port: 23,
                ..SaveTelnetProfileRequest::default()
            })
            .unwrap();
        let mosh = store
            .upsert_mosh_profile(mosh_request("mosh-move", SavedAuth::Agent))
            .unwrap();
        let standalone_sftp = store
            .upsert_standalone_sftp_profile(standalone_sftp_request(
                "standalone-sftp-move",
                SavedAuth::Agent,
            ))
            .unwrap();
        let remote = store
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                id: Some("remote-move".to_string()),
                name: "Remote desktop".to_string(),
                protocol: RemoteDesktopProtocol::Rdp,
                host: "remote.example.test".to_string(),
                port: 3389,
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();
        let ble = store
            .upsert_ble_profile(SaveBleProfileRequest {
                pre_connect_command: None,
                id: Some("ble-move".to_string()),
                name: "BLE console".to_string(),
                service_uuid: "6e400001-b5a3-f393-e0a9-e50e24dcca9e".to_string(),
                ..SaveBleProfileRequest::default()
            })
            .unwrap();

        assert_eq!(
            store
                .move_session_assets_to_group(
                    &["ssh-move".to_string()],
                    std::slice::from_ref(&serial.id),
                    std::slice::from_ref(&ble.id),
                    std::slice::from_ref(&local.id),
                    std::slice::from_ref(&telnet.id),
                    std::slice::from_ref(&mosh.id),
                    std::slice::from_ref(&standalone_sftp.id),
                    std::slice::from_ref(&remote.id),
                    &[],
                    &[],
                    Some("Moved"),
                )
                .unwrap(),
            8
        );
        assert_eq!(
            store
                .get("ssh-move")
                .and_then(|connection| connection.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store
                .serial_profiles()
                .iter()
                .find(|profile| profile.id == serial.id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store
                .ble_profiles()
                .iter()
                .find(|profile| profile.id == ble.id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store
                .telnet_profiles()
                .iter()
                .find(|profile| profile.id == telnet.id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store
                .mosh_profiles()
                .iter()
                .find(|profile| profile.id == mosh.id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store
                .get_standalone_sftp_profile(&standalone_sftp.id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store
                .get_remote_desktop_profile(&remote.id)
                .and_then(|profile| profile.group.as_deref()),
            Some("Moved")
        );
        assert_eq!(
            store.local_terminal_profiles()[0].group.as_deref(),
            Some("Moved")
        );
        let last_updated = store.get("ssh-move").unwrap().updated_at;
        assert_eq!(
            store
                .move_to_group(&["ssh-move".to_string()], Some("Moved"))
                .unwrap(),
            0
        );
        assert_eq!(store.get("ssh-move").unwrap().updated_at, last_updated);
    }

    #[test]
    fn remote_desktop_snapshot_drops_device_local_credential_references() {
        let mut store = load_empty_store("remote-desktop-snapshot-redaction");
        let profile = store
            .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
                pre_connect_command: None,
                id: Some("remote-1".to_string()),
                name: "VNC lab".to_string(),
                protocol: RemoteDesktopProtocol::Vnc,
                host: "vnc.example.com".to_string(),
                port: 5900,
                credential: Some(SecretString::from("not-in-snapshot")),
                ..SaveRemoteDesktopProfileRequest::default()
            })
            .unwrap();

        let snapshot = store.export_remote_desktop_profiles_snapshot().unwrap();
        assert_eq!(snapshot.records.len(), 1);
        assert!(snapshot.records[0].credential_ref.is_none());
        let serialized = serde_json::to_string(&snapshot).unwrap();
        assert!(!serialized.contains("not-in-snapshot"));
        assert!(!serialized.contains("remote-desktop:remote-1"));

        let mut imported = snapshot.records[0].clone();
        imported.credential_ref = Some("foreign-device-reference".to_string());
        imported.updated_at += Duration::seconds(1);
        store
            .apply_remote_desktop_profiles_snapshot(RemoteDesktopProfilesSyncSnapshot {
                revision: "foreign".to_string(),
                exported_at: Utc::now().to_rfc3339(),
                records: vec![imported],
                tombstones: Vec::new(),
            })
            .unwrap();
        assert_eq!(
            store
                .get_remote_desktop_profile(&profile.id)
                .unwrap()
                .credential_ref
                .as_deref(),
            profile.credential_ref.as_deref()
        );

        let mut fresh_store = load_empty_store("remote-desktop-snapshot-import");
        let mut foreign_profile = snapshot.records[0].clone();
        foreign_profile.credential_ref = Some("foreign-device-reference".to_string());
        fresh_store
            .apply_remote_desktop_profiles_snapshot(RemoteDesktopProfilesSyncSnapshot {
                revision: "foreign".to_string(),
                exported_at: Utc::now().to_rfc3339(),
                records: vec![foreign_profile],
                tombstones: Vec::new(),
            })
            .unwrap();
        assert!(
            fresh_store
                .get_remote_desktop_profile(&profile.id)
                .unwrap()
                .credential_ref
                .is_none()
        );
    }
    #[test]
    fn serial_and_ble_snapshots_propagate_deletions_without_resurrection() {
        // Two stores simulate two devices. The exported snapshot must carry
        // the deletion, the other device's stale upload must not resurrect
        // the deleted profile, and a re-created record with a newer
        // timestamp must survive the tombstone.
        let mut store_a = load_empty_store("serial-tombstone-device-a");
        let mut profile = SerialProfile::new("Board", "/dev/ttyUSB0");
        let created = Utc::now() - Duration::seconds(5);
        profile.created_at = created;
        profile.updated_at = created;
        let seed = |records: Vec<SerialProfile>| SerialProfilesSyncSnapshot {
            revision: "seed".to_string(),
            exported_at: Utc::now().to_rfc3339(),
            records,
            tombstones: Vec::new(),
        };
        store_a
            .apply_serial_profiles_snapshot(seed(vec![profile.clone()]))
            .unwrap();
        assert!(store_a.serial_profiles().iter().any(|p| p.id == profile.id));

        assert!(store_a.delete_serial_profile(&profile.id).unwrap());
        let export = store_a.export_serial_profiles_snapshot().unwrap();
        assert!(export.records.is_empty());
        assert_eq!(
            export
                .tombstones
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            [profile.id.as_str()]
        );

        let mut store_b = load_empty_store("serial-tombstone-device-b");
        let stale_upload = seed(vec![profile.clone()]);
        store_b
            .apply_serial_profiles_snapshot(stale_upload.clone())
            .unwrap();
        store_b.apply_serial_profiles_snapshot(export).unwrap();
        assert!(!store_b.serial_profiles().iter().any(|p| p.id == profile.id));
        store_a
            .apply_serial_profiles_snapshot(stale_upload)
            .unwrap();
        assert!(!store_a.serial_profiles().iter().any(|p| p.id == profile.id));

        let mut reborn = profile.clone();
        reborn.updated_at = Utc::now() + Duration::seconds(5);
        store_a
            .apply_serial_profiles_snapshot(seed(vec![reborn.clone()]))
            .unwrap();
        assert_eq!(
            store_a
                .serial_profiles()
                .iter()
                .find(|p| p.id == profile.id)
                .unwrap()
                .updated_at,
            reborn.updated_at
        );
        store_b
            .apply_serial_profiles_snapshot(seed(vec![reborn]))
            .unwrap();
        assert!(store_b.serial_profiles().iter().any(|p| p.id == profile.id));

        let mut store_a = load_empty_store("ble-tombstone-device-a");
        let mut profile = BleProfile::new("Tag", uuid::Uuid::new_v4().to_string());
        let created = Utc::now() - Duration::seconds(5);
        profile.created_at = created;
        profile.updated_at = created;
        let seed = |records: Vec<BleProfile>| BleProfilesSyncSnapshot {
            revision: "seed".to_string(),
            exported_at: Utc::now().to_rfc3339(),
            records,
            tombstones: Vec::new(),
        };
        store_a
            .apply_ble_profiles_snapshot(seed(vec![profile.clone()]))
            .unwrap();
        assert!(store_a.ble_profiles().iter().any(|p| p.id == profile.id));

        assert!(store_a.delete_ble_profile(&profile.id).unwrap());
        let export = store_a.export_ble_profiles_snapshot().unwrap();
        assert!(export.records.is_empty());
        assert_eq!(
            export
                .tombstones
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            [profile.id.as_str()]
        );

        let mut store_b = load_empty_store("ble-tombstone-device-b");
        let stale_upload = seed(vec![profile.clone()]);
        store_b
            .apply_ble_profiles_snapshot(stale_upload.clone())
            .unwrap();
        store_b.apply_ble_profiles_snapshot(export).unwrap();
        assert!(!store_b.ble_profiles().iter().any(|p| p.id == profile.id));
        store_a.apply_ble_profiles_snapshot(stale_upload).unwrap();
        assert!(!store_a.ble_profiles().iter().any(|p| p.id == profile.id));

        let mut reborn = profile;
        reborn.updated_at = Utc::now() + Duration::seconds(5);
        store_a
            .apply_ble_profiles_snapshot(seed(vec![reborn.clone()]))
            .unwrap();
        assert_eq!(
            store_a
                .ble_profiles()
                .iter()
                .find(|p| p.id == reborn.id)
                .unwrap()
                .updated_at,
            reborn.updated_at
        );
        store_b
            .apply_ble_profiles_snapshot(seed(vec![reborn.clone()]))
            .unwrap();
        assert!(store_b.ble_profiles().iter().any(|p| p.id == reborn.id));
    }

    #[test]
    fn container_profile_upsert_edits_in_place_and_survives_reload() {
        // Guards the save path that backs the container form: a second upsert
        // with the same id must replace the row, and engine/launch (the fields
        // without a Default) must survive the storage round trip.
        let path = temp_store_path("container-profile-edit");
        let mut store = ConnectionStore::load(path.clone()).expect("store should load");
        let engine = oxideterm_docker::EngineTarget::DockerSocket {
            socket_path: "/var/run/docker.sock".to_string(),
        };
        let saved = store
            .upsert_container_profile(SaveContainerProfileRequest {
                id: None,
                name: "Build box".to_string(),
                group: Some("lab".to_string()),
                notes: None,
                icon: None,
                color: None,
                icon_background_color: None,
                engine: engine.clone(),
                container_name: "buildkit".to_string(),
                namespace: None,
                pod_container: None,
                user: Some("root".to_string()),
                working_dir: Some("/app".to_string()),
                launch: oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
                terminal: ConnectionTerminalOptions::default(),
            })
            .unwrap();
        assert_eq!(saved.container_name, "buildkit");
        assert_eq!(
            saved.launch,
            oxideterm_docker::ContainerLaunchMode::Shell { shell: None }
        );
        assert_eq!(saved.group.as_deref(), Some("lab"));

        let edited = store
            .upsert_container_profile(SaveContainerProfileRequest {
                id: Some(saved.id.clone()),
                name: "Build box".to_string(),
                group: None,
                notes: None,
                icon: None,
                color: None,
                icon_background_color: None,
                engine: engine.clone(),
                container_name: "buildkit-renamed".to_string(),
                namespace: None,
                pod_container: None,
                user: None,
                working_dir: None,
                launch: oxideterm_docker::ContainerLaunchMode::Attach,
                terminal: ConnectionTerminalOptions::default(),
            })
            .unwrap();
        assert_eq!(edited.id, saved.id);
        assert_eq!(store.container_profiles().len(), 1);
        let row = &store.container_profiles()[0];
        assert_eq!(row.container_name, "buildkit-renamed");
        assert_eq!(row.launch, oxideterm_docker::ContainerLaunchMode::Attach);
        assert!(row.group.is_none());

        let reloaded = ConnectionStore::load(path).unwrap();
        let rows = reloaded.container_profiles();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, saved.id);
        assert_eq!(rows[0].engine, engine);
        assert_eq!(rows[0].container_name, "buildkit-renamed");
        assert_eq!(
            rows[0].launch,
            oxideterm_docker::ContainerLaunchMode::Attach
        );
    }

    #[test]
    fn container_profile_validation_requires_namespace_for_kube() {
        // A kube pod without a namespace is ambiguous on open; the store must
        // reject it before the profile can be saved.
        let mut profile = ContainerProfile::new(
            "Pod shell",
            oxideterm_docker::EngineTarget::Kube {
                context: None,
                namespace: "default".to_string(),
            },
            "metrics-agent",
            None,
            None,
            oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
        );
        assert!(profile.validate().is_err());

        profile.namespace = Some("default".to_string());
        assert!(profile.validate().is_ok());

        profile.engine = oxideterm_docker::EngineTarget::DockerSocket {
            socket_path: "/var/run/docker.sock".to_string(),
        };
        profile.namespace = None;
        assert!(profile.validate().is_ok());
    }

    #[test]
    fn container_snapshots_propagate_deletions_without_resurrection() {
        // Two stores simulate two devices. The exported snapshot must carry
        // the deletion, a stale upload must not resurrect the deleted
        // profile, and a re-created record with a newer timestamp must win.
        let mut store_a = load_empty_store("container-tombstone-device-a");
        let mut profile = ContainerProfile::new(
            "Board",
            oxideterm_docker::EngineTarget::DockerSocket {
                socket_path: "/var/run/docker.sock".to_string(),
            },
            "buildkit",
            None,
            None,
            oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
        );
        let created = Utc::now() - Duration::seconds(5);
        profile.created_at = created;
        profile.updated_at = created;
        let seed = |records: Vec<ContainerProfile>| ContainerProfilesSyncSnapshot {
            revision: "seed".to_string(),
            exported_at: Utc::now().to_rfc3339(),
            records,
            tombstones: Vec::new(),
        };
        store_a
            .apply_container_profiles_snapshot(seed(vec![profile.clone()]))
            .unwrap();
        assert!(
            store_a
                .container_profiles()
                .iter()
                .any(|p| p.id == profile.id)
        );

        assert!(store_a.delete_container_profile(&profile.id).unwrap());
        let export = store_a.export_container_profiles_snapshot().unwrap();
        assert!(export.records.is_empty());
        assert_eq!(
            export
                .tombstones
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            [profile.id.as_str()]
        );

        let mut store_b = load_empty_store("container-tombstone-device-b");
        let stale_upload = seed(vec![profile.clone()]);
        store_b
            .apply_container_profiles_snapshot(stale_upload.clone())
            .unwrap();
        store_b.apply_container_profiles_snapshot(export).unwrap();
        assert!(
            !store_b
                .container_profiles()
                .iter()
                .any(|p| p.id == profile.id)
        );
        store_a
            .apply_container_profiles_snapshot(stale_upload)
            .unwrap();
        assert!(
            !store_a
                .container_profiles()
                .iter()
                .any(|p| p.id == profile.id)
        );

        let mut reborn = profile;
        reborn.updated_at = Utc::now() + Duration::seconds(5);
        store_a
            .apply_container_profiles_snapshot(seed(vec![reborn.clone()]))
            .unwrap();
        assert_eq!(
            store_a
                .container_profiles()
                .iter()
                .find(|p| p.id == reborn.id)
                .unwrap()
                .updated_at,
            reborn.updated_at
        );
        store_b
            .apply_container_profiles_snapshot(seed(vec![reborn.clone()]))
            .unwrap();
        assert!(
            store_b
                .container_profiles()
                .iter()
                .any(|p| p.id == reborn.id)
        );
    }

    #[test]
    fn resolved_configuration_tombstones_missing_container_profiles() {
        // The resolved set is identity-complete: a profile missing from it was
        // deleted on the publishing device. Without the tombstone here, the
        // next snapshot export would resurrect the deleted profile.
        let mut store = load_empty_store("container-resolved");
        let docker_engine = || oxideterm_docker::EngineTarget::DockerSocket {
            socket_path: "/var/run/docker.sock".to_string(),
        };
        let kept = ContainerProfile::new(
            "Kept",
            docker_engine(),
            "buildkit",
            None,
            None,
            oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
        );
        let removed = ContainerProfile::new(
            "Removed",
            docker_engine(),
            "old-runner",
            None,
            None,
            oxideterm_docker::ContainerLaunchMode::Attach,
        );
        store
            .apply_container_profiles_snapshot(ContainerProfilesSyncSnapshot {
                revision: "seed".to_string(),
                exported_at: Utc::now().to_rfc3339(),
                records: vec![kept.clone(), removed.clone()],
                tombstones: Vec::new(),
            })
            .unwrap();

        let _ = store
            .prepare_resolved_configuration(
                ResolvedConnectionConfiguration {
                    connections: SavedConnectionsSyncSnapshot {
                        plugin_profiles: Vec::new(),
                        plugin_tombstones: Vec::new(),
                        ssh_login_credentials: Vec::new(),
                        totp_credentials: Vec::new(),
                        revision: "resolved".to_string(),
                        exported_at: Utc::now().to_rfc3339(),
                        records: Vec::new(),
                        local_terminal_profiles: Vec::new(),
                        local_terminal_tombstones: Vec::new(),
                    },
                    serial: Vec::new(),
                    container: vec![kept.clone()],
                    ble: Vec::new(),
                    telnet: Vec::new(),
                    mosh: Vec::new(),
                    et_profiles: Vec::new(),
                    sftp: Vec::new(),
                    ftp: Vec::new(),
                    remote_desktop: Vec::new(),
                },
                &[],
                |_| Ok(false),
            )
            .unwrap();
        let export = store.export_container_profiles_snapshot().unwrap();
        assert_eq!(
            export
                .records
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            [kept.id.as_str()]
        );
        assert!(export.tombstones.iter().any(|t| t.id == removed.id));

        let stale_upload = ContainerProfilesSyncSnapshot {
            revision: "seed".to_string(),
            exported_at: Utc::now().to_rfc3339(),
            records: vec![kept, removed],
            tombstones: Vec::new(),
        };
        store
            .apply_container_profiles_snapshot(stale_upload)
            .unwrap();
        assert!(
            !store
                .container_profiles()
                .iter()
                .any(|p| p.container_name == "old-runner")
        );
    }

    #[test]
    fn upsert_ble_profile_keeps_platform_identifier_through_reload() {
        let mut store = load_empty_store("ble-platform-identifier");
        let identifier = "1b4d2f6e-1234-4c5d-9e8f-aabbccddeeff";
        store
            .upsert_ble_profile(SaveBleProfileRequest {
                pre_connect_command: None,
                id: Some("ble-direct".to_string()),
                name: "BLE direct".to_string(),
                device_mac: Some("AA:BB:CC:DD:EE:FF".to_string()),
                device_name: Some("NUC Console".to_string()),
                platform_identifier: Some(identifier.to_string()),
                service_uuid: "6e400001-b5a3-f393-e0a9-e50e24dcca9e".to_string(),
                ..SaveBleProfileRequest::default()
            })
            .unwrap();

        // The identifier survives a save/reload round trip.
        let path = store.path.clone();
        let reloaded = ConnectionStore::load(path.clone()).unwrap();
        let profile = reloaded
            .ble_profiles()
            .iter()
            .find(|p| p.id == "ble-direct")
            .unwrap();
        assert_eq!(profile.platform_identifier.as_deref(), Some(identifier));

        // A profile written before this field existed must still load; the
        // missing key deserializes as `None`.
        let raw = std::fs::read_to_string(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        value["ble_profiles"][0]["platform_identifier"] = serde_json::Value::Null;
        std::fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();

        let mut reloaded = ConnectionStore::load(path).unwrap();
        assert_eq!(
            reloaded
                .ble_profiles()
                .iter()
                .find(|p| p.id == "ble-direct")
                .unwrap()
                .platform_identifier,
            None
        );

        // A save without an identifier clears it instead of keeping a stale
        // platform-local value pointing at a device the OS may no longer know.
        reloaded
            .upsert_ble_profile(SaveBleProfileRequest {
                pre_connect_command: None,
                id: Some("ble-direct".to_string()),
                name: "BLE direct".to_string(),
                service_uuid: "6e400001-b5a3-f393-e0a9-e50e24dcca9e".to_string(),
                ..SaveBleProfileRequest::default()
            })
            .unwrap();
        assert_eq!(
            reloaded
                .ble_profiles()
                .iter()
                .find(|p| p.id == "ble-direct")
                .unwrap()
                .platform_identifier,
            None
        );
    }
    #[test]
    fn local_profiles_persist_sync_and_delete_without_syncing_usage() {
        let mut source = load_empty_store("local-profile-source");
        let mut target = load_empty_store("local-profile-target");
        let profile = source
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                pre_connect_command: None,
                id: Some("project".into()),
                name: "Project".into(),
                group: Some("Work/Code".into()),
                shell_id: Some("zsh".into()),
                cwd: Some("~/work/project".into()),
                icon: Some("debian".into()),
                ..Default::default()
            })
            .unwrap();
        let snapshot = source.export_saved_connections_snapshot().unwrap();
        source.mark_local_terminal_profile_used("project").unwrap();
        assert_eq!(
            source.export_saved_connections_snapshot().unwrap().revision,
            snapshot.revision
        );
        assert_eq!(snapshot.local_terminal_profiles, vec![profile.clone()]);
        target
            .apply_saved_connections_snapshot(
                snapshot.clone(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        assert_eq!(
            target.local_terminal_profiles(),
            std::slice::from_ref(&profile)
        );
        let reloaded = ConnectionStore::load(target.path.clone()).unwrap();
        assert_eq!(
            reloaded.local_terminal_profiles()[0].cwd.as_deref(),
            Some("~/work/project")
        );
        assert_eq!(
            reloaded.local_terminal_profiles()[0].icon.as_deref(),
            Some("debian")
        );
        source.delete_local_terminal_profile("project").unwrap();
        target
            .apply_saved_connections_snapshot(
                source.export_saved_connections_snapshot().unwrap(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        assert!(target.local_terminal_profiles().is_empty());
        target
            .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Replace)
            .unwrap();
        assert!(
            target.local_terminal_profiles().is_empty(),
            "stale devices must not resurrect deleted profiles"
        );
        assert_eq!(
            target
                .export_saved_connections_snapshot()
                .unwrap()
                .local_terminal_tombstones[0]
                .id,
            "project"
        );
    }

    #[test]
    fn local_profile_sync_keeps_newer_edits_and_rolls_back_invalid_batches() {
        let mut store = load_empty_store("local-profile-conflict");
        store
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                pre_connect_command: None,
                id: Some("project".into()),
                name: "Project".into(),
                cwd: Some("~/old".into()),
                ..Default::default()
            })
            .unwrap();
        let stale = store.export_saved_connections_snapshot().unwrap();
        store
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                pre_connect_command: None,
                id: Some("project".into()),
                name: "Project".into(),
                cwd: Some("~/new".into()),
                ..Default::default()
            })
            .unwrap();
        store
            .apply_saved_connections_snapshot(
                stale.clone(),
                SavedConnectionsConflictStrategy::Merge,
            )
            .unwrap();
        assert_eq!(
            store.local_terminal_profiles()[0].cwd.as_deref(),
            Some("~/new")
        );
        let before = fs::read(store.path()).unwrap();
        let mut invalid = stale;
        let mut bad = invalid.local_terminal_profiles[0].clone();
        bad.id = "invalid".into();
        bad.name.clear();
        invalid.local_terminal_profiles.push(bad);
        assert!(
            store
                .apply_saved_connections_snapshot(
                    invalid,
                    SavedConnectionsConflictStrategy::Replace
                )
                .is_err()
        );
        assert_eq!(
            store.local_terminal_profiles()[0].cwd.as_deref(),
            Some("~/new")
        );
        assert_eq!(fs::read(store.path()).unwrap(), before);
        let legacy: SavedConnectionsSyncSnapshot = serde_json::from_str(
            r#"{"revision":"old","exportedAt":"2026-01-01T00:00:00Z","records":[]}"#,
        )
        .unwrap();
        store
            .apply_saved_connections_snapshot(legacy, SavedConnectionsConflictStrategy::Replace)
            .unwrap();
        assert_eq!(store.local_terminal_profiles()[0].id, "project");
    }

    #[test]
    fn terminal_term_type_and_emulation_persist_across_profiles_and_normalize_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut store = ConnectionStore::load(&path).unwrap();

        let local = store
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                name: "Legacy Local".into(),
                terminal: ConnectionTerminalOptions {
                    term_type: Some(" vt220 ".into()),
                    emulation_mode: Some(ConnectionTerminalEmulationMode::Vt220),
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
        assert_eq!(local.terminal.term_type.as_deref(), Some("vt220"));
        assert_eq!(
            local.terminal.emulation_mode,
            Some(ConnectionTerminalEmulationMode::Vt220)
        );

        let telnet = store
            .upsert_telnet_profile(SaveTelnetProfileRequest {
                name: "Switch".into(),
                host: "192.0.2.10".into(),
                port: 23,
                terminal: ConnectionTerminalOptions {
                    term_type: Some("bad term\n".into()),
                    emulation_mode: Some(ConnectionTerminalEmulationMode::Vt52),
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
        assert_eq!(telnet.terminal.term_type, None);
        assert_eq!(
            telnet.terminal.emulation_mode,
            Some(ConnectionTerminalEmulationMode::Vt52)
        );

        let reloaded = ConnectionStore::load(&path).unwrap();
        assert_eq!(
            reloaded.local_terminal_profiles()[0]
                .terminal
                .term_type
                .as_deref(),
            Some("vt220")
        );
        assert_eq!(
            reloaded.local_terminal_profiles()[0].terminal.emulation_mode,
            Some(ConnectionTerminalEmulationMode::Vt220)
        );
        assert_eq!(
            reloaded.telnet_profiles()[0].terminal.emulation_mode,
            Some(ConnectionTerminalEmulationMode::Vt52)
        );
        assert_eq!(reloaded.telnet_profiles()[0].terminal.term_type, None);

        // Saving an SSH profile with an explicit empty term_type clears legacy options.term_type.
        let mut ssh_req = request("ssh-term-host", SavedAuth::Agent);
        ssh_req.terminal.term_type = Some("xterm-direct".into());
        let ssh = store.upsert(ssh_req).unwrap();
        assert_eq!(
            store.get(&ssh.id).unwrap().options.term_type.as_deref(),
            Some("xterm-direct")
        );
        let mut clear_req = request(&ssh.id, SavedAuth::Agent);
        clear_req.terminal.term_type = Some(String::new());
        store.upsert(clear_req).unwrap();
        assert_eq!(store.get(&ssh.id).unwrap().options.term_type, None);
    }
}
