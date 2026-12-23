pub fn preflight_export(
    store: &ConnectionStore,
    connection_ids: &[String],
    embed_keys: bool,
    include_managed_keys: bool,
    portable_secret_count: usize,
) -> ExportPreflightResult {
    let mut result = ExportPreflightResult {
        total_connections: connection_ids.len(),
        can_export: true,
        portable_secret_count,
        ..ExportPreflightResult::default()
    };
    let mut managed_key_ids = HashSet::new();

    for id in connection_ids {
        let Some(conn) = store.get(id) else {
            if let Some(profile) = store
                .plugin_profiles()
                .iter()
                .find(|profile| &profile.id == id)
            {
                result.connections_with_passwords +=
                    usize::from(profile.credential_refs.values().any(Option::is_some));
            }
            continue;
        };
        let resolve = |auth: &SavedAuth| -> Option<SavedAuth> {
            if let Some(id) = auth.shared_credential_id() {
                return store.ssh_login_credential(id).map(|item| item.auth.clone());
            }
            Some(auth.conventional_fallback().clone())
        };
        let Some(auth) = resolve(&conn.auth) else {
            result.can_export = false;
            continue;
        };
        collect_managed_key_id(&auth, &mut managed_key_ids);
        if !include_managed_keys
            && conn.auth.shared_credential_id().is_none()
            && auth_uses_managed_key(&auth)
        {
            result
                .blocked_managed_key_connections
                .push(conn.name.clone());
        }
        count_auth_preflight(&conn.name, &auth, embed_keys, true, &mut result);
        let Ok(referenced_jump) = referenced_export_jump(store, conn) else {
            result.can_export = false;
            continue;
        };
        for hop_auth in conn
            .proxy_chain
            .iter()
            .map(|hop| &hop.auth)
            .chain(referenced_jump.map(|jump| &jump.auth))
        {
            let Some(auth) = resolve(hop_auth) else {
                result.can_export = false;
                continue;
            };
            collect_managed_key_id(&auth, &mut managed_key_ids);
            if !include_managed_keys
                && hop_auth.shared_credential_id().is_none()
                && auth_uses_managed_key(&auth)
            {
                result
                    .blocked_managed_key_connections
                    .push(conn.name.clone());
            }
            count_auth_preflight(
                &format!("{} (proxy)", conn.name),
                &auth,
                embed_keys,
                false,
                &mut result,
            );
        }
    }
    result.managed_key_count = managed_key_ids.len();
    result.blocked_managed_key_connections.sort();
    result.blocked_managed_key_connections.dedup();
    if !include_managed_keys && !result.blocked_managed_key_connections.is_empty() {
        result.can_export = false;
    }

    result
}

pub fn export_connections_to_oxide(
    store: &ConnectionStore,
    connection_ids: &[String],
    password: &str,
    options: OxideExportOptions,
) -> Result<Vec<u8>, OxideFileError> {
    export_connections_to_oxide_inner(
        store,
        connection_ids,
        Some(password),
        options,
        None,
        None,
        None,
    )
}

pub fn export_connections_to_oxide_with_progress<F>(
    store: &ConnectionStore,
    connection_ids: &[String],
    password: &str,
    options: OxideExportOptions,
    mut on_progress: F,
) -> Result<Vec<u8>, OxideFileError>
where
    F: FnMut(&str, usize, usize),
{
    export_connections_to_oxide_inner(
        store,
        connection_ids,
        Some(password),
        options,
        None,
        None,
        Some(&mut on_progress),
    )
}

pub fn export_connections_to_oxide_with_context_and_progress<F>(
    store: &ConnectionStore,
    connection_ids: &[String],
    options: OxideExportOptions,
    encryption_context: &OxideBatchEncryptionContext,
    mut on_progress: F,
) -> Result<Vec<u8>, OxideFileError>
where
    F: FnMut(&str, usize, usize),
{
    export_connections_to_oxide_inner(
        store,
        connection_ids,
        None,
        options,
        None,
        Some(encryption_context),
        Some(&mut on_progress),
    )
}

