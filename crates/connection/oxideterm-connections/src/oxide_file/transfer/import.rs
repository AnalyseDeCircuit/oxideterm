pub fn apply_oxide_import(
    store: &mut ConnectionStore,
    bytes: &[u8],
    password: &str,
    strategy: ImportConflictStrategy,
) -> Result<ImportResultEnvelope, OxideFileError> {
    apply_oxide_import_with_options(
        store,
        bytes,
        password,
        OxideImportOptions {
            conflict_strategy: strategy,
            ..OxideImportOptions::default()
        },
    )
}

pub fn apply_oxide_import_with_options(
    store: &mut ConnectionStore,
    bytes: &[u8],
    password: &str,
    options: OxideImportOptions,
) -> Result<ImportResultEnvelope, OxideFileError> {
    apply_oxide_import_with_options_inner(store, bytes, Some(password), options, None, None)
}

pub fn apply_oxide_import_with_options_with_progress<F>(
    store: &mut ConnectionStore,
    bytes: &[u8],
    password: &str,
    options: OxideImportOptions,
    mut on_progress: F,
) -> Result<ImportResultEnvelope, OxideFileError>
where
    F: FnMut(&str, usize, usize),
{
    apply_oxide_import_with_options_inner(
        store,
        bytes,
        Some(password),
        options,
        None,
        Some(&mut on_progress),
    )
}

pub fn apply_oxide_import_with_options_with_context_and_progress<F>(
    store: &mut ConnectionStore,
    bytes: &[u8],
    decryption_context: &mut OxideBatchDecryptionContext,
    options: OxideImportOptions,
    mut on_progress: F,
) -> Result<ImportResultEnvelope, OxideFileError>
where
    F: FnMut(&str, usize, usize),
{
    apply_oxide_import_with_options_inner(
        store,
        bytes,
        None,
        options,
        Some(decryption_context),
        Some(&mut on_progress),
    )
}

