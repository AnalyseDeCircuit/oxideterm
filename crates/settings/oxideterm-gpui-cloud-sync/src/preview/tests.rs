use oxideterm_cloud_sync::{
    StructuredDirtyInfo, StructuredDirtySections, StructuredLocalState, StructuredSectionRevisions,
    SyncScope, service::CloudSyncLocalSnapshot, state::CloudSyncPersistedState,
};

use super::*;

#[test]
fn upload_diff_items_mark_local_changes_and_remote_overwrites() {
    let snapshot = test_snapshot(
        SyncScope::default(),
        StructuredLocalState {
            connections: Some("local-connections-2".to_string()),
            forwards: Some("forwards-1".to_string()),
            ..StructuredLocalState::default()
        },
    );
    let state = CloudSyncPersistedState {
        last_check_at: Some("2026-06-12T00:00:00Z".to_string()),
        last_synced_structured_state: Some(StructuredLocalState {
            connections: Some("local-connections-1".to_string()),
            forwards: Some("forwards-1".to_string()),
            ..StructuredLocalState::default()
        }),
        remote_section_revisions: Some(StructuredSectionRevisions {
            connections: Some("remote-connections".to_string()),
            forwards: Some("forwards-1".to_string()),
            ..StructuredSectionRevisions::default()
        }),
        ..CloudSyncPersistedState::default()
    };

    let items = cloud_sync_upload_diff_items(&snapshot, &state);

    let connections = items
        .iter()
        .find(|item| {
            item.label == CloudSyncDiffLabel::Key("plugin.cloud_sync.settings.sync_connections")
        })
        .expect("connections diff item");
    assert_eq!(connections.local_status, CloudSyncLocalDiffStatus::Modified);
    assert_eq!(
        connections.remote_status,
        CloudSyncRemoteDiffStatus::Overwrites
    );
    let forwards = items
        .iter()
        .find(|item| {
            item.label == CloudSyncDiffLabel::Key("plugin.cloud_sync.settings.sync_forwards")
        })
        .expect("forwards diff item");
    assert_eq!(forwards.local_status, CloudSyncLocalDiffStatus::Unchanged);
    assert_eq!(forwards.remote_status, CloudSyncRemoteDiffStatus::Unchanged);
}

#[test]
fn upload_diff_items_show_scope_exclusions_that_remove_remote_sections() {
    let mut scope = SyncScope::default();
    scope.sync_sensitive_credentials = false;
    let snapshot = test_snapshot(scope, StructuredLocalState::default());
    let state = CloudSyncPersistedState {
        last_check_at: Some("2026-06-12T00:00:00Z".to_string()),
        remote_section_revisions: Some(StructuredSectionRevisions {
            sensitive_credentials: Some("remote-secrets".to_string()),
            ..StructuredSectionRevisions::default()
        }),
        ..CloudSyncPersistedState::default()
    };

    let items = cloud_sync_upload_diff_items(&snapshot, &state);

    let sensitive = items
        .iter()
        .find(|item| {
            item.label
                == CloudSyncDiffLabel::Key("plugin.cloud_sync.settings.sync_sensitive_credentials")
        })
        .expect("sensitive credentials diff item");
    assert_eq!(sensitive.local_status, CloudSyncLocalDiffStatus::Excluded);
    assert_eq!(
        sensitive.remote_status,
        CloudSyncRemoteDiffStatus::RemovedByScope
    );
}

#[test]
fn apply_field_diff_items_show_remote_command_and_preserve_local_notes() {
    let snapshot = |command, updated_at| QuickCommandsSnapshot {
        version: oxideterm_quick_commands::QUICK_COMMANDS_SCHEMA_VERSION,
        categories: Vec::new(),
        commands: vec![command],
        updated_at,
    };
    let selection = CloudSyncPreviewSelection {
        import_quick_commands: true,
        ..CloudSyncPreviewSelection::default()
    };
    for (base_text, local_text, local_note, local_updated_at) in [
        (None, "deploy --staging", None, 1),
        (Some("deploy --old"), "deploy --old", Some("local note"), 3),
    ] {
        let mut local_command = quick_command("cmd-1", "Deploy", local_text);
        local_command.description = local_note.map(str::to_string);
        let preview = structured_preview(
            snapshot(quick_command("cmd-1", "Deploy", "deploy --prod"), 2),
            base_text.map(|text| snapshot(quick_command("cmd-1", "Deploy", text), 1)),
        );
        let local = CloudSyncLocalFieldDiffSnapshot {
            quick_commands: Some(snapshot(local_command, local_updated_at)),
            ..CloudSyncLocalFieldDiffSnapshot::default()
        };
        let items = cloud_sync_apply_field_diff_items(&preview, &selection, &local);
        assert_eq!(items.len(), 1, "base: {base_text:?}");
        assert_eq!(items[0].status, CloudSyncFieldDiffStatus::Modified);
        assert!(
            items[0].fields.iter().any(|field| {
                field.label_key == "plugin.cloud_sync.diff_fields.command"
                    && field.before.as_deref() == Some(local_text)
                    && field.after.as_deref() == Some("deploy --prod")
                    && (base_text.is_none()
                        || field.merge_outcome == Some(CloudSyncFieldMergeOutcome::Remote))
            }),
            "base: {base_text:?}"
        );
        if let Some(note) = local_note {
            assert!(items[0].fields.iter().any(|field| {
                field.label_key == "plugin.cloud_sync.diff_fields.description"
                    && field.before.as_deref() == Some(note)
                    && field.after.as_deref() == Some(note)
                    && field.merge_outcome == Some(CloudSyncFieldMergeOutcome::Local)
            }));
        }
    }
}