/// Plugin export options apply to independently configured connections. Following a
/// shared login reference grants access only to its portable authentication metadata.
pub fn export_connections_to_oxide_for_plugin(
    store: &ConnectionStore,
    connection_ids: &[String],
    password: &str,
    options: OxideExportOptions,
    on_progress: Option<&mut dyn FnMut(&str, usize, usize)>,
) -> Result<Vec<u8>, OxideFileError> {
    let metadata_only = OxideExportOptions {
        embed_keys: false,
        include_passwords: false,
        include_key_passphrases: false,
        include_managed_keys: false,
        include_managed_key_passphrases: false,
        ..Default::default()
    };
    export_connections_to_oxide_inner(
        store,
        connection_ids,
        Some(password),
        options,
        Some(&metadata_only),
        None,
        on_progress,
    )
}

fn export_connections_to_oxide_inner(
    store: &ConnectionStore,
    connection_ids: &[String],
    password: Option<&str>,
    mut options: OxideExportOptions,
    shared_login_options: Option<&OxideExportOptions>,
    encryption_context: Option<&OxideBatchEncryptionContext>,
    mut on_progress: Option<&mut dyn FnMut(&str, usize, usize)>,
) -> Result<Vec<u8>, OxideFileError> {
    if let Some(password) = password {
        validate_password(password)?;
    }

    let total_steps = connection_ids.len() + 9;
    let mut current_step = 0usize;
    let has_progress = on_progress.is_some();
    let mut report_progress = |stage: &str| {
        current_step += 1;
        if let Some(callback) = on_progress.as_deref_mut() {
            callback(stage, current_step, total_steps);
        }
    };

    let selected: HashSet<&str> = connection_ids.iter().map(String::as_str).collect();
    if let Some(snapshot_json) = options.remote_desktop_profiles_json.as_deref() {
        let snapshot = serde_json::from_str::<RemoteDesktopProfilesSyncSnapshot>(snapshot_json)
            .map_err(|error| {
                OxideFileError::InvalidFormat(format!(
                    "Invalid remote desktop profiles snapshot for .oxide export: {error}"
                ))
            })?;
        for profile in snapshot.records {
            let Some(gateway_connection_id) = profile.ssh_gateway_connection_id else {
                continue;
            };
            if !selected.contains(gateway_connection_id.as_str()) {
                // The encrypted archive needs both sides of this relation so
                // import can remap the saved SSH connection safely.
                return Err(OxideFileError::InvalidFormat(format!(
                    "Remote desktop profile '{}' requires its SSH gateway connection to be selected",
                    profile.name
                )));
            }
        }
    }
    let mut referenced_login_ids = HashSet::new();
    let mosh_profiles_json = options
        .mosh_profiles_json
        .as_deref()
        .map(|json| -> Result<_, OxideFileError> {
            let mut snapshot: MoshProfilesSyncSnapshot = serde_json::from_str(json)?;
            for profile in &mut snapshot.records {
                referenced_login_ids.extend(
                    profile
                        .ssh_auths()
                        .filter_map(SavedAuth::shared_credential_id)
                        .map(str::to_owned),
                );
                crate::store::make_mosh_profile_portable(profile);
            }
            Ok(serde_json::to_string(&snapshot)?)
        })
        .transpose()?;
    let standalone_sftp_profiles_json = options
        .standalone_sftp_profiles_json
        .as_deref()
        .map(|json| portable_standalone_sftp_profiles_json(json, &mut referenced_login_ids))
        .transpose()?;
    let forwards_by_connection = options
        .forwards
        .iter()
        .filter(|forward| selected.contains(forward.connection_id.as_str()))
        .fold(
            HashMap::<&str, Vec<EncryptedForward>>::new(),
            |mut map, forward| {
                map.entry(forward.connection_id.as_str())
                    .or_default()
                    .push(export_forward(forward));
                map
            },
        );

    let mut encrypted_connections = Vec::new();
    let mut ssh_login_credentials = std::collections::BTreeMap::new();
    let mut plugin_profiles = Vec::new();
    let (mut et_profiles, et_tombstones) = options
        .et_profiles_snapshot
        .take()
        .map(|snapshot| (snapshot.records, snapshot.tombstones))
        .unwrap_or_default();
    let mut managed_key_ids = HashSet::new();
    for id in connection_ids {
        if let Some(profile) = store
            .plugin_profiles()
            .iter()
            .find(|profile| &profile.id == id)
        {
            profile.validate()?;
            plugin_profiles.push(profile.portable());
            continue;
        }
        if let Some(profile) = store.get_et_profile(id) {
            if !et_profiles.iter().any(|record| record.id == profile.id) {
                et_profiles.push(profile.clone());
            }
            continue;
        }
        let conn = store
            .get(id)
            .ok_or_else(|| OxideFileError::InvalidFormat(format!("Connection {id} not found")))?;
        let referenced_jump = referenced_export_jump(store, conn)?;
        for auth in std::iter::once(&conn.auth)
            .chain(conn.proxy_chain.iter().map(|h| &h.auth))
            .chain(referenced_jump.map(|p| &p.auth))
        {
            if let Some(id) = auth.shared_credential_id() {
                referenced_login_ids.insert(id.to_owned());
            }
        }
        if let SavedAuth::ManagedKey { key_id, .. } = &conn.auth {
            managed_key_ids.insert(key_id.clone());
        }
        for hop in &conn.proxy_chain {
            if let SavedAuth::ManagedKey { key_id, .. } = &hop.auth {
                managed_key_ids.insert(key_id.clone());
            }
        }
        encrypted_connections.push(export_connection(
            store,
            conn,
            &options,
            forwards_by_connection
                .get(id.as_str())
                .cloned()
                .unwrap_or_default(),
        )?);
        report_progress("collecting_connections");
    }
    let login_options = shared_login_options.unwrap_or(&options);
    for id in &referenced_login_ids {
        let item = store.ssh_login_credential(id).ok_or_else(|| {
            OxideFileError::InvalidFormat("Referenced SSH login credential is missing".into())
        })?;
        let archive_auth = if !login_options.include_managed_keys
            && let Some(key_id) = item.auth.managed_key_id()
        {
            let metadata = store
                .managed_ssh_keys()
                .into_iter()
                .find(|key| key.id == key_id)
                .map(|key| store.managed_ssh_key_metadata(&key.id))
                .transpose()?;
            EncryptedAuth::ManagedKeyReference {
                fingerprint: metadata.as_ref().map(|key| key.fingerprint.clone()),
                certificate: metadata.and_then(|key| key.certificate),
            }
        } else {
            collect_managed_key_id(&item.auth, &mut managed_key_ids);
            export_auth(store, &item.auth, login_options)?
        };
        ssh_login_credentials.insert(
            id.clone(),
            EncryptedSshLoginCredential {
                id: item.id.clone(),
                name: item.name.clone(),
                revision: item.revision.clone(),
                expects_secret: item.expects_protected_material(),
                identity_agent: item.identity_agent.clone(),
                auth: archive_auth,
            },
        );
    }
    report_progress("collecting_portable_secrets");
    for profile in &mut et_profiles {
        profile.validate()?;
        crate::store::make_et_profile_portable(profile);
    }
    let et_profiles_count = (!et_profiles.is_empty()).then_some(et_profiles.len());
    let et_ids = et_profiles
        .iter()
        .map(|profile| profile.id.clone())
        .collect::<std::collections::BTreeSet<_>>();

    let mut credential_selection = crate::CredentialSyncSelection {
        connection_ids: connection_ids.iter().cloned().collect(),
        et_ids: et_ids.clone(),
        ..Default::default()
    };
    // Only TOTP seeds referenced by the privilege copies that actually appear
    // in this archive should travel; excluded shared credentials must not leak
    // their verification-code credential.
    for connection in &encrypted_connections {
        for credential in &connection.privilege_credentials {
            if credential.response_mode.uses_totp()
                && let Some(totp_credential_id) = credential.totp_credential_id.as_deref()
            {
                credential_selection
                    .totp_ids
                    .insert(totp_credential_id.to_string());
            }
        }
    }
    let selected_totp = store
        .totp_credentials()
        .iter()
        .filter(|p| store.totp_selected(&p.id, &credential_selection))
        .collect::<Vec<_>>();
    let totp_credentials = selected_totp.iter().map(|p| p.portable()).collect();
    let mut portable_secrets = options.portable_secrets.clone();
    if options.include_passwords {
        let selected_plugins = crate::CredentialSyncSelection {
            plugin_connection_ids: plugin_profiles.iter().map(|p| p.id.clone()).collect(),
            et_ids,
            ..Default::default()
        };
        for secret in store.export_profile_credentials(&selected_plugins, None)? {
            if !portable_secrets
                .iter()
                .any(|existing| existing.id == secret.id && existing.kind == secret.kind)
            {
                portable_secrets.push(secret);
            }
        }
        for credential in selected_totp {
            let already_exported = portable_secrets.iter().any(|secret| {
                crate::is_profile_credential(secret)
                    && serde_json::from_str::<crate::CredentialTarget>(&secret.id).is_ok_and(
                        |target| {
                            target.owner == crate::CredentialOwner::Totp(credential.id.clone())
                        },
                    )
            });
            if !already_exported && let Some(secret) = store.export_totp_secret(credential)? {
                portable_secrets.push(secret);
            }
        }
    }

    let quick_command_counts =
        count_quick_commands_for_export(options.quick_commands_json.as_deref());
    let serial_profiles_count =
        count_serial_profiles_for_export(options.serial_profiles_json.as_deref());
    // The counter is a generic snapshot parser; reuse it for the identically
    // shaped container snapshot instead of duplicating the function.
    let container_profiles_count =
        count_serial_profiles_for_export(options.container_profiles_json.as_deref());
    let telnet_profiles_count =
        count_telnet_profiles_for_export(options.telnet_profiles_json.as_deref());
    let mosh_profiles_count = count_mosh_profiles_for_export(mosh_profiles_json.as_deref());
    let standalone_sftp_profiles_count =
        count_standalone_sftp_profiles_for_export(standalone_sftp_profiles_json.as_deref());
    let remote_desktop_profiles_count =
        count_remote_desktop_profiles_for_export(options.remote_desktop_profiles_json.as_deref());
    let ble_profiles_count = count_ble_profiles_for_export(options.ble_profiles_json.as_deref());
    let has_extra_payload = options.app_settings_json.is_some()
        || !plugin_profiles.is_empty()
        || options.quick_commands_json.is_some()
        || options.serial_profiles_json.is_some()
        || options.container_profiles_json.is_some()
        || options.telnet_profiles_json.is_some()
        || options.mosh_profiles_json.is_some()
        || !et_profiles.is_empty()
        || !et_tombstones.is_empty()
        || standalone_sftp_profiles_json.is_some()
        || options.remote_desktop_profiles_json.is_some()
        || options.ble_profiles_json.is_some()
        || !options.plugin_settings.is_empty()
        || !portable_secrets.is_empty();
    let mut payload = EncryptedPayload {
        plugin_profiles,
        totp_credentials,
        version: if !ssh_login_credentials.is_empty() {
            3
        } else if has_extra_payload {
            2
        } else {
            1
        },
        ssh_login_credentials: ssh_login_credentials.into_values().collect(),
        connections: encrypted_connections,
        app_settings_json: options.app_settings_json,
        quick_commands_json: options.quick_commands_json,
        serial_profiles_json: options.serial_profiles_json,
        container_profiles_json: options.container_profiles_json,
        telnet_profiles_json: options.telnet_profiles_json,
        mosh_profiles_json,
        et_profiles,
        et_tombstones,
        standalone_sftp_profiles_json,
        remote_desktop_profiles_json: options.remote_desktop_profiles_json,
        ble_profiles_json: options.ble_profiles_json,
        plugin_settings: options.plugin_settings,
        portable_secrets,
        checksum: String::new(),
    };
    payload.checksum = compute_checksum(&payload)?;
    report_progress("computing_checksum");

    let metadata = OxideMetadata {
        exported_at: Utc::now(),
        exported_by: format!("OxideTerm v{}", oxideterm_environment::app_version()),
        description: options.description,
        num_connections: payload.connections.len() + payload.plugin_profiles.len(),
        connection_names: payload
            .connections
            .iter()
            .map(|conn| conn.name.clone())
            .chain(
                payload
                    .plugin_profiles
                    .iter()
                    .map(|profile| profile.name.clone()),
            )
            .collect(),
        has_app_settings: payload.app_settings_json.as_ref().map(|_| true),
        has_quick_commands: payload.quick_commands_json.as_ref().map(|_| true),
        quick_commands_count: quick_command_counts.map(|counts| counts.0),
        quick_command_categories_count: quick_command_counts.map(|counts| counts.1),
        serial_profiles_count,
        container_profiles_count,
        telnet_profiles_count,
        mosh_profiles_count,
        et_profiles_count,
        standalone_sftp_profiles_count,
        remote_desktop_profiles_count,
        ble_profiles_count,
        plugin_settings_count: (!payload.plugin_settings.is_empty())
            .then_some(payload.plugin_settings.len()),
        portable_secret_count: (!payload.portable_secrets.is_empty())
            .then_some(payload.portable_secrets.len()),
        managed_key_count: (!managed_key_ids.is_empty()).then_some(managed_key_ids.len()),
    };
    report_progress("building_metadata");

    let oxide_file = if let Some(encryption_context) = encryption_context {
        encrypt_oxide_file_with_context_and_progress(
            &payload,
            encryption_context,
            metadata,
            |stage| {
                report_progress(stage);
            },
        )?
    } else if has_progress {
        let password = password.ok_or(OxideFileError::CryptoError)?;
        encrypt_oxide_file_with_progress(&payload, password, metadata, |stage| {
            report_progress(stage);
        })?
    } else {
        let password = password.ok_or(OxideFileError::CryptoError)?;
        encrypt_oxide_file(&payload, password, metadata)?
    };
    let bytes = oxide_file.to_bytes()?;
    report_progress("serializing_file");
    Ok(bytes)
}

