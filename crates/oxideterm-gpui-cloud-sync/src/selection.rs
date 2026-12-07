// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Cloud Sync preview selection rules.

use std::collections::{BTreeSet, HashSet};

use oxideterm_cloud_sync::{
    ConflictStrategy, RawSyncScope, StructuredApplySelection, StructuredDirtySections,
    StructuredManifest, StructuredSectionRevisions, SyncScope,
    operation::{LegacyPreview, StructuredPreview, StructuredUploadItemFilter},
    state::CloudSyncHistorySummary,
};
use oxideterm_connections::oxide_file::{ImportConflictStrategy, OxideImportOptions};

use crate::{
    CloudSyncApplySuccessCopySpec, CloudSyncLocalFieldDiffSnapshot, CloudSyncPendingPreview,
    CloudSyncPreviewSource, CloudSyncPreviewSummary, cloud_sync_legacy_apply_success_copy_spec,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CloudSyncPreviewSelectionAction {
    ToggleConnections,
    ToggleConnectionItem(String),
    ToggleQuickCommands,
    ToggleQuickCommandItem(String),
    ToggleSerialProfiles,
    ToggleSerialProfileItem(String),
    ToggleContainerProfiles,
    ToggleContainerProfileItem(String),
    ToggleBleProfiles,
    ToggleBleProfileItem(String),
    ToggleTelnetProfiles,
    ToggleTelnetProfileItem(String),
    ToggleMoshProfiles,
    ToggleMoshProfileItem(String),
    ToggleEtProfiles,
    ToggleEtProfileItem(String),
    ToggleRemoteDesktopProfiles,
    ToggleRemoteDesktopProfileItem(String),
    ToggleSensitiveCredentials,
    ToggleAppSettings,
    ToggleAppSettingsSection(String),
    TogglePluginSettings,
    TogglePlugin(String),
    ToggleForwards,
    ToggleForwardItem(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CloudSyncPreviewSelectionLabel {
    I18nCount {
        key: &'static str,
        count_name: &'static str,
        count: usize,
    },
    AppSettings,
    AppSettingsSection {
        section_id: String,
    },
    PluginId(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CloudSyncPreviewSelectionRow {
    pub label: CloudSyncPreviewSelectionLabel,
    pub meta: Option<CloudSyncPreviewSelectionLabel>,
    pub checked: bool,
    pub disabled: bool,
    pub action: CloudSyncPreviewSelectionAction,
}

#[derive(Clone, Debug)]
pub struct CloudSyncLegacyImportOptions {
    pub oxide_options: OxideImportOptions,
    pub import_plugin_settings: bool,
    pub selected_plugin_ids: Option<HashSet<String>>,
    pub import_app_settings: bool,
    pub selected_app_settings_sections: Option<HashSet<String>>,
}

#[derive(Clone, Debug)]
pub struct CloudSyncLegacyApplyPlan {
    pub import_options: CloudSyncLegacyImportOptions,
    pub success_copy: CloudSyncApplySuccessCopySpec,
}

#[derive(Clone, Debug, Default)]
pub struct CloudSyncPreviewSelection {
    pub import_connections: bool,
    pub selected_connection_names: BTreeSet<String>,
    pub selected_connection_ids: BTreeSet<String>,
    pub import_quick_commands: bool,
    pub selected_quick_command_ids: BTreeSet<String>,
    pub import_serial_profiles: bool,
    pub selected_serial_profile_ids: BTreeSet<String>,
    pub import_container_profiles: bool,
    pub selected_container_profile_ids: BTreeSet<String>,
    pub import_ble_profiles: bool,
    pub selected_ble_profile_ids: BTreeSet<String>,
    pub import_telnet_profiles: bool,
    pub selected_telnet_profile_ids: BTreeSet<String>,
    pub import_mosh_profiles: bool,
    pub selected_mosh_profile_ids: BTreeSet<String>,
    pub import_et_profiles: bool,
    pub selected_et_profile_ids: BTreeSet<String>,
    pub import_remote_desktop_profiles: bool,
    pub selected_remote_desktop_profile_ids: BTreeSet<String>,
    pub import_sensitive_credentials: bool,
    pub import_app_settings: bool,
    pub selected_app_settings_sections: BTreeSet<String>,
    pub import_plugin_settings: bool,
    pub selected_plugin_ids: BTreeSet<String>,
    pub import_forwards: bool,
    pub selected_forward_ids: BTreeSet<String>,
    pub conflict_strategy: ConflictStrategy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CloudSyncUploadSelectionAction {
    ToggleConnections,
    ToggleConnectionItem(String),
    ToggleForwards,
    ToggleForwardItem(String),
    ToggleQuickCommands,
    ToggleQuickCommandItem(String),
    ToggleSerialProfiles,
    ToggleSerialProfileItem(String),
    ToggleContainerProfiles,
    ToggleContainerProfileItem(String),
    ToggleBleProfiles,
    ToggleBleProfileItem(String),
    ToggleTelnetProfiles,
    ToggleTelnetProfileItem(String),
    ToggleMoshProfiles,
    ToggleMoshProfileItem(String),
    ToggleEtProfiles,
    ToggleEtProfileItem(String),
    ToggleRemoteDesktopProfiles,
    ToggleRemoteDesktopProfileItem(String),
    ToggleSensitiveCredentials,
    ToggleAppSettings,
    ToggleAppSettingsSection(String),
    TogglePluginSettings,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CloudSyncUploadSelection {
    pub sync_connections: bool,
    pub connection_item_ids: BTreeSet<String>,
    pub selected_connection_ids: Option<BTreeSet<String>>,
    pub sync_forwards: bool,
    pub forward_item_ids: BTreeSet<String>,
    pub selected_forward_ids: Option<BTreeSet<String>>,
    pub sync_quick_commands: bool,
    pub quick_command_item_ids: BTreeSet<String>,
    pub selected_quick_command_ids: Option<BTreeSet<String>>,
    pub sync_serial_profiles: bool,
    pub serial_profile_item_ids: BTreeSet<String>,
    pub selected_serial_profile_ids: Option<BTreeSet<String>>,
    pub sync_container_profiles: bool,
    pub container_profile_item_ids: BTreeSet<String>,
    pub selected_container_profile_ids: Option<BTreeSet<String>>,
    pub sync_ble_profiles: bool,
    pub ble_profile_item_ids: BTreeSet<String>,
    pub selected_ble_profile_ids: Option<BTreeSet<String>>,
    pub sync_telnet_profiles: bool,
    pub telnet_profile_item_ids: BTreeSet<String>,
    pub selected_telnet_profile_ids: Option<BTreeSet<String>>,
    pub sync_mosh_profiles: bool,
    pub mosh_profile_item_ids: BTreeSet<String>,
    pub selected_mosh_profile_ids: Option<BTreeSet<String>>,
    pub sync_et_profiles: bool,
    pub et_profile_item_ids: BTreeSet<String>,
    pub selected_et_profile_ids: Option<BTreeSet<String>>,
    pub sync_remote_desktop_profiles: bool,
    pub remote_desktop_profile_item_ids: BTreeSet<String>,
    pub selected_remote_desktop_profile_ids: Option<BTreeSet<String>>,
    pub sync_sensitive_credentials: bool,
    pub sync_app_settings: bool,
    pub selected_app_settings_sections: BTreeSet<String>,
    pub sync_plugin_settings: bool,
}

impl CloudSyncUploadSelection {
    pub fn from_scope_and_local_snapshot(
        scope: &SyncScope,
        local: &CloudSyncLocalFieldDiffSnapshot,
    ) -> Self {
        // None means the section follows the global switch until the user excludes a specific item.
        Self {
            sync_connections: scope.sync_connections,
            connection_item_ids: local
                .connections
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| snapshot.record_ids())
                .map(ToOwned::to_owned)
                .chain(
                    local
                        .standalone_sftp_profiles
                        .as_ref()
                        .into_iter()
                        .flat_map(|snapshot| {
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone())
                        }),
                )
                .collect(),
            selected_connection_ids: None,
            sync_forwards: scope.sync_forwards,
            forward_item_ids: local
                .forwards
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| snapshot.records.iter())
                .map(|record| record.id.clone())
                .collect(),
            selected_forward_ids: None,
            sync_quick_commands: scope.sync_quick_commands,
            quick_command_item_ids: local
                .quick_commands
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| snapshot.commands.iter())
                .map(|command| command.id.clone())
                .collect(),
            selected_quick_command_ids: None,
            sync_serial_profiles: scope.sync_serial_profiles,
            serial_profile_item_ids: local
                .serial_profiles
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .records
                        .iter()
                        .map(|profile| profile.id.clone())
                        .chain(
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone()),
                        )
                })
                .collect(),
            selected_serial_profile_ids: None,
            sync_container_profiles: scope.sync_container_profiles,
            container_profile_item_ids: local
                .container_profiles
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .records
                        .iter()
                        .map(|profile| profile.id.clone())
                        .chain(
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone()),
                        )
                })
                .collect(),
            selected_container_profile_ids: None,
            sync_ble_profiles: scope.sync_ble_profiles,
            ble_profile_item_ids: local
                .ble_profiles
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .records
                        .iter()
                        .map(|profile| profile.id.clone())
                        .chain(
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone()),
                        )
                })
                .collect(),
            selected_ble_profile_ids: None,
            sync_telnet_profiles: scope.sync_telnet_profiles,
            telnet_profile_item_ids: local
                .telnet_profiles
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .records
                        .iter()
                        .map(|profile| profile.id.clone())
                        .chain(
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone()),
                        )
                })
                .collect(),
            selected_telnet_profile_ids: None,
            sync_mosh_profiles: scope.sync_mosh_profiles,
            mosh_profile_item_ids: local
                .mosh_profiles
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .records
                        .iter()
                        .map(|profile| profile.id.clone())
                        .chain(
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone()),
                        )
                })
                .collect(),
            selected_mosh_profile_ids: None,
            sync_et_profiles: scope.sync_et_profiles,
            et_profile_item_ids: local
                .et_profiles
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .records
                        .iter()
                        .map(|profile| profile.id.clone())
                        .chain(
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone()),
                        )
                })
                .collect(),
            selected_et_profile_ids: None,
            sync_remote_desktop_profiles: scope.sync_remote_desktop_profiles,
            remote_desktop_profile_item_ids: local
                .remote_desktop_profiles
                .as_ref()
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .records
                        .iter()
                        .map(|profile| profile.id.clone())
                        .chain(
                            snapshot
                                .tombstones
                                .iter()
                                .map(|tombstone| tombstone.id.clone()),
                        )
                })
                .collect(),
            selected_remote_desktop_profile_ids: None,
            sync_sensitive_credentials: scope.sync_sensitive_credentials,
            sync_app_settings: scope.sync_app_settings,
            selected_app_settings_sections: scope.app_settings_sections.iter().cloned().collect(),
            sync_plugin_settings: scope.sync_plugin_settings,
        }
    }

    pub fn raw_scope(&self, base: &RawSyncScope) -> RawSyncScope {
        let mut scope = base.clone();
        scope.sync_connections = Some(self.sync_connections);
        scope.sync_forwards = Some(self.sync_forwards);
        scope.sync_quick_commands = Some(self.sync_quick_commands);
        scope.sync_serial_profiles = Some(self.sync_serial_profiles);
        scope.sync_container_profiles = Some(self.sync_container_profiles);
        scope.sync_ble_profiles = Some(self.sync_ble_profiles);
        scope.sync_telnet_profiles = Some(self.sync_telnet_profiles);
        scope.sync_mosh_profiles = Some(self.sync_mosh_profiles);
        scope.sync_et_profiles = Some(self.sync_et_profiles);
        scope.sync_remote_desktop_profiles = Some(self.sync_remote_desktop_profiles);
        scope.sync_sensitive_credentials = Some(self.sync_sensitive_credentials);
        scope.sync_app_settings = Some(self.sync_app_settings);
        scope.app_settings_sections = Some(
            self.selected_app_settings_sections
                .iter()
                .cloned()
                .collect(),
        );
        scope.sync_plugin_settings = Some(self.sync_plugin_settings);
        scope
    }

    pub fn item_filter(&self) -> StructuredUploadItemFilter {
        StructuredUploadItemFilter {
            connection_ids: self.selected_connection_ids.clone(),
            forward_ids: self.selected_forward_ids.clone(),
            quick_command_ids: self.selected_quick_command_ids.clone(),
            serial_profile_ids: self.selected_serial_profile_ids.clone(),
            container_profile_ids: self.selected_container_profile_ids.clone(),
            ble_profile_ids: self.selected_ble_profile_ids.clone(),
            telnet_profile_ids: self.selected_telnet_profile_ids.clone(),
            mosh_profile_ids: self.selected_mosh_profile_ids.clone(),
            et_profile_ids: self.selected_et_profile_ids.clone(),
            remote_desktop_profile_ids: self.selected_remote_desktop_profile_ids.clone(),
        }
    }

    pub fn is_item_checked(&self, action: &CloudSyncUploadSelectionAction) -> bool {
        match action {
            CloudSyncUploadSelectionAction::ToggleConnectionItem(id) => self
                .selected_connection_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleForwardItem(id) => self
                .selected_forward_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleQuickCommandItem(id) => self
                .selected_quick_command_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleSerialProfileItem(id) => self
                .selected_serial_profile_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleContainerProfileItem(id) => self
                .selected_container_profile_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleBleProfileItem(id) => self
                .selected_ble_profile_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleTelnetProfileItem(id) => self
                .selected_telnet_profile_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleMoshProfileItem(id) => self
                .selected_mosh_profile_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleEtProfileItem(id) => self
                .selected_et_profile_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleRemoteDesktopProfileItem(id) => self
                .selected_remote_desktop_profile_ids
                .as_ref()
                .is_none_or(|selected| selected.contains(id)),
            CloudSyncUploadSelectionAction::ToggleAppSettingsSection(id) => {
                self.selected_app_settings_sections.contains(id)
            }
            CloudSyncUploadSelectionAction::ToggleConnections => self.sync_connections,
            CloudSyncUploadSelectionAction::ToggleForwards => self.sync_forwards,
            CloudSyncUploadSelectionAction::ToggleQuickCommands => self.sync_quick_commands,
            CloudSyncUploadSelectionAction::ToggleSerialProfiles => self.sync_serial_profiles,
            CloudSyncUploadSelectionAction::ToggleContainerProfiles => self.sync_container_profiles,
            CloudSyncUploadSelectionAction::ToggleBleProfiles => self.sync_ble_profiles,
            CloudSyncUploadSelectionAction::ToggleTelnetProfiles => self.sync_telnet_profiles,
            CloudSyncUploadSelectionAction::ToggleMoshProfiles => self.sync_mosh_profiles,
            CloudSyncUploadSelectionAction::ToggleEtProfiles => self.sync_et_profiles,
            CloudSyncUploadSelectionAction::ToggleRemoteDesktopProfiles => {
                self.sync_remote_desktop_profiles
            }
            CloudSyncUploadSelectionAction::ToggleSensitiveCredentials => {
                self.sync_sensitive_credentials
            }
            CloudSyncUploadSelectionAction::ToggleAppSettings => self.sync_app_settings,
            CloudSyncUploadSelectionAction::TogglePluginSettings => self.sync_plugin_settings,
        }
    }

    pub fn apply_action(&mut self, action: CloudSyncUploadSelectionAction) {
        match action {
            CloudSyncUploadSelectionAction::ToggleConnections => {
                self.sync_connections = !self.sync_connections;
            }
            CloudSyncUploadSelectionAction::ToggleConnectionItem(id) => toggle_optional_set_value(
                &mut self.selected_connection_ids,
                &self.connection_item_ids,
                id,
            ),
            CloudSyncUploadSelectionAction::ToggleForwards => {
                self.sync_forwards = !self.sync_forwards;
            }
            CloudSyncUploadSelectionAction::ToggleForwardItem(id) => toggle_optional_set_value(
                &mut self.selected_forward_ids,
                &self.forward_item_ids,
                id,
            ),
            CloudSyncUploadSelectionAction::ToggleQuickCommands => {
                self.sync_quick_commands = !self.sync_quick_commands;
            }
            CloudSyncUploadSelectionAction::ToggleQuickCommandItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_quick_command_ids,
                    &self.quick_command_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleSerialProfiles => {
                self.sync_serial_profiles = !self.sync_serial_profiles;
            }
            CloudSyncUploadSelectionAction::ToggleSerialProfileItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_serial_profile_ids,
                    &self.serial_profile_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleContainerProfiles => {
                self.sync_container_profiles = !self.sync_container_profiles;
            }
            CloudSyncUploadSelectionAction::ToggleContainerProfileItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_container_profile_ids,
                    &self.container_profile_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleBleProfiles => {
                self.sync_ble_profiles = !self.sync_ble_profiles;
            }
            CloudSyncUploadSelectionAction::ToggleBleProfileItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_ble_profile_ids,
                    &self.ble_profile_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleTelnetProfiles => {
                self.sync_telnet_profiles = !self.sync_telnet_profiles;
            }
            CloudSyncUploadSelectionAction::ToggleTelnetProfileItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_telnet_profile_ids,
                    &self.telnet_profile_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleMoshProfiles => {
                self.sync_mosh_profiles = !self.sync_mosh_profiles;
            }
            CloudSyncUploadSelectionAction::ToggleMoshProfileItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_mosh_profile_ids,
                    &self.mosh_profile_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleEtProfiles => {
                self.sync_et_profiles = !self.sync_et_profiles;
            }
            CloudSyncUploadSelectionAction::ToggleEtProfileItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_et_profile_ids,
                    &self.et_profile_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleRemoteDesktopProfiles => {
                self.sync_remote_desktop_profiles = !self.sync_remote_desktop_profiles;
            }
            CloudSyncUploadSelectionAction::ToggleRemoteDesktopProfileItem(id) => {
                toggle_optional_set_value(
                    &mut self.selected_remote_desktop_profile_ids,
                    &self.remote_desktop_profile_item_ids,
                    id,
                );
            }
            CloudSyncUploadSelectionAction::ToggleSensitiveCredentials => {
                self.sync_sensitive_credentials = !self.sync_sensitive_credentials;
            }
            CloudSyncUploadSelectionAction::ToggleAppSettings => {
                self.sync_app_settings = !self.sync_app_settings;
            }
            CloudSyncUploadSelectionAction::ToggleAppSettingsSection(id) => {
                toggle_set_value(&mut self.selected_app_settings_sections, id);
            }
            CloudSyncUploadSelectionAction::TogglePluginSettings => {
                self.sync_plugin_settings = !self.sync_plugin_settings;
            }
        }
    }
}