#[test]
fn upload_field_diff_items_show_local_after_remote_before() {
    let preview = structured_preview(
        QuickCommandsSnapshot {
            version: oxideterm_quick_commands::QUICK_COMMANDS_SCHEMA_VERSION,
            categories: Vec::new(),
            commands: vec![quick_command("cmd-1", "Deploy", "deploy --prod")],
            updated_at: 2,
        },
        None,
    );

    let local = CloudSyncLocalFieldDiffSnapshot {
        quick_commands: Some(QuickCommandsSnapshot {
            version: oxideterm_quick_commands::QUICK_COMMANDS_SCHEMA_VERSION,
            categories: Vec::new(),
            commands: vec![quick_command("cmd-1", "Deploy", "deploy --staging")],
            updated_at: 3,
        }),
        ..CloudSyncLocalFieldDiffSnapshot::default()
    };

    let items = cloud_sync_upload_field_diff_items(&preview, &local, &SyncScope::default());

    assert_eq!(items.len(), 1);
    assert_eq!(items[0].status, CloudSyncFieldDiffStatus::Modified);
    assert!(items[0].fields.iter().any(|field| {
        field.label_key == "plugin.cloud_sync.diff_fields.command"
            && field.before.as_deref() == Some("deploy --prod")
            && field.after.as_deref() == Some("deploy --staging")
    }));
}

fn structured_preview(
    remote_quick_commands: QuickCommandsSnapshot,
    base_quick_commands: Option<QuickCommandsSnapshot>,
) -> CloudSyncPendingPreview {
    CloudSyncPendingPreview::Structured(StructuredPreview {
        remote_metadata: Default::default(),
        manifest: oxideterm_cloud_sync::create_manifest_base(
            "rev-1",
            "2026-06-12T00:00:00Z",
            "device",
            SyncScope::default(),
        ),
        connections_snapshot: None,
        forwards_snapshot: None,
        quick_commands_snapshot_json: Some(
            serde_json::to_string(&remote_quick_commands).expect("remote quick commands"),
        ),
        serial_profiles_snapshot: None,
        container_profiles_snapshot: None,
        ble_profiles_snapshot: None,
        telnet_profiles_snapshot: None,
        mosh_profiles_snapshot: None,
        et_profiles_snapshot: None,
        standalone_sftp_profiles_snapshot: None,
        remote_desktop_profiles_snapshot: None,
        base_connections_snapshot: None,
        base_forwards_snapshot: None,
        base_quick_commands_snapshot_json: base_quick_commands.map(|snapshot| {
            serde_json::to_string(&snapshot)
                .expect("base quick commands")
                .into()
        }),
        base_serial_profiles_snapshot: None,
        base_container_profiles_snapshot: None,
        base_ble_profiles_snapshot: None,
        base_telnet_profiles_snapshot: None,
        base_mosh_profiles_snapshot: None,
        base_et_profiles_snapshot: None,
        base_standalone_sftp_profiles_snapshot: None,
        base_remote_desktop_profiles_snapshot: None,
        sensitive_credentials_entry: None,
        sensitive_credentials_preview: None,
        app_settings_entries: Default::default(),
        app_settings_sections: Default::default(),
        plugin_settings_entries: Default::default(),
        plugin_settings_counts: Default::default(),
    })
}