fn count_auth_preflight(
    label: &str,
    auth: &SavedAuth,
    embed_keys: bool,
    count_auth_kind: bool,
    result: &mut ExportPreflightResult,
) {
    if count_auth_kind {
        match auth.auth_type() {
            AuthType::Password => result.connections_with_passwords += 1,
            AuthType::Agent => result.connections_with_agent += 1,
            AuthType::Shared | AuthType::KeyboardInteractive => {}
            AuthType::Key | AuthType::ManagedKey | AuthType::Certificate => {
                result.connections_with_keys += 1
            }
        }
    }
    if auth_has_saved_passphrase(auth) {
        match auth {
            SavedAuth::ManagedKey { .. } => result.managed_key_passphrase_count += 1,
            _ => result.key_passphrase_count += 1,
        }
    }
    if !embed_keys {
        return;
    }
    if let Some(path) = auth.key_path() {
        count_key_path(label, path, result);
    }
    if let Some(path) = auth.cert_path() {
        count_key_path(label, path, result);
    }
}

fn collect_managed_key_id(auth: &SavedAuth, managed_key_ids: &mut HashSet<String>) {
    if let SavedAuth::ManagedKey { key_id, .. } = auth {
        managed_key_ids.insert(key_id.clone());
    }
}

fn auth_uses_managed_key(auth: &SavedAuth) -> bool {
    matches!(auth, SavedAuth::ManagedKey { .. })
}

