// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result, bail};
use chrono::DateTime;
use oxideterm_connections::{
    ApplySavedConnectionsSyncOutcome, BleProfilesSyncSnapshot, ConnectionStore,
    ContainerProfilesSyncSnapshot, EtProfilesSyncSnapshot, ManagedSshKeyInfo,
    MoshProfilesSyncSnapshot, RemoteDesktopProfilesSyncSnapshot, SavedConnectionsConflictStrategy,
    SavedConnectionsSyncSnapshot, SerialProfilesSyncSnapshot, StandaloneSftpProfilesSyncSnapshot,
    TelnetProfilesSyncSnapshot, oxide_file::EncryptedPluginSetting,
};
use oxideterm_forwarding::{
    ApplySavedForwardsSyncSnapshotResult, ForwardType, ForwardingRegistry,
    SavedForwardsSyncSnapshot,
};
use oxideterm_settings::{PersistedSettings, SettingsStore, export_oxide_settings_snapshot_json};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    LocalSyncMetadata, OXIDE_APP_SETTINGS_SECTION_IDS, RawSyncScope, StructuredDirtyInfo,
    StructuredLocalState, SyncScope, compute_structured_dirty_sections,
    count_structured_upload_plan_units, normalize_sync_scope, plugin_settings,
};

/// Snapshot fields default to an empty local state so callers can specify only
/// the sections relevant to a projection or test fixture.
#[derive(Clone, Debug, Default)]
pub struct CloudSyncLocalSnapshot {
    pub metadata: LocalSyncMetadata,
    pub scope: SyncScope,
    pub dirty: StructuredDirtyInfo,
    pub upload_units: usize,
    pub connections_record_count: usize,
    pub forwards_record_count: usize,
    pub quick_commands_record_count: usize,
    pub serial_profiles_record_count: usize,
    pub container_profiles_record_count: usize,
    pub ble_profiles_record_count: usize,
    pub telnet_profiles_record_count: usize,
    pub mosh_profiles_record_count: usize,
    pub et_profiles_record_count: usize,
    pub remote_desktop_profiles_record_count: usize,
    pub sensitive_credentials_record_count: usize,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct CloudSyncApplyOutcome {
    pub connections: Option<ApplySavedConnectionsSyncOutcome>,
    pub forwards: Option<ApplySavedForwardsSyncSnapshotResult>,
    pub quick_commands_applied: usize,
    pub serial_profiles_applied: usize,
    pub container_profiles_applied: usize,
    pub ble_profiles_applied: usize,
    pub telnet_profiles_applied: usize,
    pub mosh_profiles_applied: usize,
    pub et_profiles_applied: usize,
    pub remote_desktop_profiles_applied: usize,
    pub app_settings_applied: usize,
    pub plugin_settings_applied: usize,
}

pub fn build_local_snapshot(
    connection_store: &ConnectionStore,
    forwarding_registry: &ForwardingRegistry,
    settings_store: &SettingsStore,
    baseline_state: Option<&StructuredLocalState>,
    raw_scope: Option<&RawSyncScope>,
) -> Result<CloudSyncLocalSnapshot> {
    let available_plugin_ids = plugin_settings::plugin_settings_revision_map(settings_store.path())
        .map_err(anyhow::Error::msg)?
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let scope = normalize_sync_scope(raw_scope, &available_plugin_ids);

    let connections_snapshot = connection_store.export_saved_connections_snapshot()?;
    let forwards_snapshot = forwarding_registry.export_saved_forwards_snapshot()?;
    let quick_commands_json = oxideterm_quick_commands::export_snapshot_json(settings_store.path())
        .map_err(anyhow::Error::msg)?;
    let quick_commands_snapshot =
        oxideterm_quick_commands::decode_snapshot_json(&quick_commands_json)
            .map_err(anyhow::Error::msg)
            .context("failed to decode quick commands snapshot")?;
    let serial_profiles_snapshot = connection_store.export_serial_profiles_snapshot()?;
    let container_profiles_snapshot = connection_store.export_container_profiles_snapshot()?;
    let ble_profiles_snapshot = connection_store.export_ble_profiles_snapshot()?;
    let telnet_profiles_snapshot = connection_store.export_telnet_profiles_snapshot()?;
    let mosh_profiles_snapshot = connection_store.export_mosh_profiles_snapshot()?;
    let et_profiles_snapshot = connection_store.export_et_profiles_snapshot()?;
    let standalone_sftp_profiles_snapshot =
        connection_store.export_standalone_sftp_profiles_snapshot()?;
    let remote_desktop_profiles_snapshot =
        connection_store.export_remote_desktop_profiles_snapshot()?;
    let app_settings_section_revisions =
        build_app_settings_section_revision_map(settings_store, &scope)?;
    let plugin_settings_revisions =
        plugin_settings::plugin_settings_revision_map(settings_store.path())
            .map_err(anyhow::Error::msg)?;
    let syncable_settings_payload = build_syncable_settings_payload(settings_store);
    let sensitive_credentials_revision = tauri_simple_stable_hash(&(
        connection_store.profile_credentials_revision()?,
        build_sensitive_credentials_revision_payload(
            &connections_snapshot,
            &settings_store.settings().ai.providers,
            &referenced_managed_key_revision_payload(connection_store, &connections_snapshot),
        )?,
    ))?;

    let saved_connections_revision = tauri_simple_stable_hash(&(
        connections_snapshot.revision.as_str(),
        standalone_sftp_profiles_snapshot.revision.as_str(),
    ))?;
    let metadata = LocalSyncMetadata {
        // Standalone SFTP profiles share the Connections cloud-sync section.
        saved_connections_revision: Some(saved_connections_revision),
        saved_forwards_revision: Some(forwards_snapshot.revision.clone()),
        quick_commands_revision: Some(tauri_simple_stable_hash(&quick_commands_json)?),
        serial_profiles_revision: Some(serial_profiles_snapshot.revision.clone()),
        container_profiles_revision: Some(container_profiles_snapshot.revision.clone()),
        ble_profiles_revision: Some(ble_profiles_snapshot.revision.clone()),
        telnet_profiles_revision: Some(telnet_profiles_snapshot.revision.clone()),
        mosh_profiles_revision: Some(mosh_profiles_snapshot.revision.clone()),
        et_profiles_revision: (!et_profiles_snapshot.records.is_empty()
            || !et_profiles_snapshot.tombstones.is_empty())
        .then_some(et_profiles_snapshot.revision),
        remote_desktop_profiles_revision: Some(remote_desktop_profiles_snapshot.revision.clone()),
        sensitive_credentials_revision: Some(sensitive_credentials_revision),
        settings_revision: Some(tauri_simple_stable_hash(&syncable_settings_payload)?),
        app_settings_section_revisions,
        plugin_settings_revisions,
    };
    let dirty = compute_structured_dirty_sections(&metadata, baseline_state, &scope);
    let upload_units = count_structured_upload_plan_units(&metadata, &scope);

    Ok(CloudSyncLocalSnapshot {
        metadata,
        scope: scope.clone(),
        dirty,
        upload_units,
        connections_record_count: connections_snapshot.record_count(),
        forwards_record_count: forwards_snapshot.records.len(),
        quick_commands_record_count: quick_commands_snapshot.commands.len(),
        serial_profiles_record_count: serial_profiles_snapshot.records.len(),
        container_profiles_record_count: container_profiles_snapshot.records.len(),
        ble_profiles_record_count: ble_profiles_snapshot.records.len(),
        telnet_profiles_record_count: telnet_profiles_snapshot.records.len(),
        mosh_profiles_record_count: mosh_profiles_snapshot.records.len(),
        et_profiles_record_count: et_profiles_snapshot.records.len(),
        remote_desktop_profiles_record_count: remote_desktop_profiles_snapshot.records.len(),
        sensitive_credentials_record_count: if scope.sync_connections {
            connections_snapshot.record_count()
        } else {
            0
        } + connection_store.profile_credential_count(
            &crate::credentials::credential_selection(
                connection_store,
                &scope,
                &crate::operation::StructuredUploadItemFilter::default(),
            ),
            crate::credentials::global_proxy(settings_store.settings()).as_ref(),
        ),
    })
}

#[allow(dead_code)]
pub fn apply_structured_snapshots(
    connection_store: &mut ConnectionStore,
    forwarding_registry: &ForwardingRegistry,
    settings_store: &mut SettingsStore,
    connections_snapshot: Option<SavedConnectionsSyncSnapshot>,
    forwards_snapshot: Option<SavedForwardsSyncSnapshot>,
    quick_commands_snapshot_json: Option<String>,
    serial_profiles_snapshot: Option<SerialProfilesSyncSnapshot>,
    container_profiles_snapshot: Option<ContainerProfilesSyncSnapshot>,
    ble_profiles_snapshot: Option<BleProfilesSyncSnapshot>,
    telnet_profiles_snapshot: Option<TelnetProfilesSyncSnapshot>,
    mosh_profiles_snapshot: Option<MoshProfilesSyncSnapshot>,
    standalone_sftp_profiles_snapshot: Option<StandaloneSftpProfilesSyncSnapshot>,
    remote_desktop_profiles_snapshot: Option<RemoteDesktopProfilesSyncSnapshot>,
    app_settings_snapshots: BTreeMap<String, String>,
    plugin_settings_snapshot: Vec<EncryptedPluginSetting>,
    conflict_strategy: SavedConnectionsConflictStrategy,
) -> Result<CloudSyncApplyOutcome> {
    apply_structured_snapshots_with_credentials(
        connection_store,
        forwarding_registry,
        settings_store,
        connections_snapshot,
        forwards_snapshot,
        quick_commands_snapshot_json,
        serial_profiles_snapshot,
        container_profiles_snapshot,
        ble_profiles_snapshot,
        telnet_profiles_snapshot,
        mosh_profiles_snapshot,
        None,
        standalone_sftp_profiles_snapshot,
        remote_desktop_profiles_snapshot,
        app_settings_snapshots,
        plugin_settings_snapshot,
        conflict_strategy,
        None,
    )
}

pub(crate) fn apply_structured_snapshots_with_credentials(
    connection_store: &mut ConnectionStore,
    forwarding_registry: &ForwardingRegistry,
    settings_store: &mut SettingsStore,
    connections_snapshot: Option<SavedConnectionsSyncSnapshot>,
    forwards_snapshot: Option<SavedForwardsSyncSnapshot>,
    quick_commands_snapshot_json: Option<String>,
    serial_profiles_snapshot: Option<SerialProfilesSyncSnapshot>,
    container_profiles_snapshot: Option<ContainerProfilesSyncSnapshot>,
    ble_profiles_snapshot: Option<BleProfilesSyncSnapshot>,
    telnet_profiles_snapshot: Option<TelnetProfilesSyncSnapshot>,
    mosh_profiles_snapshot: Option<MoshProfilesSyncSnapshot>,
    et_profiles_snapshot: Option<EtProfilesSyncSnapshot>,
    standalone_sftp_profiles_snapshot: Option<StandaloneSftpProfilesSyncSnapshot>,
    mut remote_desktop_profiles_snapshot: Option<RemoteDesktopProfilesSyncSnapshot>,
    app_settings_snapshots: BTreeMap<String, String>,
    plugin_settings_snapshot: Vec<EncryptedPluginSetting>,
    conflict_strategy: SavedConnectionsConflictStrategy,
    mut credentials: Option<&mut crate::credentials::ProfileCredentialImport>,
) -> Result<CloudSyncApplyOutcome> {
    let mut audit = oxideterm_audit::AuditOperation::begin(
        oxideterm_audit::AuditCategory::Configuration,
        "cloud_sync_apply",
        None,
        Some("structured"),
    );
    audit.summary(&format!(
        "mode=structured,connections={},forwards={},profiles={}",
        connections_snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.records.len()),
        forwards_snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.records.len()),
        serial_profiles_snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.records.len())
            + container_profiles_snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.records.len())
            + ble_profiles_snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.records.len())
            + telnet_profiles_snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.records.len())
            + mosh_profiles_snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.records.len())
            + et_profiles_snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.records.len())
            + standalone_sftp_profiles_snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.records.len())
            + remote_desktop_profiles_snapshot
                .as_ref()
                .map_or(0, |snapshot| snapshot.records.len()),
    ));
    let mut rollback_attempted = false;
    let mut rollback_failed = false;
    let mut standalone_sftp_applied = 0usize;
    let mut credentials_applied = 0usize;
    let child_context = oxideterm_audit::AuditContext::current_request()
        .or_else(oxideterm_audit::AuditContext::current)
        .map(|mut context| {
            context.parent_id = audit.id().map(str::to_owned);
            context.protocol = Some("cloud_sync_apply".to_string());
            context
        });
    let audit_result = oxideterm_audit::AuditContext::with_sync_request(
        child_context.as_ref(),
        || {
            // Validate every independently supplied resource before the coordinated
            // transaction captures owner checkpoints and performs its first write.
            let mut staged_app_settings = preflight_structured_snapshots(
                settings_store,
                forwards_snapshot.as_ref(),
                quick_commands_snapshot_json.as_deref(),
                serial_profiles_snapshot.as_ref(),
                container_profiles_snapshot.as_ref(),
                ble_profiles_snapshot.as_ref(),
                telnet_profiles_snapshot.as_ref(),
                mosh_profiles_snapshot.as_ref(),
                et_profiles_snapshot.as_ref(),
                standalone_sftp_profiles_snapshot.as_ref(),
                remote_desktop_profiles_snapshot.as_ref(),
                &app_settings_snapshots,
                &plugin_settings_snapshot,
            )?;

            if let Some(next) = staged_app_settings.as_mut() {
                crate::credentials::preserve_global_proxy_reference(
                    settings_store.settings(),
                    next,
                );
            }

            // Capture every owner before the first write. The connection checkpoint is
            // always required because profile-only sync still mutates ConnectionStore.
            let settings_path = settings_store.path().to_path_buf();
            let connection_checkpoint = connection_store
                .create_checkpoint()
                .context("failed to checkpoint connection store before cloud sync apply")?;
            let forwards_checkpoint = forwarding_registry
                .checkpoint_saved_forwards()
                .map_err(anyhow::Error::msg)
                .context("failed to checkpoint saved forwards before cloud sync apply")?;
            let quick_commands_checkpoint =
                oxideterm_quick_commands::capture_checkpoint(&settings_path)
                    .map_err(anyhow::Error::msg)
                    .context("failed to checkpoint Quick Commands before cloud sync apply")?;
            let plugin_settings_checkpoint =
                plugin_settings::checkpoint_plugin_settings(&settings_path)
                    .map_err(anyhow::Error::msg)
                    .context("failed to checkpoint plugin settings before cloud sync apply")?;
            let settings_checkpoint = settings_store
                .create_checkpoint()
                .context("failed to checkpoint app settings before cloud sync apply")?;

            let mut prepared_connections = None;
            let mut prepared_credentials = None;
            let mut forwards_attempted = false;
            let mut quick_commands_attempted = false;
            let mut settings_applied = false;
            let mut plugin_settings_attempted = false;

            let apply_result = (|| -> Result<CloudSyncApplyOutcome> {
                let connections = if let Some(snapshot) = connections_snapshot {
                    let prepared = connection_store
                        .prepare_saved_connections_snapshot_with_credentials(
                            snapshot,
                            conflict_strategy,
                            credentials
                                .as_ref()
                                .map_or(&[], |bundle| bundle.secrets.as_slice()),
                        )?;
                    let outcome = prepared.outcome().clone();
                    prepared_connections = Some(prepared);
                    Some(outcome)
                } else {
                    None
                };
                if let Some(snapshot) = remote_desktop_profiles_snapshot.as_mut() {
                    // Connection preparation has already resolved skip/replace/merge
                    // conflicts, so only references in the staged store remain valid.
                    crate::operation::selection::retain_available_remote_desktop_gateway_refs(
                        snapshot,
                        connection_store,
                    );
                }

                if let Some(outcome) = connections.as_ref() {
                    forwards_attempted = true;
                    for connection_id in &outcome.deleted_connection_ids {
                        forwarding_registry
                            .delete_owned_forwards(connection_id)
                            .map_err(anyhow::Error::msg)?;
                    }
                }

                let valid_owner_connection_ids = connection_store
                    .connections()
                    .iter()
                    .map(|connection| connection.id.clone())
                    .collect::<HashSet<_>>();
                let forwards = if let Some(snapshot) = forwards_snapshot {
                    forwards_attempted = true;
                    Some(
                        forwarding_registry
                            .apply_saved_forwards_snapshot(snapshot, &valid_owner_connection_ids)
                            .map_err(anyhow::Error::msg)?,
                    )
                } else {
                    None
                };

                let quick_commands_applied =
                    if let Some(snapshot_json) = quick_commands_snapshot_json {
                        quick_commands_attempted = true;
                        let result = oxideterm_quick_commands::apply_snapshot_json(
                            &settings_path,
                            &snapshot_json,
                            oxideterm_quick_commands::QuickCommandImportStrategy::Merge,
                        );
                        if !result.errors.is_empty() {
                            bail!(
                                "failed to apply quick commands snapshot: {}",
                                result.errors.join("; ")
                            );
                        }
                        result.imported
                    } else {
                        0
                    };

                let serial_profiles_applied = if let Some(snapshot) = serial_profiles_snapshot {
                    connection_store.apply_serial_profiles_snapshot(snapshot)?
                } else {
                    0
                };
                let container_profiles_applied = if let Some(snapshot) = container_profiles_snapshot
                {
                    connection_store.apply_container_profiles_snapshot(snapshot)?
                } else {
                    0
                };
                let ble_profiles_applied = if let Some(snapshot) = ble_profiles_snapshot {
                    connection_store.apply_ble_profiles_snapshot(snapshot)?
                } else {
                    0
                };
                let telnet_profiles_applied = if let Some(snapshot) = telnet_profiles_snapshot {
                    connection_store.apply_telnet_profiles_snapshot(snapshot)?
                } else {
                    0
                };
                let mosh_profiles_applied = if let Some(snapshot) = mosh_profiles_snapshot {
                    connection_store.apply_mosh_profiles_snapshot(snapshot)?
                } else {
                    0
                };
                let et_profiles_applied = if let Some(snapshot) = et_profiles_snapshot {
                    connection_store.apply_et_profiles_snapshot(snapshot)?
                } else {
                    0
                };
                if let Some(snapshot) = standalone_sftp_profiles_snapshot {
                    standalone_sftp_applied =
                        connection_store.apply_standalone_sftp_profiles_snapshot(snapshot)?;
                }
                let remote_desktop_profiles_applied =
                    if let Some(snapshot) = remote_desktop_profiles_snapshot {
                        connection_store.apply_remote_desktop_profiles_snapshot(snapshot)?
                    } else {
                        0
                    };
                fail_structured_apply_after(StructuredApplyStage::Profiles)?;

                let app_settings_applied = app_settings_snapshots.len();
                if let Some(next) = staged_app_settings {
                    // SettingsStore changes memory only after its durable swap succeeds.
                    settings_store.replace_and_save(next)?;
                    settings_applied = true;
                }
                fail_structured_apply_after(StructuredApplyStage::Settings)?;

                plugin_settings_attempted = true;
                let plugin_settings_applied = plugin_settings::upsert_plugin_settings(
                    &settings_path,
                    &plugin_settings_snapshot,
                )
                .map_err(anyhow::Error::msg)?;
                fail_structured_apply_after(StructuredApplyStage::PluginSettings)?;

                if let Some(batch) = credentials.as_mut() {
                    let mut proxy = crate::credentials::global_proxy(settings_store.settings());
                    let prepared = connection_store.prepare_profile_credentials(
                        &batch.secrets,
                        &batch.selection,
                        &mut proxy,
                    )?;
                    batch.summary = prepared.summary;
                    credentials_applied = batch.summary.restored + batch.summary.cleared;
                    prepared_credentials = Some(prepared);
                    let mut next = settings_store.settings().clone();
                    crate::credentials::apply_global_proxy_reference(&mut next, proxy.as_ref());
                    if &next != settings_store.settings() {
                        settings_store.replace_and_save(next)?;
                        settings_applied = true;
                    }
                    connection_store.save()?;
                    fail_structured_apply_after(StructuredApplyStage::Credentials)?;
                }

                Ok(CloudSyncApplyOutcome {
                    connections,
                    forwards,
                    quick_commands_applied,
                    serial_profiles_applied,
                    container_profiles_applied,
                    ble_profiles_applied,
                    telnet_profiles_applied,
                    mosh_profiles_applied,
                    et_profiles_applied,
                    remote_desktop_profiles_applied,
                    app_settings_applied,
                    plugin_settings_applied,
                })
            })();

            let outcome = match apply_result {
                Ok(outcome) => outcome,
                Err(error) => {
                    rollback_attempted = true;
                    let rollback_errors = rollback_structured_apply(
                        connection_store,
                        forwarding_registry,
                        settings_store,
                        &settings_path,
                        &connection_checkpoint,
                        forwards_checkpoint.as_ref(),
                        &quick_commands_checkpoint,
                        &plugin_settings_checkpoint,
                        &settings_checkpoint,
                        forwards_attempted,
                        quick_commands_attempted,
                        settings_applied,
                        plugin_settings_attempted,
                    );
                    let mut rollback_errors = rollback_errors;
                    if let Some(prepared) = prepared_credentials.take() {
                        if let Err(cleanup) =
                            connection_store.rollback_profile_credentials(prepared)
                        {
                            rollback_errors.push(cleanup.to_string());
                        }
                    }
                    rollback_failed = !rollback_errors.is_empty();
                    return Err(cloud_sync_transaction_error(error, rollback_errors));
                }
            };

            if let Some(prepared) = prepared_connections {
                let mut cleanup = match connection_store
                    .commit_prepared_saved_connections_snapshot(prepared)
                {
                    Ok(cleanup) => cleanup,
                    Err(error) => {
                        rollback_attempted = true;
                        let rollback_errors = rollback_structured_apply(
                            connection_store,
                            forwarding_registry,
                            settings_store,
                            &settings_path,
                            &connection_checkpoint,
                            forwards_checkpoint.as_ref(),
                            &quick_commands_checkpoint,
                            &plugin_settings_checkpoint,
                            &settings_checkpoint,
                            forwards_attempted,
                            quick_commands_attempted,
                            settings_applied,
                            plugin_settings_attempted,
                        );
                        let mut rollback_errors = rollback_errors;
                        if let Some(prepared) = prepared_credentials.take() {
                            if let Err(cleanup) =
                                connection_store.rollback_profile_credentials(prepared)
                            {
                                rollback_errors.push(cleanup.to_string());
                            }
                        }
                        rollback_failed = !rollback_errors.is_empty();
                        return Err(cloud_sync_transaction_error(
                            error.context("failed to commit prepared saved connections cloud sync"),
                            rollback_errors,
                        ));
                    }
                };

                // Cleanup is intentionally outside the rollback boundary: all data is
                // committed, and stale credentials are harmless if deletion fails.
                if connection_store
                    .finalize_saved_connections_sync_cleanup(&mut cleanup)
                    .is_err()
                    && connection_store
                        .finalize_saved_connections_sync_cleanup(&mut cleanup)
                        .is_err()
                {
                    // The synchronized data is already committed, so housekeeping must
                    // not make the operation look failed and trigger a duplicate apply.
                    // A future cleanup queue should persist this retry state across runs.
                    tracing::warn!(
                        pending_keychain_entries = cleanup.pending_keychain_entries(),
                        "cloud sync committed, but stale keychain entries remain after cleanup retry"
                    );
                }
            }

            if let Some(mut prepared) = prepared_credentials {
                if connection_store
                    .commit_profile_credentials(&mut prepared)
                    .is_err()
                    && connection_store
                        .commit_profile_credentials(&mut prepared)
                        .is_err()
                {
                    // Metadata is committed; cleanup can retry without replaying the import.
                    tracing::warn!(
                        pending_cleanup_count = prepared.pending_cleanup_count(),
                        "cloud sync committed, but credential slots await cleanup"
                    );
                }
            }
            Ok(outcome)
        },
    );
    if let Ok(outcome) = &audit_result {
        audit.summary(&format!(
            "mode=structured,connections_applied={},forwards_applied={},profiles_applied={},settings_applied={},plugins_applied={},credentials_applied={}",
            outcome.connections.as_ref().map_or(0, |connections| connections.result.applied),
            outcome.forwards.as_ref().map_or(0, |forwards| forwards.applied),
            outcome.serial_profiles_applied + outcome.container_profiles_applied
                + outcome.ble_profiles_applied
                + outcome.telnet_profiles_applied
                + outcome.mosh_profiles_applied + outcome.et_profiles_applied + standalone_sftp_applied
                + outcome.remote_desktop_profiles_applied,
            outcome.app_settings_applied,
            outcome.plugin_settings_applied,
            credentials_applied,
        ));
    } else {
        audit.summary(match (rollback_attempted, rollback_failed) {
            (true, true) => "mode=structured,rollback=failed",
            (true, false) => "mode=structured,rollback=complete",
            (false, _) => "mode=structured,phase=preflight",
        });
    }
    audit.finish(
        match &audit_result {
            Ok(outcome)
                if outcome
                    .connections
                    .as_ref()
                    .map_or(0, |connections| connections.result.applied)
                    + outcome
                        .forwards
                        .as_ref()
                        .map_or(0, |forwards| forwards.applied)
                    + outcome.quick_commands_applied
                    + outcome.serial_profiles_applied
                    + outcome.container_profiles_applied
                    + outcome.ble_profiles_applied
                    + outcome.telnet_profiles_applied
                    + outcome.mosh_profiles_applied
                    + outcome.et_profiles_applied
                    + standalone_sftp_applied
                    + outcome.remote_desktop_profiles_applied
                    + outcome.app_settings_applied
                    + outcome.plugin_settings_applied
                    + credentials_applied
                    == 0 =>
            {
                oxideterm_audit::AuditOutcome::Unchanged
            }
            Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
            Err(_) if rollback_failed => oxideterm_audit::AuditOutcome::Partial,
            Err(_) => oxideterm_audit::AuditOutcome::Failed,
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        None,
    );
    audit_result
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StructuredApplyStage {
    Credentials,
    Profiles,
    Settings,
    PluginSettings,
}

#[cfg(test)]
thread_local! {
    static FAIL_STRUCTURED_APPLY_AFTER: std::cell::Cell<Option<StructuredApplyStage>> = const {
        std::cell::Cell::new(None)
    };
}

fn fail_structured_apply_after(stage: StructuredApplyStage) -> Result<()> {
    #[cfg(test)]
    if FAIL_STRUCTURED_APPLY_AFTER.with(|failure| {
        let matches = failure.get() == Some(stage);
        if matches {
            failure.set(None);
        }
        matches
    }) {
        bail!("injected cloud sync apply failure after {stage:?}");
    }
    #[cfg(not(test))]
    let _ = stage;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn rollback_structured_apply(
    connection_store: &mut ConnectionStore,
    forwarding_registry: &ForwardingRegistry,
    settings_store: &mut SettingsStore,
    settings_path: &std::path::Path,
    connection_checkpoint: &oxideterm_connections::ConnectionStoreCheckpoint,
    forwards_checkpoint: Option<&oxideterm_forwarding::SavedForwardCheckpoint>,
    quick_commands_checkpoint: &oxideterm_quick_commands::QuickCommandsCheckpoint,
    plugin_settings_checkpoint: &plugin_settings::PluginSettingsCheckpoint,
    settings_checkpoint: &oxideterm_settings::SettingsStoreCheckpoint,
    forwards_attempted: bool,
    quick_commands_attempted: bool,
    settings_applied: bool,
    plugin_settings_attempted: bool,
) -> Vec<String> {
    let mut errors = Vec::new();

    if plugin_settings_attempted
        && let Err(error) =
            plugin_settings::restore_plugin_settings(settings_path, plugin_settings_checkpoint)
    {
        errors.push(format!("plugin settings restore failed: {error}"));
    }
    if settings_applied && let Err(error) = settings_store.restore_checkpoint(settings_checkpoint) {
        errors.push(format!("app settings restore failed: {error}"));
    }
    if quick_commands_attempted
        && let Err(error) =
            oxideterm_quick_commands::restore_checkpoint(settings_path, quick_commands_checkpoint)
    {
        errors.push(format!("Quick Commands restore failed: {error}"));
    }
    if forwards_attempted
        && let Some(checkpoint) = forwards_checkpoint
        && let Err(error) = forwarding_registry.restore_saved_forwards(checkpoint)
    {
        errors.push(format!("saved forwards restore failed: {error}"));
    }
    if let Err(error) = connection_store.restore_checkpoint(connection_checkpoint) {
        errors.push(format!("connection store restore failed: {error}"));
    }

    errors
}

fn cloud_sync_transaction_error(
    error: anyhow::Error,
    rollback_errors: Vec<String>,
) -> anyhow::Error {
    if rollback_errors.is_empty() {
        error.context("cloud sync apply failed; all modified stores were restored")
    } else {
        anyhow::anyhow!(
            "cloud sync apply failed: {error:#}; rollback also failed: {}",
            rollback_errors.join("; ")
        )
    }
}

fn preflight_structured_snapshots(
    settings_store: &SettingsStore,
    forwards_snapshot: Option<&SavedForwardsSyncSnapshot>,
    quick_commands_snapshot_json: Option<&str>,
    serial_profiles_snapshot: Option<&SerialProfilesSyncSnapshot>,
    container_profiles_snapshot: Option<&ContainerProfilesSyncSnapshot>,
    ble_profiles_snapshot: Option<&BleProfilesSyncSnapshot>,
    telnet_profiles_snapshot: Option<&TelnetProfilesSyncSnapshot>,
    mosh_profiles_snapshot: Option<&MoshProfilesSyncSnapshot>,
    et_profiles_snapshot: Option<&EtProfilesSyncSnapshot>,
    standalone_sftp_profiles_snapshot: Option<&StandaloneSftpProfilesSyncSnapshot>,
    remote_desktop_profiles_snapshot: Option<&RemoteDesktopProfilesSyncSnapshot>,
    app_settings_snapshots: &BTreeMap<String, String>,
    plugin_settings_snapshot: &[EncryptedPluginSetting],
) -> Result<Option<PersistedSettings>> {
    if let Some(snapshot) = forwards_snapshot {
        validate_forwards_snapshot(snapshot)?;
    }
    if let Some(snapshot_json) = quick_commands_snapshot_json {
        oxideterm_quick_commands::decode_snapshot_json(snapshot_json)
            .map_err(anyhow::Error::msg)
            .context("failed to decode quick commands snapshot")?;
    }
    for profile in serial_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }
    for profile in container_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }
    for profile in ble_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }
    for profile in telnet_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }
    for profile in mosh_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }
    for profile in et_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }
    for profile in standalone_sftp_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }
    for profile in standalone_sftp_profiles_snapshot
        .and_then(|s| s.ftp.as_ref())
        .into_iter()
        .flat_map(|s| &s.records)
    {
        profile.validate()?;
    }
    for profile in remote_desktop_profiles_snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.records)
    {
        profile.validate()?;
    }

    let mut staged_settings = settings_store.settings().clone();
    for (section_id, snapshot_json) in app_settings_snapshots {
        let selected = HashSet::from([section_id.clone()]);
        staged_settings = oxideterm_settings::merge_oxide_settings_snapshot(
            &staged_settings,
            snapshot_json,
            Some(&selected),
        )?;
    }

    if !plugin_settings_snapshot.is_empty() {
        // Reading the current plugin file before any mutation prevents a late
        // parse failure from following successful connection/profile writes.
        plugin_settings::load_plugin_settings(settings_store.path()).map_err(anyhow::Error::msg)?;
    }

    Ok((!app_settings_snapshots.is_empty()).then_some(staged_settings))
}