fn test_snapshot(scope: SyncScope, current_state: StructuredLocalState) -> CloudSyncLocalSnapshot {
    CloudSyncLocalSnapshot {
        scope,
        dirty: StructuredDirtyInfo {
            current_state,
            dirty_sections: StructuredDirtySections::default(),
            has_dirty: true,
        },
        upload_units: 0,
        connections_record_count: 2,
        forwards_record_count: 1,
        ..CloudSyncLocalSnapshot::default()
    }
}

fn quick_command(id: &str, name: &str, command: &str) -> QuickCommand {
    QuickCommand {
        id: id.to_string(),
        name: name.to_string(),
        command: command.to_string(),
        category: "default".to_string(),
        description: None,
        parameters: Vec::new(),
        availability: oxideterm_quick_commands::QuickCommandAvailability::default(),
        confirmation: oxideterm_quick_commands::QuickCommandConfirmationPolicy::Inherit,
        send_enter: true,
        sort_order: 0,
        created_at: 1,
        updated_at: 1,
    }
}

#[test]
fn plugin_profiles_appear_in_upload_selection_and_field_diffs_without_secret_references() {
    let before: SavedConnectionsSyncSnapshot = serde_json::from_value(serde_json::json!({
        "revision":"before", "exportedAt":"2026-10-19T00:00:00Z", "records":[],
        "pluginProfiles":[{
            "id":"custom", "plugin_id":"missing.provider", "type_id":"new-type", "name":"Device", "group":null,
            "config":{"future/options":{"enabled":true}}, "credential_refs":{"auth/token":"private-local-reference"},
            "created_at":"2026-10-19T00:00:00Z", "updated_at":"2026-10-19T00:00:00Z", "last_used_at":null
        }]
    })).unwrap();
    let mut after = before.clone();
    after.plugin_profiles[0]
        .config
        .insert("root/host".into(), serde_json::json!("device.local"));
    let mut changes = Vec::new();
    push_upload_connection_field_diffs(&mut changes, Some(&before), &after);
    assert_eq!(changes[0].item_key, "custom");
    assert_eq!(changes[0].status, CloudSyncFieldDiffStatus::Modified);
    assert_eq!(
        changes[0]
            .fields
            .iter()
            .map(|f| f.label_key)
            .collect::<Vec<_>>(),
        vec!["plugin.cloud_sync.diff_fields.plugin_configuration"]
    );
    let displayed: serde_json::Value =
        serde_json::from_str(changes[0].fields[0].after.as_deref().unwrap()).unwrap();
    assert_eq!(
        displayed,
        serde_json::json!({"pluginId":"missing.provider","typeId":"new-type","config":{"future/options":{"enabled":true},"root/host":"device.local"}})
    );
    let local = CloudSyncLocalFieldDiffSnapshot {
        connections: Some(after),
        ..Default::default()
    };
    let mut selection = crate::selection::CloudSyncUploadSelection::from_scope_and_local_snapshot(
        &SyncScope::default(),
        &local,
    );
    assert_eq!(selection.connection_item_ids, ["custom".to_owned()].into());
    selection.selected_connection_ids = Some(BTreeSet::new());
    assert_eq!(
        selection.item_filter().connection_ids,
        Some(BTreeSet::new())
    );
}