fn auth_has_saved_passphrase(auth: &SavedAuth) -> bool {
    match auth {
        SavedAuth::Key {
            has_passphrase,
            passphrase_keychain_id,
            ..
        }
        | SavedAuth::Certificate {
            has_passphrase,
            passphrase_keychain_id,
            ..
        } => *has_passphrase && passphrase_keychain_id.is_some(),
        SavedAuth::ManagedKey {
            passphrase_keychain_id,
            ..
        } => passphrase_keychain_id.is_some(),
        _ => false,
    }
}

fn count_key_path(label: &str, path: &str, result: &mut ExportPreflightResult) {
    match expand_home(Path::new(path)).and_then(|path| fs::metadata(path).ok()) {
        Some(metadata) => result.total_key_bytes += metadata.len(),
        None => result
            .missing_keys
            .push((label.to_string(), path.to_string())),
    }
}

fn export_connection(
    store: &ConnectionStore,
    conn: &SavedConnection,
    options: &OxideExportOptions,
    forwards: Vec<EncryptedForward>,
) -> Result<EncryptedConnection, OxideFileError> {
    let proxy_chain = export_proxy_chain(store, conn, options)?;
    Ok(EncryptedConnection {
        source_connection_id: Some(conn.id.clone()),
        name: conn.name.clone(),
        group: conn.group.clone(),
        notes: conn.notes.clone(),
        host: conn.host.clone(),
        port: conn.port,
        username: conn.username.clone(),
        auth: export_auth(store, &conn.auth, options)?,
        color: conn.color.clone(),
        icon_background_color: conn.icon_background_color.clone(),
        icon: conn.icon.clone(),
        tags: conn.tags.clone(),
        options: crate::ConnectionOptions {
            login_actions: None,
            pre_connect_command: None,
            host_tool_overrides: Default::default(),
            ..conn.options.clone()
        },
        upstream_proxy: export_upstream_proxy_policy(&conn.upstream_proxy),
        proxy_chain,
        forwards,
        privilege_credentials: export_privilege_credentials(store, conn, options)?,
    })
}