/// Plans a legacy preview apply without touching app-owned stores or GPUI state.
pub fn cloud_sync_legacy_apply_plan(
    preview: &LegacyPreview,
    source: &CloudSyncPreviewSource,
    selection: &CloudSyncPreviewSelection,
) -> CloudSyncLegacyApplyPlan {
    let summary = crate::cloud_sync_preview_summary(&CloudSyncPendingPreview::Legacy {
        preview: preview.clone(),
        source: source.clone(),
    });
    CloudSyncLegacyApplyPlan {
        import_options: cloud_sync_legacy_import_options(&summary, selection),
        success_copy: cloud_sync_legacy_apply_success_copy_spec(source),
    }
}

/// Converts Cloud Sync's conflict setting into the legacy `.oxide` importer mode.
pub fn import_strategy_from_cloud_settings(strategy: ConflictStrategy) -> ImportConflictStrategy {
    match strategy {
        ConflictStrategy::Merge => ImportConflictStrategy::Merge,
        ConflictStrategy::Replace => ImportConflictStrategy::Replace,
        ConflictStrategy::Skip => ImportConflictStrategy::Skip,
        ConflictStrategy::Rename => ImportConflictStrategy::Rename,
    }
}

/// Builds the non-UI import plan for applying a legacy Cloud Sync preview.
pub fn cloud_sync_legacy_import_options(
    summary: &CloudSyncPreviewSummary,
    selection: &CloudSyncPreviewSelection,
) -> CloudSyncLegacyImportOptions {
    let import_portable_secrets = selection.import_sensitive_credentials;
    let mut selected_names = selection.selected_connection_names_for_import(summary);
    // The archive's name filter also limits ET records and excludes their tombstones.
    if selection.import_et_profiles
        && (summary.connections == 0
            || (selection.import_connections
                && summary
                    .connection_record_names()
                    .is_subset(&selection.selected_connection_names)))
    {
        selected_names = None;
    }
    CloudSyncLegacyImportOptions {
        oxide_options: OxideImportOptions {
            selected_names,
            selected_forward_ids: None,
            conflict_strategy: import_strategy_from_cloud_settings(
                selection.conflict_strategy.clone(),
            ),
            import_forwards: selection.import_forwards,
            import_serial_profiles: selection.import_serial_profiles,
            import_container_profiles: selection.import_container_profiles,
            import_telnet_profiles: selection.import_telnet_profiles,
            import_mosh_profiles: selection.import_mosh_profiles,
            import_et_profiles: selection.import_et_profiles,
            import_standalone_sftp_profiles: selection.import_connections,
            import_remote_desktop_profiles: selection.import_remote_desktop_profiles,
            import_ble_profiles: selection.import_ble_profiles,
            restore_managed_key_passphrases: import_portable_secrets,
            import_portable_secrets,
            ..OxideImportOptions::default()
        },
        import_plugin_settings: selection.effective_import_plugin_settings(),
        selected_plugin_ids: selection.selected_plugin_hash_set(),
        import_app_settings: selection.effective_import_app_settings(summary),
        selected_app_settings_sections: selection.selected_app_settings_hash_set(summary),
    }
}