fn apply_oxide_import_with_options_inner(
    store: &mut ConnectionStore,
    bytes: &[u8],
    password: Option<&str>,
    options: OxideImportOptions,
    decryption_context: Option<&mut OxideBatchDecryptionContext>,
    mut on_progress: Option<&mut dyn FnMut(&str, usize, usize)>,
) -> Result<ImportResultEnvelope, OxideFileError> {
    const APPLY_IMPORT_TOTAL_STEPS: usize = 10;
    let mut current_step = 1usize;
    let mut report_progress = |stage: &str, current: usize| {
        if let Some(callback) = on_progress.as_deref_mut() {
            callback(stage, current, APPLY_IMPORT_TOTAL_STEPS);
        }
    };
    let file = OxideFile::from_bytes(bytes).inspect_err(|error| {
        tracing::warn!(
            bytes = bytes.len(),
            error = %error,
            "failed to parse .oxide archive for import"
        );
    })?;
    report_progress("parsing_file", current_step);
    let payload = if let Some(decryption_context) = decryption_context {
        decrypt_oxide_file_with_context_and_progress(&file, decryption_context, |stage| {
            current_step += 1;
            report_progress(stage, current_step);
        })
        .inspect_err(|error| {
            tracing::warn!(error = %error, "failed to decrypt .oxide archive with batch context");
        })?
    } else {
        let password = password.ok_or(OxideFileError::CryptoError)?;
        decrypt_oxide_file_with_progress(&file, password, |stage| {
            current_step += 1;
            report_progress(stage, current_step);
        })
        .inspect_err(|error| {
            tracing::warn!(error = %error, "failed to decrypt .oxide archive");
        })?
    };
    let EncryptedPayload {
        mut plugin_profiles,
        ssh_login_credentials,
        totp_credentials,
        connections,
        app_settings_json,
        quick_commands_json,
        serial_profiles_json,
        container_profiles_json,
        telnet_profiles_json,
        mosh_profiles_json,
        et_profiles,
        et_tombstones,
        standalone_sftp_profiles_json,
        remote_desktop_profiles_json,
        ble_profiles_json,
        plugin_settings,
        mut portable_secrets,
        ..
    } = payload;
    plugin_profiles.retain(|profile| {
        options
            .selected_names
            .as_ref()
            .is_none_or(|names| names.contains(&profile.name))
    });
    let plugin_plans = plan_plugin_import(store, &plugin_profiles, options.conflict_strategy)?;

    // Parse and validate every selected profile resource before preparing or
    // committing connections. This keeps a bad late archive section from
    // leaving the connection half of the import on disk.
    let serial_profiles_snapshot = serial_profiles_json
        .as_deref()
        .map(|snapshot_json| {
            serde_json::from_str::<SerialProfilesSyncSnapshot>(snapshot_json).map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Invalid serial profiles snapshot in .oxide payload: {error}"
                ))
            })
        })
        .transpose()?;
    let container_profiles_snapshot = container_profiles_json
        .as_deref()
        .map(|snapshot_json| {
            serde_json::from_str::<ContainerProfilesSyncSnapshot>(snapshot_json).map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Invalid container profiles snapshot in .oxide payload: {error}"
                ))
            })
        })
        .transpose()?;
    if options.import_serial_profiles {
        for profile in serial_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| &snapshot.records)
        {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Failed to validate serial profiles from .oxide payload: {error}"
                ))
            })?;
        }
    }
    let telnet_profiles_snapshot = telnet_profiles_json
        .as_deref()
        .map(|snapshot_json| {
            serde_json::from_str::<TelnetProfilesSyncSnapshot>(snapshot_json).map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Invalid Telnet profiles snapshot in .oxide payload: {error}"
                ))
            })
        })
        .transpose()?;
    if options.import_telnet_profiles {
        for profile in telnet_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| &snapshot.records)
        {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Failed to validate Telnet profiles from .oxide payload: {error}"
                ))
            })?;
        }
    }
    if options.import_et_profiles {
        for profile in &et_profiles {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Invalid ET profile in .oxide payload: {error}"
                ))
            })?;
        }
    }
    let mut mosh_profiles_snapshot = mosh_profiles_json
        .as_deref()
        .map(|snapshot_json| {
            serde_json::from_str::<MoshProfilesSyncSnapshot>(snapshot_json).map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Invalid Mosh profiles snapshot in .oxide payload: {error}"
                ))
            })
        })
        .transpose()?;
    if options.import_mosh_profiles {
        for profile in mosh_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| &snapshot.records)
        {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Failed to validate Mosh profiles from .oxide payload: {error}"
                ))
            })?;
        }
    }
    let mut standalone_sftp_profiles_snapshot = standalone_sftp_profiles_json
        .as_deref()
        .map(|snapshot_json| {
            serde_json::from_str::<StandaloneSftpProfilesSyncSnapshot>(snapshot_json).map_err(
                |error| {
                    OxideFileError::InvalidFormat(format!(
                        "Invalid standalone SFTP profiles snapshot in .oxide payload: {error}"
                    ))
                },
            )
        })
        .transpose()?;
    if options.import_standalone_sftp_profiles {
        for profile in standalone_sftp_profiles_snapshot
            .as_ref()
            .and_then(|s| s.ftp.as_ref())
            .into_iter()
            .flat_map(|s| &s.records)
        {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!("Invalid FTP profile: {error}"))
            })?;
        }
        for profile in standalone_sftp_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| &snapshot.records)
        {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Failed to validate standalone SFTP profiles from .oxide payload: {error}"
                ))
            })?;
        }
    }
    let mut remote_desktop_profiles_snapshot = remote_desktop_profiles_json
        .as_deref()
        .map(|snapshot_json| {
            serde_json::from_str::<RemoteDesktopProfilesSyncSnapshot>(snapshot_json).map_err(
                |error| {
                    OxideFileError::InvalidFormat(format!(
                        "Invalid remote desktop profiles snapshot in .oxide payload: {error}"
                    ))
                },
            )
        })
        .transpose()?;
    if options.import_remote_desktop_profiles {
        for profile in remote_desktop_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| &snapshot.records)
        {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Failed to validate remote desktop profiles from .oxide payload: {error}"
                ))
            })?;
        }
    }
    let ble_profiles_snapshot = ble_profiles_json
        .as_deref()
        .map(|snapshot_json| {
            serde_json::from_str::<BleProfilesSyncSnapshot>(snapshot_json).map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Invalid BLE profiles snapshot in .oxide payload: {error}"
                ))
            })
        })
        .transpose()?;
    if options.import_ble_profiles {
        for profile in ble_profiles_snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| &snapshot.records)
        {
            profile.validate().map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Failed to validate BLE profiles from .oxide payload: {error}"
                ))
            })?;
        }
    }
    current_step += 1;
    report_progress("filtering_selection", current_step);
    let mut selected_connections =
        filter_selected_connections(connections, options.selected_names.as_ref());
    let total_available_forwards = selected_connections
        .iter()
        .map(|connection| connection.forwards.len())
        .sum::<usize>();
    let forward_filter = options.selected_forward_ids.as_ref();
    let forward_selection = filter_selected_forward_ids(&mut selected_connections, forward_filter);
    let total_selected_forwards = selected_connections
        .iter()
        .map(|connection| connection.forwards.len())
        .sum::<usize>();
    current_step += 1;
    report_progress("collecting_existing", current_step);
    let plans = plan_import(store, &selected_connections, options.conflict_strategy);
    let mut result = ImportResultEnvelope {
        app_settings_json,
        quick_commands_json,
        serial_profiles_json,
        container_profiles_json,
        telnet_profiles_json,
        mosh_profiles_json,
        standalone_sftp_profiles_json,
        remote_desktop_profiles_json,
        ble_profiles_json,
        plugin_settings,
        portable_secrets: if options.import_portable_secrets {
            portable_secrets.clone()
        } else {
            Vec::new()
        },
        ..ImportResultEnvelope::default()
    };
    result.skipped_forwards += forward_selection.skipped;
    result.errors.extend(
        forward_selection
            .missing
            .into_iter()
            .map(|id| format!("Forward id not found in .oxide payload: {id}")),
    );
    let credential_counts =
        count_sensitive_credentials_for_import(&selected_connections, &plans, &options);
    result.restored_connection_passwords = credential_counts.restored_connection_passwords;
    result.restored_key_passphrases = credential_counts.restored_key_passphrases;
    result.restored_managed_keys = credential_counts.restored_managed_keys;
    result.restored_managed_key_passphrases = credential_counts.restored_managed_key_passphrases;
    result.restored_privilege_credentials = credential_counts.restored_privilege_credentials;
    result.skipped_sensitive_credentials = credential_counts.skipped_sensitive_credentials;
    let mut seen_source_connection_ids = HashSet::new();
    for connection in &selected_connections {
        let Some(source_connection_id) = connection.source_connection_id.as_deref() else {
            continue;
        };
        // Archive-local relation keys must be unique before any import action
        // can use them to resolve a remote desktop gateway.
        if !seen_source_connection_ids.insert(source_connection_id) {
            return Err(OxideFileError::InvalidFormat(format!(
                "Duplicate source connection id in .oxide payload: {source_connection_id}"
            )));
        }
    }
    let mut connections_to_save = Vec::new();
    let mut imported_connection_ids = HashMap::<String, String>::new();
    let mut restored_managed_keys = HashMap::new();
    let mut imported_managed_keys = Vec::new();
    let mut extracted_files = ExtractedKeyFiles::default();
    let planned_connections = selected_connections
        .iter()
        .zip(&plans)
        .filter(|(_, plan)| !matches!(plan, PlannedImportAction::Skip))
        .map(|(connection, _)| connection);
    let required_logins =
        |mosh: Option<&MoshProfilesSyncSnapshot>,
         sftp: Option<&StandaloneSftpProfilesSyncSnapshot>| {
            referenced_archive_logins(
                planned_connections.clone(),
                &ssh_login_credentials,
                profile_archive_logins(mosh, sftp),
            )
        };
    let mut mosh = mosh_profiles_snapshot
        .as_mut()
        .filter(|_| options.import_mosh_profiles);
    let mut sftp = standalone_sftp_profiles_snapshot
        .as_mut()
        .filter(|_| options.import_standalone_sftp_profiles);
    // Even stale incoming records must resolve inside their own archive.
    let mut needed = required_logins(mosh.as_deref(), sftp.as_deref())?;
    if let Some(snapshot) = mosh.as_deref_mut() {
        let before = snapshot.records.len();
        snapshot
            .records
            .retain(|p| store.accepts_mosh_profile_update(p, &snapshot.tombstones));
        result.skipped_mosh_profiles = before - snapshot.records.len();
    }
    if let Some(snapshot) = sftp.as_deref_mut() {
        let before = snapshot.records.len();
        snapshot
            .records
            .retain(|p| store.accepts_sftp_profile_update(p, &snapshot.tombstones));
        result.skipped_standalone_sftp_profiles = before - snapshot.records.len();
    }
    if result.skipped_mosh_profiles != 0 || result.skipped_standalone_sftp_profiles != 0 {
        // Resolve the surviving owners before extracting any credential or key material.
        needed = required_logins(mosh.as_deref(), sftp.as_deref())?;
    }
    let mut imported_logins = Vec::new();
    let mut mapped = HashMap::new();
    for credential in ssh_login_credentials {
        if !needed.contains(&credential.id) {
            continue;
        }
        let old_id = credential.id;
        // A partial archive cannot replace authentication used by unrelated local hosts.
        // A collision is imported into its own identity, even if the archive claims a local revision.
        let id = if store.ssh_login_credential(&old_id).is_some() {
            Uuid::new_v4().to_string()
        } else {
            old_id.clone()
        };
        mapped.insert(old_id, id.clone());
        let mut counts = SensitiveCredentialImportCounts::default();
        let auth = match credential.auth {
            EncryptedAuth::Key {
                embedded_key: Some(encoded),
                managed_key: None,
                passphrase,
                ..
            } if options.restore_managed_keys => restore_shared_file_key(
                store,
                &mut imported_managed_keys,
                &credential.name,
                encoded,
                None,
                passphrase,
                &mut counts,
            )?,
            EncryptedAuth::Certificate {
                embedded_key: Some(encoded),
                embedded_cert,
                passphrase,
                ..
            } if options.restore_managed_keys => {
                let certificate = embedded_cert.ok_or_else(|| OxideFileError::InvalidFormat(
                    "Restoring a shared managed key requires its certificate in the archive. Turn off managed key restoration to retain the certificate file path.".into()
                ))?;
                restore_shared_file_key(
                    store,
                    &mut imported_managed_keys,
                    &credential.name,
                    encoded,
                    Some(certificate),
                    passphrase,
                    &mut counts,
                )?
            }
            auth => {
                count_sensitive_credentials_for_auth(&auth, &options, &mut counts);
                import_auth(
                    store,
                    auth,
                    &mut restored_managed_keys,
                    &mut imported_managed_keys,
                    &mut extracted_files,
                    &options,
                )?
            }
        };
        result.restored_connection_passwords += counts.restored_connection_passwords;
        result.restored_key_passphrases += counts.restored_key_passphrases;
        result.restored_managed_keys += counts.restored_managed_keys;
        result.restored_managed_key_passphrases += counts.restored_managed_key_passphrases;
        let item = crate::SshLoginCredential {
            expects_secret: credential.expects_secret,
            id,
            name: credential.name,
            revision: credential.revision,
            identity_agent: credential.identity_agent,
            auth,
        };
        item.validate()?;
        imported_logins.push(item);
    }
    for connection in &mut selected_connections {
        for auth in std::iter::once(&mut connection.auth)
            .chain(connection.proxy_chain.iter_mut().map(|h| &mut h.auth))
        {
            if let Some(id) = archive_shared_id_mut(auth)
                && let Some(next) = mapped.get(id)
            {
                id.clone_from(next);
            }
        }
    }

    if options.import_mosh_profiles
        && let Some(snapshot) = &mut mosh_profiles_snapshot
    {
        for profile in &mut snapshot.records {
            crate::store::make_mosh_profile_portable(profile);
            for auth in profile.ssh_auths_mut() {
                remap_profile_login(auth, &mapped)?;
            }
        }
        result.mosh_profiles_json = Some(serde_json::to_string(snapshot)?);
    }
    if options.import_standalone_sftp_profiles
        && let Some(snapshot) = &mut standalone_sftp_profiles_snapshot
    {
        for profile in &mut snapshot.records {
            crate::store::make_standalone_sftp_profile_portable(profile);
            for auth in profile.ssh_auths_mut() {
                remap_profile_login(auth, &mapped)?;
            }
        }
        result.standalone_sftp_profiles_json = Some(serde_json::to_string(snapshot)?);
    }

    current_step += 1;
    report_progress("preparing_connections", current_step);
    for (conn, action) in selected_connections.into_iter().zip(plans) {
        let source_connection_id = conn.source_connection_id.clone();
        let imported_connection_id = match action {
            PlannedImportAction::Skip => {
                result.skipped += 1;
                find_import_conflict(store, &conn).map(|existing| existing.id.clone())
            }
            PlannedImportAction::Import => {
                let saved = encrypted_connection_to_saved(
                    store,
                    conn,
                    None,
                    None,
                    &mut restored_managed_keys,
                    &mut imported_managed_keys,
                    &mut extracted_files,
                    &options,
                )?;
                if options.import_forwards {
                    result.imported_forwards += saved.1.len();
                    result.forward_records.extend(saved.1);
                }
                let imported_id = saved.0.id.clone();
                connections_to_save.push(saved.0);
                result.imported += 1;
                Some(imported_id)
            }
            PlannedImportAction::Rename(new_name) => {
                let original = conn.name.clone();
                let saved = encrypted_connection_to_saved(
                    store,
                    conn,
                    Some(new_name.clone()),
                    None,
                    &mut restored_managed_keys,
                    &mut imported_managed_keys,
                    &mut extracted_files,
                    &options,
                )?;
                if options.import_forwards {
                    result.imported_forwards += saved.1.len();
                    result.forward_records.extend(saved.1);
                }
                let imported_id = saved.0.id.clone();
                connections_to_save.push(saved.0);
                result.imported += 1;
                result.renamed += 1;
                result.renames.push((original, new_name));
                Some(imported_id)
            }
            PlannedImportAction::Replace(existing_id) => {
                let mut saved = encrypted_connection_to_saved(
                    store,
                    conn,
                    None,
                    Some(existing_id.clone()),
                    &mut restored_managed_keys,
                    &mut imported_managed_keys,
                    &mut extracted_files,
                    &options,
                )?;
                if options.import_forwards {
                    result.imported_forwards += saved.1.len();
                    result.forward_records.extend(saved.1);
                    result.forward_replace_owner_ids.push(existing_id.clone());
                }
                saved.0.options.login_actions = store
                    .get(&existing_id)
                    .filter(|local| {
                        local.host == saved.0.host
                            && local.port == saved.0.port
                            && local.username == saved.0.username
                    })
                    .and_then(|local| local.options.login_actions.clone());
                saved.0.options.pre_connect_command = store
                    .get(&existing_id)
                    .and_then(|local| local.options.pre_connect_command.clone());
                connections_to_save.push(saved.0);
                result.imported += 1;
                result.replaced += 1;
                Some(existing_id)
            }
            PlannedImportAction::Merge(existing_id) => {
                let existing = store.get(&existing_id).cloned();
                let saved = encrypted_connection_to_saved(
                    store,
                    conn,
                    None,
                    Some(existing_id.clone()),
                    &mut restored_managed_keys,
                    &mut imported_managed_keys,
                    &mut extracted_files,
                    &options,
                )?;
                let (saved_connection, forward_records) = saved;
                let merged = if let Some(existing) = existing {
                    merge_saved_connection(existing, saved_connection)
                } else {
                    saved_connection
                };
                if options.import_forwards {
                    result.imported_forwards += forward_records.len();
                    result.forward_records.extend(forward_records);
                    result.forward_merge_owner_ids.push(existing_id.clone());
                }
                connections_to_save.push(merged);
                result.imported += 1;
                result.merged += 1;
                Some(existing_id)
            }
        };
        if let (Some(source_connection_id), Some(imported_connection_id)) =
            (source_connection_id, imported_connection_id)
        {
            imported_connection_ids.insert(source_connection_id, imported_connection_id);
        }
    }

    if let Some(snapshot) = remote_desktop_profiles_snapshot.as_mut() {
        for profile in &mut snapshot.records {
            let Some(source_connection_id) = profile.ssh_gateway_connection_id.as_deref() else {
                continue;
            };
            // Archive-local relation ids are remapped to the imported saved
            // connection and are cleared when their dependency was omitted.
            profile.ssh_gateway_connection_id =
                imported_connection_ids.get(source_connection_id).cloned();
        }
    }

    if !options.import_forwards {
        result.skipped_forwards = total_selected_forwards;
    } else if forward_filter.is_some() {
        result.skipped_forwards = total_available_forwards.saturating_sub(total_selected_forwards);
    }

    // Profiles and connections share one store file, so checkpoint the complete
    // owner state before the first write. Secret-bearing connection upserts run
    // last, leaving no fallible archive stage after credentials are committed.
    let checkpoint = store.create_checkpoint()?;
    let mut credential_selection = crate::CredentialSyncSelection {
        totp_ids: connections_to_save
            .iter()
            .flat_map(|p| {
                p.options
                    .totp_credential_id
                    .iter()
                    .cloned()
                    .chain(
                        p.proxy_chain
                            .iter()
                            .filter_map(|h| h.totp_credential_id.clone()),
                    )
                    .chain(
                        p.privilege_credentials
                            .iter()
                            .filter_map(|credential| credential.totp_credential_id.clone()),
                    )
            })
            .collect(),
        connection_ids: connections_to_save.iter().map(|p| p.id.clone()).collect(),
        ..Default::default()
    };
    let mut prepared_credentials = None;
    let apply_result = (|| {
        current_step += 1;
        report_progress("saving_config", current_step);
        let plugin_ids =
            stage_plugin_connections(store, plugin_profiles, plugin_plans, &mut result)?;
        credential_selection.plugin_connection_ids = plugin_ids.values().cloned().collect();
        if options.import_portable_secrets && !plugin_ids.is_empty() {
            for secret in portable_secrets
                .iter_mut()
                .filter(|secret| crate::is_profile_credential(secret))
            {
                let mut target: crate::CredentialTarget = serde_json::from_str(&secret.id)
                    .map_err(|_| {
                        OxideFileError::InvalidFormat("Invalid portable credential target".into())
                    })?;
                if let crate::CredentialOwner::PluginConnection(id) = &mut target.owner {
                    if let Some(imported) = plugin_ids.get(id) {
                        *id = imported.clone();
                        let remapped = serde_json::to_string(&target)?;
                        // Deferred credential consumers must use the imported profile identity too.
                        if let Some(deferred) = result
                            .portable_secrets
                            .iter_mut()
                            .find(|entry| entry.id == secret.id && entry.kind == secret.kind)
                        {
                            deferred.id = remapped.clone();
                        }
                        secret.id = remapped;
                    }
                }
            }
        }

        if let Some(serial_profiles_snapshot) = serial_profiles_snapshot {
            let serial_profiles_count = serial_profiles_snapshot.records.len();
            if options.import_serial_profiles {
                result.imported_serial_profiles = store
                    .apply_serial_profiles_snapshot(serial_profiles_snapshot)
                    .map_err(|error| {
                        OxideFileError::InvalidFormat(format!(
                            "Failed to import serial profiles from .oxide payload: {error}"
                        ))
                    })?;
                result.skipped_serial_profiles =
                    serial_profiles_count.saturating_sub(result.imported_serial_profiles);
            } else {
                result.skipped_serial_profiles = serial_profiles_count;
            }
        }
        if let Some(container_profiles_snapshot) = container_profiles_snapshot {
            let container_profiles_count = container_profiles_snapshot.records.len();
            if options.import_container_profiles {
                result.imported_container_profiles = store
                    .apply_container_profiles_snapshot(container_profiles_snapshot)
                    .map_err(|error| {
                        OxideFileError::InvalidFormat(format!(
                            "Failed to import container profiles from .oxide payload: {error}"
                        ))
                    })?;
                result.skipped_container_profiles =
                    container_profiles_count.saturating_sub(result.imported_container_profiles);
            } else {
                result.skipped_container_profiles = container_profiles_count;
            }
        }
        if let Some(telnet_profiles_snapshot) = telnet_profiles_snapshot {
            let profile_count = telnet_profiles_snapshot.records.len();
            if options.import_telnet_profiles {
                result.imported_telnet_profiles = store
                    .apply_telnet_profiles_snapshot(telnet_profiles_snapshot)
                    .map_err(|error| {
                        OxideFileError::InvalidFormat(format!(
                            "Failed to import Telnet profiles from .oxide payload: {error}"
                        ))
                    })?;
                result.skipped_telnet_profiles =
                    profile_count.saturating_sub(result.imported_telnet_profiles);
            } else {
                result.skipped_telnet_profiles = profile_count;
            }
        }
        let et_count = et_profiles.len();
        if options.import_et_profiles && (et_count > 0 || !et_tombstones.is_empty()) {
            credential_selection.et_ids = et_profiles
                .iter()
                .map(|profile| profile.id.clone())
                .collect();
            result.imported_et_profiles =
                store.apply_et_profiles_snapshot(EtProfilesSyncSnapshot {
                    revision: String::new(),
                    exported_at: String::new(),
                    records: et_profiles,
                    tombstones: et_tombstones,
                })?;
        }
        result.skipped_et_profiles = et_count.saturating_sub(result.imported_et_profiles);
        if let Some(remote_desktop_profiles_snapshot) = remote_desktop_profiles_snapshot {
            let profile_count = remote_desktop_profiles_snapshot.records.len();
            if options.import_remote_desktop_profiles {
                result.imported_remote_desktop_profiles = store
                    .apply_remote_desktop_profiles_snapshot(remote_desktop_profiles_snapshot)
                    .map_err(|error| {
                        OxideFileError::InvalidFormat(format!(
                            "Failed to import remote desktop profiles from .oxide payload: {error}"
                        ))
                    })?;
                result.skipped_remote_desktop_profiles =
                    profile_count.saturating_sub(result.imported_remote_desktop_profiles);
            } else {
                result.skipped_remote_desktop_profiles = profile_count;
            }
        }
        if let Some(ble_profiles_snapshot) = ble_profiles_snapshot {
            let profile_count = ble_profiles_snapshot.records.len();
            if options.import_ble_profiles {
                result.imported_ble_profiles = store
                    .apply_ble_profiles_snapshot(ble_profiles_snapshot)
                    .map_err(|error| {
                        OxideFileError::InvalidFormat(format!(
                            "Failed to import BLE profiles from .oxide payload: {error}"
                        ))
                    })?;
                result.skipped_ble_profiles =
                    profile_count.saturating_sub(result.imported_ble_profiles);
            } else {
                result.skipped_ble_profiles = profile_count;
            }
        }

        current_step += 1;
        report_progress("applying_connections", current_step);
        if !credential_selection.et_ids.is_empty() {
            let et_selection = crate::CredentialSyncSelection {
                et_ids: credential_selection.et_ids.clone(),
                ..Default::default()
            };
            credential_selection.totp_ids.extend(
                totp_credentials
                    .iter()
                    .filter(|p| store.totp_selected(&p.id, &et_selection))
                    .map(|p| p.id.clone()),
            );
        }
        let credentials = totp_credentials
            .into_iter()
            .filter(|p| credential_selection.totp_ids.contains(&p.id))
            .collect();
        store.merge_totp_credentials(
            credentials,
            options.conflict_strategy == ImportConflictStrategy::Replace,
        )?;
        if options.import_portable_secrets && !options.defer_totp_secrets {
            let secrets = portable_secrets
                .iter()
                .filter(|secret| {
                    crate::is_profile_credential(secret)
                        && serde_json::from_str::<crate::CredentialTarget>(&secret.id).is_ok_and(
                            |target| {
                                matches!(
                                    target.owner,
                                    crate::CredentialOwner::Totp(_)
                                        | crate::CredentialOwner::PluginConnection(_)
                                        | crate::CredentialOwner::Et(_)
                                )
                            },
                        )
                })
                .cloned()
                .collect::<Vec<_>>();
            prepared_credentials = Some(store.prepare_profile_credentials(
                &secrets,
                &credential_selection,
                &mut None,
            )?);
            result.portable_secrets.retain(|secret| {
                !crate::is_profile_credential(secret)
                    || !serde_json::from_str::<crate::CredentialTarget>(&secret.id).is_ok_and(
                        |target| {
                            matches!(
                                target.owner,
                                crate::CredentialOwner::Totp(_)
                                    | crate::CredentialOwner::PluginConnection(_)
                                    | crate::CredentialOwner::Et(_)
                            )
                        },
                    )
            });
        }
        let available_totp_ids = store
            .totp_credentials()
            .iter()
            .map(|credential| credential.id.clone())
            .collect::<HashSet<_>>();
        for connection in &mut connections_to_save {
            for credential in &mut connection.privilege_credentials {
                if credential
                    .totp_credential_id
                    .as_deref()
                    .is_some_and(|id| !available_totp_ids.contains(id))
                {
                    credential.totp_credential_id = None;
                }
            }
        }
        // FTP does not use SSH logins and its apply path persists independently.
        // Apply it before staging any SSH profile that refers to the new catalog.
        if options.import_standalone_sftp_profiles
            && let Some(ftp) = standalone_sftp_profiles_snapshot
                .as_mut()
                .and_then(|s| s.ftp.take())
        {
            let count = ftp.records.len();
            result.imported_standalone_sftp_profiles = store.apply_ftp_profiles_snapshot(ftp)?;
            result.skipped_standalone_sftp_profiles +=
                count.saturating_sub(result.imported_standalone_sftp_profiles);
        }
        store.upsert_imported_connections_and_managed_keys_transaction(
            connections_to_save,
            imported_managed_keys,
            imported_logins,
            |store| {
                if let Some(snapshot) = mosh_profiles_snapshot {
                    let count = snapshot.records.len();
                    if options.import_mosh_profiles {
                        result.imported_mosh_profiles = store.stage_mosh_profiles(snapshot)?.0;
                    }
                    result.skipped_mosh_profiles +=
                        count.saturating_sub(result.imported_mosh_profiles);
                }
                if let Some(snapshot) = standalone_sftp_profiles_snapshot {
                    let count = snapshot.record_count();
                    let applied = if options.import_standalone_sftp_profiles {
                        store
                            .stage_standalone_sftp_profiles(snapshot.records, snapshot.tombstones)?
                            .0
                    } else {
                        0
                    };
                    result.imported_standalone_sftp_profiles += applied;
                    result.skipped_standalone_sftp_profiles += count.saturating_sub(applied);
                }
                Ok(())
            },
        )?;
        Ok::<(), OxideFileError>(())
    })();

    if let Err(import_error) = apply_result {
        let secret_rollback = prepared_credentials
            .take()
            .map(|prepared| store.rollback_profile_credentials(prepared))
            .transpose();
        // Restore metadata even if protected-slot cleanup fails.
        return match store.restore_checkpoint(&checkpoint) {
            Ok(()) => {
                secret_rollback?;
                Err(import_error)
            }
            Err(rollback_error) => Err(OxideFileError::Store(format!(
                "Import transaction failed ({import_error}); the connection store checkpoint also could not be restored ({rollback_error:#})"
            ))),
        };
    }

    extracted_files.commit();
    if let Some(mut prepared) = prepared_credentials {
        result.restored_profile_credentials += prepared.summary.restored;
        result.cleared_profile_credentials += prepared.summary.cleared;
        result.skipped_profile_credentials += prepared.summary.skipped;
        // Durable metadata is already committed; cleanup retains failed references for retry.
        let _ = store.commit_profile_credentials(&mut prepared);
    }

    if options.import_portable_secrets {
        for secret in &portable_secrets {
            if !options.defer_totp_secrets
                && crate::is_profile_credential(secret)
                && serde_json::from_str::<crate::CredentialTarget>(&secret.id).is_ok_and(|target| {
                    matches!(
                        target.owner,
                        crate::CredentialOwner::Totp(_)
                            | crate::CredentialOwner::PluginConnection(_)
                            | crate::CredentialOwner::Et(_)
                    )
                })
            {
                continue;
            }
            if secret.kind == "ai_provider_key" && !secret.id.trim().is_empty() {
                result.imported_portable_secrets += 1;
            } else {
                result.skipped_portable_secrets += 1;
            }
        }
    } else {
        result.skipped_portable_secrets = portable_secrets.len();
    }

    Ok(result)
}