fn validate_forwards_snapshot(snapshot: &SavedForwardsSyncSnapshot) -> Result<()> {
    for record in &snapshot.records {
        DateTime::parse_from_rfc3339(&record.updated_at)
            .with_context(|| format!("invalid saved forward updated_at '{}'", record.updated_at))?;
        if record.deleted {
            continue;
        }
        let Some(payload) = record.payload.as_ref() else {
            continue;
        };
        DateTime::parse_from_rfc3339(&payload.created_at).with_context(|| {
            format!("invalid saved forward created_at '{}'", payload.created_at)
        })?;
        ForwardType::try_from_tauri_str(&payload.forward_type).map_err(anyhow::Error::msg)?;
    }
    Ok(())
}

fn build_app_settings_section_revision_map(
    settings_store: &SettingsStore,
    scope: &SyncScope,
) -> Result<BTreeMap<String, String>> {
    let mut revisions = BTreeMap::new();
    for section_id in OXIDE_APP_SETTINGS_SECTION_IDS {
        let section_id = (*section_id).to_string();
        let selected = HashSet::from([section_id.clone()]);
        let snapshot = export_oxide_settings_snapshot_json(
            settings_store.settings(),
            Some(&selected),
            scope.include_local_terminal_env_vars,
        )
        .with_context(|| format!("failed to export app settings section {section_id}"))?;
        revisions.insert(section_id, app_settings_snapshot_revision(&snapshot)?);
    }
    Ok(revisions)
}