impl CloudSyncPreviewSelection {
    pub fn from_preview(
        preview: &CloudSyncPendingPreview,
        default_conflict_strategy: ConflictStrategy,
    ) -> Self {
        let summary = crate::cloud_sync_preview_summary(preview);
        let conflict_strategy = match preview {
            CloudSyncPendingPreview::Legacy {
                source: CloudSyncPreviewSource::Backup { .. },
                ..
            } => ConflictStrategy::Replace,
            _ => default_conflict_strategy,
        };
        let structured_full_selection = match preview {
            CloudSyncPendingPreview::Structured(preview) => Some(preview.full_selection()),
            CloudSyncPendingPreview::Legacy { .. } => None,
        };
        Self {
            import_connections: structured_full_selection.as_ref().map_or(
                summary.connections > 0 || summary.standalone_sftp_profiles > 0,
                |selection| selection.connections,
            ),
            selected_connection_names: summary.connection_record_names(),
            selected_connection_ids: preview_connection_ids(preview),
            import_quick_commands: structured_full_selection
                .as_ref()
                .map_or(summary.quick_commands > 0, |selection| {
                    selection.quick_commands
                }),
            selected_quick_command_ids: preview_quick_command_ids(preview),
            import_serial_profiles: structured_full_selection
                .as_ref()
                .map_or(summary.serial_profiles > 0, |selection| {
                    selection.serial_profiles
                }),
            selected_serial_profile_ids: preview_serial_profile_ids(preview),
            import_container_profiles: structured_full_selection
                .as_ref()
                .map_or(summary.container_profiles > 0, |selection| {
                    selection.container_profiles
                }),
            selected_container_profile_ids: preview_container_profile_ids(preview),
            import_ble_profiles: structured_full_selection
                .as_ref()
                .map_or(summary.ble_profiles > 0, |selection| selection.ble_profiles),
            selected_ble_profile_ids: preview_ble_profile_ids(preview),
            import_telnet_profiles: structured_full_selection
                .as_ref()
                .map_or(summary.telnet_profiles > 0, |selection| {
                    selection.telnet_profiles
                }),
            selected_telnet_profile_ids: preview_telnet_profile_ids(preview),
            import_mosh_profiles: structured_full_selection
                .as_ref()
                .map_or(summary.mosh_profiles > 0, |selection| {
                    selection.mosh_profiles
                }),
            selected_mosh_profile_ids: preview_mosh_profile_ids(preview),
            import_et_profiles: structured_full_selection
                .as_ref()
                .map_or(summary.et_profiles > 0, |selection| selection.et_profiles),
            selected_et_profile_ids: preview_et_profile_ids(preview),
            import_remote_desktop_profiles: structured_full_selection
                .as_ref()
                .map_or(summary.remote_desktop_profiles > 0, |selection| {
                    selection.remote_desktop_profiles
                }),
            selected_remote_desktop_profile_ids: preview_remote_desktop_profile_ids(preview),
            import_sensitive_credentials: structured_full_selection
                .as_ref()
                .map_or(summary.sensitive_credentials > 0, |selection| {
                    selection.sensitive_credentials
                }),
            import_app_settings: summary.has_app_settings,
            selected_app_settings_sections: summary
                .app_settings_sections
                .iter()
                .map(|section| section.id.clone())
                .collect(),
            import_plugin_settings: structured_full_selection
                .as_ref()
                .map_or(summary.plugin_settings_count > 0, |selection| {
                    !selection.plugin_ids.is_empty()
                }),
            selected_plugin_ids: summary.plugin_settings_by_plugin.keys().cloned().collect(),
            import_forwards: structured_full_selection
                .as_ref()
                .map_or(summary.forwards > 0, |selection| selection.forwards),
            selected_forward_ids: preview_forward_ids(preview),
            conflict_strategy,
        }
    }