#[derive(Debug, Default)]
struct SensitiveCredentialImportCounts {
    restored_connection_passwords: usize,
    restored_key_passphrases: usize,
    restored_managed_keys: usize,
    restored_managed_key_passphrases: usize,
    restored_privilege_credentials: usize,
    skipped_sensitive_credentials: usize,
}

impl SensitiveCredentialImportCounts {
    fn add_restored(&mut self, other: Self) {
        self.restored_connection_passwords += other.restored_connection_passwords;
        self.restored_key_passphrases += other.restored_key_passphrases;
        self.restored_managed_keys += other.restored_managed_keys;
        self.restored_managed_key_passphrases += other.restored_managed_key_passphrases;
        self.restored_privilege_credentials += other.restored_privilege_credentials;
    }

    fn restored_total(&self) -> usize {
        self.restored_connection_passwords
            + self.restored_key_passphrases
            + self.restored_managed_keys
            + self.restored_managed_key_passphrases
            + self.restored_privilege_credentials
    }
}

fn count_sensitive_credentials_for_import(
    connections: &[EncryptedConnection],
    plans: &[PlannedImportAction],
    options: &OxideImportOptions,
) -> SensitiveCredentialImportCounts {
    let mut counts = SensitiveCredentialImportCounts::default();
    for (connection, plan) in connections.iter().zip(plans.iter()) {
        let connection_counts = count_sensitive_credentials_for_connection(connection, options);
        if matches!(plan, PlannedImportAction::Skip) {
            counts.skipped_sensitive_credentials += connection_counts.restored_total();
        } else {
            counts.add_restored(connection_counts);
        }
    }
    counts
}

