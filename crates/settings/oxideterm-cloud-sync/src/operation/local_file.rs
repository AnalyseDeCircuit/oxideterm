// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[derive(Default)]
pub struct LocalForwardSelection {
    pub unselected_owners: BTreeMap<String, String>,
    pub orphaned_rules: BTreeMap<String, String>,
    ready: Vec<(String, oxideterm_forwarding::PersistedForward)>,
}

impl LocalForwardSelection {
    pub fn review(
        connections: &ConnectionStore,
        forwarding: &ForwardingRegistry,
        scope: &crate::SyncScope,
        filter: &StructuredUploadItemFilter,
    ) -> Self {
        let mut selection = Self::default();
        if !scope.sync_forwards {
            return selection;
        }
        let forwards = forwarding.saved_forwards_for_local_export();
        if forwards.is_empty() {
            return selection;
        }
        // The archive embeds rules in SSH connections, not in plugin profiles.
        let owners: BTreeMap<_, _> = connections
            .connections()
            .iter()
            .map(|connection| (connection.id.as_str(), connection.name.as_str()))
            .collect();
        for mut forward in forwards {
            if filter
                .forward_ids
                .as_ref()
                .is_some_and(|ids| !ids.contains(&forward.id))
            {
                continue;
            }
            let owner = forward.owner_connection_id.take().unwrap_or_default();
            if let Some(name) = owners.get(owner.as_str()) {
                if scope.sync_connections
                    && filter
                        .connection_ids
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&owner))
                {
                    selection.ready.push((owner, forward));
                } else {
                    selection
                        .unselected_owners
                        .insert(owner, (*name).to_owned());
                }
            } else {
                let name = forward
                    .tunnel
                    .as_ref()
                    .map(|tunnel| tunnel.name.as_str())
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(&forward.rule.description);
                let mut label = format!("{}:{}", forward.rule.bind_address, forward.rule.bind_port);
                if !name.trim().is_empty() {
                    label = format!("{name} · {label}");
                }
                if !owner.is_empty() {
                    label.push_str(&format!(" → {owner}"));
                }
                selection.orphaned_rules.insert(forward.id, label);
            }
        }
        selection
    }

    /// Restrict this export only. A new or changed orphan needs its own confirmation.
    pub fn skip_confirmed_orphans(
        &self,
        confirmed: &BTreeMap<String, String>,
        filter: &mut StructuredUploadItemFilter,
    ) -> bool {
        if !self.unselected_owners.is_empty() || &self.orphaned_rules != confirmed {
            return false;
        }
        filter.forward_ids = Some(self.ready.iter().map(|(_, rule)| rule.id.clone()).collect());
        true
    }
}

