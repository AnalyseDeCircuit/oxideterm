// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl CloudSyncOperationService {
    pub fn apply_structured_preview(
        &self,
        connection_store: &mut ConnectionStore,
        forwarding_registry: &ForwardingRegistry,
        settings_store: &mut SettingsStore,
        _settings: &CloudSyncSettings,
        mut preview: StructuredPreview,
        selection: StructuredApplySelection,
        conflict_strategy: ConflictStrategy,
        sync_password: Option<&str>,
        progress: Option<&mut dyn CloudSyncProgressSink>,
    ) -> Result<Option<ApplyStructuredPreviewOutcome>> {
        let Some(_permit) = self
            .guard
            .begin(CloudSyncOperationKind::ApplyPreview, false)?
        else {
            return Ok(None);
        };
        let mut noop = |_| {};
        let progress = progress.unwrap_or(&mut noop);
        let app_settings_entry_ids = selection
            .app_settings_sections
            .iter()
            .filter(|section_id| preview.app_settings_entries.contains_key(*section_id))
            .cloned()
            .collect::<Vec<_>>();
        let plugin_entry_ids = selection
            .plugin_ids
            .iter()
            .filter(|plugin_id| preview.plugin_settings_entries.contains_key(*plugin_id))
            .cloned()
            .collect::<Vec<_>>();
        let apply_quick_commands =
            selection.quick_commands && preview.quick_commands_snapshot_json.is_some();
        let apply_serial_profiles =
            selection.serial_profiles && preview.serial_profiles_snapshot.is_some();
        let apply_container_profiles =
            selection.container_profiles && preview.container_profiles_snapshot.is_some();
        let apply_ble_profiles = selection.ble_profiles && preview.ble_profiles_snapshot.is_some();
        let apply_telnet_profiles =
            selection.telnet_profiles && preview.telnet_profiles_snapshot.is_some();
        let apply_mosh_profiles =
            selection.mosh_profiles && preview.mosh_profiles_snapshot.is_some();
        let apply_et_profiles = selection.et_profiles && preview.et_profiles_snapshot.is_some();
        let apply_standalone_sftp_profiles =
            selection.connections && preview.standalone_sftp_profiles_snapshot.is_some();
        let apply_remote_desktop_profiles =
            selection.remote_desktop_profiles && preview.remote_desktop_profiles_snapshot.is_some();
        let apply_sensitive_credentials =
            selection.sensitive_credentials && preview.sensitive_credentials_entry.is_some();
        let needs_password = !app_settings_entry_ids.is_empty() || !plugin_entry_ids.is_empty();
        let needs_password = needs_password || apply_sensitive_credentials;
        let sync_password = if needs_password {
            Some(required_sync_password(sync_password)?)
        } else {
            None
        };
        let mut decryption_context = sync_password
            .map(OxideBatchDecryptionContext::new)
            .transpose()
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;

        let total = (app_settings_entry_ids.len()
            + plugin_entry_ids.len()
            + usize::from(selection.connections && preview.connections_snapshot.is_some())
            + usize::from(selection.forwards && preview.forwards_snapshot.is_some())
            + usize::from(apply_quick_commands)
            + usize::from(apply_serial_profiles)
            + usize::from(apply_container_profiles)
            + usize::from(apply_ble_profiles)
            + usize::from(apply_telnet_profiles)
            + usize::from(apply_mosh_profiles)
            + usize::from(apply_et_profiles)
            + usize::from(apply_standalone_sftp_profiles)
            + usize::from(apply_remote_desktop_profiles)
            + usize::from(apply_sensitive_credentials))
        .max(1);
        report_progress(progress, CloudSyncProgressStage::Importing, 0, total);

        let mut completed = 0usize;
        let content_summary = CloudSyncHistorySummary {
            connections: preview
                .connections_snapshot
                .as_ref()
                .map(|snapshot| snapshot.record_count())
                .unwrap_or(0),
            forwards: preview
                .forwards_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            quick_commands: preview
                .quick_commands_snapshot_json
                .as_deref()
                .and_then(|json| {
                    oxideterm_quick_commands::decode_snapshot_json(json)
                        .ok()
                        .map(|snapshot| snapshot.commands.len())
                })
                .unwrap_or(0),
            serial_profiles: preview
                .serial_profiles_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            container_profiles: preview
                .container_profiles_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            ble_profiles: preview
                .ble_profiles_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            telnet_profiles: preview
                .telnet_profiles_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            mosh_profiles: preview
                .mosh_profiles_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            et_profiles: preview
                .et_profiles_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            remote_desktop_profiles: preview
                .remote_desktop_profiles_snapshot
                .as_ref()
                .map(|snapshot| snapshot.records.len())
                .unwrap_or(0),
            sensitive_credentials: preview
                .sensitive_credentials_preview
                .as_ref()
                .map(|preview| preview.total_connections + preview.portable_secret_count)
                .unwrap_or(0),
            has_app_settings: !preview.app_settings_entries.is_empty(),
            plugin_settings_count: preview
                .plugin_settings_counts
                .values()
                .copied()
                .sum::<usize>()
                .max(preview.plugin_settings_entries.len()),
        };
        let mut app_settings_snapshots = std::collections::BTreeMap::new();
        let mut plugin_settings_snapshot = Vec::new();
        let mut sensitive_credentials_envelope = None;
        if let Some(decryption_context) = decryption_context.as_mut() {
            if apply_sensitive_credentials {
                if let Some(bytes) = preview.sensitive_credentials_entry.as_ref() {
                    let envelope = apply_oxide_import_with_options_with_context_and_progress(
                        connection_store,
                        bytes,
                        decryption_context,
                        OxideImportOptions {
                            selected_names: Some(if selection.connections {
                                preview
                                    .connections_snapshot
                                    .as_ref()
                                    .map(|snapshot| {
                                        snapshot
                                            .records
                                            .iter()
                                            .filter_map(|record| {
                                                record
                                                    .payload
                                                    .as_ref()
                                                    .map(|payload| payload.name.clone())
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default()
                            } else {
                                Vec::new()
                            }),
                            selected_forward_ids: None,
                            conflict_strategy: ImportConflictStrategy::Merge,
                            import_forwards: false,
                            import_serial_profiles: false,
                            import_container_profiles: false,
                            import_telnet_profiles: false,
                            import_mosh_profiles: false,
                            import_et_profiles: false,
                            import_standalone_sftp_profiles: false,
                            import_remote_desktop_profiles: false,
                            import_ble_profiles: false,
                            import_portable_secrets: true,
                            defer_totp_secrets: true,
                            restore_managed_keys: true,
                            restore_managed_key_passphrases: true,
                        },
                        |stage, current, import_total| {
                            let fraction = fractional_import_progress(current, import_total);
                            report_fractional_progress(
                                progress,
                                host_import_progress_stage(stage, false),
                                (completed as f64 + fraction).min(total as f64),
                                total as f64,
                            );
                        },
                    )
                    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                    sensitive_credentials_envelope = Some(envelope);
                    completed += 1;
                    report_progress(
                        progress,
                        CloudSyncProgressStage::Importing,
                        completed,
                        total,
                    );
                }
            }
            for section_id in &app_settings_entry_ids {
                let Some(bytes) = preview.app_settings_entries.get(section_id) else {
                    continue;
                };
                let envelope = apply_oxide_import_with_options_with_context_and_progress(
                    connection_store,
                    bytes,
                    decryption_context,
                    OxideImportOptions {
                        selected_names: Some(Vec::new()),
                        selected_forward_ids: None,
                        conflict_strategy: ImportConflictStrategy::Replace,
                        import_forwards: false,
                        import_portable_secrets: false,
                        ..OxideImportOptions::default()
                    },
                    |stage, current, import_total| {
                        let fraction = fractional_import_progress(current, import_total);
                        report_fractional_progress(
                            progress,
                            host_import_progress_stage(stage, false),
                            (completed as f64 + fraction).min(total as f64),
                            total as f64,
                        );
                    },
                )
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                if let Some(app_settings_json) = envelope.app_settings_json {
                    app_settings_snapshots.insert(section_id.clone(), app_settings_json);
                }
                completed += 1;
                report_progress(
                    progress,
                    CloudSyncProgressStage::Importing,
                    completed,
                    total,
                );
            }

            for plugin_id in &plugin_entry_ids {
                let Some(bytes) = preview.plugin_settings_entries.get(plugin_id) else {
                    continue;
                };
                let envelope = apply_oxide_import_with_options_with_context_and_progress(
                    connection_store,
                    bytes,
                    decryption_context,
                    OxideImportOptions {
                        selected_names: Some(Vec::new()),
                        selected_forward_ids: None,
                        conflict_strategy: ImportConflictStrategy::Replace,
                        import_forwards: false,
                        import_portable_secrets: false,
                        ..OxideImportOptions::default()
                    },
                    |stage, current, import_total| {
                        let fraction = fractional_import_progress(current, import_total);
                        report_fractional_progress(
                            progress,
                            host_import_progress_stage(stage, false),
                            (completed as f64 + fraction).min(total as f64),
                            total as f64,
                        );
                    },
                )
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                plugin_settings_snapshot.extend(envelope.plugin_settings);
                completed += 1;
                report_progress(
                    progress,
                    CloudSyncProgressStage::Importing,
                    completed,
                    total,
                );
            }
        }

        let requires_upload_after_merge = merge_structured_preview_fields(
            connection_store,
            forwarding_registry,
            settings_store,
            &mut preview,
            &selection,
            &conflict_strategy,
        )?;

        let mut credential_selection = oxideterm_connections::CredentialSyncSelection::default();
        if selection.connections {
            credential_selection.ssh_login_ids = preview
                .connections_snapshot
                .iter()
                .flat_map(|snapshot| {
                    snapshot
                        .ssh_login_credentials
                        .iter()
                        .map(|item| item.id.clone())
                })
                .collect();
            credential_selection.plugin_connection_ids = preview
                .connections_snapshot
                .as_ref()
                .into_iter()
                .flat_map(|s| &s.plugin_profiles)
                .map(|p| p.id.clone())
                .collect();
            credential_selection.connection_ids = preview
                .connections_snapshot
                .as_ref()
                .into_iter()
                .flat_map(|s| &s.records)
                .map(|p| p.id.clone())
                .collect();
            credential_selection.sftp_ids = preview
                .standalone_sftp_profiles_snapshot
                .as_ref()
                .into_iter()
                .flat_map(|s| &s.records)
                .map(|p| p.id.clone())
                .collect();
            credential_selection.ftp_ids = preview
                .standalone_sftp_profiles_snapshot
                .as_ref()
                .and_then(|s| s.ftp.as_ref())
                .into_iter()
                .flat_map(|s| &s.records)
                .map(|p| p.id.clone())
                .collect();
        }
        if selection.mosh_profiles {
            credential_selection.mosh_ids = preview
                .mosh_profiles_snapshot
                .as_ref()
                .into_iter()
                .flat_map(|s| &s.records)
                .map(|p| p.id.clone())
                .collect();
        }
        if selection.et_profiles {
            credential_selection.et_ids = preview
                .et_profiles_snapshot
                .as_ref()
                .into_iter()
                .flat_map(|s| &s.records)
                .map(|p| p.id.clone())
                .collect();
        }
        if selection.telnet_profiles {
            credential_selection.telnet_ids = preview
                .telnet_profiles_snapshot
                .as_ref()
                .into_iter()
                .flat_map(|s| &s.records)
                .map(|p| p.id.clone())
                .collect();
        }
        if selection.remote_desktop_profiles {
            credential_selection.remote_desktop_ids = preview
                .remote_desktop_profiles_snapshot
                .as_ref()
                .into_iter()
                .flat_map(|s| &s.records)
                .map(|p| p.id.clone())
                .collect();
        }
        credential_selection.global_proxy = selection
            .app_settings_sections
            .iter()
            .any(|section| section == "network");
        let mut profile_credentials = crate::credentials::ProfileCredentialImport {
            secrets: Vec::new(),
            selection: credential_selection,
            summary: Default::default(),
        };
        if let Some(envelope) = sensitive_credentials_envelope.as_mut() {
            let mut other_secrets = Vec::new();
            for secret in envelope.portable_secrets.drain(..) {
                if oxideterm_connections::is_profile_credential(&secret) {
                    profile_credentials.secrets.push(secret);
                } else {
                    other_secrets.push(secret);
                }
            }
            envelope.portable_secrets = other_secrets;
        }

        let connections_snapshot = if selection.connections {
            preview.connections_snapshot
        } else {
            None
        };
        let forwards_snapshot = if selection.forwards {
            preview.forwards_snapshot
        } else {
            None
        };
        let quick_commands_snapshot_json = if selection.quick_commands {
            preview.quick_commands_snapshot_json
        } else {
            None
        };
        let serial_profiles_snapshot = if selection.serial_profiles {
            preview.serial_profiles_snapshot
        } else {
            None
        };
        let container_profiles_snapshot = if selection.container_profiles {
            preview.container_profiles_snapshot
        } else {
            None
        };
        let ble_profiles_snapshot = if selection.ble_profiles {
            preview.ble_profiles_snapshot
        } else {
            None
        };
        let telnet_profiles_snapshot = if selection.telnet_profiles {
            preview.telnet_profiles_snapshot
        } else {
            None
        };
        let mosh_profiles_snapshot = if selection.mosh_profiles {
            preview.mosh_profiles_snapshot
        } else {
            None
        };
        let et_profiles_snapshot = if selection.et_profiles {
            preview.et_profiles_snapshot
        } else {
            None
        };
        let standalone_sftp_profiles_snapshot = if selection.connections {
            preview.standalone_sftp_profiles_snapshot
        } else {
            None
        };
        let mut remote_desktop_profiles_snapshot = if selection.remote_desktop_profiles {
            preview.remote_desktop_profiles_snapshot
        } else {
            None
        };
        if let Some(snapshot) = remote_desktop_profiles_snapshot.as_mut() {
            preserve_local_remote_desktop_credential_refs(snapshot, connection_store);
        }
        let connection_conflict_strategy = match conflict_strategy {
            ConflictStrategy::Skip => SavedConnectionsConflictStrategy::Skip,
            ConflictStrategy::Replace => SavedConnectionsConflictStrategy::Replace,
            ConflictStrategy::Merge | ConflictStrategy::Rename => {
                SavedConnectionsConflictStrategy::Merge
            }
        };
        let applied = crate::service::apply_structured_snapshots_with_credentials(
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
            et_profiles_snapshot,
            standalone_sftp_profiles_snapshot,
            remote_desktop_profiles_snapshot,
            app_settings_snapshots,
            plugin_settings_snapshot,
            connection_conflict_strategy,
            apply_sensitive_credentials.then_some(&mut profile_credentials),
        )?;
        if let Some(envelope) = sensitive_credentials_envelope.as_mut() {
            envelope.restored_profile_credentials = profile_credentials.summary.restored;
            envelope.cleared_profile_credentials = profile_credentials.summary.cleared;
            envelope.skipped_profile_credentials = profile_credentials.summary.skipped;
        }
        completed += usize::from(applied.connections.is_some())
            + usize::from(applied.forwards.is_some())
            + usize::from(apply_quick_commands)
            + usize::from(apply_serial_profiles)
            + usize::from(apply_container_profiles)
            + usize::from(apply_ble_profiles)
            + usize::from(apply_telnet_profiles)
            + usize::from(apply_mosh_profiles)
            + usize::from(apply_et_profiles)
            + usize::from(apply_standalone_sftp_profiles)
            + usize::from(apply_remote_desktop_profiles);
        report_progress(
            progress,
            CloudSyncProgressStage::Importing,
            completed.min(total),
            total,
        );

        let local_snapshot = build_local_snapshot(
            connection_store,
            forwarding_registry,
            settings_store,
            None,
            None,
        )?;
        report_progress(progress, CloudSyncProgressStage::Done, total, total);

        let applied_selection = StructuredApplySelection {
            connections: applied.connections.as_ref().is_some_and(|outcome| {
                outcome.result.skipped == 0 && outcome.result.conflicts == 0
            }),
            forwards: applied
                .forwards
                .as_ref()
                .is_some_and(|outcome| outcome.skipped == 0),
            quick_commands: apply_quick_commands,
            serial_profiles: apply_serial_profiles,
            container_profiles: apply_container_profiles,
            ble_profiles: apply_ble_profiles,
            telnet_profiles: apply_telnet_profiles,
            mosh_profiles: apply_mosh_profiles,
            et_profiles: apply_et_profiles,
            remote_desktop_profiles: apply_remote_desktop_profiles,
            sensitive_credentials: apply_sensitive_credentials,
            app_settings_sections: app_settings_entry_ids,
            plugin_ids: plugin_entry_ids,
        };

        Ok(Some(ApplyStructuredPreviewOutcome {
            local_snapshot,
            applied,
            sensitive_credentials_envelope,
            content_summary,
            manifest: preview.manifest,
            remote_metadata: preview.remote_metadata,
            selection: applied_selection,
            requires_upload_after_merge,
        }))
    }

    pub fn apply_legacy_preview(
        &self,
        connection_store: &mut ConnectionStore,
        _settings: &CloudSyncSettings,
        preview: &LegacyPreview,
        sync_password: Option<&str>,
        import_connections: bool,
        selected_connection_names: Option<Vec<String>>,
        import_forwards: bool,
        import_portable_secrets: bool,
        conflict_strategy: ConflictStrategy,
        progress: Option<&mut dyn CloudSyncProgressSink>,
    ) -> Result<Option<ApplyLegacyPreviewOutcome>> {
        self.apply_legacy_preview_with_options(
            connection_store,
            preview,
            sync_password,
            OxideImportOptions {
                selected_names: legacy_preview_selected_names(
                    import_connections,
                    selected_connection_names,
                ),
                conflict_strategy: import_strategy_from_cloud(conflict_strategy),
                import_forwards,
                import_portable_secrets,
                ..OxideImportOptions::default()
            },
            progress,
        )
    }

    pub fn apply_legacy_preview_with_options(
        &self,
        connection_store: &mut ConnectionStore,
        preview: &LegacyPreview,
        sync_password: Option<&str>,
        options: OxideImportOptions,
        progress: Option<&mut dyn CloudSyncProgressSink>,
    ) -> Result<Option<ApplyLegacyPreviewOutcome>> {
        let Some(_permit) = self
            .guard
            .begin(CloudSyncOperationKind::ApplyPreview, false)?
        else {
            return Ok(None);
        };
        let mut noop = |_| {};
        let progress = progress.unwrap_or(&mut noop);
        let total = 1.0;
        report_fractional_progress(progress, CloudSyncProgressStage::Importing, 0.0, total);
        let password = required_sync_password(sync_password)?;
        let mut import_progress = |stage: &str, current: usize, total: usize| {
            report_fractional_progress(
                progress,
                host_import_progress_stage(stage, false),
                fractional_import_progress(current, total),
                1.0,
            );
        };
        let envelope = apply_oxide_import_with_options_with_progress(
            connection_store,
            &preview.bytes,
            password,
            options,
            &mut import_progress,
        )
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        report_fractional_progress(progress, CloudSyncProgressStage::Done, total, total);
        Ok(Some(ApplyLegacyPreviewOutcome { envelope }))
    }
}