fn count_sensitive_credentials_for_connection(
    connection: &EncryptedConnection,
    options: &OxideImportOptions,
) -> SensitiveCredentialImportCounts {
    let mut counts = SensitiveCredentialImportCounts::default();
    count_sensitive_credentials_for_auth(&connection.auth, options, &mut counts);
    for hop in &connection.proxy_chain {
        count_sensitive_credentials_for_auth(&hop.auth, options, &mut counts);
    }
    counts.restored_privilege_credentials += connection
        .privilege_credentials
        .iter()
        .filter(|credential| credential.secret.is_some())
        .count();
    counts
}

fn count_sensitive_credentials_for_auth(
    auth: &EncryptedAuth,
    options: &OxideImportOptions,
    counts: &mut SensitiveCredentialImportCounts,
) {
    // This reports only presence/count metadata; secret values stay in their
    // zeroizing archive owners and are never cloned into UI-facing summaries.
    match auth {
        EncryptedAuth::Password { password, .. } => {
            if !password.is_empty() {
                counts.restored_connection_passwords += 1;
            }
        }
        EncryptedAuth::Key {
            passphrase,
            managed_key,
            ..
        } => {
            if managed_key.is_some() && options.restore_managed_keys {
                counts.restored_managed_keys += 1;
                if passphrase.is_some() && options.restore_managed_key_passphrases {
                    counts.restored_managed_key_passphrases += 1;
                }
            } else if passphrase.is_some() {
                counts.restored_key_passphrases += 1;
            }
        }
        EncryptedAuth::Certificate { passphrase, .. } => {
            if passphrase.is_some() {
                counts.restored_key_passphrases += 1;
            }
        }
        EncryptedAuth::ManagedKeyReference { .. }
        | EncryptedAuth::Shared { .. }
        | EncryptedAuth::KeyboardInteractive => {}
        EncryptedAuth::Agent => {}
        EncryptedAuth::KerberosPreferred { fallback, .. } => {
            count_sensitive_credentials_for_auth(fallback, options, counts);
        }
    }
}