    pub fn effective_import_connections(&self, summary: &CloudSyncPreviewSummary) -> bool {
        if !self.import_connections {
            return false;
        }
        if summary.standalone_sftp_profiles > 0 {
            return true;
        }
        if summary.records.is_empty() && summary.connections > 0 {
            return !self.selected_connection_ids.is_empty();
        }
        let record_names = summary.connection_record_names();
        record_names.is_empty()
            || record_names
                .iter()
                .any(|name| self.selected_connection_names.contains(name))
    }

    pub fn selected_connection_names_for_import(
        &self,
        summary: &CloudSyncPreviewSummary,
    ) -> Option<Vec<String>> {
        if !self.import_connections {
            return Some(Vec::new());
        }
        let record_names = summary.connection_record_names();
        if record_names.is_empty() {
            return None;
        }
        Some(
            record_names
                .into_iter()
                .filter(|name| self.selected_connection_names.contains(name))
                .collect(),
        )
    }

    pub fn effective_import_app_settings(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_app_settings
            && (!self.selected_app_settings_sections.is_empty()
                || summary.app_settings_sections.is_empty())
    }

    pub fn effective_import_plugin_settings(&self) -> bool {
        self.import_plugin_settings && !self.selected_plugin_ids.is_empty()
    }

    pub fn can_apply(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.effective_import_connections(summary)
            || self.effective_import_forwards(summary)
            || self.effective_import_quick_commands(summary)
            || self.effective_import_serial_profiles(summary)
            || self.effective_import_ble_profiles(summary)
            || self.effective_import_telnet_profiles(summary)
            || self.effective_import_mosh_profiles(summary)
            || self.effective_import_et_profiles(summary)
            || self.effective_import_remote_desktop_profiles(summary)
            || self.import_sensitive_credentials
            || self.effective_import_app_settings(summary)
            || self.effective_import_plugin_settings()
    }