fn app_settings_snapshot_revision(snapshot: &str) -> Result<String> {
    let mut value: Value = serde_json::from_str(snapshot)
        .context("failed to parse app settings snapshot for revision")?;
    if let Some(envelope) = value.as_object_mut() {
        // Export time describes the artifact, not the settings content, so it must not make a clean section dirty.
        envelope.remove("exportedAt");
    }
    tauri_simple_stable_hash(&value)
}

fn build_syncable_settings_payload(settings_store: &SettingsStore) -> Value {
    let settings = settings_store.settings();
    json!({
        "appearance": {
            "language": settings.general.language,
            "uiDensity": settings.appearance.ui_density,
        },
        "terminal": {
            "fontSize": settings.terminal.font_size,
            "theme": settings.terminal.theme,
        },
        "reconnect": {
            "autoReconnect": settings.reconnect.enabled,
        },
    })
}

fn build_sensitive_credentials_revision_payload(
    connections_snapshot: &SavedConnectionsSyncSnapshot,
    ai_providers: &[Value],
    managed_keys: &[Value],
) -> Result<Value> {
    let provider_ids = ai_providers
        .iter()
        .filter_map(|provider| provider.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .collect::<Vec<_>>();
    Ok(json!({
        "connectionsRevision": connections_snapshot.revision,
        "aiProviderIds": provider_ids,
        "managedKeys": managed_keys,
    }))
}

fn referenced_managed_key_revision_payload(
    connection_store: &ConnectionStore,
    connections_snapshot: &SavedConnectionsSyncSnapshot,
) -> Vec<Value> {
    let referenced_ids = connections_snapshot
        .records
        .iter()
        .filter_map(|record| record.payload.as_ref())
        .flat_map(|payload| {
            std::iter::once(payload.managed_key_id.as_ref()).chain(
                payload
                    .proxy_chain
                    .iter()
                    .map(|hop| hop.managed_key_id.as_ref()),
            )
        })
        .flatten()
        .cloned()
        .collect::<HashSet<_>>();
    let mut managed_keys = connection_store
        .managed_ssh_keys()
        .into_iter()
        .filter(|key| referenced_ids.contains(&key.id))
        .collect::<Vec<_>>();
    managed_keys.sort_by(|left, right| left.id.cmp(&right.id));
    managed_keys
        .into_iter()
        .map(managed_key_revision_payload)
        .collect()
}

fn managed_key_revision_payload(key: ManagedSshKeyInfo) -> Value {
    json!({
        "id": key.id,
        "name": key.name,
        "fingerprint": key.fingerprint,
        "publicKey": key.public_key,
        "requiresPassphrase": key.requires_passphrase,
        "origin": key.origin,
        "updatedAt": key.updated_at,
    })
}

fn tauri_simple_stable_hash<T: Serialize>(value: &T) -> Result<String> {
    let text = serde_json::to_string(value).context("failed to serialize stable hash value")?;
    Ok(tauri_fnv1a_stable_hash_text(&text))
}

fn tauri_fnv1a_stable_hash_text(text: &str) -> String {
    let mut hash = 2166136261u32;
    for code_unit in text.encode_utf16() {
        hash ^= u32::from(code_unit);
        hash = hash.wrapping_mul(16777619);
    }
    format!("fnv1a-{hash:x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use oxideterm_connections::{
        SaveConnectionRequest, SavedAuth, SavedUpstreamProxyPolicy, SerialProfile,
    };

    struct TestAuditKeys;

    impl oxideterm_audit::AuditKeyProvider for TestAuditKeys {
        fn load(
            &self,
            _: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(zeroize::Zeroizing::new(vec![7; 32]))
        }

        fn create(
            &self,
            id: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    fn temp_path(name: &str, file_name: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join(format!(
                "oxideterm-cloud-sync-{name}-{}",
                uuid::Uuid::new_v4()
            ))
            .join(file_name)
    }

    fn set_failure_after(stage: StructuredApplyStage) {
        FAIL_STRUCTURED_APPLY_AFTER.with(|failure| failure.set(Some(stage)));
    }

    #[test]
    fn app_settings_revision_ignores_export_timestamp() {
        let first = r#"{"format":"oxideterm-settings","exportedAt":100,"sectionIds":["general"],"settings":{"general":{"language":"zh-CN"}}}"#;
        let second = r#"{"format":"oxideterm-settings","exportedAt":200,"sectionIds":["general"],"settings":{"general":{"language":"zh-CN"}}}"#;
        let changed = r#"{"format":"oxideterm-settings","exportedAt":200,"sectionIds":["general"],"settings":{"general":{"language":"en"}}}"#;

        assert_eq!(
            app_settings_snapshot_revision(first).unwrap(),
            app_settings_snapshot_revision(second).unwrap()
        );
        assert_ne!(
            app_settings_snapshot_revision(second).unwrap(),
            app_settings_snapshot_revision(changed).unwrap()
        );
    }

    #[test]
    fn application_theme_changes_only_the_appearance_sync_revision() {
        let path = temp_path("theme-revision", "settings.json");
        let mut settings = SettingsStore::load_from_path(&path).unwrap();
        let scope = SyncScope::default();
        let before = build_app_settings_section_revision_map(&settings, &scope).unwrap();
        settings.settings_mut().appearance.theme = "github-dark".into();
        let after = build_app_settings_section_revision_map(&settings, &scope).unwrap();
        assert_ne!(before["appearance"], after["appearance"]);
        assert_eq!(before["terminalAppearance"], after["terminalAppearance"]);
        if path.parent().unwrap().exists() {
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn failed_credential_stage_rolls_back_profile_metadata() {
        use oxideterm_connections::{
            CLEARED_PROFILE_CREDENTIAL_KIND, CredentialOwner, CredentialSlot,
            CredentialSyncSelection, CredentialTarget, RemoteDesktopProfile,
        };
        let directory = std::env::temp_dir().join(format!(
            "cloud-credential-rollback-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let mut store = ConnectionStore::load(directory.join("connections.json")).unwrap();
        store.save().unwrap();
        let original = std::fs::read(store.path()).unwrap();
        let mut settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
        let profile = RemoteDesktopProfile::new(
            "screen",
            serde_json::from_str("\"vnc\"").unwrap(),
            "screen.test",
            5900,
        );
        let incoming = RemoteDesktopProfilesSyncSnapshot {
            revision: "remote".into(),
            exported_at: "2026-09-07T00:00:00Z".into(),
            records: vec![profile.clone()],
            tombstones: Vec::new(),
        };
        // A valid clear on an empty slot exercises the transaction without accessing OS secrets.
        let identity_value = (
            &profile.protocol,
            &profile.host,
            profile.port,
            &profile.username,
            &profile.domain,
        );
        use sha2::Digest;
        let identity = format!(
            "{:x}",
            sha2::Sha256::digest(serde_json::to_vec(&identity_value).unwrap())
        );
        let target = CredentialTarget {
            owner: CredentialOwner::RemoteDesktop(profile.id.clone()),
            slot: CredentialSlot::Primary,
            identity,
        };
        let mut credentials = crate::credentials::ProfileCredentialImport {
            secrets: vec![oxideterm_connections::oxide_file::EncryptedPortableSecret {
                kind: CLEARED_PROFILE_CREDENTIAL_KIND.into(),
                id: serde_json::to_string(&target).unwrap(),
                secret: zeroize::Zeroizing::new(String::new()),
            }],
            selection: CredentialSyncSelection {
                remote_desktop_ids: std::collections::BTreeSet::from([profile.id]),
                ..Default::default()
            },
            summary: Default::default(),
        };
        set_failure_after(StructuredApplyStage::Credentials);
        let result = apply_structured_snapshots_with_credentials(
            &mut store,
            &ForwardingRegistry::new(),
            &mut settings,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(incoming),
            BTreeMap::new(),
            Vec::new(),
            SavedConnectionsConflictStrategy::Merge,
            Some(&mut credentials),
        );
        assert!(result.is_err());
        assert_eq!(credentials.summary.cleared, 1);
        assert!(store.remote_desktop_profiles().is_empty());
        assert_eq!(std::fs::read(store.path()).unwrap(), original);
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn empty_apply_arguments(
        connection_store: &mut ConnectionStore,
        forwarding_registry: &ForwardingRegistry,
        settings_store: &mut SettingsStore,
        serial_profiles_snapshot: Option<SerialProfilesSyncSnapshot>,
        app_settings_snapshots: BTreeMap<String, String>,
        plugin_settings_snapshot: Vec<EncryptedPluginSetting>,
        quick_commands_snapshot_json: Option<String>,
    ) -> Result<CloudSyncApplyOutcome> {
        apply_structured_snapshots(
            connection_store,
            forwarding_registry,
            settings_store,
            None,
            None,
            quick_commands_snapshot_json,
            serial_profiles_snapshot,
            None,
            None,
            None,
            None,
            None,
            None,
            app_settings_snapshots,
            plugin_settings_snapshot,
            SavedConnectionsConflictStrategy::Replace,
        )
    }

    #[test]
    fn invalid_late_resource_does_not_commit_connections() {
        let source_path = std::env::temp_dir().join(format!(
            "oxideterm-cloud-sync-source-{}.json",
            uuid::Uuid::new_v4()
        ));
        let mut source = ConnectionStore::load(source_path).unwrap();
        source
            .upsert(SaveConnectionRequest {
                pre_connect_command: None,
                totp_credential_id: None,
                id: Some("conn-1".to_string()),
                name: "Production".to_string(),
                group: None,
                notes: None,
                host: "example.test".to_string(),
                port: 22,
                username: "ops".to_string(),
                auth: SavedAuth::Agent,
                proxy_chain: Vec::new(),
                upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
                proxy_command: None,
                color: None,
                icon_background_color: None,
                icon: None,
                tags: Vec::new(),
                connect_timeout_seconds: oxideterm_connections::DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
                keep_alive_interval_seconds:
                    oxideterm_connections::DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS,
                keep_alive_count_max: oxideterm_connections::DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX,
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
                dedicated_new_terminal_connection: false,
                open_sftp_on_connect: false,
                ssh_channel_strategy: oxideterm_connections::SshChannelStrategy::default(),
                x11_forwarding: Default::default(),
                post_connect_command: None,
                default_project_directory: None,
                disable_remote_env_detection: false,
                terminal: Default::default(),
            })
            .unwrap();
        let connections_snapshot = source.export_saved_connections_snapshot().unwrap();

        let target_path = std::env::temp_dir().join(format!(
            "oxideterm-cloud-sync-target-{}.json",
            uuid::Uuid::new_v4()
        ));
        let mut target = ConnectionStore::load(&target_path).unwrap();
        let forwarding_registry = ForwardingRegistry::new();
        let settings_path = std::env::temp_dir().join(format!(
            "oxideterm-cloud-sync-settings-{}.json",
            uuid::Uuid::new_v4()
        ));
        let mut settings_store =
            SettingsStore::from_read_only(settings_path, PersistedSettings::default());

        let result = apply_structured_snapshots(
            &mut target,
            &forwarding_registry,
            &mut settings_store,
            Some(connections_snapshot),
            None,
            Some("{".to_string()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            BTreeMap::new(),
            Vec::new(),
            SavedConnectionsConflictStrategy::Replace,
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

    #[tokio::test]
    async fn profile_stage_failure_restores_missing_connection_store() {
        let audit_dir = std::env::temp_dir().join(format!("cloud-audit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&audit_dir).unwrap();
        oxideterm_audit::AuditStore::open(&audit_dir.join("audit.db"), &TestAuditKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service = oxideterm_audit::AuditService::with_key_provider(
            audit_dir.join("audit.db"),
            TestAuditKeys,
        )
        .unwrap();
        let context =
            oxideterm_audit::AuditContext::new(service.client(), oxideterm_audit::AuditSource::Cli);
        let target_path = temp_path("profile-rollback", "connections.json");
        let mut target = ConnectionStore::load(&target_path).unwrap();
        let forwarding_registry = ForwardingRegistry::new();
        let settings_path = temp_path("profile-rollback", "settings.json");
        let mut settings_store = SettingsStore::load_from_path(&settings_path).unwrap();
        let profiles = SerialProfilesSyncSnapshot {
            revision: "profile-revision".to_string(),
            exported_at: chrono::Utc::now().to_rfc3339(),
            records: vec![SerialProfile::new("secret-for-test", "/dev/ttyUSB0")],
            tombstones: Vec::new(),
        };

        set_failure_after(StructuredApplyStage::Profiles);
        let error = oxideterm_audit::AuditContext::with_sync_request(Some(&context), || {
            empty_apply_arguments(
                &mut target,
                &forwarding_registry,
                &mut settings_store,
                Some(profiles),
                BTreeMap::new(),
                Vec::new(),
                None,
            )
        })
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("all modified stores were restored")
        );
        assert!(target.serial_profiles().is_empty());
        assert!(!target_path.exists());
        let page = service
            .client()
            .query(oxideterm_audit::AuditQuery {
                category: Some(oxideterm_audit::AuditCategory::Configuration),
                limit: 50,
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(
            page.records
                .iter()
                .any(|record| record
                    .details
                    .operation
                    .as_ref()
                    .is_some_and(|operation| operation.action == "cloud_sync_apply"
                        && operation.phase == Some(oxideterm_audit::AuditPhase::Result)
                        && operation.outcome == oxideterm_audit::AuditOutcome::Failed))
        );
        assert!(
            !page
                .records
                .iter()
                .any(|record| record
                    .details
                    .operation
                    .as_ref()
                    .is_some_and(
                        |operation| operation.action == "configuration_snapshot_apply"
                            && operation.outcome == oxideterm_audit::AuditOutcome::Succeeded
                    ))
        );
        assert!(
            !serde_json::to_string(&page.records)
                .unwrap()
                .contains("secret-for-test")
        );
        drop(service);
        std::fs::remove_dir_all(audit_dir).unwrap();
    }

    #[tokio::test]
    async fn settings_stage_failure_restores_settings_and_missing_quick_commands_file() {
        let audit_dir = std::env::temp_dir().join(format!("cloud-audit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&audit_dir).unwrap();
        oxideterm_audit::AuditStore::open(&audit_dir.join("audit.db"), &TestAuditKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service = oxideterm_audit::AuditService::with_key_provider(
            audit_dir.join("audit.db"),
            TestAuditKeys,
        )
        .unwrap();
        let context =
            oxideterm_audit::AuditContext::new(service.client(), oxideterm_audit::AuditSource::Cli);
        let target_path = temp_path("settings-rollback", "connections.json");
        let mut target = ConnectionStore::load(target_path).unwrap();
        let forwarding_registry = ForwardingRegistry::new();
        let settings_path = temp_path("settings-rollback", "settings.json");
        let mut settings_store = SettingsStore::load_from_path(&settings_path).unwrap();
        settings_store.save().unwrap();
        let previous_settings = settings_store.settings().clone();
        let mut incoming_settings = previous_settings.clone();
        incoming_settings.terminal.font_size += 3;
        let section_id = crate::APP_SECTION_TERMINAL_APPEARANCE.to_string();
        let selected = HashSet::from([section_id.clone()]);
        let app_snapshot =
            export_oxide_settings_snapshot_json(&incoming_settings, Some(&selected), false)
                .unwrap();
        let app_snapshots = BTreeMap::from([(section_id, app_snapshot)]);
        let quick_snapshot = serde_json::to_string(
            &oxideterm_quick_commands::load_snapshot(&settings_path).unwrap(),
        )
        .unwrap();
        let quick_commands_path = oxideterm_quick_commands::quick_commands_path(&settings_path);
        assert!(!quick_commands_path.exists());

        set_failure_after(StructuredApplyStage::Settings);
        oxideterm_audit::AuditContext::with_sync_request(Some(&context), || {
            empty_apply_arguments(
                &mut target,
                &forwarding_registry,
                &mut settings_store,
                None,
                app_snapshots,
                Vec::new(),
                Some(quick_snapshot),
            )
        })
        .unwrap_err();

        assert_eq!(settings_store.settings(), &previous_settings);
        assert!(!quick_commands_path.exists());
        assert_eq!(
            SettingsStore::load_from_path(&settings_path)
                .unwrap()
                .settings(),
            &previous_settings
        );
        let page = service
            .client()
            .query(oxideterm_audit::AuditQuery {
                category: Some(oxideterm_audit::AuditCategory::Configuration),
                limit: 50,
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(
            page.records
                .iter()
                .any(|record| record
                    .details
                    .operation
                    .as_ref()
                    .is_some_and(|operation| operation.action == "cloud_sync_apply"
                        && operation.phase == Some(oxideterm_audit::AuditPhase::Result)
                        && operation.outcome == oxideterm_audit::AuditOutcome::Failed))
        );
        assert!(!page.records.iter().any(|record| {
            record.details.operation.as_ref().is_some_and(|operation| {
                operation.action == "settings_save"
                    && operation.outcome == oxideterm_audit::AuditOutcome::Succeeded
            })
        }));
        drop(service);
        std::fs::remove_dir_all(audit_dir).unwrap();
    }

    #[test]
    fn plugin_stage_failure_restores_missing_plugin_settings_file() {
        let target_path = temp_path("plugin-rollback", "connections.json");
        let mut target = ConnectionStore::load(target_path).unwrap();
        let forwarding_registry = ForwardingRegistry::new();
        let settings_path = temp_path("plugin-rollback", "settings.json");
        let mut settings_store = SettingsStore::load_from_path(&settings_path).unwrap();
        let plugin_settings_path = plugin_settings::plugin_settings_path(&settings_path);
        assert!(!plugin_settings_path.exists());
        let incoming = vec![EncryptedPluginSetting {
            storage_key: "oxide-plugin-example-setting-token".to_string(),
            serialized_value: "encrypted-test-value".to_string(),
        }];

        set_failure_after(StructuredApplyStage::PluginSettings);
        empty_apply_arguments(
            &mut target,
            &forwarding_registry,
            &mut settings_store,
            None,
            BTreeMap::new(),
            incoming,
            None,
        )
        .unwrap_err();

        assert!(!plugin_settings_path.exists());
        assert!(
            plugin_settings::load_plugin_settings(&settings_path)
                .unwrap()
                .is_empty()
        );
        assert!(
            fs::read_dir(settings_path.parent().unwrap())
                .unwrap()
                .all(|entry| !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".tmp"))
        );
    }
}