#[derive(Debug, Default)]
struct ForwardSelectionResult {
    skipped: usize,
    missing: Vec<String>,
}

fn filter_selected_forward_ids(
    connections: &mut [EncryptedConnection],
    selected_forward_ids: Option<&Vec<String>>,
) -> ForwardSelectionResult {
    let Some(selected_forward_ids) = selected_forward_ids else {
        return ForwardSelectionResult::default();
    };
    let requested = selected_forward_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect::<HashSet<_>>();
    if requested.is_empty() {
        return ForwardSelectionResult::default();
    }

    let mut matched = HashSet::new();
    let mut skipped = 0usize;
    for connection in connections {
        connection.forwards.retain(|forward| {
            let keep = forward.id.as_ref().is_some_and(|id| requested.contains(id));
            if keep {
                if let Some(id) = &forward.id {
                    matched.insert(id.clone());
                }
            } else {
                skipped += 1;
            }
            keep
        });
    }
    let missing = requested.difference(&matched).cloned().collect::<Vec<_>>();
    ForwardSelectionResult { skipped, missing }
}

fn encrypted_connection_to_saved(
    store: &ConnectionStore,
    conn: EncryptedConnection,
    name_override: Option<String>,
    id_override: Option<String>,
    restored_managed_keys: &mut HashMap<String, String>,
    imported_managed_keys: &mut Vec<ImportedManagedSshKey>,
    extracted_files: &mut ExtractedKeyFiles,
    import_options: &OxideImportOptions,
) -> Result<(SavedConnection, Vec<OxideForwardRecord>), OxideFileError> {
    let id = id_override.unwrap_or_else(|| Uuid::new_v4().to_string());
    let credential_connection_id = id.clone();
    let forward_records = import_forwards(&id, conn.forwards);
    let mut options = conn.options;
    options.default_project_directory =
        crate::store::normalize_optional_text(options.default_project_directory);
    // Imported files cannot opt in to local command execution.
    options.login_actions = None;
    options.pre_connect_command = None;
    // Only causal connection sync can replace this profile's polling preferences.
    options.host_tool_overrides = store
        .get(&id)
        .map(|local| local.options.host_tool_overrides.clone())
        .unwrap_or_default();
    options.jump_host = None;
    let now = Utc::now();
    Ok((
        SavedConnection {
            id,
            version: CONFIG_VERSION,
            name: name_override.unwrap_or(conn.name),
            group: conn.group,
            notes: conn.notes,
            host: conn.host,
            port: conn.port,
            username: conn.username,
            auth: import_auth(
                store,
                conn.auth,
                restored_managed_keys,
                imported_managed_keys,
                extracted_files,
                import_options,
            )?,
            proxy_chain: conn
                .proxy_chain
                .into_iter()
                .map(|hop| {
                    import_proxy_hop(
                        store,
                        hop,
                        restored_managed_keys,
                        imported_managed_keys,
                        extracted_files,
                        import_options,
                    )
                })
                .collect::<Result<_, _>>()?,
            upstream_proxy: import_upstream_proxy_policy(conn.upstream_proxy),
            proxy_command: None,
            options,
            created_at: now,
            last_used_at: None,
            updated_at: Some(now),
            color: conn.color,
            icon_background_color: conn.icon_background_color,
            icon: conn.icon,
            tags: conn.tags,
            post_connect_command: None,
            privilege_credentials: import_privilege_credentials(
                &credential_connection_id,
                conn.privilege_credentials,
            ),
        },
        forward_records,
    ))
}