    pub fn structured_selection(&self, preview: &StructuredPreview) -> StructuredApplySelection {
        let quick_command_count =
            preview
                .quick_commands_snapshot_json
                .as_deref()
                .and_then(|json| {
                    oxideterm_quick_commands::decode_snapshot_json(json)
                        .ok()
                        .map(|snapshot| snapshot.commands.len())
                });
        StructuredApplySelection {
            connections: self.import_connections
                && (preview.standalone_sftp_profiles_snapshot.is_some()
                    || structured_record_section_selected(
                        !self.selected_connection_ids.is_empty(),
                        preview
                            .connections_snapshot
                            .as_ref()
                            .map(|snapshot| snapshot.record_count()),
                    )),
            forwards: self.import_forwards
                && structured_record_section_selected(
                    !self.selected_forward_ids.is_empty(),
                    preview
                        .forwards_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            quick_commands: self.import_quick_commands
                && structured_record_section_selected(
                    !self.selected_quick_command_ids.is_empty(),
                    quick_command_count,
                ),
            serial_profiles: self.import_serial_profiles
                && structured_record_section_selected(
                    !self.selected_serial_profile_ids.is_empty(),
                    preview
                        .serial_profiles_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            container_profiles: self.import_container_profiles
                && structured_record_section_selected(
                    !self.selected_container_profile_ids.is_empty(),
                    preview
                        .container_profiles_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            ble_profiles: self.import_ble_profiles
                && structured_record_section_selected(
                    !self.selected_ble_profile_ids.is_empty(),
                    preview
                        .ble_profiles_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            telnet_profiles: self.import_telnet_profiles
                && structured_record_section_selected(
                    !self.selected_telnet_profile_ids.is_empty(),
                    preview
                        .telnet_profiles_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            mosh_profiles: self.import_mosh_profiles
                && structured_record_section_selected(
                    !self.selected_mosh_profile_ids.is_empty(),
                    preview
                        .mosh_profiles_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            et_profiles: self.import_et_profiles
                && structured_record_section_selected(
                    !self.selected_et_profile_ids.is_empty(),
                    preview
                        .et_profiles_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            remote_desktop_profiles: self.import_remote_desktop_profiles
                && structured_record_section_selected(
                    !self.selected_remote_desktop_profile_ids.is_empty(),
                    preview
                        .remote_desktop_profiles_snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.records.len()),
                ),
            sensitive_credentials: self.import_sensitive_credentials
                && preview.sensitive_credentials_entry.is_some(),
            app_settings_sections: if self.import_app_settings {
                self.selected_app_settings_sections
                    .iter()
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            },
            plugin_ids: if self.import_plugin_settings {
                self.selected_plugin_ids.iter().cloned().collect()
            } else {
                Vec::new()
            },
        }
    }

    pub fn effective_import_forwards(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_forwards && (summary.forwards == 0 || !self.selected_forward_ids.is_empty())
    }

    pub fn effective_import_quick_commands(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_quick_commands
            && (summary.quick_commands == 0 || !self.selected_quick_command_ids.is_empty())
    }

    pub fn effective_import_serial_profiles(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_serial_profiles
            && (summary.serial_profiles == 0 || !self.selected_serial_profile_ids.is_empty())
    }

    pub fn effective_import_ble_profiles(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_ble_profiles
            && (summary.ble_profiles == 0 || !self.selected_ble_profile_ids.is_empty())
    }

    pub fn effective_import_telnet_profiles(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_telnet_profiles
            && (summary.telnet_profiles == 0 || !self.selected_telnet_profile_ids.is_empty())
    }

    pub fn effective_import_mosh_profiles(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_mosh_profiles
            && (summary.mosh_profiles == 0 || !self.selected_mosh_profile_ids.is_empty())
    }

    pub fn effective_import_et_profiles(&self, summary: &CloudSyncPreviewSummary) -> bool {
        self.import_et_profiles
            && (summary.et_profiles == 0 || !self.selected_et_profile_ids.is_empty())
    }

    pub fn effective_import_remote_desktop_profiles(
        &self,
        summary: &CloudSyncPreviewSummary,
    ) -> bool {
        self.import_remote_desktop_profiles
            && (summary.remote_desktop_profiles == 0
                || !self.selected_remote_desktop_profile_ids.is_empty())
    }

    pub fn selected_app_settings_hash_set(
        &self,
        summary: &CloudSyncPreviewSummary,
    ) -> Option<HashSet<String>> {
        if !self.effective_import_app_settings(summary) {
            return Some(HashSet::new());
        }
        if self.selected_app_settings_sections.is_empty() {
            None
        } else {
            Some(
                self.selected_app_settings_sections
                    .iter()
                    .cloned()
                    .collect(),
            )
        }
    }

    pub fn selected_plugin_hash_set(&self) -> Option<HashSet<String>> {
        if !self.import_plugin_settings {
            return Some(HashSet::new());
        }
        if self.selected_plugin_ids.is_empty() {
            Some(HashSet::new())
        } else {
            Some(self.selected_plugin_ids.iter().cloned().collect())
        }
    }

    pub fn preview_rows(
        &self,
        summary: &CloudSyncPreviewSummary,
    ) -> Vec<CloudSyncPreviewSelectionRow> {
        let mut rows = Vec::new();
        if summary.standalone_sftp_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.standalone_sftp_profiles",
                    count_name: "count",
                    count: summary.standalone_sftp_profiles,
                },
                meta: None,
                checked: self.import_connections,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleConnections,
            });
        }
        if summary.connections > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_connections",
                    count_name: "count",
                    count: summary.connections,
                },
                meta: None,
                checked: self.import_connections,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleConnections,
            });
        }
        if summary.quick_commands > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_quick_commands",
                    count_name: "count",
                    count: summary.quick_commands,
                },
                meta: None,
                checked: self.import_quick_commands,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleQuickCommands,
            });
        }
        if summary.serial_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_serial_profiles",
                    count_name: "count",
                    count: summary.serial_profiles,
                },
                meta: None,
                checked: self.import_serial_profiles,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleSerialProfiles,
            });
        }
        if summary.ble_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_ble_profiles",
                    count_name: "count",
                    count: summary.ble_profiles,
                },
                meta: None,
                checked: self.import_ble_profiles,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleBleProfiles,
            });
        }
        if summary.telnet_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_telnet_profiles",
                    count_name: "count",
                    count: summary.telnet_profiles,
                },
                meta: None,
                checked: self.import_telnet_profiles,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleTelnetProfiles,
            });
        }
        if summary.mosh_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_mosh_profiles",
                    count_name: "count",
                    count: summary.mosh_profiles,
                },
                meta: None,
                checked: self.import_mosh_profiles,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleMoshProfiles,
            });
        }
        if summary.et_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_et_profiles",
                    count_name: "count",
                    count: summary.et_profiles,
                },
                meta: None,
                checked: self.import_et_profiles,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleEtProfiles,
            });
        }
        if summary.remote_desktop_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_remote_desktop_profiles",
                    count_name: "count",
                    count: summary.remote_desktop_profiles,
                },
                meta: None,
                checked: self.import_remote_desktop_profiles,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleRemoteDesktopProfiles,
            });
        }
        if summary.sensitive_credentials > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_sensitive_credentials",
                    count_name: "count",
                    count: summary.sensitive_credentials,
                },
                meta: None,
                checked: self.import_sensitive_credentials,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleSensitiveCredentials,
            });
        }
        if summary.has_app_settings {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::AppSettings,
                meta: None,
                checked: self.import_app_settings,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleAppSettings,
            });
            rows.extend(summary.app_settings_sections.iter().map(|section| {
                CloudSyncPreviewSelectionRow {
                    label: CloudSyncPreviewSelectionLabel::AppSettingsSection {
                        section_id: section.id.clone(),
                    },
                    meta: Some(CloudSyncPreviewSelectionLabel::I18nCount {
                        key: "plugin.cloud_sync.preview.section_field_count",
                        count_name: "count",
                        count: section.field_count,
                    }),
                    checked: self.import_app_settings
                        && self.selected_app_settings_sections.contains(&section.id),
                    disabled: !self.import_app_settings,
                    action: CloudSyncPreviewSelectionAction::ToggleAppSettingsSection(
                        section.id.clone(),
                    ),
                }
            }));
        }
        if summary.plugin_settings_count > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_plugin_settings",
                    count_name: "count",
                    count: summary.plugin_settings_count,
                },
                meta: None,
                checked: self.import_plugin_settings,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::TogglePluginSettings,
            });
            rows.extend(
                summary
                    .plugin_settings_by_plugin
                    .iter()
                    .map(|(plugin_id, count)| CloudSyncPreviewSelectionRow {
                        label: CloudSyncPreviewSelectionLabel::PluginId(plugin_id.clone()),
                        meta: Some(CloudSyncPreviewSelectionLabel::I18nCount {
                            key: "plugin.cloud_sync.preview.plugin_settings",
                            count_name: "count",
                            count: *count,
                        }),
                        checked: self.import_plugin_settings
                            && self.selected_plugin_ids.contains(plugin_id),
                        disabled: !self.import_plugin_settings,
                        action: CloudSyncPreviewSelectionAction::TogglePlugin(plugin_id.clone()),
                    }),
            );
        }
        if summary.container_profiles > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_container_profiles",
                    count_name: "count",
                    count: summary.container_profiles,
                },
                meta: None,
                checked: self.import_container_profiles,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleContainerProfiles,
            });
        }
        if summary.forwards > 0 {
            rows.push(CloudSyncPreviewSelectionRow {
                label: CloudSyncPreviewSelectionLabel::I18nCount {
                    key: "plugin.cloud_sync.preview.toggle_forwards",
                    count_name: "count",
                    count: summary.forwards,
                },
                meta: None,
                checked: self.import_forwards,
                disabled: false,
                action: CloudSyncPreviewSelectionAction::ToggleForwards,
            });
        }
        rows
    }

    pub fn apply_action(
        &mut self,
        action: CloudSyncPreviewSelectionAction,
        all_connection_names: BTreeSet<String>,
    ) {
        match action {
            CloudSyncPreviewSelectionAction::ToggleConnections => {
                self.import_connections = !self.import_connections;
                if self.import_connections && self.selected_connection_names.is_empty() {
                    self.selected_connection_names = all_connection_names;
                }
            }
            CloudSyncPreviewSelectionAction::ToggleConnectionItem(connection_id) => {
                toggle_set_value(&mut self.selected_connection_ids, connection_id);
            }
            CloudSyncPreviewSelectionAction::ToggleQuickCommands => {
                self.import_quick_commands = !self.import_quick_commands;
            }
            CloudSyncPreviewSelectionAction::ToggleQuickCommandItem(command_id) => {
                toggle_set_value(&mut self.selected_quick_command_ids, command_id);
            }
            CloudSyncPreviewSelectionAction::ToggleSerialProfiles => {
                self.import_serial_profiles = !self.import_serial_profiles;
            }
            CloudSyncPreviewSelectionAction::ToggleSerialProfileItem(profile_id) => {
                toggle_set_value(&mut self.selected_serial_profile_ids, profile_id);
            }
            CloudSyncPreviewSelectionAction::ToggleContainerProfiles => {
                self.import_container_profiles = !self.import_container_profiles;
            }
            CloudSyncPreviewSelectionAction::ToggleContainerProfileItem(profile_id) => {
                toggle_set_value(&mut self.selected_container_profile_ids, profile_id);
            }
            CloudSyncPreviewSelectionAction::ToggleBleProfiles => {
                self.import_ble_profiles = !self.import_ble_profiles;
            }
            CloudSyncPreviewSelectionAction::ToggleBleProfileItem(profile_id) => {
                toggle_set_value(&mut self.selected_ble_profile_ids, profile_id);
            }
            CloudSyncPreviewSelectionAction::ToggleTelnetProfiles => {
                self.import_telnet_profiles = !self.import_telnet_profiles;
            }
            CloudSyncPreviewSelectionAction::ToggleTelnetProfileItem(profile_id) => {
                toggle_set_value(&mut self.selected_telnet_profile_ids, profile_id);
            }
            CloudSyncPreviewSelectionAction::ToggleMoshProfiles => {
                self.import_mosh_profiles = !self.import_mosh_profiles;
            }
            CloudSyncPreviewSelectionAction::ToggleMoshProfileItem(profile_id) => {
                toggle_set_value(&mut self.selected_mosh_profile_ids, profile_id);
            }
            CloudSyncPreviewSelectionAction::ToggleEtProfiles => {
                self.import_et_profiles = !self.import_et_profiles;
            }
            CloudSyncPreviewSelectionAction::ToggleEtProfileItem(profile_id) => {
                toggle_set_value(&mut self.selected_et_profile_ids, profile_id);
            }
            CloudSyncPreviewSelectionAction::ToggleRemoteDesktopProfiles => {
                self.import_remote_desktop_profiles = !self.import_remote_desktop_profiles;
            }
            CloudSyncPreviewSelectionAction::ToggleRemoteDesktopProfileItem(profile_id) => {
                toggle_set_value(&mut self.selected_remote_desktop_profile_ids, profile_id);
            }
            CloudSyncPreviewSelectionAction::ToggleSensitiveCredentials => {
                self.import_sensitive_credentials = !self.import_sensitive_credentials;
            }
            CloudSyncPreviewSelectionAction::ToggleAppSettings => {
                self.import_app_settings = !self.import_app_settings;
            }
            CloudSyncPreviewSelectionAction::ToggleAppSettingsSection(section_id) => {
                if !self.selected_app_settings_sections.remove(&section_id) {
                    self.selected_app_settings_sections.insert(section_id);
                }
            }
            CloudSyncPreviewSelectionAction::TogglePluginSettings => {
                self.import_plugin_settings = !self.import_plugin_settings;
            }
            CloudSyncPreviewSelectionAction::TogglePlugin(plugin_id) => {
                if !self.selected_plugin_ids.remove(&plugin_id) {
                    self.selected_plugin_ids.insert(plugin_id);
                }
            }
            CloudSyncPreviewSelectionAction::ToggleForwards => {
                self.import_forwards = !self.import_forwards;
            }
            CloudSyncPreviewSelectionAction::ToggleForwardItem(forward_id) => {
                toggle_set_value(&mut self.selected_forward_ids, forward_id);
            }
        }
    }
}

