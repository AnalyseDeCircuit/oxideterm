pub fn preview_oxide_import(
    store: &ConnectionStore,
    bytes: &[u8],
    password: &str,
    strategy: ImportConflictStrategy,
) -> Result<ImportPreview, OxideFileError> {
    preview_oxide_import_with_options(
        store,
        bytes,
        password,
        OxideImportOptions {
            conflict_strategy: strategy,
            ..OxideImportOptions::default()
        },
    )
}

pub fn preview_oxide_import_with_options(
    store: &ConnectionStore,
    bytes: &[u8],
    password: &str,
    options: OxideImportOptions,
) -> Result<ImportPreview, OxideFileError> {
    preview_oxide_import_inner(store, bytes, Some(password), options, None, None)
}

pub fn preview_oxide_import_with_progress<F>(
    store: &ConnectionStore,
    bytes: &[u8],
    password: &str,
    strategy: ImportConflictStrategy,
    mut on_progress: F,
) -> Result<ImportPreview, OxideFileError>
where
    F: FnMut(&str, usize, usize),
{
    preview_oxide_import_inner(
        store,
        bytes,
        Some(password),
        OxideImportOptions {
            conflict_strategy: strategy,
            ..OxideImportOptions::default()
        },
        None,
        Some(&mut on_progress),
    )
}

pub fn preview_oxide_import_with_context_and_progress<F>(
    store: &ConnectionStore,
    bytes: &[u8],
    decryption_context: &mut OxideBatchDecryptionContext,
    strategy: ImportConflictStrategy,
    mut on_progress: F,
) -> Result<ImportPreview, OxideFileError>
where
    F: FnMut(&str, usize, usize),
{
    preview_oxide_import_inner(
        store,
        bytes,
        None,
        OxideImportOptions {
            conflict_strategy: strategy,
            ..OxideImportOptions::default()
        },
        Some(decryption_context),
        Some(&mut on_progress),
    )
}

