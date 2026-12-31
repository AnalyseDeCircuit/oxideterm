use super::*;

#[test]
fn partial_profile_upload_filters_deletions_with_the_selected_ids() {
    let selected = ["chosen".to_string()].into();
    let snapshot = serde_json::json!({
        "revision": "deletions", "exportedAt": "2026-09-07T00:00:00Z", "records": [],
        "tombstones": [
            {"id": "chosen", "deleted_at": "2026-09-07T00:00:00Z"},
            {"id": "unselected", "deleted_at": "2026-09-07T00:00:00Z"}
        ]
    });
    macro_rules! check {
        ($filter:ident) => {{
            let mut snapshot = serde_json::from_value(snapshot.clone()).unwrap();
            $filter(&mut snapshot, Some(&selected));
            assert_eq!(
                snapshot
                    .tombstones
                    .iter()
                    .map(|t| t.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["chosen"],
                stringify!($filter)
            );
        }};
    }
    check!(filter_serial_profiles_snapshot);
    check!(filter_ble_profiles_snapshot);
    check!(filter_telnet_profiles_snapshot);
    check!(filter_mosh_profiles_snapshot);
    check!(filter_et_profiles_snapshot);
    check!(filter_remote_desktop_profiles_snapshot);
    check!(filter_standalone_sftp_deletions);
}

#[test]
fn ftp_cloud_merge_keeps_independent_local_and_remote_edits() {
    use oxideterm_connections::{FtpProfile, FtpProfilesSyncSnapshot, FtpSecurity};
    let profile = FtpProfile::new(
        "Files".into(),
        "files.test".into(),
        "user".into(),
        FtpSecurity::ExplicitTls,
    );
    let now = Utc::now();
    let base = StandaloneSftpProfilesSyncSnapshot {
        revision: "base".into(),
        exported_at: now.to_rfc3339(),
        records: vec![],
        tombstones: vec![],
        ftp: Some(FtpProfilesSyncSnapshot {
            revision: "base-ftp".into(),
            exported_at: now.to_rfc3339(),
            records: vec![profile],
            tombstones: vec![],
        }),
    };
    let mut local = base.clone();
    local.ftp.as_mut().unwrap().records[0].name = "Local name".into();
    let mut remote = base.clone();
    remote.ftp.as_mut().unwrap().records[0].initial_path = "/remote/archive".into();
    merge_standalone_sftp_profile_records(
        &mut remote,
        &base,
        &local,
        &ConflictStrategy::Merge,
        now,
    )
    .unwrap();
    let merged = &remote.ftp.as_ref().unwrap().records[0];
    assert_eq!(
        (&*merged.name, &*merged.initial_path),
        ("Local name", "/remote/archive")
    );
    assert_eq!(merged.security, FtpSecurity::ExplicitTls);
}

fn connection_sync_record(
    options: oxideterm_connections::ConnectionOptions,
) -> oxideterm_connections::SavedConnectionSyncRecord {
    oxideterm_connections::SavedConnectionSyncRecord {
        id: "conn-1".to_string(),
        revision: "base-revision".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
        deleted: false,
        payload: Some(oxideterm_connections::ConnectionInfo {
            totp_credential_id: None,
            id: "conn-1".to_string(),
            name: "Production".to_string(),
            group: None,
            notes: None,
            host: "example.test".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth_type: oxideterm_connections::AuthType::Agent,
            shared_credential_id: None,
            empty_password: false,
            key_path: None,
            cert_path: None,
            managed_key_id: None,
            managed_key_name: None,
            gssapi_authentication: false,
            gssapi_server_identity: None,
            gssapi_delegate_credentials: false,
            proxy_chain: Vec::new(),
            upstream_proxy: oxideterm_connections::SavedUpstreamProxyPolicy::UseGlobal,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            last_used_at: None,
            color: None,
            icon_background_color: None,
            icon: None,
            tags: Vec::new(),
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
            post_connect_command: None,
            default_project_directory: None,
            pre_connect_command: None,
        }),
        options: Some(options),
    }
}

#[test]
fn local_file_skips_only_confirmed_orphans_and_keeps_selected_rules() {
    use oxideterm_connections::oxide_file::decrypt_oxide_file;
    use oxideterm_forwarding::{ForwardRule, ForwardType, PersistedForward, SavedForwardStore};

    let dir = std::env::temp_dir().join(format!("oxide-forward-export-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut source = ConnectionStore::load(dir.join("source.json")).unwrap();
    let mut snapshot = source.export_saved_connections_snapshot().unwrap();
    snapshot
        .records
        .push(connection_sync_record(Default::default()));
    source
        .apply_saved_connections_snapshot(snapshot, SavedConnectionsConflictStrategy::Merge)
        .unwrap();
    let settings = SettingsStore::load_from_path(dir.join("settings.json")).unwrap();
    let saved = SavedForwardStore::load(dir.join("forwards.json")).unwrap();
    for (id, owner, port) in [
        ("keep", Some("conn-1"), 8100),
        ("excluded", Some("conn-1"), 8101),
        ("deleted", Some("missing"), 8102),
        ("unbound", None, 8103),
    ] {
        saved
            .persist_forward(PersistedForward::new(
                id.into(),
                "session".into(),
                owner.map(str::to_owned),
                ForwardType::Local,
                ForwardRule::local("127.0.0.1", port, "localhost", 3000),
                false,
            ))
            .unwrap();
    }
    let registry = ForwardingRegistry::new_with_store(saved);
    let original = registry.saved_forwards_for_local_export();
    let scope = crate::SyncScope {
        sync_app_settings: false,
        sync_plugin_settings: false,
        ..Default::default()
    };
    let mut filter = StructuredUploadItemFilter {
        connection_ids: Some(BTreeSet::new()),
        forward_ids: Some(["keep".into(), "deleted".into(), "unbound".into()].into()),
        ..Default::default()
    };
    let review = LocalForwardSelection::review(&source, &registry, &scope, &filter);
    assert_eq!(
        review.unselected_owners,
        [("conn-1".into(), "Production".into())].into()
    );
    assert!(!review.skip_confirmed_orphans(&review.orphaned_rules, &mut filter));
    filter.connection_ids = None;
    let export = |filter: &StructuredUploadItemFilter| {
        CloudSyncOperationService::new().export_local_file(
            &source,
            &registry,
            &settings,
            "test archive password",
            &scope,
            filter,
            Vec::new(),
        )
    };
    assert_eq!(
        export(&filter).unwrap_err().to_string(),
        "local_forward_requires_connection"
    );
    let review = LocalForwardSelection::review(&source, &registry, &scope, &filter);
    assert_eq!(
        review
            .orphaned_rules
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["deleted", "unbound"]
    );
    let mut stale = review.orphaned_rules.clone();
    stale.remove("unbound");
    assert!(!review.skip_confirmed_orphans(&stale, &mut filter));
    assert!(review.skip_confirmed_orphans(&review.orphaned_rules, &mut filter));
    let archive = OxideFile::from_bytes(&export(&filter).unwrap()).unwrap();
    let payload = decrypt_oxide_file(&archive, "test archive password").unwrap();
    let rules: Vec<_> = payload
        .connections
        .iter()
        .flat_map(|connection| {
            connection
                .forwards
                .iter()
                .map(|rule| (connection.name.as_str(), rule.bind_port))
        })
        .collect();
    assert_eq!(rules, [("Production", 8100)]);
    assert_eq!(registry.saved_forwards_for_local_export(), original);
    std::fs::remove_dir_all(dir).unwrap();
}

fn remote_desktop_snapshot(
    credential_ref: Option<&str>,
    host: &str,
) -> oxideterm_connections::RemoteDesktopProfilesSyncSnapshot {
    serde_json::from_value(serde_json::json!({
        "revision": "remote-desktop-revision",
        "exportedAt": "2026-07-26T00:00:00Z",
        "records": [{
            "id": "desktop-1",
            "name": "Production desktop",
            "protocol": "vnc",
            "host": host,
            "port": 5900,
            "credential_ref": credential_ref,
            "created_at": "2026-07-26T00:00:00Z",
            "updated_at": "2026-07-26T00:00:00Z"
        }]
    }))
    .expect("remote desktop snapshot should deserialize")
}

#[test]
fn remote_desktop_cloud_metadata_omits_device_local_credential_refs() {
    let mut snapshot = remote_desktop_snapshot(Some("device-keychain-entry"), "desktop.test");

    strip_remote_desktop_credential_refs(&mut snapshot);

    let json = serde_json::to_string(&snapshot).expect("snapshot should serialize");
    assert!(!json.contains("device-keychain-entry"));
    assert!(snapshot.records[0].credential_ref.is_none());
}

#[test]
fn remote_desktop_apply_preserves_local_credentials_and_valid_gateway_refs() {
    let path = std::env::temp_dir().join(format!(
        "oxideterm-cloud-sync-remote-desktop-{}.json",
        uuid::Uuid::new_v4()
    ));
    let mut store_data = oxideterm_connections::ConnectionStoreData::default();
    store_data.remote_desktop_profiles =
        remote_desktop_snapshot(Some("current-device-keychain-entry"), "desktop.test").records;
    std::fs::write(&path, serde_json::to_vec(&store_data).unwrap()).unwrap();
    let mut store = ConnectionStore::load(&path).expect("connection store should load");
    let mut incoming =
        remote_desktop_snapshot(Some("untrusted-remote-keychain-entry"), "remote.test");
    incoming.records[0].ssh_gateway_connection_id = Some("conn-1".to_string());
    let incoming_connections = oxideterm_connections::SavedConnectionsSyncSnapshot {
        plugin_profiles: Vec::new(),
        plugin_tombstones: Vec::new(),
        ssh_login_credentials: Vec::new(),
        totp_credentials: Vec::new(),
        local_terminal_profiles: Vec::new(),
        local_terminal_tombstones: Vec::new(),
        revision: "incoming-connections".to_string(),
        exported_at: "2026-07-26T00:00:00Z".to_string(),
        records: vec![connection_sync_record(
            oxideterm_connections::ConnectionOptions::default(),
        )],
    };
    let _prepared_connections = store
        .prepare_saved_connections_snapshot(
            incoming_connections,
            oxideterm_connections::SavedConnectionsConflictStrategy::Merge,
        )
        .expect("incoming gateway connection should prepare");

    preserve_local_remote_desktop_credential_refs(&mut incoming, &store);
    retain_available_remote_desktop_gateway_refs(&mut incoming, &store);

    assert_eq!(
        incoming.records[0].credential_ref.as_deref(),
        Some("current-device-keychain-entry")
    );
    assert_eq!(
        incoming.records[0].ssh_gateway_connection_id.as_deref(),
        Some("conn-1")
    );
    incoming.records[0].ssh_gateway_connection_id = Some("missing-gateway".to_string());
    retain_available_remote_desktop_gateway_refs(&mut incoming, &store);
    assert!(incoming.records[0].ssh_gateway_connection_id.is_none());
    let _ = std::fs::remove_file(path);
}

#[test]
fn field_merge_preserves_independent_edits_and_resolves_conflicts_by_strategy() {
    let base = serde_json::json!({
        "name": "Prod",
        "host": "old.example.test",
        "username": "ops"
    });
    let local = serde_json::json!({
        "name": "Production",
        "host": "local.example.test",
        "username": "ops"
    });
    let remote = serde_json::json!({
        "name": "Prod",
        "host": "new.example.test",
        "username": "remote-ops"
    });

    let merged = merge_structured_model_fields(&base, &local, &remote, &ConflictStrategy::Merge)
        .expect("field merge should succeed")
        .expect("independent local field should be preserved");

    assert_eq!(merged["name"], "Production");
    assert_eq!(merged["host"], "local.example.test");
    assert_eq!(merged["username"], "remote-ops");
    let replace_result =
        merge_structured_model_fields(&base, &local, &remote, &ConflictStrategy::Replace)
            .expect("replace strategy should succeed")
            .expect("independent local name should still be preserved");

    assert_eq!(replace_result["name"], "Production");
    assert_eq!(replace_result["host"], "new.example.test");
    assert_eq!(replace_result["username"], "remote-ops");
    let base = serde_json::json!({ "host": "old.example.test" });
    let local = serde_json::json!({ "host": "local.example.test" });
    let remote = serde_json::json!({ "host": "remote.example.test" });
    assert!(
        merge_structured_model_fields(&base, &local, &remote, &ConflictStrategy::Replace)
            .expect("replace strategy should leave a remote-only conflict unchanged")
            .is_none()
    );
}

#[test]
fn connection_merge_preserves_independent_full_option_changes() {
    let base_record = connection_sync_record(oxideterm_connections::ConnectionOptions::default());
    let mut local_record = base_record.clone();
    local_record.options.as_mut().unwrap().compression = true;
    local_record.options.as_mut().unwrap().ssh_algorithms.cipher =
        vec!["aes256-gcm@openssh.com".to_string()];
    let mut remote_record = base_record.clone();
    remote_record.options.as_mut().unwrap().keep_alive_interval = 45;
    remote_record.options.as_mut().unwrap().ssh_algorithms.mac =
        vec!["hmac-sha2-512-etm@openssh.com".to_string()];
    let base = SavedConnectionsSyncSnapshot {
        ssh_login_credentials: Vec::new(),
        totp_credentials: Vec::new(),
        plugin_profiles: Vec::new(),
        plugin_tombstones: Vec::new(),
        local_terminal_profiles: Vec::new(),
        local_terminal_tombstones: Vec::new(),
        revision: "base".to_string(),
        exported_at: "2026-01-01T00:00:00Z".to_string(),
        records: vec![base_record],
    };
    let local = SavedConnectionsSyncSnapshot {
        ssh_login_credentials: Vec::new(),
        totp_credentials: Vec::new(),
        plugin_profiles: Vec::new(),
        plugin_tombstones: Vec::new(),
        local_terminal_profiles: Vec::new(),
        local_terminal_tombstones: Vec::new(),
        revision: "local".to_string(),
        exported_at: "2026-01-01T00:00:00Z".to_string(),
        records: vec![local_record],
    };
    let mut remote = SavedConnectionsSyncSnapshot {
        ssh_login_credentials: Vec::new(),
        totp_credentials: Vec::new(),
        plugin_profiles: Vec::new(),
        plugin_tombstones: Vec::new(),
        local_terminal_profiles: Vec::new(),
        local_terminal_tombstones: Vec::new(),
        revision: "remote".to_string(),
        exported_at: "2026-01-01T00:00:00Z".to_string(),
        records: vec![remote_record],
    };

    assert!(
        merge_connection_records(
            &mut remote,
            &base,
            &local,
            &ConflictStrategy::Merge,
            "2026-01-02T00:00:00Z",
        )
        .unwrap()
    );

    let merged_record = &remote.records[0];
    let merged_options = merged_record.options.as_ref().unwrap();
    assert!(merged_options.compression);
    assert_eq!(merged_options.keep_alive_interval, 45);
    assert_eq!(
        merged_options.ssh_algorithms.cipher,
        ["aes256-gcm@openssh.com"]
    );
    assert_eq!(
        merged_options.ssh_algorithms.mac,
        ["hmac-sha2-512-etm@openssh.com"]
    );
    assert_eq!(merged_record.updated_at, "2026-01-02T00:00:00Z");
    assert_eq!(
        merged_record.revision,
        saved_connection_record_revision(merged_record).unwrap()
    );
}

#[test]
fn connection_preflight_allows_managed_keys_only_with_sensitive_credentials_scope() {
    let without_sensitive_credentials = crate::SyncScope {
        sync_sensitive_credentials: false,
        ..crate::SyncScope::default()
    };
    let with_sensitive_credentials = crate::SyncScope {
        sync_sensitive_credentials: true,
        ..crate::SyncScope::default()
    };

    assert!(!include_managed_keys_in_connection_preflight(
        &without_sensitive_credentials
    ));
    assert!(include_managed_keys_in_connection_preflight(
        &with_sensitive_credentials
    ));
}

#[test]
fn upload_conflict_check_rejects_changed_sensitive_credentials_section() {
    let local_snapshot = CloudSyncLocalSnapshot {
        scope: crate::SyncScope {
            sync_sensitive_credentials: true,
            ..crate::SyncScope::default()
        },
        dirty: crate::StructuredDirtyInfo {
            current_state: crate::StructuredLocalState {
                sensitive_credentials: Some("local-sensitive".to_string()),
                ..crate::StructuredLocalState::default()
            },
            dirty_sections: crate::StructuredDirtySections {
                sensitive_credentials: true,
                ..crate::StructuredDirtySections::default()
            },
            has_dirty: true,
        },
        upload_units: 1,
        sensitive_credentials_record_count: 1,
        ..CloudSyncLocalSnapshot::default()
    };
    let metadata = RemoteMetadata {
        exists: true,
        format: Some(STRUCTURED_MANIFEST_FORMAT.to_string()),
        section_revisions: Some(StructuredSectionRevisions {
            sensitive_credentials: Some("remote-new".to_string()),
            ..StructuredSectionRevisions::default()
        }),
        ..RemoteMetadata::default()
    };
    let previous_sections = StructuredSectionRevisions {
        sensitive_credentials: Some("remote-old".to_string()),
        ..StructuredSectionRevisions::default()
    };

    let error =
        ensure_no_remote_conflict(&local_snapshot, &metadata, None, Some(&previous_sections))
            .unwrap_err()
            .to_string();

    assert!(error.contains("remote_changed_before_upload"));
}

#[tokio::test]
async fn profile_credentials_upload_obeys_resource_selection_without_ssh_sync() {
    use oxideterm_connections::oxide_file::decrypt_oxide_file;
    use oxideterm_connections::{
        CredentialOwner, CredentialTarget, MoshProfile, SavedAuth, TelnetProfile,
    };
    let directory = std::env::temp_dir().join(format!(
        "cloud-profile-credentials-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let mut data = oxideterm_connections::ConnectionStoreData::default();
    for id in ["selected-mosh", "excluded-mosh"] {
        let mut profile = MoshProfile::new(id, "shell.test", 22, "user", SavedAuth::Agent);
        profile.id = id.into();
        data.mosh_profiles.push(profile);
    }
    for id in ["selected-telnet", "excluded-telnet"] {
        let mut profile = TelnetProfile::new(id, "router.test", 23);
        profile.id = id.into();
        data.telnet_profiles.push(profile);
    }
    let mut raw = serde_json::to_value(data).unwrap();
    for profile in raw["mosh_profiles"].as_array_mut().unwrap() {
        profile["auth"] = serde_json::json!({"type":"password", "password":"synthetic-password"});
    }
    for profile in raw["telnet_profiles"].as_array_mut().unwrap() {
        profile["upstream_proxy"] = serde_json::json!({"mode":"custom", "proxy":{
            "protocol":"socks5", "host":"proxy.test", "port":1080,
            "auth":{"type":"password", "username":"proxy-user", "password":"telnet-secret"}
        }});
    }
    let path = directory.join("connections.json");
    std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    // Read-only loading keeps the synthetic legacy value in memory without accessing OS storage.
    let store = ConnectionStore::load_read_only(&path).unwrap();
    let settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
    let forwards = ForwardingRegistry::new();
    let service = CloudSyncOperationService::new();
    let filter = StructuredUploadItemFilter {
        mosh_profile_ids: Some(BTreeSet::from(["selected-mosh".into()])),
        telnet_profile_ids: Some(BTreeSet::from(["selected-telnet".into()])),
        ..Default::default()
    };
    for enabled in [true, false] {
        let scope = RawSyncScope {
            sync_connections: Some(false),
            sync_sensitive_credentials: Some(enabled),
            sync_mosh_profiles: Some(true),
            sync_telnet_profiles: Some(true),
            sync_app_settings: Some(false),
            sync_plugin_settings: Some(false),
            ..Default::default()
        };
        let snapshot =
            build_local_snapshot(&store, &forwards, &settings, None, Some(&scope)).unwrap();
        let plan = service
            .build_structured_upload_plan(
                &store,
                &forwards,
                &settings,
                &snapshot,
                "test-revision",
                "2026-09-07T00:00:00Z",
                "test-device",
                Some("test-sync-password"),
                Vec::new(),
                &filter,
                &mut |_| {},
                10,
            )
            .await
            .unwrap();
        if enabled {
            let entry = plan
                .manifest
                .sections
                .sensitive_credentials
                .as_ref()
                .unwrap();
            assert_eq!(entry.record_count, Some(2));
            let object = plan
                .objects
                .iter()
                .find(|object| object.path == entry.path)
                .unwrap();
            let payload = decrypt_oxide_file(
                &OxideFile::from_bytes(&object.bytes).unwrap(),
                "test-sync-password",
            )
            .unwrap();
            assert!(payload.connections.is_empty());
            let targets = payload
                .portable_secrets
                .iter()
                .map(|secret| {
                    let target: CredentialTarget = serde_json::from_str(&secret.id).unwrap();
                    (target.owner, secret.secret.as_str())
                })
                .collect::<Vec<_>>();
            assert_eq!(
                targets,
                vec![
                    (
                        CredentialOwner::Mosh("selected-mosh".into()),
                        "synthetic-password"
                    ),
                    (
                        CredentialOwner::Telnet("selected-telnet".into()),
                        "telnet-secret"
                    ),
                ]
            );
        } else {
            assert!(plan.manifest.sections.sensitive_credentials.is_none());
        }
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn local_profile_cloud_merge_and_selection_preserve_independent_edits() {
    let now = Utc::now();
    let profile = oxideterm_connections::LocalTerminalProfile {
        id: "project".into(),
        icon: None,
        color: None,
        icon_background_color: None,
        name: "Project".into(),
        group: None,
        shell_id: Some("zsh".into()),
        executable: None,
        args: Vec::new(),
        cwd: Some("~/base".into()),
        pre_connect_command: None,
        terminal: Default::default(),
        created_at: now,
        updated_at: now,
        last_used_at: None,
    };
    let base = SavedConnectionsSyncSnapshot {
        revision: "base".into(),
        plugin_profiles: Vec::new(),
        plugin_tombstones: Vec::new(),
        ssh_login_credentials: Vec::new(),
        totp_credentials: Vec::new(),
        exported_at: now.to_rfc3339(),
        records: vec![],
        local_terminal_profiles: vec![profile],
        local_terminal_tombstones: vec![],
    };
    let mut local = base.clone();
    local.local_terminal_profiles[0].name = "Local name".into();
    let mut remote = base.clone();
    remote.local_terminal_profiles[0].cwd = Some("~/remote".into());
    merge_connection_records(
        &mut remote,
        &base,
        &local,
        &ConflictStrategy::Merge,
        &now.to_rfc3339(),
    )
    .unwrap();
    assert_eq!(remote.local_terminal_profiles[0].name, "Local name");
    assert_eq!(
        remote.local_terminal_profiles[0].cwd.as_deref(),
        Some("~/remote")
    );
    let mut excluded = remote.local_terminal_profiles[0].clone();
    excluded.id = "excluded".into();
    remote.local_terminal_profiles.push(excluded);
    filter_saved_connection_snapshot(&mut remote, Some(&BTreeSet::from(["project".into()])));
    assert_eq!(remote.record_ids().collect::<Vec<_>>(), ["project"]);
}