fn structured_record_section_selected(
    has_selected_records: bool,
    remote_record_count: Option<usize>,
) -> bool {
    remote_record_count.is_some_and(|record_count| record_count == 0 || has_selected_records)
}

fn toggle_set_value(values: &mut BTreeSet<String>, value: String) {
    if !values.remove(&value) {
        values.insert(value);
    }
}

fn toggle_optional_set_value(
    selected_values: &mut Option<BTreeSet<String>>,
    all_values: &BTreeSet<String>,
    value: String,
) {
    let values = selected_values.get_or_insert_with(|| all_values.clone());
    toggle_set_value(values, value);
}

fn preview_connection_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .connections_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| snapshot.record_ids())
            .map(ToOwned::to_owned)
            .chain(
                preview
                    .standalone_sftp_profiles_snapshot
                    .as_ref()
                    .into_iter()
                    .flat_map(|snapshot| {
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone())
                    }),
            )
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_forward_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .forwards_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| snapshot.records.iter())
            .map(|record| record.id.clone())
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_quick_command_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .quick_commands_snapshot_json
            .as_deref()
            .and_then(|json| oxideterm_quick_commands::decode_snapshot_json(json).ok())
            .map(|snapshot| {
                snapshot
                    .commands
                    .into_iter()
                    .map(|command| command.id)
                    .collect()
            })
            .unwrap_or_default(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_serial_profile_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .serial_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .map(|profile| profile.id.clone())
                    .chain(
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone()),
                    )
            })
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_container_profile_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .container_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .map(|profile| profile.id.clone())
                    .chain(
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone()),
                    )
            })
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_ble_profile_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .ble_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .map(|profile| profile.id.clone())
                    .chain(
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone()),
                    )
            })
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_telnet_profile_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .telnet_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .map(|profile| profile.id.clone())
                    .chain(
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone()),
                    )
            })
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_mosh_profile_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .mosh_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .map(|profile| profile.id.clone())
                    .chain(
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone()),
                    )
            })
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_et_profile_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .et_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .map(|profile| profile.id.clone())
                    .chain(
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone()),
                    )
            })
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

fn preview_remote_desktop_profile_ids(preview: &CloudSyncPendingPreview) -> BTreeSet<String> {
    match preview {
        CloudSyncPendingPreview::Structured(preview) => preview
            .remote_desktop_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| {
                snapshot
                    .records
                    .iter()
                    .map(|profile| profile.id.clone())
                    .chain(
                        snapshot
                            .tombstones
                            .iter()
                            .map(|tombstone| tombstone.id.clone()),
                    )
            })
            .collect(),
        CloudSyncPendingPreview::Legacy { .. } => BTreeSet::new(),
    }
}

pub fn structured_apply_covers_full_remote(
    manifest: &StructuredManifest,
    selection: &StructuredApplySelection,
) -> bool {
    (manifest.sections.connections.is_none() || selection.connections)
        && (manifest.sections.forwards.is_none() || selection.forwards)
        && (manifest.sections.quick_commands.is_none() || selection.quick_commands)
        && (manifest.sections.serial_profiles.is_none() || selection.serial_profiles)
        && (manifest.sections.ble_profiles.is_none() || selection.ble_profiles)
        && (manifest.sections.telnet_profiles.is_none() || selection.telnet_profiles)
        && (manifest.sections.mosh_profiles.is_none() || selection.mosh_profiles)
        && (manifest.sections.et_profiles.is_none() || selection.et_profiles)
        && (manifest.sections.remote_desktop_profiles.is_none()
            || selection.remote_desktop_profiles)
        && (manifest.sections.sensitive_credentials.is_none() || selection.sensitive_credentials)
        && manifest
            .sections
            .app_settings
            .keys()
            .all(|section_id| selection.app_settings_sections.contains(section_id))
        && manifest
            .sections
            .plugin_settings
            .keys()
            .filter(|plugin_id| plugin_id.as_str() != oxideterm_cloud_sync::CLOUD_SYNC_PLUGIN_ID)
            .all(|plugin_id| selection.plugin_ids.contains(plugin_id))
}

