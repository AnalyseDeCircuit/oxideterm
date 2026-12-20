// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub(super) fn push_profile_deletion_fields<'a>(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    section: &'static str,
    tombstones: &[oxideterm_connections::DeletedConnectionTombstone],
    incoming: impl Iterator<Item = (&'a str, &'a str, chrono::DateTime<chrono::Utc>)>,
    local: impl Iterator<Item = (&'a str, &'a str, chrono::DateTime<chrono::Utc>)>,
) {
    let incoming = incoming
        .map(|(id, name, updated)| (id, (name, updated)))
        .collect::<BTreeMap<_, _>>();
    let local = local
        .map(|(id, name, updated)| (id, (name, updated)))
        .collect::<BTreeMap<_, _>>();
    for tombstone in tombstones {
        let id = tombstone.id.as_str();
        if incoming
            .get(id)
            .into_iter()
            .chain(local.get(id))
            .any(|(_, updated)| *updated > tombstone.deleted_at)
        {
            continue;
        }
        let name = local
            .get(id)
            .or_else(|| incoming.get(id))
            .map_or(id, |(name, _)| *name)
            .to_owned();
        items.retain(|item| item.section_label_key != section || item.item_key != id);
        items.push(field_diff_item_with_key(
            section,
            id.to_owned(),
            name,
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}

pub(super) fn push_preview_impact(
    items: &mut Vec<CloudSyncPreviewImpactItem>,
    label_key: &'static str,
    count: usize,
    selected: bool,
) {
    if count == 0 {
        return;
    }
    items.push(CloudSyncPreviewImpactItem {
        label_key,
        count,
        status: coverage_status_from_bool(selected),
    });
}

pub(super) fn push_upload_connection_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: Option<&SavedConnectionsSyncSnapshot>,
    local: &SavedConnectionsSyncSnapshot,
) {
    push_local_terminal_profile_diffs(items, local, remote, None, &ConflictStrategy::Replace);
    push_plugin_connection_diffs(items, local, remote, None, &ConflictStrategy::Replace);
    let remote_records = remote
        .into_iter()
        .flat_map(|snapshot| snapshot.records.iter())
        .map(|record| (record.id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    let mut seen_ids = BTreeSet::new();
    for record in &local.records {
        let Some(local_payload) = record.payload.as_ref().filter(|_| !record.deleted) else {
            continue;
        };
        seen_ids.insert(record.id.as_str());
        let remote_record = remote_records
            .get(record.id.as_str())
            .copied()
            .filter(|record| !record.deleted);
        let mut fields = remote_record
            .and_then(|record| record.payload.as_ref())
            .map(|remote_payload| connection_changed_fields(remote_payload, local_payload))
            .unwrap_or_else(|| connection_summary_fields(local_payload));
        let local_options = record.options.clone().unwrap_or_default();
        if let Some(remote_record) = remote_record {
            let remote_options = remote_record.options.clone().unwrap_or_default();
            fields.extend(connection_options_changed_fields(
                &remote_options,
                &local_options,
            ));
        } else {
            fields.extend(connection_options_summary_fields(&local_options));
        }
        let status = if remote_record.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_connections",
            record.id.clone(),
            local_payload.name.clone(),
            status,
            fields,
        );
    }
    for (id, remote_record) in remote_records {
        if seen_ids.contains(id) || remote_record.deleted {
            continue;
        }
        let item_name = remote_record
            .payload
            .as_ref()
            .map(|payload| payload.name.clone())
            .unwrap_or_else(|| remote_record.id.clone());
        items.push(field_diff_item_with_key(
            "plugin.cloud_sync.settings.sync_connections",
            remote_record.id.clone(),
            item_name,
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}

pub(super) fn push_connection_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: &SavedConnectionsSyncSnapshot,
    base: Option<&SavedConnectionsSyncSnapshot>,
    local: Option<&SavedConnectionsSyncSnapshot>,
    conflict_strategy: &ConflictStrategy,
) {
    push_local_terminal_profile_diffs(items, remote, local, base, conflict_strategy);
    push_plugin_connection_diffs(items, remote, local, base, conflict_strategy);
    let base_records = base
        .into_iter()
        .flat_map(|snapshot| snapshot.records.iter())
        .map(|record| (record.id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    let local_records = local
        .into_iter()
        .flat_map(|snapshot| snapshot.records.iter())
        .map(|record| (record.id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    for record in &remote.records {
        let local_record = local_records.get(record.id.as_str()).copied();
        let item_name = record
            .payload
            .as_ref()
            .map(|payload| payload.name.clone())
            .or_else(|| {
                local_record
                    .and_then(|record| record.payload.as_ref().map(|payload| payload.name.clone()))
            })
            .unwrap_or_else(|| record.id.clone());
        if record.deleted {
            if local_record.is_some() {
                items.push(field_diff_item_with_key(
                    "plugin.cloud_sync.settings.sync_connections",
                    record.id.clone(),
                    item_name,
                    CloudSyncFieldDiffStatus::Deleted,
                    Vec::new(),
                ));
            }
            continue;
        }
        let Some(remote_payload) = record.payload.as_ref() else {
            continue;
        };
        let local_payload = local_record.and_then(|record| record.payload.as_ref());
        let base_payload = base_records
            .get(record.id.as_str())
            .and_then(|record| record.payload.as_ref());
        let effective_remote = local_payload
            .and_then(|local_payload| {
                base_payload.and_then(|base_payload| {
                    merge_structured_model_fields(
                        base_payload,
                        local_payload,
                        remote_payload,
                        conflict_strategy,
                    )
                    .ok()
                    .flatten()
                })
            })
            .unwrap_or_else(|| remote_payload.clone());
        let mut fields = match (base_payload, local_payload) {
            (Some(base_payload), Some(local_payload)) => connection_merge_fields(
                base_payload,
                local_payload,
                remote_payload,
                &effective_remote,
                conflict_strategy,
            ),
            (_, Some(local_payload)) => connection_changed_fields(local_payload, &effective_remote),
            _ => connection_summary_fields(remote_payload),
        };
        let base_options = base_records
            .get(record.id.as_str())
            .and_then(|record| record.options.clone())
            .unwrap_or_default();
        let local_options = local_record
            .and_then(|record| record.options.clone())
            .unwrap_or_default();
        let remote_options = record.options.clone().unwrap_or_default();
        let effective_options = if base_payload.is_some() && local_payload.is_some() {
            merge_structured_model_fields(
                &base_options,
                &local_options,
                &remote_options,
                conflict_strategy,
            )
            .ok()
            .flatten()
            .unwrap_or_else(|| remote_options.clone())
        } else {
            remote_options.clone()
        };
        fields.extend(match (base_payload, local_payload) {
            (Some(_), Some(_)) => connection_options_merge_fields(
                &base_options,
                &local_options,
                &remote_options,
                &effective_options,
                conflict_strategy,
            ),
            (_, Some(_)) => connection_options_changed_fields(&local_options, &effective_options),
            _ => connection_options_summary_fields(&remote_options),
        });
        let status = if local_payload.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_connections",
            record.id.clone(),
            item_name,
            status,
            fields,
        );
    }
}

pub(super) fn push_upload_forward_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: Option<&SavedForwardsSyncSnapshot>,
    local: &SavedForwardsSyncSnapshot,
) {
    let remote_records = remote
        .into_iter()
        .flat_map(|snapshot| snapshot.records.iter())
        .map(|record| (record.id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    let mut seen_ids = BTreeSet::new();
    for record in &local.records {
        let Some(local_payload) = record.payload.as_ref().filter(|_| !record.deleted) else {
            continue;
        };
        seen_ids.insert(record.id.as_str());
        let remote_payload = remote_records
            .get(record.id.as_str())
            .copied()
            .filter(|record| !record.deleted)
            .and_then(|record| record.payload.as_ref());
        let fields = remote_payload
            .map(|remote_payload| forward_changed_fields(remote_payload, local_payload))
            .unwrap_or_else(|| forward_summary_fields(local_payload));
        let status = if remote_payload.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_forwards",
            record.id.clone(),
            forward_item_name(local_payload),
            status,
            fields,
        );
    }
    for (id, remote_record) in remote_records {
        if seen_ids.contains(id) || remote_record.deleted {
            continue;
        }
        let item_name = remote_record
            .payload
            .as_ref()
            .map(forward_item_name)
            .unwrap_or_else(|| remote_record.id.clone());
        items.push(field_diff_item_with_key(
            "plugin.cloud_sync.settings.sync_forwards",
            remote_record.id.clone(),
            item_name,
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}

pub(super) fn push_forward_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: &SavedForwardsSyncSnapshot,
    base: Option<&SavedForwardsSyncSnapshot>,
    local: Option<&SavedForwardsSyncSnapshot>,
    conflict_strategy: &ConflictStrategy,
) {
    let base_records = base
        .into_iter()
        .flat_map(|snapshot| snapshot.records.iter())
        .map(|record| (record.id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    let local_records = local
        .into_iter()
        .flat_map(|snapshot| snapshot.records.iter())
        .map(|record| (record.id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    for record in &remote.records {
        let local_record = local_records.get(record.id.as_str()).copied();
        let item_name = record
            .payload
            .as_ref()
            .map(forward_item_name)
            .or_else(|| {
                local_record.and_then(|record| record.payload.as_ref().map(forward_item_name))
            })
            .unwrap_or_else(|| record.id.clone());
        if record.deleted {
            if local_record.is_some() {
                items.push(field_diff_item_with_key(
                    "plugin.cloud_sync.settings.sync_forwards",
                    record.id.clone(),
                    item_name,
                    CloudSyncFieldDiffStatus::Deleted,
                    Vec::new(),
                ));
            }
            continue;
        }
        let Some(remote_payload) = record.payload.as_ref() else {
            continue;
        };
        let local_payload = local_record.and_then(|record| record.payload.as_ref());
        let base_payload = base_records
            .get(record.id.as_str())
            .and_then(|record| record.payload.as_ref());
        let effective_remote = local_payload
            .and_then(|local_payload| {
                base_payload.and_then(|base_payload| {
                    merge_structured_model_fields(
                        base_payload,
                        local_payload,
                        remote_payload,
                        conflict_strategy,
                    )
                    .ok()
                    .flatten()
                })
            })
            .unwrap_or_else(|| remote_payload.clone());
        let fields = match (base_payload, local_payload) {
            (Some(base_payload), Some(local_payload)) => forward_merge_fields(
                base_payload,
                local_payload,
                remote_payload,
                &effective_remote,
                conflict_strategy,
            ),
            (_, Some(local_payload)) => forward_changed_fields(local_payload, &effective_remote),
            _ => forward_summary_fields(remote_payload),
        };
        let status = if local_payload.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_forwards",
            record.id.clone(),
            item_name,
            status,
            fields,
        );
    }
}

pub(super) fn push_upload_quick_command_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: Option<&QuickCommandsSnapshot>,
    local: &QuickCommandsSnapshot,
) {
    let remote_commands = remote
        .into_iter()
        .flat_map(|snapshot| snapshot.commands.iter())
        .map(|command| (command.id.as_str(), command))
        .collect::<BTreeMap<_, _>>();
    let mut seen_ids = BTreeSet::new();
    for local_command in &local.commands {
        seen_ids.insert(local_command.id.as_str());
        let remote_command = remote_commands.get(local_command.id.as_str()).copied();
        let fields = remote_command
            .map(|remote_command| quick_command_changed_fields(remote_command, local_command))
            .unwrap_or_else(|| quick_command_summary_fields(local_command));
        let status = if remote_command.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_quick_commands",
            local_command.id.clone(),
            local_command.name.clone(),
            status,
            fields,
        );
    }
    for (id, remote_command) in remote_commands {
        if seen_ids.contains(id) {
            continue;
        }
        items.push(field_diff_item_with_key(
            "plugin.cloud_sync.settings.sync_quick_commands",
            remote_command.id.clone(),
            remote_command.name.clone(),
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}

pub(super) fn push_quick_command_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: &QuickCommandsSnapshot,
    base: Option<&QuickCommandsSnapshot>,
    local: Option<&QuickCommandsSnapshot>,
    conflict_strategy: &ConflictStrategy,
) {
    let base_commands = base
        .into_iter()
        .flat_map(|snapshot| snapshot.commands.iter())
        .map(|command| (command.id.as_str(), command))
        .collect::<BTreeMap<_, _>>();
    let local_commands = local
        .into_iter()
        .flat_map(|snapshot| snapshot.commands.iter())
        .map(|command| (command.id.as_str(), command))
        .collect::<BTreeMap<_, _>>();
    for remote_command in &remote.commands {
        let local_command = local_commands.get(remote_command.id.as_str()).copied();
        let base_command = base_commands.get(remote_command.id.as_str()).copied();
        let effective_remote = local_command
            .and_then(|local_command| {
                base_command.and_then(|base_command| {
                    merge_structured_model_fields(
                        base_command,
                        local_command,
                        remote_command,
                        conflict_strategy,
                    )
                    .ok()
                    .flatten()
                })
            })
            .unwrap_or_else(|| remote_command.clone());
        let fields = match (base_command, local_command) {
            (Some(base_command), Some(local_command)) => quick_command_merge_fields(
                base_command,
                local_command,
                remote_command,
                &effective_remote,
                conflict_strategy,
            ),
            (_, Some(local_command)) => {
                quick_command_changed_fields(local_command, &effective_remote)
            }
            _ => quick_command_summary_fields(remote_command),
        };
        let status = if local_command.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_quick_commands",
            remote_command.id.clone(),
            remote_command.name.clone(),
            status,
            fields,
        );
    }
}

/// Per-family hooks that keep the push loops below generic: the settings key
/// names the sync scope and the field functions describe how a family's
/// records render into preview diffs.
trait ProfileFieldDiffRecord: Clone + serde::Serialize + serde::de::DeserializeOwned {
    const SETTINGS_KEY: &'static str;
    fn diff_record_id(&self) -> &str;
    fn diff_record_name(&self) -> &str;
    fn diff_merge_fields(
        base: &Self,
        local: &Self,
        remote: &Self,
        effective_remote: &Self,
        conflict_strategy: &ConflictStrategy,
    ) -> Vec<CloudSyncFieldDiffField>;
    fn diff_changed_fields(remote: &Self, local: &Self) -> Vec<CloudSyncFieldDiffField>;
    fn diff_summary_fields(profile: &Self) -> Vec<CloudSyncFieldDiffField>;
}

impl ProfileFieldDiffRecord for BleProfile {
    const SETTINGS_KEY: &'static str = "plugin.cloud_sync.settings.sync_ble_profiles";
    fn diff_record_id(&self) -> &str {
        &self.id
    }
    fn diff_record_name(&self) -> &str {
        &self.name
    }
    fn diff_merge_fields(
        base: &Self,
        local: &Self,
        remote: &Self,
        effective_remote: &Self,
        conflict_strategy: &ConflictStrategy,
    ) -> Vec<CloudSyncFieldDiffField> {
        ble_profile_merge_fields(base, local, remote, effective_remote, conflict_strategy)
    }
    fn diff_changed_fields(remote: &Self, local: &Self) -> Vec<CloudSyncFieldDiffField> {
        ble_profile_changed_fields(remote, local)
    }
    fn diff_summary_fields(profile: &Self) -> Vec<CloudSyncFieldDiffField> {
        ble_profile_summary_fields(profile)
    }
}

impl ProfileFieldDiffRecord for SerialProfile {
    const SETTINGS_KEY: &'static str = "plugin.cloud_sync.settings.sync_serial_profiles";
    fn diff_record_id(&self) -> &str {
        &self.id
    }
    fn diff_record_name(&self) -> &str {
        &self.name
    }
    fn diff_merge_fields(
        base: &Self,
        local: &Self,
        remote: &Self,
        effective_remote: &Self,
        conflict_strategy: &ConflictStrategy,
    ) -> Vec<CloudSyncFieldDiffField> {
        serial_profile_merge_fields(base, local, remote, effective_remote, conflict_strategy)
    }
    fn diff_changed_fields(remote: &Self, local: &Self) -> Vec<CloudSyncFieldDiffField> {
        serial_profile_changed_fields(remote, local)
    }
    fn diff_summary_fields(profile: &Self) -> Vec<CloudSyncFieldDiffField> {
        serial_profile_summary_fields(profile)
    }
}

impl ProfileFieldDiffRecord for ContainerProfile {
    const SETTINGS_KEY: &'static str = "plugin.cloud_sync.settings.sync_container_profiles";
    fn diff_record_id(&self) -> &str {
        &self.id
    }
    fn diff_record_name(&self) -> &str {
        &self.name
    }
    fn diff_merge_fields(
        base: &Self,
        local: &Self,
        remote: &Self,
        effective_remote: &Self,
        conflict_strategy: &ConflictStrategy,
    ) -> Vec<CloudSyncFieldDiffField> {
        container_profile_merge_fields(base, local, remote, effective_remote, conflict_strategy)
    }
    fn diff_changed_fields(remote: &Self, local: &Self) -> Vec<CloudSyncFieldDiffField> {
        container_profile_changed_fields(remote, local)
    }
    fn diff_summary_fields(profile: &Self) -> Vec<CloudSyncFieldDiffField> {
        container_profile_summary_fields(profile)
    }
}

impl ProfileFieldDiffRecord for RemoteDesktopProfile {
    const SETTINGS_KEY: &'static str = "plugin.cloud_sync.settings.sync_remote_desktop_profiles";
    fn diff_record_id(&self) -> &str {
        &self.id
    }
    fn diff_record_name(&self) -> &str {
        &self.name
    }
    fn diff_merge_fields(
        base: &Self,
        local: &Self,
        remote: &Self,
        effective_remote: &Self,
        conflict_strategy: &ConflictStrategy,
    ) -> Vec<CloudSyncFieldDiffField> {
        remote_desktop_profile_merge_fields(
            base,
            local,
            remote,
            effective_remote,
            conflict_strategy,
        )
    }
    fn diff_changed_fields(remote: &Self, local: &Self) -> Vec<CloudSyncFieldDiffField> {
        remote_desktop_profile_changed_fields(remote, local)
    }
    fn diff_summary_fields(profile: &Self) -> Vec<CloudSyncFieldDiffField> {
        remote_desktop_profile_summary_fields(profile)
    }
}

fn push_upload_profile_field_diffs<P: ProfileFieldDiffRecord>(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote_records: &[P],
    local_records: &[P],
) {
    let remote_profiles = remote_records
        .iter()
        .map(|profile| (profile.diff_record_id(), profile))
        .collect::<BTreeMap<_, _>>();
    let mut seen_ids = BTreeSet::new();
    for local_profile in local_records {
        seen_ids.insert(local_profile.diff_record_id());
        let remote_profile = remote_profiles.get(local_profile.diff_record_id()).copied();
        let fields = remote_profile
            .map(|remote_profile| P::diff_changed_fields(remote_profile, local_profile))
            .unwrap_or_else(|| P::diff_summary_fields(local_profile));
        let status = if remote_profile.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            P::SETTINGS_KEY,
            local_profile.diff_record_id().to_owned(),
            local_profile.diff_record_name().to_owned(),
            status,
            fields,
        );
    }
    for (id, remote_profile) in remote_profiles {
        if seen_ids.contains(id) {
            continue;
        }
        items.push(field_diff_item_with_key(
            P::SETTINGS_KEY,
            remote_profile.diff_record_id().to_owned(),
            remote_profile.diff_record_name().to_owned(),
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}

fn push_profile_field_diffs<P: ProfileFieldDiffRecord>(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote_records: &[P],
    base: Option<&[P]>,
    local: Option<&[P]>,
    conflict_strategy: &ConflictStrategy,
) {
    let base_profiles = base
        .into_iter()
        .flat_map(|records| records.iter())
        .map(|profile| (profile.diff_record_id(), profile))
        .collect::<BTreeMap<_, _>>();
    let local_profiles = local
        .into_iter()
        .flat_map(|records| records.iter())
        .map(|profile| (profile.diff_record_id(), profile))
        .collect::<BTreeMap<_, _>>();
    for remote_profile in remote_records {
        let local_profile = local_profiles.get(remote_profile.diff_record_id()).copied();
        let base_profile = base_profiles.get(remote_profile.diff_record_id()).copied();
        let effective_remote = local_profile
            .and_then(|local_profile| {
                base_profile.and_then(|base_profile| {
                    merge_structured_model_fields(
                        base_profile,
                        local_profile,
                        remote_profile,
                        conflict_strategy,
                    )
                    .ok()
                    .flatten()
                })
            })
            .unwrap_or_else(|| remote_profile.clone());
        let fields = match (base_profile, local_profile) {
            (Some(base_profile), Some(local_profile)) => P::diff_merge_fields(
                base_profile,
                local_profile,
                remote_profile,
                &effective_remote,
                conflict_strategy,
            ),
            (_, Some(local_profile)) => P::diff_changed_fields(local_profile, &effective_remote),
            _ => P::diff_summary_fields(remote_profile),
        };
        let status = if local_profile.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            P::SETTINGS_KEY,
            remote_profile.diff_record_id().to_owned(),
            remote_profile.diff_record_name().to_owned(),
            status,
            fields,
        );
    }
}

pub(super) fn push_upload_ble_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: Option<&BleProfilesSyncSnapshot>,
    local: &BleProfilesSyncSnapshot,
) {
    push_upload_profile_field_diffs(
        items,
        remote
            .map(|snapshot| snapshot.records.as_slice())
            .unwrap_or(&[]),
        &local.records,
    );
}

pub(super) fn push_ble_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: &BleProfilesSyncSnapshot,
    base: Option<&BleProfilesSyncSnapshot>,
    local: Option<&BleProfilesSyncSnapshot>,
    conflict_strategy: &ConflictStrategy,
) {
    push_profile_field_diffs(
        items,
        &remote.records,
        base.map(|snapshot| snapshot.records.as_slice()),
        local.map(|snapshot| snapshot.records.as_slice()),
        conflict_strategy,
    );
}

pub(super) fn push_upload_serial_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: Option<&SerialProfilesSyncSnapshot>,
    local: &SerialProfilesSyncSnapshot,
) {
    push_upload_profile_field_diffs(
        items,
        remote
            .map(|snapshot| snapshot.records.as_slice())
            .unwrap_or(&[]),
        &local.records,
    );
}

pub(super) fn push_upload_container_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: Option<&ContainerProfilesSyncSnapshot>,
    local: &ContainerProfilesSyncSnapshot,
) {
    push_upload_profile_field_diffs(
        items,
        remote
            .map(|snapshot| snapshot.records.as_slice())
            .unwrap_or(&[]),
        &local.records,
    );
}

pub(super) fn push_container_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: &ContainerProfilesSyncSnapshot,
    base: Option<&ContainerProfilesSyncSnapshot>,
    local: Option<&ContainerProfilesSyncSnapshot>,
    conflict_strategy: &ConflictStrategy,
) {
    push_profile_field_diffs(
        items,
        &remote.records,
        base.map(|snapshot| snapshot.records.as_slice()),
        local.map(|snapshot| snapshot.records.as_slice()),
        conflict_strategy,
    );
}

pub(super) fn push_serial_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: &SerialProfilesSyncSnapshot,
    base: Option<&SerialProfilesSyncSnapshot>,
    local: Option<&SerialProfilesSyncSnapshot>,
    conflict_strategy: &ConflictStrategy,
) {
    push_profile_field_diffs(
        items,
        &remote.records,
        base.map(|snapshot| snapshot.records.as_slice()),
        local.map(|snapshot| snapshot.records.as_slice()),
        conflict_strategy,
    );
}

pub(super) fn push_upload_remote_desktop_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: Option<&RemoteDesktopProfilesSyncSnapshot>,
    local: &RemoteDesktopProfilesSyncSnapshot,
) {
    push_upload_profile_field_diffs(
        items,
        remote
            .map(|snapshot| snapshot.records.as_slice())
            .unwrap_or(&[]),
        &local.records,
    );
}

pub(super) fn push_remote_desktop_profile_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote: &RemoteDesktopProfilesSyncSnapshot,
    base: Option<&RemoteDesktopProfilesSyncSnapshot>,
    local: Option<&RemoteDesktopProfilesSyncSnapshot>,
    conflict_strategy: &ConflictStrategy,
) {
    push_profile_field_diffs(
        items,
        &remote.records,
        base.map(|snapshot| snapshot.records.as_slice()),
        local.map(|snapshot| snapshot.records.as_slice()),
        conflict_strategy,
    );
}

pub(super) fn push_upload_app_settings_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    remote_preview: &StructuredPreview,
    local: &CloudSyncLocalFieldDiffSnapshot,
    scope: &SyncScope,
) {
    let local_sections = local
        .app_settings_sections
        .iter()
        .filter(|section| scope.app_settings_sections.contains(&section.id))
        .map(|section| (section.id.as_str(), section))
        .collect::<BTreeMap<_, _>>();
    let mut seen_ids = BTreeSet::new();
    for (section_id, local_section) in &local_sections {
        seen_ids.insert(*section_id);
        let remote_section = remote_preview.app_settings_sections.get(*section_id);
        let fields = remote_section
            .map(|remote_section| {
                app_settings_changed_fields(
                    &remote_section.field_values,
                    &local_section.field_values,
                )
            })
            .unwrap_or_else(|| app_settings_summary_fields(&local_section.field_values));
        let status = if remote_section.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_app_settings",
            (*section_id).to_string(),
            (*section_id).to_string(),
            status,
            fields,
        );
    }
    for (section_id, remote_section) in &remote_preview.app_settings_sections {
        if seen_ids.contains(section_id.as_str())
            || !scope.app_settings_sections.contains(section_id)
        {
            continue;
        }
        if remote_section.field_values.is_empty() {
            continue;
        }
        items.push(field_diff_item_with_key(
            "plugin.cloud_sync.settings.sync_app_settings",
            section_id.clone(),
            section_id.clone(),
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}

pub(super) fn push_app_settings_field_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    preview: &StructuredPreview,
    selection: &CloudSyncPreviewSelection,
    local: &CloudSyncLocalFieldDiffSnapshot,
) {
    let local_sections = local
        .app_settings_sections
        .iter()
        .map(|section| (section.id.as_str(), section))
        .collect::<BTreeMap<_, _>>();
    for (section_id, remote_section) in &preview.app_settings_sections {
        if !selection
            .selected_app_settings_sections
            .contains(section_id)
        {
            continue;
        }
        let local_section = local_sections.get(section_id.as_str()).copied();
        let fields = local_section
            .map(|local_section| {
                app_settings_changed_fields(
                    &local_section.field_values,
                    &remote_section.field_values,
                )
            })
            .unwrap_or_else(|| app_settings_summary_fields(&remote_section.field_values));
        let status = if local_section.is_some() {
            CloudSyncFieldDiffStatus::Modified
        } else {
            CloudSyncFieldDiffStatus::Added
        };
        push_non_empty_field_diff(
            items,
            "plugin.cloud_sync.settings.sync_app_settings",
            section_id.clone(),
            section_id.clone(),
            status,
            fields,
        );
    }
}

fn plugin_connection_fields(
    profile: &oxideterm_connections::PluginConnectionProfile,
) -> [(&'static str, Option<String>); 3] {
    [
        ("plugin.cloud_sync.diff_fields.name", Some(profile.name.clone())),
        ("plugin.cloud_sync.diff_fields.group", profile.group.clone()),
        ("plugin.cloud_sync.diff_fields.plugin_configuration", Some(serde_json::json!({"pluginId":profile.plugin_id,"typeId":profile.type_id,"config":profile.config}).to_string())),
    ]
}

fn push_plugin_connection_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    incoming: &SavedConnectionsSyncSnapshot,
    local: Option<&SavedConnectionsSyncSnapshot>,
    base: Option<&SavedConnectionsSyncSnapshot>,
    strategy: &ConflictStrategy,
) {
    const SECTION: &str = "plugin.cloud_sync.settings.sync_connections";
    for profile in &incoming.plugin_profiles {
        let previous =
            local.and_then(|snapshot| snapshot.plugin_profiles.iter().find(|p| p.id == profile.id));
        let baseline =
            base.and_then(|snapshot| snapshot.plugin_profiles.iter().find(|p| p.id == profile.id));
        let merged = match (baseline, previous) {
            (Some(base), Some(old)) => merge_structured_model_fields(base, old, profile, strategy)
                .ok()
                .flatten(),
            _ => None,
        };
        let mut fields = Vec::new();
        let old = previous.map(plugin_connection_fields);
        let base = baseline.map(plugin_connection_fields);
        let remote = plugin_connection_fields(profile);
        for (index, (label, value)) in plugin_connection_fields(merged.as_ref().unwrap_or(profile))
            .into_iter()
            .enumerate()
        {
            if let (Some(base), Some(old)) = (&base, &old) {
                push_merge_changed(
                    &mut fields,
                    label,
                    base[index].1.clone(),
                    old[index].1.clone(),
                    remote[index].1.clone(),
                    value,
                    strategy,
                );
            } else {
                push_changed(
                    &mut fields,
                    label,
                    old.as_ref().and_then(|old| old[index].1.clone()),
                    value,
                );
            }
        }
        push_non_empty_field_diff(
            items,
            SECTION,
            profile.id.clone(),
            profile.name.clone(),
            if previous.is_some() {
                CloudSyncFieldDiffStatus::Modified
            } else {
                CloudSyncFieldDiffStatus::Added
            },
            fields,
        );
    }
    for tombstone in &incoming.plugin_tombstones {
        let name = local
            .and_then(|snapshot| {
                snapshot
                    .plugin_profiles
                    .iter()
                    .find(|p| p.id == tombstone.id)
            })
            .map(|p| p.name.clone())
            .unwrap_or_else(|| tombstone.id.clone());
        items.push(field_diff_item_with_key(
            SECTION,
            tombstone.id.clone(),
            name,
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}

fn local_terminal_fields(
    profile: &oxideterm_connections::LocalTerminalProfile,
) -> [(&'static str, Option<String>); 7] {
    [
        (
            "plugin.cloud_sync.diff_fields.name",
            Some(profile.name.clone()),
        ),
        ("plugin.cloud_sync.diff_fields.group", profile.group.clone()),
        (
            "settings_view.local_terminal.select_shell",
            profile.shell_id.clone(),
        ),
        ("local_session.directory", profile.cwd.clone()),
        ("sessionManager.edit_properties.icon", profile.icon.clone()),
        (
            "sessionManager.edit_properties.color",
            profile.color.clone(),
        ),
        (
            "sessionManager.edit_properties.icon_background_color",
            profile.icon_background_color.clone(),
        ),
    ]
}

fn push_local_terminal_profile_diffs(
    items: &mut Vec<CloudSyncFieldDiffItem>,
    incoming: &SavedConnectionsSyncSnapshot,
    local: Option<&SavedConnectionsSyncSnapshot>,
    base: Option<&SavedConnectionsSyncSnapshot>,
    strategy: &ConflictStrategy,
) {
    const SECTION: &str = "plugin.cloud_sync.settings.sync_connections";
    for profile in &incoming.local_terminal_profiles {
        let previous = local.and_then(|s| {
            s.local_terminal_profiles
                .iter()
                .find(|p| p.id == profile.id)
        });
        let base_profile = base.and_then(|s| {
            s.local_terminal_profiles
                .iter()
                .find(|p| p.id == profile.id)
        });
        let effective = match (base_profile, previous) {
            (Some(base), Some(previous)) => {
                merge_structured_model_fields(base, previous, profile, strategy)
                    .ok()
                    .flatten()
            }
            _ => None,
        };
        let effective = effective.as_ref().unwrap_or(profile);
        let mut fields = Vec::new();
        let old_fields = previous.map(local_terminal_fields);
        let base_fields = base_profile.map(local_terminal_fields);
        let remote_fields = local_terminal_fields(profile);
        for (index, (label, value)) in local_terminal_fields(effective).into_iter().enumerate() {
            if let (Some(base), Some(old)) = (&base_fields, &old_fields) {
                push_merge_changed(
                    &mut fields,
                    label,
                    base[index].1.clone(),
                    old[index].1.clone(),
                    remote_fields[index].1.clone(),
                    value,
                    strategy,
                );
            } else {
                push_changed(
                    &mut fields,
                    label,
                    old_fields.as_ref().and_then(|f| f[index].1.clone()),
                    value,
                );
            }
        }
        push_non_empty_field_diff(
            items,
            SECTION,
            profile.id.clone(),
            profile.name.clone(),
            if previous.is_some() {
                CloudSyncFieldDiffStatus::Modified
            } else {
                CloudSyncFieldDiffStatus::Added
            },
            fields,
        );
    }
    for tombstone in &incoming.local_terminal_tombstones {
        let name = local
            .and_then(|s| {
                s.local_terminal_profiles
                    .iter()
                    .find(|p| p.id == tombstone.id)
            })
            .map(|p| p.name.clone())
            .unwrap_or_else(|| tombstone.id.clone());
        items.push(field_diff_item_with_key(
            SECTION,
            tombstone.id.clone(),
            name,
            CloudSyncFieldDiffStatus::Deleted,
            Vec::new(),
        ));
    }
}