fn preview_oxide_import_inner(
    store: &ConnectionStore,
    bytes: &[u8],
    password: Option<&str>,
    options: OxideImportOptions,
    decryption_context: Option<&mut OxideBatchDecryptionContext>,
    mut on_progress: Option<&mut dyn FnMut(&str, usize, usize)>,
) -> Result<ImportPreview, OxideFileError> {
    const PREVIEW_IMPORT_TOTAL_STEPS: usize = 8;
    let mut current_step = 1usize;
    let mut report_progress = |stage: &str, current: usize| {
        if let Some(callback) = on_progress.as_deref_mut() {
            callback(stage, current, PREVIEW_IMPORT_TOTAL_STEPS);
        }
    };
    let file = OxideFile::from_bytes(bytes)?;
    report_progress("parsing_file", current_step);
    let (metadata, payload) = if let Some(decryption_context) = decryption_context {
        super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            decryption_context,
            |stage| {
                current_step += 1;
                report_progress(stage, current_step);
            },
        )?
    } else {
        let password = password.ok_or(OxideFileError::CryptoError)?;
        super::crypto::decrypt_oxide_archive_with_context_and_progress(
            &file,
            &mut OxideBatchDecryptionContext::new(password)?,
            |stage| {
                current_step += 1;
                report_progress(stage, current_step);
            },
        )?
    };
    let EncryptedPayload {
        mut plugin_profiles,
        ssh_login_credentials,
        mut connections,
        app_settings_json,
        quick_commands_json,
        serial_profiles_json,
        telnet_profiles_json,
        mosh_profiles_json,
        et_profiles,
        et_tombstones: _,
        standalone_sftp_profiles_json,
        remote_desktop_profiles_json,
        ble_profiles_json,
        plugin_settings,
        portable_secrets,
        ..
    } = payload;
    connections = filter_selected_connections(connections, options.selected_names.as_ref());
    plugin_profiles.retain(|profile| {
        options
            .selected_names
            .as_ref()
            .is_none_or(|names| names.contains(&profile.name))
    });
    let _forward_selection =
        filter_selected_forward_ids(&mut connections, options.selected_forward_ids.as_ref());
    if !options.import_forwards {
        for connection in &mut connections {
            connection.forwards.clear();
        }
    }
    current_step += 1;
    report_progress("collecting_existing", current_step);
    let plans = plan_import(store, &connections, options.conflict_strategy);
    let needed_logins = referenced_archive_logins(
        connections
            .iter()
            .zip(&plans)
            .filter(|(_, plan)| !matches!(plan, PlannedImportAction::Skip))
            .map(|(conn, _)| conn),
        &ssh_login_credentials,
        profile_archive_logins_from_sections(
            mosh_profiles_json
                .as_deref()
                .filter(|_| options.import_mosh_profiles),
            standalone_sftp_profiles_json
                .as_deref()
                .filter(|_| options.import_standalone_sftp_profiles),
        )?,
    )?;
    current_step += 1;
    report_progress("building_preview", current_step);
    let mut preview = ImportPreview {
        metadata,
        total_connections: connections.len(),
        has_embedded_keys: connections
            .iter()
            .any(|conn| connection_has_embedded_key(conn, &ssh_login_credentials))
            || ssh_login_credentials
                .iter()
                .any(|item| needed_logins.contains(&item.id) && auth_has_embedded_key(&item.auth)),
        total_forwards: connections.iter().map(|conn| conn.forwards.len()).sum(),
        serial_profiles_count: count_serial_profiles(serial_profiles_json.as_deref()),
        telnet_profiles_count: count_telnet_profiles(telnet_profiles_json.as_deref()),
        mosh_profiles_count: count_mosh_profiles(mosh_profiles_json.as_deref()),
        et_profiles_count: et_profiles.len(),
        standalone_sftp_profiles_count: count_standalone_sftp_profiles(
            standalone_sftp_profiles_json.as_deref(),
        ),
        remote_desktop_profiles_count: count_remote_desktop_profiles(
            remote_desktop_profiles_json.as_deref(),
        ),
        ble_profiles_count: count_ble_profiles(ble_profiles_json.as_deref()),
        plugin_settings_count: plugin_settings.len(),
        portable_secret_count: portable_secrets.len(),
        profile_credentials: portable_secrets
            .iter()
            .filter(|secret| crate::is_profile_credential(secret))
            .map(|secret| {
                let target: crate::CredentialTarget =
                    serde_json::from_str(&secret.id).map_err(|_| {
                        OxideFileError::InvalidFormat("Invalid portable credential target".into())
                    })?;
                Ok(ProfileCredentialPreview {
                    owner: target.owner,
                    cleared: secret.kind == crate::CLEARED_PROFILE_CREDENTIAL_KIND,
                })
            })
            .collect::<Result<Vec<_>, OxideFileError>>()?,
        plugin_settings_by_plugin: plugin_settings_by_plugin(&plugin_settings),
        ..ImportPreview::default()
    };
    let (has_quick_commands, commands, categories) =
        count_quick_commands(quick_commands_json.as_deref());
    preview.has_app_settings = app_settings_json.is_some();
    if let Some(snapshot) = app_settings_json.as_deref() {
        let app_settings = preview_app_settings(snapshot);
        preview.app_settings_format = app_settings.format;
        preview.app_settings_keys = app_settings.keys;
        preview.app_settings_preview = app_settings.preview;
        preview.app_settings_section_ids = app_settings
            .sections
            .iter()
            .map(|section| section.id.clone())
            .collect();
        preview.app_settings_contains_local_terminal_env_vars = app_settings
            .sections
            .iter()
            .any(|section| section.contains_env_vars);
        preview.app_settings_sections = app_settings.sections;
    }
    preview.has_quick_commands = has_quick_commands;
    preview.quick_commands_count = commands;
    preview.quick_command_categories_count = categories;
    preview.forward_details = connections
        .iter()
        .flat_map(|conn| {
            conn.forwards.iter().map(|forward| ForwardDetail {
                owner_connection_name: conn.name.clone(),
                direction: forward.forward_type.clone(),
                description: format_forward_preview_description(forward),
            })
        })
        .collect();

    for (conn, action) in connections.iter().zip(plans) {
        let record_has_embedded_keys = connection_has_embedded_key(conn, &ssh_login_credentials);
        let reason_code = preview_reason_code(&action).to_string();
        match action {
            PlannedImportAction::Import => {
                preview.unchanged.push(conn.name.clone());
                preview.records.push(import_preview_record(
                    conn,
                    "import",
                    reason_code,
                    None,
                    None,
                    record_has_embedded_keys,
                ));
            }
            PlannedImportAction::Rename(name) => {
                preview.will_rename.push((conn.name.clone(), name.clone()));
                preview.records.push(import_preview_record(
                    conn,
                    "rename",
                    reason_code,
                    Some(name),
                    None,
                    record_has_embedded_keys,
                ));
            }
            PlannedImportAction::Skip => {
                preview.will_skip.push(conn.name.clone());
                preview.records.push(import_preview_record(
                    conn,
                    "skip",
                    reason_code,
                    None,
                    None,
                    record_has_embedded_keys,
                ));
            }
            PlannedImportAction::Replace(existing_id) => {
                preview.will_replace.push(conn.name.clone());
                let target_name = store
                    .get(&existing_id)
                    .map(|existing| existing.name.clone());
                preview.records.push(import_preview_record(
                    conn,
                    "replace",
                    reason_code,
                    target_name,
                    Some(existing_id),
                    record_has_embedded_keys,
                ));
            }
            PlannedImportAction::Merge(existing_id) => {
                preview.will_merge.push(conn.name.clone());
                let target_name = store
                    .get(&existing_id)
                    .map(|existing| existing.name.clone());
                preview.records.push(import_preview_record(
                    conn,
                    "merge",
                    reason_code,
                    target_name,
                    Some(existing_id),
                    record_has_embedded_keys,
                ));
            }
        }
    }
    current_step += 1;
    report_progress("analyzing_preview", current_step);
    preview_plugin_connections(
        &mut preview,
        store,
        &plugin_profiles,
        options.conflict_strategy,
    )?;
    Ok(preview)
}