pub fn merge_structured_remote_baseline(
    previous: Option<&StructuredSectionRevisions>,
    next: &StructuredSectionRevisions,
    selection: &StructuredApplySelection,
) -> StructuredSectionRevisions {
    let mut merged = previous.cloned().unwrap_or_default();
    if selection.connections {
        merged.connections = next.connections.clone();
    }
    if selection.forwards {
        merged.forwards = next.forwards.clone();
    }
    if selection.quick_commands {
        merged.quick_commands = next.quick_commands.clone();
    }
    if selection.serial_profiles {
        merged.serial_profiles = next.serial_profiles.clone();
    }
    if selection.ble_profiles {
        merged.ble_profiles = next.ble_profiles.clone();
    }
    if selection.telnet_profiles {
        merged.telnet_profiles = next.telnet_profiles.clone();
    }
    if selection.mosh_profiles {
        merged.mosh_profiles = next.mosh_profiles.clone();
    }
    if selection.et_profiles {
        merged.et_profiles = next.et_profiles.clone();
    }
    if selection.sensitive_credentials {
        merged.sensitive_credentials = next.sensitive_credentials.clone();
    }
    for section_id in &selection.app_settings_sections {
        if let Some(revision) = next.app_settings.get(section_id) {
            merged
                .app_settings
                .insert(section_id.clone(), revision.clone());
        }
    }
    for plugin_id in &selection.plugin_ids {
        if let Some(revision) = next.plugin_settings.get(plugin_id) {
            merged
                .plugin_settings
                .insert(plugin_id.clone(), revision.clone());
        }
    }
    merged
}

pub fn legacy_apply_covers_full_remote(
    summary: &CloudSyncPreviewSummary,
    selection: &CloudSyncPreviewSelection,
) -> bool {
    let remote_connection_names = summary.connection_record_names();
    let remote_app_section_ids = summary
        .app_settings_sections
        .iter()
        .map(|section| section.id.as_str())
        .collect::<Vec<_>>();
    let remote_plugin_ids = summary
        .plugin_settings_by_plugin
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();

    (summary.connections == 0
        || (selection.import_connections
            && (remote_connection_names.is_empty()
                || remote_connection_names
                    .iter()
                    .all(|name| selection.selected_connection_names.contains(name)))))
        && (summary.forwards == 0 || selection.import_forwards)
        && (summary.quick_commands == 0 || selection.import_quick_commands)
        && (summary.serial_profiles == 0 || selection.import_serial_profiles)
        && (summary.ble_profiles == 0 || selection.import_ble_profiles)
        && (summary.telnet_profiles == 0 || selection.import_telnet_profiles)
        && (summary.mosh_profiles == 0 || selection.import_mosh_profiles)
        && (summary.et_profiles == 0 || selection.import_et_profiles)
        && (summary.sensitive_credentials == 0 || selection.import_sensitive_credentials)
        && (!summary.has_app_settings
            || (selection.effective_import_app_settings(summary)
                && remote_app_section_ids
                    .iter()
                    .all(|id| selection.selected_app_settings_sections.contains(*id))))
        && (remote_plugin_ids.is_empty()
            || (selection.effective_import_plugin_settings()
                && remote_plugin_ids
                    .iter()
                    .all(|id| selection.selected_plugin_ids.contains(*id))))
}

pub fn cloud_sync_apply_total_units(
    preview: &CloudSyncPendingPreview,
    selection: &CloudSyncPreviewSelection,
    create_rollback_backup: bool,
) -> f64 {
    let rollback_units = usize::from(create_rollback_backup);
    let import_units =
        match preview {
            CloudSyncPendingPreview::Structured(preview) => {
                let structured_selection = selection.structured_selection(preview);
                usize::from(
                    structured_selection.connections && preview.connections_snapshot.is_some(),
                ) + usize::from(
                    structured_selection.forwards && preview.forwards_snapshot.is_some(),
                ) + usize::from(
                    structured_selection.quick_commands
                        && preview.quick_commands_snapshot_json.is_some(),
                ) + usize::from(
                    structured_selection.serial_profiles
                        && preview.serial_profiles_snapshot.is_some(),
                ) + usize::from(
                    structured_selection.ble_profiles && preview.ble_profiles_snapshot.is_some(),
                ) + usize::from(
                    structured_selection.telnet_profiles
                        && preview.telnet_profiles_snapshot.is_some(),
                ) + usize::from(
                    structured_selection.mosh_profiles && preview.mosh_profiles_snapshot.is_some(),
                ) + usize::from(
                    structured_selection.et_profiles && preview.et_profiles_snapshot.is_some(),
                ) + usize::from(
                    structured_selection.sensitive_credentials
                        && preview.sensitive_credentials_entry.is_some(),
                ) + structured_selection
                    .app_settings_sections
                    .iter()
                    .filter(|section_id| preview.app_settings_entries.contains_key(*section_id))
                    .count()
                    + structured_selection
                        .plugin_ids
                        .iter()
                        .filter(|plugin_id| {
                            preview.plugin_settings_entries.contains_key(*plugin_id)
                        })
                        .count()
            }
            CloudSyncPendingPreview::Legacy { .. } => 1,
        };
    (rollback_units + import_units).max(1) as f64
}

pub fn history_summary_from_manifest(manifest: &StructuredManifest) -> CloudSyncHistorySummary {
    CloudSyncHistorySummary {
        connections: manifest
            .sections
            .connections
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        forwards: manifest
            .sections
            .forwards
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        quick_commands: manifest
            .sections
            .quick_commands
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        serial_profiles: manifest
            .sections
            .serial_profiles
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        container_profiles: manifest
            .sections
            .container_profiles
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        ble_profiles: manifest
            .sections
            .ble_profiles
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        telnet_profiles: manifest
            .sections
            .telnet_profiles
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        mosh_profiles: manifest
            .sections
            .mosh_profiles
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        et_profiles: manifest
            .sections
            .et_profiles
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        remote_desktop_profiles: manifest
            .sections
            .remote_desktop_profiles
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        sensitive_credentials: manifest
            .sections
            .sensitive_credentials
            .as_ref()
            .and_then(|entry| entry.record_count)
            .unwrap_or(0),
        has_app_settings: !manifest.sections.app_settings.is_empty(),
        plugin_settings_count: manifest.sections.plugin_settings.len(),
    }
}

pub fn history_summary_from_legacy_preview(preview: &LegacyPreview) -> CloudSyncHistorySummary {
    CloudSyncHistorySummary {
        connections: preview.metadata.num_connections,
        forwards: preview.preview.total_forwards,
        quick_commands: preview.metadata.quick_commands_count.unwrap_or(0),
        serial_profiles: preview.metadata.serial_profiles_count.unwrap_or(0),
        container_profiles: preview.metadata.container_profiles_count.unwrap_or(0),
        ble_profiles: 0,
        telnet_profiles: preview.metadata.telnet_profiles_count.unwrap_or(0),
        mosh_profiles: preview.metadata.mosh_profiles_count.unwrap_or(0),
        et_profiles: preview.preview.et_profiles_count,
        remote_desktop_profiles: 0,
        sensitive_credentials: preview.metadata.portable_secret_count.unwrap_or(0),
        has_app_settings: preview.preview.has_app_settings,
        plugin_settings_count: preview.preview.plugin_settings_count,
    }
}