#[test]
fn container_and_remote_desktop_field_diffs_cover_metadata_and_spice_redaction() {
    let mut remote_container = ContainerProfile::new(
        "App",
        oxideterm_docker::EngineTarget::Kube {
            context: Some("prod".into()),
            namespace: "default".into(),
        },
        "web-0",
        Some("default".into()),
        Some("api".into()),
        oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
    );
    remote_container.notes = Some("remote note".into());
    let mut local_container = remote_container.clone();
    local_container.namespace = Some("staging".into());
    local_container.pod_container = Some("worker".into());
    local_container.notes = Some("local note".into());

    let mut local_desktop: RemoteDesktopProfile = serde_json::from_value(serde_json::json!({
        "id": "spice-1",
        "name": "Lab SPICE",
        "protocol": "spice",
        "host": "vm.local",
        "port": 5900,
        "created_at": "2026-12-01T00:00:00Z",
        "updated_at": "2026-12-01T00:00:00Z",
        "session_options": {
            "spice": {
                "tlsPort": 5901,
                "caCertPem": "-----BEGIN CERTIFICATE-----\nABC\n-----END CERTIFICATE-----",
                "proxy": "http://user:s3cret@proxy.internal:3128"
            }
        }
    }))
    .unwrap();
    let mut remote_desktop = local_desktop.clone();
    remote_desktop.port = 5902;
    local_desktop.domain = Some("CORP".into());

    let preview = CloudSyncPendingPreview::Structured(StructuredPreview {
        remote_metadata: Default::default(),
        manifest: oxideterm_cloud_sync::create_manifest_base(
            "rev-1",
            "2026-12-01T00:00:00Z",
            "device",
            SyncScope::default(),
        ),
        connections_snapshot: None,
        forwards_snapshot: None,
        quick_commands_snapshot_json: None,
        serial_profiles_snapshot: None,
        container_profiles_snapshot: Some(ContainerProfilesSyncSnapshot {
            revision: "c-remote".into(),
            exported_at: "2026-12-01T00:00:00Z".into(),
            records: vec![remote_container],
            tombstones: Vec::new(),
        }),
        ble_profiles_snapshot: None,
        telnet_profiles_snapshot: None,
        mosh_profiles_snapshot: None,
        et_profiles_snapshot: None,
        standalone_sftp_profiles_snapshot: None,
        remote_desktop_profiles_snapshot: Some(RemoteDesktopProfilesSyncSnapshot {
            revision: "d-remote".into(),
            exported_at: "2026-12-01T00:00:00Z".into(),
            records: vec![remote_desktop],
            tombstones: Vec::new(),
        }),
        base_connections_snapshot: None,
        base_forwards_snapshot: None,
        base_quick_commands_snapshot_json: None,
        base_serial_profiles_snapshot: None,
        base_container_profiles_snapshot: None,
        base_ble_profiles_snapshot: None,
        base_telnet_profiles_snapshot: None,
        base_mosh_profiles_snapshot: None,
        base_et_profiles_snapshot: None,
        base_standalone_sftp_profiles_snapshot: None,
        base_remote_desktop_profiles_snapshot: None,
        sensitive_credentials_entry: None,
        sensitive_credentials_preview: None,
        app_settings_entries: Default::default(),
        app_settings_sections: Default::default(),
        plugin_settings_entries: Default::default(),
        plugin_settings_counts: Default::default(),
    });
    let local = CloudSyncLocalFieldDiffSnapshot {
        container_profiles: Some(ContainerProfilesSyncSnapshot {
            revision: "c-local".into(),
            exported_at: "2026-12-01T00:00:00Z".into(),
            records: vec![local_container],
            tombstones: Vec::new(),
        }),
        remote_desktop_profiles: Some(RemoteDesktopProfilesSyncSnapshot {
            revision: "d-local".into(),
            exported_at: "2026-12-01T00:00:00Z".into(),
            records: vec![local_desktop],
            tombstones: Vec::new(),
        }),
        ..Default::default()
    };

    let items = cloud_sync_upload_field_diff_items(&preview, &local, &SyncScope::default());
    let container_item = items
        .iter()
        .find(|item| item.section_label_key == "plugin.cloud_sync.settings.sync_container_profiles")
        .expect("container field diff item");
    assert_eq!(
        container_item
            .fields
            .iter()
            .map(|f| f.label_key)
            .collect::<Vec<_>>(),
        vec![
            "modals.new_connection.container_column_namespace",
            "modals.new_connection.container_pod_container",
            "ssh.form.notes",
        ]
    );

    let desktop_item = items
        .iter()
        .find(|item| {
            item.section_label_key == "plugin.cloud_sync.settings.sync_remote_desktop_profiles"
        })
        .expect("remote desktop field diff item");
    let keys = desktop_item
        .fields
        .iter()
        .map(|f| f.label_key)
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        vec![
            "plugin.cloud_sync.diff_fields.port",
            "modals.new_connection.rdp_domain",
        ]
    );

    // Changing SPICE proxy/PEM options produces an options diff without leaking password text.
    let mut remote_desktop_changed_spice = local.remote_desktop_profiles.as_ref().unwrap().clone();
    remote_desktop_changed_spice.records[0].domain = Some("CORP".into());
    let mut local_changed_spice = remote_desktop_changed_spice.clone();
    local_changed_spice.records[0]
        .session_options
        .spice
        .tls_port = Some(5909);
    let mut spice_diffs = Vec::new();
    push_upload_remote_desktop_profile_field_diffs(
        &mut spice_diffs,
        Some(&remote_desktop_changed_spice),
        &local_changed_spice,
    );
    let options_field = spice_diffs[0]
        .fields
        .iter()
        .find(|f| f.label_key == "plugin.cloud_sync.diff_fields.plugin_configuration")
        .expect("session_options diff field");
    let rendered = options_field.after.as_deref().unwrap();
    assert!(!rendered.contains("s3cret"));
    assert!(!rendered.contains("BEGIN CERTIFICATE"));
    assert!(rendered.contains("5909"));
}