impl CloudSyncOperationService {
    /// Local archives use the same scope and item selection as remote uploads.
    pub fn export_local_file(
        &self,
        connections: &ConnectionStore,
        forwarding: &ForwardingRegistry,
        settings: &SettingsStore,
        password: &str,
        scope: &crate::SyncScope,
        filter: &StructuredUploadItemFilter,
        mut secrets: Vec<EncryptedPortableSecret>,
    ) -> Result<Vec<u8>> {
        let Some(_permit) = self.guard.begin(CloudSyncOperationKind::Upload, false)? else {
            unreachable!()
        };
        let forwards = LocalForwardSelection::review(connections, forwarding, scope, filter);
        if !forwards.unselected_owners.is_empty() || !forwards.orphaned_rules.is_empty() {
            bail!("local_forward_requires_connection");
        }
        let ids = connections
            .connections()
            .iter()
            .filter(|connection| {
                scope.sync_connections
                    && filter
                        .connection_ids
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&connection.id))
            })
            .map(|connection| connection.id.clone())
            .chain(
                connections
                    .plugin_profiles()
                    .iter()
                    .filter(|profile| {
                        scope.sync_connections
                            && filter
                                .connection_ids
                                .as_ref()
                                .is_none_or(|ids| ids.contains(&profile.id))
                    })
                    .map(|profile| profile.id.clone()),
            )
            .collect::<Vec<_>>();
        let mut options = OxideExportOptions {
            include_passwords: scope.sync_sensitive_credentials,
            include_key_passphrases: scope.sync_sensitive_credentials,
            include_managed_keys: scope.sync_sensitive_credentials,
            include_managed_key_passphrases: scope.sync_sensitive_credentials,
            ..OxideExportOptions::default()
        };
        if scope.sync_sensitive_credentials {
            secrets.extend(crate::credentials::export_profile_credentials(
                connections,
                settings.settings(),
                scope,
                filter,
            )?);
            options.portable_secrets = secrets;
        }
        if scope.sync_app_settings {
            options.app_settings_json = Some(export_oxide_settings_snapshot_json(
                settings.settings(),
                Some(&scope.app_settings_sections.iter().cloned().collect()),
                scope.include_local_terminal_env_vars,
            )?);
        }
        if scope.sync_plugin_settings {
            options.plugin_settings = crate::plugin_settings::load_plugin_settings(settings.path())
                .map_err(anyhow::Error::msg)?
                .into_iter()
                .filter(|setting| {
                    crate::plugin_settings::plugin_id_from_setting_storage_key(&setting.storage_key)
                        .is_some_and(|id| {
                            !crate::get_syncable_plugin_ids(std::slice::from_ref(&id)).is_empty()
                                && scope
                                    .plugin_ids
                                    .as_ref()
                                    .is_none_or(|ids| ids.contains(&id))
                        })
                })
                .collect();
        }
        if scope.sync_quick_commands {
            let mut json = oxideterm_quick_commands::export_snapshot_json(settings.path())
                .map_err(anyhow::Error::msg)?;
            filter_quick_commands_snapshot_json(&mut json, filter.quick_command_ids.as_ref());
            options.quick_commands_json = Some(json);
        }
        if scope.sync_serial_profiles {
            let mut snapshot = connections.export_serial_profiles_snapshot()?;
            filter_serial_profiles_snapshot(&mut snapshot, filter.serial_profile_ids.as_ref());
            options.serial_profiles_json = Some(serde_json::to_string(&snapshot)?);
        }
        if scope.sync_container_profiles {
            let mut snapshot = connections.export_container_profiles_snapshot()?;
            filter_container_profiles_snapshot(
                &mut snapshot,
                filter.container_profile_ids.as_ref(),
            );
            options.container_profiles_json = Some(serde_json::to_string(&snapshot)?);
        }
        if scope.sync_telnet_profiles {
            let mut snapshot = connections.export_telnet_profiles_snapshot()?;
            filter_telnet_profiles_snapshot(&mut snapshot, filter.telnet_profile_ids.as_ref());
            options.telnet_profiles_json = Some(serde_json::to_string(&snapshot)?);
        }
        if scope.sync_ble_profiles {
            let mut snapshot = connections.export_ble_profiles_snapshot()?;
            filter_ble_profiles_snapshot(&mut snapshot, filter.ble_profile_ids.as_ref());
            options.ble_profiles_json = Some(serde_json::to_string(&snapshot)?);
        }
        if scope.sync_mosh_profiles {
            let mut snapshot = connections.export_mosh_profiles_snapshot()?;
            filter_mosh_profiles_snapshot(&mut snapshot, filter.mosh_profile_ids.as_ref());
            options.mosh_profiles_json = Some(serde_json::to_string(&snapshot)?);
        }
        if scope.sync_et_profiles {
            let mut snapshot = connections.export_et_profiles_snapshot()?;
            filter_et_profiles_snapshot(&mut snapshot, filter.et_profile_ids.as_ref());
            options.et_profiles_snapshot = Some(snapshot);
        }
        if scope.sync_connections {
            let mut snapshot = connections.export_standalone_sftp_profiles_snapshot()?;
            filter_standalone_sftp_deletions(&mut snapshot, filter.connection_ids.as_ref());
            options.standalone_sftp_profiles_json = Some(serde_json::to_string(&snapshot)?);
        }
        if scope.sync_remote_desktop_profiles {
            let mut snapshot = connections.export_remote_desktop_profiles_snapshot()?;
            filter_remote_desktop_profiles_snapshot(
                &mut snapshot,
                filter.remote_desktop_profile_ids.as_ref(),
            );
            options.remote_desktop_profiles_json = Some(serde_json::to_string(&snapshot)?);
        }
        if scope.sync_forwards {
            options.forwards = forwards
                .ready
                .into_iter()
                .map(
                    |(owner, forward)| oxideterm_connections::oxide_file::OxideForwardRecord {
                        id: Some(forward.id),
                        connection_id: owner,
                        forward_type: match forward.forward_type {
                            oxideterm_forwarding::ForwardType::Local => "local",
                            oxideterm_forwarding::ForwardType::Remote => "remote",
                            oxideterm_forwarding::ForwardType::Dynamic => "dynamic",
                        }
                        .into(),
                        bind_address: forward.rule.bind_address,
                        bind_port: forward.rule.bind_port,
                        target_host: forward.rule.target_host,
                        target_port: forward.rule.target_port,
                        description: Some(forward.rule.description),
                        auto_start: forward.auto_start,
                        tunnel: forward.tunnel.map(|profile| {
                            oxideterm_connections::oxide_file::OxideTunnelProfile {
                                name: profile.name,
                                group: profile.group,
                                connect_on_startup: profile.connect_on_startup,
                            }
                        }),
                    },
                )
                .collect();
        }
        oxideterm_connections::oxide_file::export_connections_to_oxide(
            connections,
            &ids,
            password,
            options,
        )
        .map_err(|error| anyhow::anyhow!(error.to_string()))
    }

    pub fn preview_local_file(
        &self,
        connections: &ConnectionStore,
        bytes: Vec<u8>,
        password: &str,
        strategy: ConflictStrategy,
    ) -> Result<LegacyPreview> {
        let Some(_permit) = self.guard.begin(CloudSyncOperationKind::Pull, false)? else {
            unreachable!()
        };
        let preview = preview_oxide_import_with_progress(
            connections,
            &bytes,
            password,
            import_strategy_from_cloud(strategy),
            |_, _, _| {},
        )
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let metadata = preview.metadata.clone();
        Ok(LegacyPreview {
            bytes: bytes.into(),
            metadata,
            preview: preview.into(),
            remote_metadata: RemoteMetadata::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_file_scope_and_selection_restore_only_selected_profiles() {
        let directory =
            std::env::temp_dir().join(format!("oxide-local-file-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut source = ConnectionStore::load(directory.join("source.json")).unwrap();
        let now = Utc::now();
        for id in ["plugin-kept", "plugin-excluded"] {
            source
                .save_plugin_profile(oxideterm_connections::PluginConnectionProfile {
                    id: id.into(),
                    plugin_id: "not.installed".into(),
                    type_id: "custom".into(),
                    name: id.into(),
                    group: None,
                    config: [("future/options".into(), serde_json::json!({"enabled":true}))].into(),
                    credential_refs: Default::default(),
                    created_at: now,
                    updated_at: now,
                    last_used_at: None,
                })
                .unwrap();
        }
        let sftp = oxideterm_connections::StandaloneSftpProfile::new(
            "Files",
            "files.test",
            22,
            "ops",
            oxideterm_connections::SavedAuth::Agent,
        );
        source
            .apply_standalone_sftp_profiles_snapshot(StandaloneSftpProfilesSyncSnapshot {
                revision: "files".into(),
                exported_at: Utc::now().to_rfc3339(),
                records: vec![sftp],
                tombstones: Vec::new(),
                ftp: None,
            })
            .unwrap();
        let first = oxideterm_connections::RemoteDesktopProfile::new(
            "Keep",
            serde_json::from_str("\"vnc\"").unwrap(),
            "keep.test",
            5900,
        );
        let second = oxideterm_connections::RemoteDesktopProfile::new(
            "Exclude",
            serde_json::from_str("\"vnc\"").unwrap(),
            "exclude.test",
            5900,
        );
        let filter = StructuredUploadItemFilter {
            connection_ids: Some(["plugin-kept".into()].into()),
            remote_desktop_profile_ids: Some([first.id.clone()].into_iter().collect()),
            ..Default::default()
        };
        source
            .apply_remote_desktop_profiles_snapshot(RemoteDesktopProfilesSyncSnapshot {
                revision: "desktops".into(),
                exported_at: Utc::now().to_rfc3339(),
                records: vec![first, second],
                tombstones: Vec::new(),
            })
            .unwrap();
        let settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
        source
            .upsert_ftp_profile(oxideterm_connections::SaveFtpProfileRequest {
                profile: oxideterm_connections::FtpProfile::new(
                    "FTP files".into(),
                    "ftp.test".into(),
                    "backup".into(),
                    oxideterm_connections::FtpSecurity::ExplicitTls,
                ),
                password: None,
                clear_password: false,
            })
            .unwrap();
        let service = CloudSyncOperationService::new();
        for include_connections in [true, false] {
            let scope = crate::SyncScope {
                sync_connections: include_connections,
                sync_app_settings: false,
                sync_plugin_settings: false,
                ..Default::default()
            };
            let bytes = service
                .export_local_file(
                    &source,
                    &ForwardingRegistry::new(),
                    &settings,
                    "test archive password",
                    &scope,
                    &filter,
                    Vec::new(),
                )
                .unwrap();
            let preview = service
                .preview_local_file(
                    &source,
                    bytes.clone(),
                    "test archive password",
                    ConflictStrategy::Merge,
                )
                .unwrap();
            assert_eq!(preview.metadata.remote_desktop_profiles_count, Some(1));
            assert_eq!(
                preview.metadata.standalone_sftp_profiles_count.unwrap_or(0),
                2 * usize::from(include_connections)
            );
            assert!(!preview.preview.has_app_settings);
            assert_eq!(
                preview.metadata.connection_names,
                if include_connections {
                    vec!["plugin-kept"]
                } else {
                    vec![]
                }
            );
            let mut target =
                ConnectionStore::load(directory.join(format!("target-{include_connections}.json")))
                    .unwrap();
            oxideterm_connections::oxide_file::apply_oxide_import_with_options(
                &mut target,
                &bytes,
                "test archive password",
                OxideImportOptions::default(),
            )
            .unwrap();
            assert_eq!(
                target
                    .plugin_profiles()
                    .iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>(),
                if include_connections {
                    vec!["plugin-kept"]
                } else {
                    vec![]
                }
            );
            if include_connections {
                assert_eq!(
                    target.plugin_profiles()[0].config["future/options"],
                    serde_json::json!({"enabled":true})
                );
            }
            assert_eq!(
                target
                    .remote_desktop_profiles()
                    .iter()
                    .map(|profile| profile.host.as_str())
                    .collect::<Vec<_>>(),
                ["keep.test"]
            );
            assert_eq!(
                target
                    .standalone_sftp_profiles()
                    .iter()
                    .map(|profile| profile.host.as_str())
                    .collect::<Vec<_>>(),
                if include_connections {
                    vec!["files.test"]
                } else {
                    vec![]
                }
            );
            assert_eq!(
                target
                    .ftp_profiles()
                    .iter()
                    .map(|p| p.host.as_str())
                    .collect::<Vec<_>>(),
                if include_connections {
                    vec!["ftp.test"]
                } else {
                    vec![]
                }
            );
        }
        std::fs::remove_dir_all(directory).unwrap();
    }
}