fn export_privilege_credentials(
    store: &ConnectionStore,
    conn: &SavedConnection,
    options: &OxideExportOptions,
) -> Result<Vec<EncryptedPrivilegeCredential>, OxideFileError> {
    if !options.include_passwords {
        return Ok(Vec::new());
    }

    store
        .export_connection_privilege_records(conn)?
        .into_iter()
        .map(|record| {
            let credential = record.metadata;
            Ok(EncryptedPrivilegeCredential {
                // A connection archive carries a scoped copy, never a new global default on import.
                id: if credential.connection_id == crate::SSH_COMMON_PRIVILEGE_SCOPE_ID {
                    format!("ssh-common:{}", credential.id)
                } else {
                    credential.id.clone()
                },
                connection_id: conn.id.clone(),
                label: credential.label.clone(),
                prompt_type: credential.prompt_type,
                response_mode: credential.response_mode,
                username_hint: credential.username_hint.clone(),
                prompt_patterns: credential.prompt_patterns.clone(),
                host_patterns: Vec::new(),
                second_factor_patterns: if credential.response_mode.waits_for_totp() {
                    credential.second_factor_patterns.clone()
                } else {
                    Vec::new()
                },
                second_factor_user_hint: if credential.response_mode.waits_for_totp() {
                    credential.second_factor_user_hint.clone()
                } else {
                    None
                },
                totp_credential_id: credential.totp_credential_id.clone(),
                secret: record.secret.map(SecretString::into_zeroizing),
                enabled: credential.enabled,
                require_click_to_send: credential.require_click_to_send,
                created_at: credential.created_at,
                updated_at: credential.updated_at,
            })
        })
        .collect()
}