fn import_privilege_credentials(
    connection_id: &str,
    credentials: Vec<EncryptedPrivilegeCredential>,
) -> Vec<SavedPrivilegeCredential> {
    credentials
        .into_iter()
        .map(|credential| SavedPrivilegeCredential {
            id: credential.id,
            connection_id: connection_id.to_string(),
            label: credential.label,
            prompt_type: credential.prompt_type,
            response_mode: credential.response_mode,
            username_hint: credential.username_hint,
            prompt_patterns: credential.prompt_patterns,
            // An archive copy is scoped to one connection, so host-group
            // patterns no longer add anything and must not leak across scopes.
            host_patterns: Vec::new(),
            second_factor_patterns: if credential.response_mode.waits_for_totp() {
                credential.second_factor_patterns
            } else {
                Vec::new()
            },
            second_factor_user_hint: if credential.response_mode.waits_for_totp() {
                credential.second_factor_user_hint
            } else {
                None
            },
            // TOTP seeds are merged before connections are written. A missing
            // binding is cleared after the merge instead of consulting the
            // pre-import store here.
            totp_credential_id: if credential.response_mode.uses_totp() {
                credential.totp_credential_id
            } else {
                None
            },
            keychain_id: None,
            plaintext_secret: credential.secret.map(SecretString::from),
            enabled: credential.enabled,
            require_click_to_send: credential.require_click_to_send,
            created_at: credential.created_at,
            updated_at: credential.updated_at,
        })
        .collect()
}

fn import_forwards(
    connection_id: &str,
    forwards: Vec<EncryptedForward>,
) -> Vec<OxideForwardRecord> {
    forwards
        .into_iter()
        .map(|forward| OxideForwardRecord {
            id: forward.id,
            connection_id: connection_id.to_string(),
            forward_type: forward.forward_type,
            bind_address: forward.bind_address,
            bind_port: forward.bind_port,
            target_host: forward.target_host,
            target_port: forward.target_port,
            description: forward.description,
            auto_start: forward.auto_start,
            tunnel: forward.tunnel,
        })
        .collect()
}

fn import_proxy_hop(
    store: &ConnectionStore,
    hop: EncryptedProxyHop,
    restored_managed_keys: &mut HashMap<String, String>,
    imported_managed_keys: &mut Vec<ImportedManagedSshKey>,
    extracted_files: &mut ExtractedKeyFiles,
    import_options: &OxideImportOptions,
) -> Result<SavedProxyHop, OxideFileError> {
    Ok(SavedProxyHop {
        saved_connection_id: None,
        totp_credential_id: hop.totp_credential_id,
        host: hop.host,
        port: hop.port,
        username: hop.username,
        auth: import_auth(
            store,
            hop.auth,
            restored_managed_keys,
            imported_managed_keys,
            extracted_files,
            import_options,
        )?,
        agent_forwarding: false,
        identity_agent: None,
        agent_forwarding_socket: None,
        legacy_ssh_compatibility: false,
        ssh_algorithms: SshAlgorithmPreferences::default(),
    })
}

fn import_upstream_proxy_policy(policy: EncryptedUpstreamProxyPolicy) -> SavedUpstreamProxyPolicy {
    match policy {
        EncryptedUpstreamProxyPolicy::UseGlobal => SavedUpstreamProxyPolicy::UseGlobal,
        EncryptedUpstreamProxyPolicy::Direct => SavedUpstreamProxyPolicy::Direct,
        EncryptedUpstreamProxyPolicy::Custom { proxy } => SavedUpstreamProxyPolicy::Custom {
            proxy: SavedUpstreamProxyConfig {
                protocol: proxy.protocol,
                host: proxy.host,
                port: proxy.port,
                auth: import_upstream_proxy_auth(proxy.auth),
                remote_dns: proxy.remote_dns,
                no_proxy: proxy.no_proxy,
            },
        },
    }
}

fn import_upstream_proxy_auth(auth: EncryptedUpstreamProxyAuth) -> SavedUpstreamProxyAuth {
    match auth {
        EncryptedUpstreamProxyAuth::None => SavedUpstreamProxyAuth::None,
        EncryptedUpstreamProxyAuth::Password { username } => {
            // Passwords and local keychain ids are never portable in .oxide files.
            SavedUpstreamProxyAuth::Password {
                username,
                keychain_id: None,
                plaintext_password: None,
            }
        }
    }
}

fn profile_archive_logins(
    mosh: Option<&MoshProfilesSyncSnapshot>,
    sftp: Option<&StandaloneSftpProfilesSyncSnapshot>,
) -> HashSet<String> {
    mosh.into_iter()
        .flat_map(|s| &s.records)
        .flat_map(|p| p.ssh_auths())
        .chain(
            sftp.into_iter()
                .flat_map(|s| &s.records)
                .flat_map(|p| p.ssh_auths()),
        )
        .filter_map(SavedAuth::shared_credential_id)
        .map(str::to_owned)
        .collect()
}

fn profile_archive_logins_from_sections(
    mosh: Option<&str>,
    sftp: Option<&str>,
) -> Result<HashSet<String>, OxideFileError> {
    let mosh = mosh
        .map(serde_json::from_str::<MoshProfilesSyncSnapshot>)
        .transpose()?;
    let sftp = sftp
        .map(serde_json::from_str::<StandaloneSftpProfilesSyncSnapshot>)
        .transpose()?;
    Ok(profile_archive_logins(mosh.as_ref(), sftp.as_ref()))
}

fn remap_profile_login(
    auth: &mut SavedAuth,
    mapped: &HashMap<String, String>,
) -> Result<(), OxideFileError> {
    match auth {
        SavedAuth::Shared { credential_id } => {
            let local = mapped.get(credential_id).ok_or_else(|| {
                OxideFileError::InvalidFormat(
                    "Missing shared SSH login credential in archive".into(),
                )
            })?;
            credential_id.clone_from(local);
        }
        SavedAuth::KerberosPreferred { fallback, .. } => remap_profile_login(fallback, mapped)?,
        _ => {}
    }
    Ok(())
}

fn referenced_archive_logins<'a>(
    connections: impl Iterator<Item = &'a EncryptedConnection>,
    credentials: &[EncryptedSshLoginCredential],
    mut needed: HashSet<String>,
) -> Result<HashSet<String>, OxideFileError> {
    for conn in connections {
        for auth in std::iter::once(&conn.auth).chain(conn.proxy_chain.iter().map(|hop| &hop.auth))
        {
            let mut conventional = auth;
            while let EncryptedAuth::KerberosPreferred { fallback, .. } = conventional {
                conventional = fallback;
            }
            if matches!(conventional, EncryptedAuth::ManagedKeyReference { .. }) {
                return Err(OxideFileError::InvalidFormat(
                    "Managed key reference outside a shared SSH login credential".into(),
                ));
            }
            if let EncryptedAuth::Shared { credential_id } = conventional {
                needed.insert(credential_id.clone());
            }
        }
    }
    // Validate dependencies before preparing any embedded private key files.
    let mut seen = HashSet::new();
    for item in credentials.iter().filter(|item| needed.contains(&item.id)) {
        if item.id.trim().is_empty()
            || item.name.trim().is_empty()
            || item.revision.trim().is_empty()
            || !seen.insert(item.id.as_str())
            || matches!(
                item.auth,
                EncryptedAuth::Shared { .. } | EncryptedAuth::KerberosPreferred { .. }
            )
        {
            return Err(OxideFileError::InvalidFormat(
                "Invalid SSH login credential in archive".into(),
            ));
        }
    }
    if seen.len() != needed.len() {
        return Err(OxideFileError::InvalidFormat(
            "Referenced SSH login credential is missing from archive".into(),
        ));
    }
    Ok(needed)
}

fn archive_shared_id(auth: &EncryptedAuth) -> Option<&str> {
    match auth {
        EncryptedAuth::Shared { credential_id } => Some(credential_id),
        EncryptedAuth::KerberosPreferred { fallback, .. } => archive_shared_id(fallback),
        _ => None,
    }
}