pub fn has_cloud_sync_structured_conflict(
    dirty: &StructuredDirtySections,
    remote: Option<&StructuredSectionRevisions>,
    previous: Option<&StructuredSectionRevisions>,
) -> bool {
    let Some(previous) = previous else {
        return dirty.connections
            || dirty.forwards
            || dirty.quick_commands
            || dirty.serial_profiles
            || dirty.container_profiles
            || dirty.ble_profiles
            || dirty.telnet_profiles
            || dirty.mosh_profiles
            || dirty.et_profiles
            || dirty.sensitive_credentials
            || dirty.app_settings.values().any(|value| *value)
            || dirty.plugin_settings.values().any(|value| *value);
    };
    let remote = remote.cloned().unwrap_or_default();
    if dirty.connections && remote.connections != previous.connections {
        return true;
    }
    if dirty.forwards && remote.forwards != previous.forwards {
        return true;
    }
    if dirty.quick_commands && remote.quick_commands != previous.quick_commands {
        return true;
    }
    if dirty.serial_profiles && remote.serial_profiles != previous.serial_profiles {
        return true;
    }
    if dirty.container_profiles && remote.container_profiles != previous.container_profiles {
        return true;
    }
    if dirty.ble_profiles && remote.ble_profiles != previous.ble_profiles {
        return true;
    }
    if dirty.telnet_profiles && remote.telnet_profiles != previous.telnet_profiles {
        return true;
    }
    if dirty.mosh_profiles && remote.mosh_profiles != previous.mosh_profiles {
        return true;
    }
    if dirty.et_profiles && remote.et_profiles != previous.et_profiles {
        return true;
    }
    if dirty.sensitive_credentials && remote.sensitive_credentials != previous.sensitive_credentials
    {
        return true;
    }
    dirty.app_settings.iter().any(|(section_id, value)| {
        *value && remote.app_settings.get(section_id) != previous.app_settings.get(section_id)
    }) || dirty.plugin_settings.iter().any(|(plugin_id, value)| {
        *value && remote.plugin_settings.get(plugin_id) != previous.plugin_settings.get(plugin_id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CloudSyncPreviewRecord;
    use oxideterm_cloud_sync::{StructuredObjectEntry, create_manifest_base};
    use oxideterm_connections::SavedConnectionsSyncSnapshot;

    fn connection_record(name: &str) -> CloudSyncPreviewRecord {
        CloudSyncPreviewRecord {
            resource: "connection".to_string(),
            name: name.to_string(),
            action: "import".to_string(),
            reason_code: "new".to_string(),
            target_name: None,
        }
    }

    fn summary_with_connections(names: &[&str]) -> CloudSyncPreviewSummary {
        CloudSyncPreviewSummary {
            connections: names.len(),
            records: names.iter().map(|name| connection_record(name)).collect(),
            ..CloudSyncPreviewSummary::default()
        }
    }

    #[test]
    fn fresh_client_selects_empty_sections_and_local_only_connections() {
        let mut manifest = create_manifest_base(
            "remote-revision",
            "2026-08-21T00:00:00Z",
            "linux-device",
            SyncScope::default(),
        );
        manifest.sections.connections = Some(StructuredObjectEntry {
            revision: "empty-connections".to_string(),
            path: "objects/connections/empty.json".to_string(),
            record_count: Some(0),
            content_type: "application/json".to_string(),
        });
        let mut preview = CloudSyncPendingPreview::Structured(StructuredPreview {
            remote_metadata: Default::default(),
            manifest,
            connections_snapshot: Some(SavedConnectionsSyncSnapshot {
                plugin_profiles: Vec::new(),
                plugin_tombstones: Vec::new(),
                ssh_login_credentials: Vec::new(),
                totp_credentials: Vec::new(),
                local_terminal_profiles: Vec::new(),
                local_terminal_tombstones: Vec::new(),
                revision: "empty-connections".to_string(),
                exported_at: "2026-08-21T00:00:00Z".to_string(),
                records: Vec::new(),
            }),
            forwards_snapshot: None,
            quick_commands_snapshot_json: None,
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
        let selection = CloudSyncPreviewSelection::from_preview(&preview, ConflictStrategy::Merge);
        let CloudSyncPendingPreview::Structured(structured) = &preview else {
            unreachable!("fixture is structured");
        };
        let applied = selection.structured_selection(structured);

        assert!(selection.import_connections);
        assert!(applied.connections);
        assert!(structured_apply_covers_full_remote(
            &structured.manifest,
            &applied
        ));

        let CloudSyncPendingPreview::Structured(structured) = &mut preview else {
            unreachable!()
        };
        structured
            .connections_snapshot
            .as_mut()
            .unwrap()
            .local_terminal_profiles
            .push(
                serde_json::from_value(serde_json::json!({
                    "id": "local-project", "name": "Project", "cwd": "~/code",
                    "created_at": "2026-08-21T00:00:00Z", "updated_at": "2026-08-21T00:00:00Z"
                }))
                .unwrap(),
            );
        let mut selection =
            CloudSyncPreviewSelection::from_preview(&preview, ConflictStrategy::Merge);
        assert_eq!(
            selection.selected_connection_ids,
            BTreeSet::from(["local-project".to_owned()])
        );
        let CloudSyncPendingPreview::Structured(structured) = &preview else {
            unreachable!()
        };
        assert!(selection.structured_selection(structured).connections);
        selection.selected_connection_ids.clear();
        assert!(!selection.structured_selection(structured).connections);
    }

    #[test]
    fn legacy_preview_selection_tracks_partial_full_and_empty_selection() {
        let summary = summary_with_connections(&["Prod", "Staging"]);
        let mut selection = CloudSyncPreviewSelection {
            import_connections: true,
            selected_connection_names: BTreeSet::from(["Prod".to_string()]),
            conflict_strategy: ConflictStrategy::Rename,
            ..CloudSyncPreviewSelection::default()
        };

        assert_eq!(
            selection.selected_connection_names_for_import(&summary),
            Some(vec!["Prod".to_string()])
        );
        assert!(selection.can_apply(&summary));
        assert!(!legacy_apply_covers_full_remote(&summary, &selection));

        selection
            .selected_connection_names
            .insert("Staging".to_string());
        assert!(legacy_apply_covers_full_remote(&summary, &selection));

        selection.selected_connection_names.clear();
        assert_eq!(
            selection.selected_connection_names_for_import(&summary),
            Some(Vec::new())
        );
        assert!(!selection.can_apply(&summary));
        assert!(!legacy_apply_covers_full_remote(&summary, &selection));
    }

    #[test]
    fn legacy_import_options_preserve_selected_scope() {
        let summary = CloudSyncPreviewSummary {
            connections: 1,
            et_profiles: 1,
            sensitive_credentials: 1,
            records: vec![connection_record("Prod")],
            ..CloudSyncPreviewSummary::default()
        };
        let mut selection = CloudSyncPreviewSelection {
            import_sensitive_credentials: true,
            conflict_strategy: ConflictStrategy::Rename,
            ..CloudSyncPreviewSelection::default()
        };

        let options = cloud_sync_legacy_import_options(&summary, &selection);
        assert!(options.oxide_options.import_portable_secrets);
        assert!(!options.oxide_options.import_et_profiles);
        assert_eq!(options.oxide_options.selected_names, Some(Vec::new()));

        selection.import_sensitive_credentials = false;
        let options = cloud_sync_legacy_import_options(&summary, &selection);
        assert!(!options.oxide_options.import_portable_secrets);
        assert!(!options.oxide_options.import_remote_desktop_profiles);
        assert!(!options.oxide_options.import_standalone_sftp_profiles);
        selection.import_connections = true;
        selection.import_remote_desktop_profiles = true;
        selection.import_et_profiles = true;
        selection
            .selected_connection_names
            .insert("Prod".to_owned());
        let options = cloud_sync_legacy_import_options(&summary, &selection);
        assert!(options.oxide_options.import_et_profiles);
        assert_eq!(options.oxide_options.selected_names, None);
        assert!(options.oxide_options.import_remote_desktop_profiles);
        assert!(options.oxide_options.import_standalone_sftp_profiles);
    }
}