fn export_upstream_proxy_policy(policy: &SavedUpstreamProxyPolicy) -> EncryptedUpstreamProxyPolicy {
    match policy {
        SavedUpstreamProxyPolicy::UseGlobal => EncryptedUpstreamProxyPolicy::UseGlobal,
        SavedUpstreamProxyPolicy::Direct => EncryptedUpstreamProxyPolicy::Direct,
        SavedUpstreamProxyPolicy::Custom { proxy } => EncryptedUpstreamProxyPolicy::Custom {
            proxy: EncryptedUpstreamProxyConfig {
                protocol: proxy.protocol,
                host: proxy.host.clone(),
                port: proxy.port,
                auth: export_upstream_proxy_auth(&proxy.auth),
                remote_dns: proxy.remote_dns,
                no_proxy: proxy.no_proxy.clone(),
            },
        },
    }
}

fn export_upstream_proxy_auth(auth: &SavedUpstreamProxyAuth) -> EncryptedUpstreamProxyAuth {
    match auth {
        SavedUpstreamProxyAuth::None => EncryptedUpstreamProxyAuth::None,
        SavedUpstreamProxyAuth::Password { username, .. } => {
            // .oxide archives preserve proxy auth metadata only; the password and
            // local keychain id are intentionally not portable.
            EncryptedUpstreamProxyAuth::Password {
                username: username.clone(),
            }
        }
    }
}

fn referenced_export_jump<'a>(
    store: &'a ConnectionStore,
    conn: &SavedConnection,
) -> Result<Option<&'a SavedConnection>, OxideFileError> {
    let Some(jump_id) = conn
        .options
        .jump_host
        .as_deref()
        .filter(|_| conn.proxy_chain.is_empty())
    else {
        return Ok(None);
    };
    store.get(jump_id).map(Some).ok_or_else(|| {
        OxideFileError::InvalidFormat(format!(
            "Connection '{}' references jump host '{}' which does not exist. Please ensure all jump hosts are saved before exporting.",
            conn.name, jump_id
        ))
    })
}

fn export_proxy_chain(
    store: &ConnectionStore,
    conn: &SavedConnection,
    options: &OxideExportOptions,
) -> Result<Vec<EncryptedProxyHop>, OxideFileError> {
    if !conn.proxy_chain.is_empty() {
        return conn
            .proxy_chain
            .iter()
            .map(|hop| export_proxy_hop(store, hop, options))
            .collect();
    }

    let Some(jump) = referenced_export_jump(store, conn)? else {
        return Ok(Vec::new());
    };
    Ok(vec![EncryptedProxyHop {
        totp_credential_id: jump.options.totp_credential_id.clone(),
        host: jump.host.clone(),
        port: jump.port,
        username: jump.username.clone(),
        auth: export_auth(store, &jump.auth, options)?,
    }])
}

fn export_proxy_hop(
    store: &ConnectionStore,
    hop: &SavedProxyHop,
    options: &OxideExportOptions,
) -> Result<EncryptedProxyHop, OxideFileError> {
    Ok(EncryptedProxyHop {
        totp_credential_id: hop.totp_credential_id.clone(),
        host: hop.host.clone(),
        port: hop.port,
        username: hop.username.clone(),
        auth: export_auth(store, &hop.auth, options)?,
    })
}