fn archive_shared_id_mut(auth: &mut EncryptedAuth) -> Option<&mut String> {
    match auth {
        EncryptedAuth::Shared { credential_id } => Some(credential_id),
        EncryptedAuth::KerberosPreferred { fallback, .. } => archive_shared_id_mut(fallback),
        _ => None,
    }
}

fn import_auth(
    store: &ConnectionStore,
    mut auth: EncryptedAuth,
    restored_managed_keys: &mut HashMap<String, String>,
    imported_managed_keys: &mut Vec<ImportedManagedSshKey>,
    extracted_files: &mut ExtractedKeyFiles,
    import_options: &OxideImportOptions,
) -> Result<SavedAuth, OxideFileError> {
    if import_options.restore_managed_keys
        && matches!(
            &auth,
            EncryptedAuth::Certificate {
                embedded_key: Some(_),
                embedded_cert: Some(_),
                ..
            }
        )
    {
        prepare_sync_auth(&mut auth, &mut Vec::new(), &mut HashMap::new())?;
        let options = OxideImportOptions {
            restore_managed_key_passphrases: true,
            ..import_options.clone()
        };
        return import_auth(
            store,
            auth,
            restored_managed_keys,
            imported_managed_keys,
            extracted_files,
            &options,
        );
    }
    Ok(match auth {
        EncryptedAuth::Password {
            password,
            empty_password,
        } => SavedAuth::Password {
            empty_password,

            keychain_id: None,
            plaintext_password: (!password.is_empty()).then(|| SecretString::from(password)),
        },
        EncryptedAuth::Key {
            key_path,
            passphrase,
            embedded_key,
            managed_key,
        } => {
            if managed_key.is_some() && import_options.restore_managed_keys {
                let managed_passphrase = if import_options.restore_managed_key_passphrases {
                    passphrase
                } else {
                    None
                };
                prepare_managed_key_restore(
                    store,
                    &key_path,
                    managed_passphrase,
                    embedded_key,
                    managed_key,
                    restored_managed_keys,
                    imported_managed_keys,
                )?
                .expect("managed key metadata was provided")
            } else {
                SavedAuth::Key {
                    key_path: embedded_key
                        .map(|encoded| extracted_files.extract(&key_path, encoded))
                        .transpose()?
                        .unwrap_or(key_path),
                    has_passphrase: passphrase.is_some(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: passphrase.map(SecretString::from),
                }
            }
        }
        EncryptedAuth::Certificate {
            key_path,
            cert_path,
            passphrase,
            embedded_key,
            embedded_cert,
            managed_key: _,
        } => SavedAuth::Certificate {
            key_path: embedded_key
                .map(|encoded| extracted_files.extract(&key_path, encoded))
                .transpose()?
                .unwrap_or(key_path),
            cert_path: embedded_cert
                .map(|encoded| extracted_files.extract(&cert_path, encoded))
                .transpose()?
                .unwrap_or(cert_path),
            has_passphrase: passphrase.is_some(),
            passphrase_keychain_id: None,
            plaintext_passphrase: passphrase.map(SecretString::from),
        },
        EncryptedAuth::ManagedKeyReference {
            fingerprint,
            certificate,
        } => {
            // A metadata-only package cannot select a device-local private key by a foreign id.
            let mut matched = None;
            if import_options.restore_managed_keys
                && let Some(fingerprint) = fingerprint
            {
                for key in store
                    .managed_ssh_keys()
                    .into_iter()
                    .filter(|p| p.fingerprint == fingerprint)
                {
                    if store.managed_ssh_key_metadata(&key.id)?.certificate == certificate {
                        matched = Some(key.id);
                        break;
                    }
                }
                if matched.is_none() {
                    matched = imported_managed_keys
                        .iter()
                        .find(|p| {
                            p.key.fingerprint == fingerprint && p.key.certificate == certificate
                        })
                        .map(|p| p.key.id.clone());
                }
            }
            SavedAuth::ManagedKey {
                key_id: matched.unwrap_or_else(|| Uuid::new_v4().to_string()),
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            }
        }
        EncryptedAuth::Shared { credential_id } => SavedAuth::Shared { credential_id },
        EncryptedAuth::KeyboardInteractive => SavedAuth::KeyboardInteractive,
        EncryptedAuth::Agent => SavedAuth::Agent,
        EncryptedAuth::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
        } => SavedAuth::with_kerberos_preferred(
            import_auth(
                store,
                *fallback,
                restored_managed_keys,
                imported_managed_keys,
                extracted_files,
                import_options,
            )?,
            server_identity,
            delegate_credentials,
        ),
    })
}

fn restore_shared_file_key(
    store: &ConnectionStore,
    staged: &mut Vec<ImportedManagedSshKey>,
    name: &str,
    encoded: Zeroizing<String>,
    certificate: Option<Zeroizing<String>>,
    passphrase: Option<Zeroizing<String>>,
    counts: &mut SensitiveCredentialImportCounts,
) -> Result<SavedAuth, OxideFileError> {
    // File-key passphrases were already selected at export. Preserve that choice
    // when relocating the private key into protected storage.
    counts.restored_managed_keys += 1;
    counts.restored_managed_key_passphrases += usize::from(passphrase.is_some());
    let passphrase = passphrase.map(SecretString::from);
    let decoded = Zeroizing::new(
        BASE64
            .decode(encoded.as_bytes())
            .map_err(|_| OxideFileError::InvalidFormat("Invalid archived key encoding".into()))?,
    );
    let private = std::str::from_utf8(&decoded)
        .map_err(|_| OxideFileError::InvalidFormat("Invalid archived key text".into()))?;
    let mut prepared = crate::store::prepare_managed_ssh_key(
        SecretString::from(private),
        name.to_owned(),
        passphrase.as_ref(),
        ManagedSshKeyOrigin::OxideImport,
        true,
    )?;
    if let Some(certificate) = certificate {
        let bytes = BASE64.decode(certificate.as_bytes()).map_err(|_| {
            OxideFileError::InvalidFormat("Invalid archived certificate encoding".into())
        })?;
        let text = String::from_utf8(bytes).map_err(|_| {
            OxideFileError::InvalidFormat("Invalid archived certificate text".into())
        })?;
        let cert = russh::keys::ssh_key::Certificate::from_openssh(&text).map_err(|_| {
            OxideFileError::InvalidFormat("Invalid archived SSH certificate".into())
        })?;
        let public = russh::keys::PublicKey::from_openssh(&prepared.key.public_key)
            .map_err(|_| OxideFileError::InvalidFormat("Invalid archived SSH public key".into()))?;
        if cert.public_key() != public.key_data() {
            return Err(OxideFileError::InvalidFormat(
                "Archived certificate does not match its private key".into(),
            ));
        }
        prepared.key.certificate = Some(text);
    }
    let key_id = matching_imported_managed_key(
        store,
        staged,
        &prepared.key.fingerprint,
        prepared.key.certificate.as_deref(),
    )
    .unwrap_or_else(|| {
        let key_id = prepared.key.id.clone();
        staged.push(prepared);
        key_id
    });
    Ok(SavedAuth::ManagedKey {
        key_id,
        passphrase_keychain_id: None,
        plaintext_passphrase: passphrase,
    })
}

fn matching_imported_managed_key(
    store: &ConnectionStore,
    staged: &[ImportedManagedSshKey],
    fingerprint: &str,
    certificate: Option<&str>,
) -> Option<String> {
    store
        .managed_ssh_keys()
        .into_iter()
        .find(|key| {
            key.fingerprint == fingerprint
                && store
                    .managed_ssh_key_metadata(&key.id)
                    .is_ok_and(|found| found.certificate.as_deref() == certificate)
        })
        .map(|key| key.id)
        .or_else(|| {
            staged
                .iter()
                .find(|entry| {
                    entry.key.fingerprint == fingerprint
                        && entry.key.certificate.as_deref() == certificate
                })
                .map(|entry| entry.key.id.clone())
        })
}

