use super::*;
use crate::secrets::{
    CloudSyncSecretError, CloudSyncSecretProvider, CloudSyncSecretValue, SecretReadMode,
};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Secrets(std::collections::BTreeMap<String, CloudSyncSecretValue>);

impl CloudSyncSecretProvider for Secrets {
    fn has_hint(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
    fn get_secret(
        &mut self,
        key: &str,
        _: SecretReadMode,
    ) -> Result<Option<CloudSyncSecretValue>, CloudSyncSecretError> {
        Ok(self.0.get(key).cloned())
    }
    fn store_secret(&mut self, key: &str, value: Option<&str>) -> Result<(), CloudSyncSecretError> {
        if let Some(value) = value {
            self.0
                .insert(key.into(), zeroize::Zeroizing::new(value.into()));
        } else {
            self.0.remove(key);
        }
        Ok(())
    }
}

fn resource() -> SyncResource {
    SyncResource {
        kind: ResourceKind::Connection,
        id: "connection-1".into(),
    }
}

fn field(group: &str) -> SyncField {
    SyncField {
        resource: resource(),
        group: group.into(),
    }
}

fn values(name: &str, note: &str) -> SyncValues {
    [
        (
            SyncField::presence(resource()),
            FieldValue::encode(&true).unwrap(),
        ),
        (field("name"), FieldValue::encode(&name).unwrap()),
        (field("note"), FieldValue::encode(&note).unwrap()),
    ]
    .into()
}

fn replicas() -> (SyncReplica, SyncReplica, SyncValues, BTreeSet<SyncResource>) {
    let baseline = values("Original", "original note");
    let selected = BTreeSet::from([resource()]);
    let mut left = SyncReplica::new(Uuid::from_u128(1));
    left.capture_local(&SyncValues::new(), &baseline, &selected)
        .unwrap();
    let right = SyncReplica::load(left.snapshot(), Uuid::from_u128(2)).unwrap();
    (left, right, baseline, selected)
}

#[test]
fn et_profile_merges_display_and_transport_edits_with_selected_jumphost_credential() {
    use oxideterm_connections::{
        ConnectionStore, CredentialOwner, CredentialSlot, CredentialTarget,
    };
    use oxideterm_forwarding::ForwardingRegistry;
    use oxideterm_settings::SettingsStore;

    let directory = std::env::temp_dir().join(format!("et-sync-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("connections.json");
    // Legacy plaintext fixtures exercise collection without touching the system keychain.
    let profile = |id: &str, secret: &str| {
        serde_json::json!({
            "id": id, "name": "Shell", "host": "shell.test", "username": "ops",
            "created_at": "2026-10-01T00:00:00Z", "updated_at": "2026-10-01T00:00:00Z",
            "auth": {"type": "agent"},
            "jumphost": {
                "host": "jump.test", "username": "jump-user",
                "auth": {"type":"password", "password":secret}
            }
        })
    };
    let data = serde_json::json!({"et_profiles": [
        profile("selected", "selected-jump-fixture"),
        profile("excluded", "excluded-jump-fixture"),
    ]});
    std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let store = ConnectionStore::load_read_only(&path).unwrap();
    let settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
    let scope = crate::SyncScope {
        sync_sensitive_credentials: true,
        ..Default::default()
    };
    let filter = crate::operation::StructuredUploadItemFilter {
        et_profile_ids: Some(BTreeSet::from(["selected".into()])),
        ..Default::default()
    };
    let selection = crate::credentials::credential_selection(&store, &scope, &filter);
    let mut view =
        ConfigurationView::collect(&store, &ForwardingRegistry::new(), &settings, &scope).unwrap();
    view.include_credentials(store.export_sync_credentials(&selection, None).unwrap())
        .unwrap();
    let selected = view.selected(std::iter::empty(), &scope, &filter);
    let baseline = &view.values;
    let mut local = SyncReplica::new(Uuid::new_v4());
    local
        .capture_local(&SyncValues::new(), baseline, &selected)
        .unwrap();
    let mut remote = SyncReplica::load(local.snapshot(), Uuid::new_v4()).unwrap();
    let resource = SyncResource {
        kind: ResourceKind::Et,
        id: "selected".into(),
    };
    let name_field = SyncField {
        resource: resource.clone(),
        group: "name".into(),
    };
    let config_field = SyncField {
        resource,
        group: "configuration".into(),
    };

    let mut left = baseline.clone();
    left.insert(name_field, FieldValue::encode(&"Renamed locally").unwrap());
    local.capture_local(baseline, &left, &selected).unwrap();
    let mut right = baseline.clone();
    let mut configuration: serde_json::Value = baseline[&config_field].decode().unwrap();
    configuration["et_port"] = serde_json::json!(2202);
    right.insert(config_field, FieldValue::encode(&configuration).unwrap());
    remote.capture_local(baseline, &right, &selected).unwrap();

    local.merge(remote.snapshot()).unwrap();
    let restored = local.materialize(&SyncValues::new(), &selected).unwrap();
    let resolved = view.resolved_connections(&restored).unwrap();
    let [profile] = resolved.et_profiles.as_slice() else {
        panic!("expected only the selected ET profile")
    };
    assert_eq!(
        (profile.id.as_str(), profile.name.as_str(), profile.et_port),
        ("selected", "Renamed locally", 2202)
    );
    let jump = profile.jumphost.as_ref().unwrap();
    assert_eq!(
        (jump.host.as_str(), jump.ssh_port, jump.et_port),
        ("jump.test", 22, 2022)
    );
    let credentials = view.resolved_credentials(&restored).unwrap();
    let [secret] = credentials.as_slice() else {
        panic!("expected only the selected ET jumphost secret")
    };
    let target: CredentialTarget = serde_json::from_str(&secret.id).unwrap();
    assert_eq!(
        (target.owner, target.slot),
        (
            CredentialOwner::Et("selected".into()),
            CredentialSlot::Jumphost
        )
    );
    assert_eq!(secret.secret.as_str(), "selected-jump-fixture");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn host_tool_overrides_follow_selected_profiles_and_merge_independently() {
    use oxideterm_settings::{HostToolId, HostToolsSettings};
    use serde_json::json;

    let view = |name: &str, overrides: serde_json::Value| {
        let mut view = ConfigurationView::empty();
        let mut connection = json!({
            "name": name, "host": "shared.test", "port": 22, "username": "ops",
            "auth_type": "agent", "proxy_chain": [], "upstream_proxy": {"mode":"use_global"},
            "created_at": "2026-10-01T00:00:00Z", "tags": [], "agent_forwarding": false,
            "legacy_ssh_compatibility": false, "options": oxideterm_connections::ConnectionOptions::default()
        });
        if !overrides.is_null() {
            connection["options"]["host_tool_overrides"] = overrides;
        }
        view.insert(ResourceKind::Connection, "connection-1", &connection)
            .unwrap();
        view.insert(ResourceKind::Connection, "excluded", &connection)
            .unwrap();
        view
    };
    let baseline = view("Build", json!(null));
    let selected = baseline.selected(
        std::iter::empty(),
        &crate::SyncScope {
            sync_connections: true,
            sync_app_settings: false,
            sync_sensitive_credentials: false,
            ..Default::default()
        },
        &crate::operation::StructuredUploadItemFilter {
            connection_ids: Some(BTreeSet::from(["connection-1".to_owned()])),
            ..Default::default()
        },
    );
    let mut left = SyncReplica::new(Uuid::from_u128(1));
    left.capture_local(&SyncValues::new(), &baseline.values, &selected)
        .unwrap();
    let old = left.snapshot();
    let mut right = SyncReplica::load(old.clone(), Uuid::from_u128(2)).unwrap();
    let local = view(
        "Renamed",
        json!({
            "monitor": {"interval_secs":30}, "gpu":{"enabled":false}, "logs":{"interval_secs":0}
        }),
    );
    let remote = view("Build", json!({"monitor":{"enabled":true}}));
    assert_eq!(
        local.values[&field("configuration")],
        baseline.values[&field("configuration")]
    );
    left.capture_local(&baseline.values, &local.values, &selected)
        .unwrap();
    right
        .capture_local(&baseline.values, &remote.values, &selected)
        .unwrap();
    left.merge(right.snapshot()).unwrap();
    left.merge(old).unwrap();
    let merged = left.materialize(&SyncValues::new(), &selected).unwrap();
    let resolved = baseline.resolved_connections(&merged).unwrap();
    let [profile] = resolved.connections.records.as_slice() else {
        panic!("Unexpected selected profiles")
    };
    assert_eq!(profile.id, "connection-1");
    assert_eq!(profile.payload.as_ref().unwrap().name, "Renamed");
    let overrides = &profile.options.as_ref().unwrap().host_tool_overrides;
    let mut defaults = HostToolsSettings {
        monitor_enabled: false,
        monitor_sampling_interval_secs: 15,
        logs_sampling_interval_secs: 5,
        ..Default::default()
    };
    overrides.apply_to(&mut defaults);
    assert!(defaults.monitor_enabled);
    assert_eq!(defaults.monitor_sampling_interval_secs, 30);
    assert!(!defaults.gpu_enabled);
    assert_eq!(defaults.logs_sampling_interval_secs, 0);

    // A concurrent reset is a field deletion. It must not erase the power preference.
    let mut right = SyncReplica::load(left.snapshot(), Uuid::from_u128(2)).unwrap();
    let interval = field("host_tool:monitor:interval_secs");
    let mut cleared = merged.clone();
    cleared.remove(&interval);
    let mut changed = merged.clone();
    changed.insert(interval.clone(), FieldValue::encode(&10).unwrap());
    left.capture_local(&merged, &cleared, &selected).unwrap();
    right.capture_local(&merged, &changed, &selected).unwrap();
    left.merge(right.snapshot()).unwrap();
    let conflicts = left.conflicts().unwrap();
    let [conflict] = conflicts.as_slice() else {
        panic!("Expected one interval conflict")
    };
    assert_eq!(conflict.field, interval);
    assert_eq!(left.materialize(&cleared, &selected).unwrap(), cleared);
    assert_eq!(
        left.materialize(&SyncValues::new(), &selected).unwrap(),
        SyncValues::new()
    );
    left.resolve(conflict, None).unwrap();
    right.merge(left.snapshot()).unwrap();
    let final_values = right.materialize(&changed, &selected).unwrap();
    let resolved = remote.resolved_connections(&final_values).unwrap();
    let options = resolved.connections.records[0].options.as_ref().unwrap();
    let monitor = options.host_tool_overrides.get(HostToolId::Monitor);
    assert_eq!(monitor.enabled, Some(true));
    assert_eq!(monitor.interval_secs, None);
}

#[test]
fn host_tool_sync_rejects_invalid_fields_and_intervals_before_application() {
    for (group, value) in [
        ("host_tool:unknown:enabled", true.into()),
        ("host_tool:gpu:enabled", serde_json::Value::Null),
        ("host_tool:tmux:interval_secs", 5.into()),
        ("host_tool:monitor:interval_secs", 0.into()),
        ("host_tool:logs:interval_secs", 123.into()),
    ] {
        let (mut left, mut right, baseline, selected) = replicas();
        let mut data = baseline.clone();
        data.insert(field(group), FieldValue::encode(&value).unwrap());
        right.capture_local(&baseline, &data, &selected).unwrap();
        assert!(left.merge(right.snapshot()).is_err(), "{group}");
        assert_eq!(left.materialize(&baseline, &selected).unwrap(), baseline);
    }
}

#[test]
fn independent_changes_and_repeated_delivery_preserve_both_edits() {
    let (mut left, mut right, baseline, selected) = replicas();
    let local = values("Renamed locally", "original note");
    let remote = values("Original", "remote note");
    left.capture_local(&baseline, &local, &selected).unwrap();
    right.capture_local(&baseline, &remote, &selected).unwrap();
    let remote_snapshot = right.snapshot();
    right.merge(left.snapshot()).unwrap();
    left.merge(remote_snapshot.clone()).unwrap();
    left.merge(remote_snapshot).unwrap();
    assert_eq!(
        left.materialize(&local, &selected).unwrap(),
        values("Renamed locally", "remote note")
    );
    assert_eq!(
        right.materialize(&remote, &selected).unwrap(),
        values("Renamed locally", "remote note")
    );
    assert_eq!(left.conflicts().unwrap(), Vec::new());
}

#[test]
fn divergent_replica_edits_preserve_local_values_and_defer_new_records_until_resolution() {
    let (mut left, mut right, baseline, selected) = replicas();
    let local = values("Local name", "original note");
    let remote = values("Remote name", "original note");
    left.capture_local(&baseline, &local, &selected).unwrap();
    right.capture_local(&baseline, &remote, &selected).unwrap();
    left.merge(right.snapshot()).unwrap();
    right.merge(left.snapshot()).unwrap();
    assert_eq!(left.materialize(&local, &selected).unwrap(), local);
    assert_eq!(right.materialize(&remote, &selected).unwrap(), remote);
    assert_eq!(
        left.materialize(&SyncValues::new(), &selected).unwrap(),
        SyncValues::new(),
        "a new device cannot import only the unambiguous fields of a conflicting record"
    );
    let conflicts = left.conflicts().unwrap();
    assert_eq!(
        conflicts
            .iter()
            .map(|conflict| conflict.field.clone())
            .collect::<Vec<_>>(),
        vec![field("name")]
    );
    let candidates = conflicts[0]
        .candidates
        .iter()
        .map(|candidate| {
            left.candidate_value(candidate)
                .unwrap()
                .decode::<String>()
                .unwrap()
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        candidates,
        BTreeSet::from(["Local name".to_string(), "Remote name".to_string()])
    );
    left.resolve(
        &conflicts[0],
        Some(&FieldValue::encode(&"Chosen name").unwrap()),
    )
    .unwrap();
    assert!(
        left.resolve(
            &conflicts[0],
            Some(&FieldValue::encode(&"Stale choice").unwrap())
        )
        .is_err()
    );
    right.merge(left.snapshot()).unwrap();
    assert_eq!(
        right.materialize(&remote, &selected).unwrap(),
        values("Chosen name", "original note")
    );
    assert_eq!(right.conflicts().unwrap(), Vec::new());
}

#[test]
fn deselection_does_not_delete_and_concurrent_delete_edit_remains_pending() {
    let (mut left, mut right, baseline, selected) = replicas();
    left.capture_local(&baseline, &SyncValues::new(), &BTreeSet::new())
        .unwrap();
    assert_eq!(left.materialize(&baseline, &selected).unwrap(), baseline);
    left.capture_local(&baseline, &SyncValues::new(), &selected)
        .unwrap();
    let remote = values("Original", "edited while other device deletes");
    right.capture_local(&baseline, &remote, &selected).unwrap();
    left.merge(right.snapshot()).unwrap();
    right.merge(left.snapshot()).unwrap();
    assert_eq!(
        left.materialize(&SyncValues::new(), &selected).unwrap(),
        SyncValues::new()
    );
    assert_eq!(right.materialize(&remote, &selected).unwrap(), remote);
    let conflicts = right.conflicts().unwrap();
    let presence = conflicts
        .iter()
        .find(|conflict| conflict.field.is_presence())
        .unwrap();
    assert_eq!(
        presence
            .candidates
            .iter()
            .map(|candidate| {
                right
                    .candidate_value(candidate)
                    .unwrap()
                    .decode::<bool>()
                    .unwrap()
            })
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([false, true])
    );
    right
        .resolve(presence, Some(&FieldValue::encode(&false).unwrap()))
        .unwrap();
    assert_eq!(
        right.materialize(&remote, &selected).unwrap(),
        SyncValues::new()
    );
    assert_eq!(right.conflicts().unwrap(), Vec::new());
}

#[test]
fn preparing_sync_does_not_lock_password_and_old_unused_bindings_can_be_replaced() {
    let path = std::env::temp_dir().join(format!("oxideterm-password-{}", Uuid::new_v4()));
    let mut secrets = Secrets::default();
    let store = ReplicaStore::open(&path, &mut secrets).unwrap();
    let mut record = LocalReplica::new();
    store
        .bind_sync_password(&mut record, "first-password")
        .unwrap();
    assert!(
        store.load().unwrap().is_none(),
        "preparation must not persist a binding"
    );

    // Released builds saved the binding even when preparation failed or was cancelled.
    record.effective = values("Local host", "local note");
    store.save(&record).unwrap();
    drop(store);
    let store = ReplicaStore::open(&path, &mut secrets).unwrap();
    let mut record = store.load().unwrap().unwrap();
    store
        .bind_sync_password(&mut record, "replacement-password")
        .unwrap();
    store.save(&record).unwrap();
    let mut reloaded = store.load().unwrap().unwrap();
    assert_eq!(reloaded.effective, values("Local host", "local note"));
    store
        .bind_sync_password(&mut reloaded, "replacement-password")
        .unwrap();

    for downloaded in [false, true] {
        let mut imported = reloaded.clone();
        if downloaded {
            imported.accept_download();
        } else {
            imported.legacy_imported = true;
        }
        assert!(
            store
                .bind_sync_password(&mut imported, "another-password")
                .is_err()
        );
    }
    drop(store);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn shared_login_publications_merge_later_v3_edits_without_exposing_bindings_to_v3_readers() {
    use automerge::{Automerge, ROOT, ReadDoc};
    use oxideterm_connections::oxide_file::{
        OxideBatchDecryptionContext, OxideBatchEncryptionContext, OxideDocumentKind,
        open_oxide_document,
    };
    use serde::Deserialize;

    let (mut legacy, mut upgraded, baseline, selected) = replicas();
    let legacy_writer = Uuid::from_u128(1);
    let upgraded_writer = Uuid::from_u128(2);
    let encryption = OxideBatchEncryptionContext::new("sync-fixture").unwrap();
    let mut decryption = OxideBatchDecryptionContext::new("sync-fixture").unwrap();
    let original =
        PublishedReplica::encode(upgraded_writer, 1, upgraded.snapshot(), &encryption).unwrap();
    let binding = FieldValue::encode(&serde_json::json!({
        "proxy_chain": [{"auth_type": "shared", "shared_credential_id": "jump-login"}]
    }))
    .unwrap();
    let mut bound = baseline.clone();
    bound.insert(field("configuration"), binding.clone());
    upgraded
        .capture_local(&baseline, &bound, &selected)
        .unwrap();
    let updated =
        PublishedReplica::encode(upgraded_writer, 2, upgraded.snapshot(), &encryption).unwrap();
    let visible_to_v3 = [&original, &updated]
        .into_iter()
        .filter(|p| p.path.ends_with(".oxide"))
        .collect::<Vec<_>>();
    assert_eq!(visible_to_v3.len(), 1);
    // Read the released envelope and inspect its causal keys independently of the new decoder.
    #[derive(Deserialize)]
    struct V3Envelope {
        schema: u32,
        writer: Uuid,
        sequence: u64,
        snapshot: V3Snapshot,
    }
    #[derive(Deserialize)]
    struct V3Snapshot {
        schema: u32,
        document: Vec<u8>,
    }
    let plaintext = open_oxide_document(
        &visible_to_v3[0].bytes,
        OxideDocumentKind::SyncSnapshot,
        &mut decryption,
    )
    .unwrap();
    let envelope: V3Envelope = rmp_serde::from_slice(&plaintext).unwrap();
    assert_eq!(
        (
            envelope.schema,
            envelope.snapshot.schema,
            envelope.writer,
            envelope.sequence
        ),
        (3, 3, upgraded_writer, 1)
    );
    let document = Automerge::load(&envelope.snapshot.document).unwrap();
    assert_eq!(document.keys(ROOT).collect::<BTreeSet<_>>(), ["$present", "name", "note"].into_iter().map(|group| {
        format!(r#"{{"resource":{{"kind":"connection","id":"connection-1"}},"group":"{group}"}}"#)
    }).collect());
    let new_id = PublicationId::parse(&updated.path).unwrap();
    let snapshot = PublishedReplica::decode(&new_id, &updated.bytes, &mut decryption)
        .unwrap()
        .snapshot;
    let forged_v3 = PublicationId::parse(updated.path.strip_suffix("-v4").unwrap()).unwrap();
    assert!(PublishedReplica::decode(&forged_v3, &updated.bytes, &mut decryption).is_err());

    let renamed = values("Name from V3", "original note");
    legacy
        .capture_local(&baseline, &renamed, &selected)
        .unwrap();
    let late = PublishedReplica::encode(legacy_writer, 1, legacy.snapshot(), &encryption).unwrap();
    assert!(late.path.ends_with(".oxide"));
    let late_id = PublicationId::parse(&late.path).unwrap();
    let late = PublishedReplica::decode(&late_id, &late.bytes, &mut decryption).unwrap();
    // A third device can receive both histories independently of listing order.
    for reverse in [false, true] {
        let mut receiver = SyncReplica::new(Uuid::from_u128(3));
        let mut arrivals = [late.snapshot.clone(), snapshot.clone()];
        if reverse {
            arrivals.reverse();
        }
        for arrival in arrivals {
            receiver.merge(arrival).unwrap();
        }
        let mut expected = renamed.clone();
        expected.insert(field("configuration"), binding.clone());
        assert_eq!(
            receiver.materialize(&SyncValues::new(), &selected).unwrap(),
            expected
        );
        receiver
            .capture_local(&expected, &renamed, &selected)
            .unwrap();
        let next =
            PublishedReplica::encode(Uuid::from_u128(3), 1, receiver.snapshot(), &encryption)
                .unwrap();
        assert!(
            next.path.ends_with(".oxide-v4"),
            "removing a binding retains its causal history"
        );
    }
}

#[test]
fn shared_login_metadata_and_material_publish_outside_the_v3_listing_even_without_a_profile() {
    use oxideterm_connections::oxide_file::OxideBatchEncryptionContext;
    let encryption = OxideBatchEncryptionContext::new("sync-fixture").unwrap();
    let writer = Uuid::from_u128(4);
    let target =
        r#"{"owner":{"type":"ssh_login","id":"fleet"},"slot":"primary","identity":"revision"}"#;
    for (resource, config) in [
        (
            SyncResource {
                kind: ResourceKind::SshLoginCredential,
                id: "fleet".into(),
            },
            serde_json::json!({"revision":"revision","auth":{"type":"password"},"expects_secret":true}),
        ),
        (
            SyncResource {
                kind: ResourceKind::Credential,
                id: target.into(),
            },
            serde_json::json!({"id":target,"kind":"profile_credential","secret":"fixture"}),
        ),
    ] {
        let presence = SyncField::presence(resource.clone());
        let configuration = SyncField {
            resource: resource.clone(),
            group: "configuration".into(),
        };
        let selected = BTreeSet::from([resource]);
        let fields = [
            (presence, FieldValue::encode(&true).unwrap()),
            (configuration, FieldValue::encode(&config).unwrap()),
        ]
        .into();
        let mut replica = SyncReplica::new(writer);
        replica
            .capture_local(&SyncValues::new(), &fields, &selected)
            .unwrap();
        let pending = PublishedReplica::encode(writer, 1, replica.snapshot(), &encryption).unwrap();
        assert!(pending.path.ends_with(".oxide-v4"), "{selected:?}");
    }
}

#[test]
fn encrypted_replica_reopens_and_retries_the_exact_pending_publication() {
    use oxideterm_connections::oxide_file::{
        OxideBatchDecryptionContext, OxideBatchEncryptionContext, OxideDocumentKind,
        open_oxide_document,
    };

    let path = std::env::temp_dir().join(format!("oxideterm-replica-{}", Uuid::new_v4()));
    let mut secrets = Secrets::default();
    let store = ReplicaStore::open(&path, &mut secrets).unwrap();
    assert!(ReplicaStore::open(&path, &mut secrets).is_err());
    let local = values("Private host", "synthetic-private-value");
    let selected = BTreeSet::from([resource()]);
    let mut record = LocalReplica::new();
    let mut replica = SyncReplica::load(record.snapshot, record.writer).unwrap();
    replica
        .capture_local(&SyncValues::new(), &local, &selected)
        .unwrap();
    record.snapshot = replica.snapshot();
    record.effective = local;
    store
        .bind_sync_password(&mut record, "synthetic-sync-password")
        .unwrap();
    let context = OxideBatchEncryptionContext::new("synthetic-sync-password").unwrap();
    store.stage_publication(&mut record, &context).unwrap();
    assert!(
        store
            .bind_sync_password(&mut record, "changed-password")
            .is_err()
    );
    let pending = record.pending.clone().unwrap();
    let id = PublicationId::parse(&pending.path).unwrap();
    assert_eq!(id.sequence, 1);
    assert_eq!(record.next_sequence, 2);
    let disk_bytes = std::fs::read(path.join("replica.oxide")).unwrap();
    assert!(
        !disk_bytes
            .windows(b"synthetic-private-value".len())
            .any(|window| window == b"synthetic-private-value")
    );
    drop(store);
    let moved = path.with_extension("moved");
    std::fs::rename(&path, &moved).unwrap();
    let path = moved;
    let store = ReplicaStore::open(&path, &mut secrets).unwrap();
    let mut reloaded = store.load().unwrap().unwrap();
    assert_eq!(
        reloaded.effective,
        values("Private host", "synthetic-private-value")
    );
    store.stage_publication(&mut reloaded, &context).unwrap();
    assert_eq!(reloaded.pending.as_ref().unwrap().path, pending.path);
    assert_eq!(reloaded.pending.as_ref().unwrap().bytes, pending.bytes);
    assert_eq!(reloaded.next_sequence, 2);
    let mut decryption = OxideBatchDecryptionContext::new("synthetic-sync-password").unwrap();
    let publication = PublishedReplica::decode(&id, &pending.bytes, &mut decryption).unwrap();
    let received = SyncReplica::load(publication.snapshot, Uuid::from_u128(8)).unwrap();
    assert_eq!(
        received.materialize(&SyncValues::new(), &selected).unwrap(),
        values("Private host", "synthetic-private-value")
    );
    assert!(
        open_oxide_document(&pending.bytes, OxideDocumentKind::Archive, &mut decryption).is_err()
    );
    let mut wrong_identity = id.clone();
    wrong_identity.sequence += 1;
    assert!(PublishedReplica::decode(&wrong_identity, &pending.bytes, &mut decryption).is_err());
    assert!(
        store
            .confirm_publication(&mut reloaded, &wrong_identity.path())
            .is_err()
    );
    // Force the atomic replace to fail after acknowledgement preparation.
    let destination = path.join("replica.oxide");
    let saved = path.join("saved.oxide");
    std::fs::rename(&destination, &saved).unwrap();
    std::fs::create_dir(&destination).unwrap();
    assert!(
        store
            .confirm_publication(&mut reloaded, &pending.path)
            .is_err()
    );
    assert_eq!(reloaded.pending.as_ref().unwrap().bytes, pending.bytes);
    assert!(!reloaded.observed.contains_key(&record.writer));
    std::fs::remove_dir(&destination).unwrap();
    std::fs::rename(&saved, &destination).unwrap();
    store
        .confirm_publication(&mut reloaded, &pending.path)
        .unwrap();
    assert!(store.load().unwrap().unwrap().pending.is_none());
    assert!(!reloaded.needs_publication());
    assert!(
        store
            .bind_sync_password(&mut reloaded, "changed-password")
            .is_err()
    );
    store
        .bind_sync_password(&mut reloaded, "synthetic-sync-password")
        .unwrap();
    drop(store);
    secrets.0.clear();
    assert!(ReplicaStore::open(&path, &mut secrets).is_err());
    assert!(path.join("replica.oxide").exists());
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn plugin_connections_sync_without_provider_registry_and_keep_unknown_configuration() {
    use oxideterm_connections::{ConnectionStore, ConnectionStoreData, PluginConnectionProfile};
    use oxideterm_forwarding::{ForwardingRegistry, SavedForwardStore};
    use oxideterm_settings::SettingsStore;
    let directory = std::env::temp_dir().join(format!("oxide-plugin-sync-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("connections.json");
    let now = chrono::Utc::now();
    let mut data = ConnectionStoreData::default();
    for id in ["dynamic", "excluded"] {
        data.plugin_profiles.push(PluginConnectionProfile {
            id: id.into(),
            plugin_id: "not.installed".into(),
            type_id: "arbitrary-type".into(),
            name: id.into(),
            group: None,
            config: [(
                "future/options".into(),
                serde_json::json!({"opaque":[true,42]}),
            )]
            .into(),
            credential_refs: [("auth/token".into(), None)].into(),
            created_at: now,
            updated_at: now,
            last_used_at: None,
        });
    }
    std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let mut connections = ConnectionStore::load(&path).unwrap();
    let forwards = ForwardingRegistry::new_with_store(
        SavedForwardStore::load(directory.join("forwards.json")).unwrap(),
    );
    let settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
    let scope = crate::SyncScope::default();
    let view = ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
    let resource = SyncResource {
        kind: ResourceKind::PluginConnection,
        id: "dynamic".into(),
    };
    let selected = view.selected(
        std::iter::empty(),
        &scope,
        &crate::operation::StructuredUploadItemFilter {
            connection_ids: Some(["dynamic".into()].into()),
            ..Default::default()
        },
    );
    assert!(selected.contains(&resource));
    assert!(!selected.contains(&SyncResource {
        kind: ResourceKind::PluginConnection,
        id: "excluded".into()
    }));
    let configuration = SyncField {
        resource: resource.clone(),
        group: "configuration".into(),
    };
    let name = SyncField {
        resource: resource.clone(),
        group: "name".into(),
    };
    let portable = view.values[&configuration]
        .decode::<serde_json::Value>()
        .unwrap();
    assert_eq!(
        portable["credential_refs"],
        serde_json::json!({"auth/token":null})
    );
    assert_eq!(portable["plugin_id"], "not.installed");
    let mut left = SyncReplica::new(Uuid::from_u128(1));
    left.capture_local(&SyncValues::new(), &view.values, &selected)
        .unwrap();
    let mut right = SyncReplica::load(left.snapshot(), Uuid::from_u128(2)).unwrap();
    let mut local = view.values.clone();
    local.insert(name, FieldValue::encode(&"Renamed locally").unwrap());
    let mut remote = view.values.clone();
    let mut config = portable;
    config["config"]["root/host"] = serde_json::json!("remote.device");
    remote.insert(configuration, FieldValue::encode(&config).unwrap());
    left.capture_local(&view.values, &local, &selected).unwrap();
    right
        .capture_local(&view.values, &remote, &selected)
        .unwrap();
    left.merge(right.snapshot()).unwrap();
    let merged = left.materialize(&local, &selected).unwrap();
    let resolved = view.resolved_connections(&merged).unwrap();
    let profile = resolved
        .connections
        .plugin_profiles
        .iter()
        .find(|p| p.id == "dynamic")
        .unwrap();
    assert_eq!(profile.name, "Renamed locally");
    assert_eq!(
        profile.config,
        [
            (
                "future/options".into(),
                serde_json::json!({"opaque":[true,42]})
            ),
            ("root/host".into(), serde_json::json!("remote.device"))
        ]
        .into()
    );
    let prepared = connections
        .prepare_resolved_configuration(resolved, &[], |_| Ok(false))
        .unwrap();
    let mut cleanup = connections
        .commit_prepared_saved_connections_snapshot(prepared)
        .unwrap();
    connections
        .finalize_saved_connections_sync_cleanup(&mut cleanup)
        .unwrap();
    assert_eq!(
        ConnectionStore::load(&path)
            .unwrap()
            .plugin_profiles()
            .iter()
            .find(|p| p.id == "dynamic")
            .unwrap()
            .name,
        "Renamed locally"
    );

    let remaining: SyncValues = merged
        .iter()
        .filter(|(field, _)| field.resource != resource)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    left.capture_local(&merged, &remaining, &selected).unwrap();
    let deleted = left.materialize(&merged, &selected).unwrap();
    let prepared = connections
        .prepare_resolved_configuration(view.resolved_connections(&deleted).unwrap(), &[], |_| {
            Ok(false)
        })
        .unwrap();
    let mut cleanup = connections
        .commit_prepared_saved_connections_snapshot(prepared)
        .unwrap();
    connections
        .finalize_saved_connections_sync_cleanup(&mut cleanup)
        .unwrap();
    assert_eq!(
        connections
            .plugin_profiles()
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        vec!["excluded"]
    );
    assert_eq!(
        connections
            .export_saved_connections_snapshot()
            .unwrap()
            .plugin_tombstones[0]
            .id,
        "dynamic"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn ssh_tunnel_policy_survives_cloud_field_mapping_and_forward_scope_filtering() {
    use oxideterm_connections::ConnectionStore;
    use oxideterm_forwarding::{
        ForwardRule, ForwardingRegistry, PersistedForward, SavedForwardStore, SshTunnelProfile,
    };
    use oxideterm_settings::SettingsStore;
    let directory = std::env::temp_dir().join(format!("oxide-tunnel-sync-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let connections = ConnectionStore::load(directory.join("connections.json")).unwrap();
    let store = SavedForwardStore::load(directory.join("forwards.json")).unwrap();
    let rule = ForwardRule::local("127.0.0.1", 15432, "localhost", 5432);
    let id = rule.id.clone();
    let mut saved = PersistedForward::new(
        id.clone(),
        "node:local".into(),
        Some("host-1".into()),
        rule.forward_type,
        rule,
        false,
    );
    saved.tunnel = Some(SshTunnelProfile {
        name: "Database".into(),
        group: Some("Work/Production".into()),
        connect_on_startup: true,
    });
    store.persist_forward(saved).unwrap();
    let forwards = ForwardingRegistry::new_with_store(store);
    let settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
    let mut scope = crate::SyncScope::default();
    let view = ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
    let decoded = view.resolved_forwards(&view.values).unwrap();
    let saved = decoded.iter().find(|rule| rule.id == id).unwrap();
    let tunnel = saved.tunnel.as_ref().unwrap();
    assert_eq!(
        (
            &*tunnel.name,
            tunnel.group.as_deref(),
            tunnel.connect_on_startup
        ),
        ("Database", Some("Work/Production"), true)
    );
    assert_eq!(
        (
            saved.owner_connection_id.as_deref(),
            saved.bind_port,
            saved.target_port,
            saved.auto_start
        ),
        (Some("host-1"), 15432, 5432, false)
    );
    let resource = SyncResource {
        kind: ResourceKind::Forward,
        id,
    };
    let filter = crate::operation::StructuredUploadItemFilter::default();
    scope.sync_forwards = true;
    assert!(
        view.selected(std::iter::empty(), &scope, &filter)
            .contains(&resource)
    );
    scope.sync_forwards = false;
    assert!(
        !view
            .selected(std::iter::empty(), &scope, &filter)
            .contains(&resource)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn domain_mapping_and_recovery_restore_interrupted_writes_then_keep_committed_values() {
    use oxideterm_connections::{
        ConnectionStore, ConnectionStoreData, LocalTerminalProfile, SerialProfile, TelnetProfile,
    };
    use oxideterm_forwarding::{ForwardingRegistry, SavedForwardStore};
    use oxideterm_settings::SettingsStore;
    let directory = std::env::temp_dir().join(format!("oxide-sync-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let connection_path = directory.join("connections.json");
    let settings_path = directory.join("settings.json");
    let now = chrono::Utc::now();
    let mut data = ConnectionStoreData::default();
    data.local_terminal_profiles.push(LocalTerminalProfile {
        id: "local-1".into(),
        name: "Original terminal".into(),
        group: None,
        icon: None,
        color: None,
        icon_background_color: None,
        shell_id: Some("zsh".into()),
        executable: Some("/bin/zsh".into()),
        args: vec!["-l".into()],
        cwd: Some("/original".into()),
        pre_connect_command: None,
        terminal: Default::default(),
        created_at: now,
        updated_at: now,
        last_used_at: None,
    });
    data.serial_profiles
        .push(SerialProfile::new("Console", "/dev/test"));
    data.telnet_profiles
        .push(TelnetProfile::new("Router", "router.test", 23));
    std::fs::write(&connection_path, serde_json::to_vec(&data).unwrap()).unwrap();
    let mut connections = ConnectionStore::load(&connection_path).unwrap();
    let forwards = ForwardingRegistry::new_with_store(
        SavedForwardStore::load(directory.join("forwards.json")).unwrap(),
    );
    let mut settings = SettingsStore::load_from_path(&settings_path).unwrap();
    let mut secrets = Secrets::default();
    let scope = crate::SyncScope::default();
    let view = ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
    let mut desired = view.values.clone();
    desired.insert(
        SyncField {
            resource: SyncResource {
                kind: ResourceKind::LocalTerminal,
                id: "local-1".into(),
            },
            group: "name".into(),
        },
        FieldValue::encode(&"Merged terminal").unwrap(),
    );
    let resolved = view.resolved_connections(&desired).unwrap();
    assert_eq!(
        resolved.connections.local_terminal_profiles[0].name,
        "Merged terminal"
    );
    assert_eq!(
        resolved.connections.local_terminal_profiles[0]
            .cwd
            .as_deref(),
        Some("/original")
    );
    assert_eq!(resolved.serial[0].port_path, "/dev/test");
    assert_eq!(resolved.telnet[0].host, "router.test");
    let original = std::fs::read(&connection_path).unwrap();
    let replica_directory = directory.join("cloud-sync-v3/target");
    let store = ReplicaStore::open(&replica_directory, &mut secrets).unwrap();
    let local = LocalReplica::new();
    store.save(&local).unwrap();
    let journal =
        RecoveryJournal::begin(&store, &local, &connections, &forwards, &settings).unwrap();
    let prepared = connections
        .prepare_resolved_configuration(resolved, &[], |_| Ok(false))
        .unwrap();
    let _cleanup = connections
        .commit_prepared_saved_connections_snapshot(prepared)
        .unwrap();
    // Simulate process loss after a domain write, without an in-memory rollback.
    drop(journal);
    drop(connections);
    drop(store);
    let mut connections = ConnectionStore::load(&connection_path).unwrap();
    assert_eq!(
        connections.local_terminal_profiles()[0].name,
        "Merged terminal"
    );
    assert_eq!(
        RecoveryJournal::recover_pending(
            &mut connections,
            &mut settings,
            &directory.join("forwards.json"),
            &mut secrets
        )
        .unwrap(),
        1
    );
    let store = ReplicaStore::open(&replica_directory, &mut secrets).unwrap();
    assert_eq!(std::fs::read(&connection_path).unwrap(), original);
    assert_eq!(
        connections.local_terminal_profiles()[0].name,
        "Original terminal"
    );

    let mut journal =
        RecoveryJournal::begin(&store, &local, &connections, &forwards, &settings).unwrap();
    let prepared = connections
        .prepare_resolved_configuration(view.resolved_connections(&desired).unwrap(), &[], |_| {
            Ok(false)
        })
        .unwrap();
    let cleanup = connections
        .commit_prepared_saved_connections_snapshot(prepared)
        .unwrap();
    let mut next = local;
    next.effective = desired;
    journal.commit(&store, &next, Some(cleanup), None).unwrap();
    drop(journal);
    drop(store);
    assert_eq!(
        RecoveryJournal::recover_pending(
            &mut connections,
            &mut settings,
            &directory.join("forwards.json"),
            &mut secrets
        )
        .unwrap(),
        1
    );
    let store = ReplicaStore::open(&replica_directory, &mut secrets).unwrap();
    let restored = ConnectionStore::load(&connection_path).unwrap();
    let profile = &restored.local_terminal_profiles()[0];
    assert_eq!(profile.name, "Merged terminal");
    assert_eq!(profile.executable.as_deref(), Some("/bin/zsh"));
    assert_eq!(profile.args, ["-l"]);
    assert_eq!(store.load().unwrap().unwrap().effective, next.effective);
    assert!(!RecoveryJournal::recover(&store, &mut connections, &forwards, &mut settings).unwrap());
    drop(store);
    std::fs::remove_dir_all(directory).unwrap();
}