fn export_auth(
    store: &ConnectionStore,
    auth: &SavedAuth,
    options: &OxideExportOptions,
) -> Result<EncryptedAuth, OxideFileError> {
    match auth {
        SavedAuth::Shared { credential_id } => Ok(EncryptedAuth::Shared {
            credential_id: credential_id.clone(),
        }),
        SavedAuth::Password { .. } => Ok(EncryptedAuth::Password {
            empty_password: auth.uses_empty_password(),
            password: if options.include_passwords {
                store
                    .get_saved_auth_password(auth)
                    .ok()
                    .map(SecretString::into_zeroizing)
                    .unwrap_or_else(|| Zeroizing::new(String::new()))
            } else {
                Zeroizing::new(String::new())
            },
        }),
        SavedAuth::Key { key_path, .. } => Ok(EncryptedAuth::Key {
            key_path: key_path.clone(),
            passphrase: if options.include_key_passphrases {
                store
                    .get_saved_auth_passphrase(auth)
                    .ok()
                    .flatten()
                    .map(SecretString::into_zeroizing)
            } else {
                None
            },
            embedded_key: if options.embed_keys {
                read_and_embed_key(key_path)?
            } else {
                None
            },
            managed_key: None,
        }),
        SavedAuth::Certificate {
            key_path,
            cert_path,
            ..
        } => Ok(EncryptedAuth::Certificate {
            key_path: key_path.clone(),
            cert_path: cert_path.clone(),
            passphrase: if options.include_key_passphrases {
                store
                    .get_saved_auth_passphrase(auth)
                    .ok()
                    .flatten()
                    .map(SecretString::into_zeroizing)
            } else {
                None
            },
            embedded_key: if options.embed_keys {
                read_and_embed_key(key_path)?
            } else {
                None
            },
            embedded_cert: if options.embed_keys {
                read_and_embed_key(cert_path)?
            } else {
                None
            },
            managed_key: None,
        }),
        SavedAuth::ManagedKey { key_id, .. } => {
            if !options.include_managed_keys {
                return Err(OxideFileError::InvalidFormat(
                    "Managed key export is disabled for a selected connection".to_string(),
                ));
            }
            let metadata = store
                .managed_ssh_key_metadata(key_id)
                .map_err(|error| OxideFileError::InvalidFormat(error.to_string()))?;
            let private_key = store
                .resolve_managed_ssh_key_private_key(key_id)
                .map_err(|error| OxideFileError::InvalidFormat(error.to_string()))?;
            Ok(EncryptedAuth::Key {
                key_path: managed_key_fallback_filename(&metadata.fingerprint),
                passphrase: if options.include_managed_key_passphrases {
                    store
                        .get_saved_auth_passphrase(auth)
                        .ok()
                        .flatten()
                        .map(SecretString::into_zeroizing)
                } else {
                    None
                },
                // The encoded private key is secret material and remains inside
                // the encrypted .oxide payload with Zeroizing ownership.
                embedded_key: Some(Zeroizing::new(
                    BASE64.encode(private_key.expose_secret().as_bytes()),
                )),
                managed_key: Some(EncryptedManagedKeyMetadata {
                    certificate: metadata.certificate,
                    key_id: metadata.id,
                    name: metadata.name,
                    fingerprint: Some(metadata.fingerprint),
                    public_key: Some(metadata.public_key),
                    origin: Some("oxide_import".to_string()),
                    requires_passphrase: Some(metadata.requires_passphrase),
                }),
            })
        }
        SavedAuth::KeyboardInteractive => Ok(EncryptedAuth::KeyboardInteractive),
        SavedAuth::Agent => Ok(EncryptedAuth::Agent),
        SavedAuth::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
        } => Ok(EncryptedAuth::KerberosPreferred {
            server_identity: server_identity.clone(),
            delegate_credentials: *delegate_credentials,
            fallback: Box::new(export_auth(store, fallback, options)?),
        }),
    }
}

fn managed_key_fallback_filename(fingerprint: &str) -> String {
    let sanitized = fingerprint
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    format!("managed-{}.key", sanitized)
}