fn prepare_managed_key_restore(
    store: &ConnectionStore,
    key_path: &str,
    passphrase: Option<Zeroizing<String>>,
    embedded_key: Option<Zeroizing<String>>,
    managed_key: Option<EncryptedManagedKeyMetadata>,
    restored_managed_keys: &mut HashMap<String, String>,
    imported_managed_keys: &mut Vec<ImportedManagedSshKey>,
) -> Result<Option<SavedAuth>, OxideFileError> {
    let Some(metadata) = managed_key else {
        return Ok(None);
    };
    let Some(encoded_key) = embedded_key else {
        return Err(OxideFileError::InvalidFormat(format!(
            "Managed key '{}' is missing embedded key data",
            metadata.name
        )));
    };

    if let Some(restored_id) = restored_managed_keys.get(&metadata.key_id) {
        return Ok(Some(SavedAuth::ManagedKey {
            key_id: restored_id.clone(),
            passphrase_keychain_id: None,
            plaintext_passphrase: passphrase.map(SecretString::from),
        }));
    }

    if let Some(fingerprint) = metadata.fingerprint.as_deref()
        && let Some(key_id) = matching_imported_managed_key(
            store,
            imported_managed_keys,
            fingerprint,
            metadata.certificate.as_deref(),
        )
    {
        restored_managed_keys.insert(metadata.key_id, key_id.clone());
        return Ok(Some(SavedAuth::ManagedKey {
            key_id,
            passphrase_keychain_id: None,
            plaintext_passphrase: passphrase.map(SecretString::from),
        }));
    }

    let decoded = Zeroizing::new(
        BASE64
            .decode(encoded_key.as_bytes())
            .map_err(|error| OxideFileError::InvalidFormat(error.to_string()))?,
    );
    let private_key = std::str::from_utf8(&decoded).map_err(|error| {
        OxideFileError::InvalidFormat(format!(
            "Managed key '{key_path}' is not valid UTF-8: {error}"
        ))
    })?;
    let key_id = Uuid::new_v4().to_string();
    let secret_id = format!("managed-key-{key_id}");
    let now = Utc::now();
    let fingerprint = metadata
        .fingerprint
        .clone()
        .unwrap_or_else(|| format!("imported-{key_id}"));
    let key = ManagedSshKey {
        certificate: metadata.certificate,
        id: key_id.clone(),
        secret_id,
        name: metadata
            .name
            .trim()
            .is_empty()
            .then_some("Managed SSH Key")
            .unwrap_or(metadata.name.trim())
            .to_string(),
        fingerprint,
        public_key: metadata.public_key.unwrap_or_default(),
        requires_passphrase: metadata.requires_passphrase.unwrap_or(passphrase.is_some()),
        origin: ManagedSshKeyOrigin::OxideImport,
        created_at: now,
        updated_at: now,
    };
    if key.certificate.is_some() {
        crate::ManagedSshKeySyncRecord {
            metadata: key.clone(),
            private_key: SecretString::from(private_key),
        }
        .validate_certificate()
        .map_err(|error| OxideFileError::InvalidFormat(error.to_string()))?;
    }
    let saved_auth = SavedAuth::ManagedKey {
        key_id: key_id.clone(),
        passphrase_keychain_id: None,
        plaintext_passphrase: passphrase.map(SecretString::from),
    };

    // Staged managed keys are committed with the imported connections so
    // config metadata and secret storage roll back together on failure.
    imported_managed_keys.push(ImportedManagedSshKey {
        key,
        secret: SecretString::from(private_key),
    });
    restored_managed_keys.insert(metadata.key_id, key_id);
    Ok(Some(saved_auth))
}

fn merge_saved_connection(
    mut existing: SavedConnection,
    imported: SavedConnection,
) -> SavedConnection {
    existing.group = imported.group.or(existing.group);
    existing.notes = imported.notes.or(existing.notes);
    existing.host = imported.host;
    existing.port = imported.port;
    existing.username = imported.username;
    existing.auth = merge_auth(existing.auth, imported.auth);
    let imported_has_proxy_chain = !imported.proxy_chain.is_empty();
    if imported_has_proxy_chain {
        existing.proxy_chain = imported.proxy_chain;
    }
    existing.upstream_proxy = imported.upstream_proxy;
    let legacy_post_connect_command = imported.post_connect_command;
    existing.options = merge_options(existing.options, imported.options, imported_has_proxy_chain);
    if existing.options.post_connect_command.is_none() {
        existing.options.post_connect_command = legacy_post_connect_command;
    }
    existing.color = imported.color.or(existing.color);
    existing.icon_background_color = imported
        .icon_background_color
        .or(existing.icon_background_color);
    existing.icon = imported.icon.or(existing.icon);
    existing.tags = merge_tags(existing.tags, imported.tags);
    existing.post_connect_command = None;
    existing
}

fn merge_auth(existing: SavedAuth, imported: SavedAuth) -> SavedAuth {
    match (&existing, &imported) {
        (
            SavedAuth::Password {
                keychain_id: Some(_),
                ..
            },
            SavedAuth::Password {
                empty_password: false,

                plaintext_password: None,
                keychain_id: None,
            },
        ) => existing,
        _ => imported,
    }
}

fn merge_options(
    mut existing: ConnectionOptions,
    imported: ConnectionOptions,
    imported_has_proxy_chain: bool,
) -> ConnectionOptions {
    let policy = imported.sftp_on_connect_policy();
    // The archive omits enabled fields; merge only the explicit disables.
    existing.ssh_tools.sftp &= imported.ssh_tools.sftp;
    existing.ssh_tools.ide &= imported.ssh_tools.ide;
    existing.ssh_tools.port_forwarding &= imported.ssh_tools.port_forwarding;
    existing.ssh_tools.drill_down &= imported.ssh_tools.drill_down;
    existing.ssh_tools.host_tools &= imported.ssh_tools.host_tools;
    if policy != crate::ConnectionSftpOnConnectPolicy::Inherit {
        existing.set_sftp_on_connect_policy(policy);
    }
    if imported.connect_timeout_seconds.is_some() {
        existing.connect_timeout_seconds = imported.connect_timeout_seconds;
    }
    if imported.keep_alive_interval != 0 {
        existing.keep_alive_interval = imported.keep_alive_interval;
    }
    if imported.keep_alive_count_max.is_some() {
        existing.keep_alive_count_max = imported.keep_alive_count_max;
    }
    existing.compression |= imported.compression;
    if imported.term_type.is_some() {
        existing.term_type = imported.term_type;
    }
    existing.agent_forwarding |= imported.agent_forwarding;
    if imported.identity_agent.is_some() {
        existing.identity_agent = imported.identity_agent;
    }
    if imported.agent_forwarding_socket.is_some() {
        existing.agent_forwarding_socket = imported.agent_forwarding_socket;
    }
    existing.legacy_ssh_compatibility |= imported.legacy_ssh_compatibility;
    existing.dedicated_new_terminal_connection |= imported.dedicated_new_terminal_connection;
    existing.disable_remote_env_detection |= imported.disable_remote_env_detection;

    if imported.ssh_channel_strategy.requires_dedicated_consumers() {
        existing.ssh_channel_strategy = imported.ssh_channel_strategy;
    }
    if imported.x11_forwarding.enabled {
        // An imported enabled policy is explicit; absent legacy fields remain disabled.
        existing.x11_forwarding = imported.x11_forwarding;
    }
    existing.post_connect_command = imported
        .post_connect_command
        .or(existing.post_connect_command);
    existing.default_project_directory = imported
        .default_project_directory
        .or(existing.default_project_directory);
    if !imported.terminal.inherits_application_defaults() {
        // Explicit imported host overrides replace the destination defaults as one unit.
        existing.terminal = imported.terminal;
    }
    if imported_has_proxy_chain {
        existing.jump_host = None;
    }
    if existing.ssh_channel_strategy.requires_dedicated_consumers() {
        // Imported single-channel policy must not retain unsupported shared channels.
        existing.agent_forwarding = false;
        existing.x11_forwarding = Default::default();
    }
    existing
}

fn merge_tags(mut existing: Vec<String>, imported: Vec<String>) -> Vec<String> {
    for tag in imported {
        if !existing.contains(&tag) {
            existing.push(tag);
        }
    }
    existing
}