fn export_forward(forward: &OxideForwardRecord) -> EncryptedForward {
    EncryptedForward {
        id: forward.id.clone(),
        forward_type: forward.forward_type.clone(),
        bind_address: forward.bind_address.clone(),
        bind_port: forward.bind_port,
        target_host: forward.target_host.clone(),
        target_port: forward.target_port,
        description: forward.description.clone(),
        auto_start: forward.auto_start,
        tunnel: forward.tunnel.clone(),
    }
}

fn read_and_embed_key(path: &str) -> Result<Option<Zeroizing<String>>, OxideFileError> {
    let Some(path) = expand_home(Path::new(path)) else {
        return Ok(None);
    };
    if !path.exists() {
        return Ok(None);
    }
    let metadata = fs::metadata(&path)?;
    if metadata.len() > EMBEDDED_KEY_MAX_BYTES {
        return Err(OxideFileError::InvalidFormat(
            "Key file exceeds 1MB limit".to_string(),
        ));
    }
    // Embedded private keys are serialized into the encrypted .oxide payload;
    // wipe the raw file bytes after producing the encoded in-memory copy.
    let mut key_bytes = fs::read(path)?;
    let encoded = Zeroizing::new(BASE64.encode(&key_bytes));
    key_bytes.zeroize();
    Ok(Some(encoded))
}

fn count_quick_commands_for_export(snapshot_json: Option<&str>) -> Option<(usize, usize)> {
    let value = serde_json::from_str::<Value>(snapshot_json?).ok()?;
    let commands = value.get("commands")?.as_array()?.len();
    let categories = value
        .get("collections")
        .or_else(|| value.get("categories"))?
        .as_array()?
        .len();
    Some((commands, categories))
}

fn count_serial_profiles_for_export(snapshot_json: Option<&str>) -> Option<usize> {
    let value = serde_json::from_str::<Value>(snapshot_json?).ok()?;
    value.get("records")?.as_array().map(|records| {
        records.len()
            + value
                .get("tombstones")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
    })
}

fn count_telnet_profiles_for_export(snapshot_json: Option<&str>) -> Option<usize> {
    let value = serde_json::from_str::<Value>(snapshot_json?).ok()?;
    value.get("records")?.as_array().map(|records| {
        records.len()
            + value
                .get("tombstones")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
    })
}

fn count_ble_profiles_for_export(snapshot_json: Option<&str>) -> Option<usize> {
    let value = serde_json::from_str::<Value>(snapshot_json?).ok()?;
    value.get("records")?.as_array().map(|records| {
        records.len()
            + value
                .get("tombstones")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
    })
}

fn count_mosh_profiles_for_export(snapshot_json: Option<&str>) -> Option<usize> {
    let value = serde_json::from_str::<Value>(snapshot_json?).ok()?;
    value.get("records")?.as_array().map(|records| {
        records.len()
            + value
                .get("tombstones")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
    })
}

fn count_standalone_sftp_profiles_for_export(snapshot_json: Option<&str>) -> Option<usize> {
    let snapshot =
        serde_json::from_str::<StandaloneSftpProfilesSyncSnapshot>(snapshot_json?).ok()?;
    Some(snapshot.record_count() + snapshot.tombstones.len())
}

fn portable_standalone_sftp_profiles_json(
    snapshot_json: &str,
    logins: &mut HashSet<String>,
) -> Result<String, OxideFileError> {
    let mut snapshot = serde_json::from_str::<StandaloneSftpProfilesSyncSnapshot>(snapshot_json)
        .map_err(|error| {
            OxideFileError::InvalidFormat(format!(
                "Invalid standalone SFTP profiles snapshot for .oxide export: {error}"
            ))
        })?;
    for profile in &mut snapshot.records {
        logins.extend(
            profile
                .ssh_auths()
                .filter_map(SavedAuth::shared_credential_id)
                .map(str::to_owned),
        );
        crate::store::make_standalone_sftp_profile_portable(profile);
    }
    for profile in snapshot
        .ftp
        .as_mut()
        .into_iter()
        .flat_map(|s| &mut s.records)
    {
        crate::store::make_ftp_profile_portable(profile);
    }
    serde_json::to_string(&snapshot).map_err(|error| {
        OxideFileError::InvalidFormat(format!(
            "Failed to serialize standalone SFTP profiles for .oxide export: {error}"
        ))
    })
}

fn count_remote_desktop_profiles_for_export(snapshot_json: Option<&str>) -> Option<usize> {
    let snapshot =
        serde_json::from_str::<RemoteDesktopProfilesSyncSnapshot>(snapshot_json?).ok()?;
    Some(snapshot.records.len() + snapshot.tombstones.len())
}
