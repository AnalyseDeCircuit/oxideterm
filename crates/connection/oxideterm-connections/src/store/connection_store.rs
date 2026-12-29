#[derive(Default)]
struct LaunchCredentials<'a> {
    logins: HashSet<&'a str>,
    totps: HashSet<&'a str>,
}

impl<'a> LaunchCredentials<'a> {
    fn add_route(&mut self, auth: &'a SavedAuth, totp: Option<&'a str>, hops: &'a [SavedProxyHop]) {
        self.logins.extend(auth.shared_credential_id());
        self.totps.extend(totp);
        for hop in hops {
            self.logins.extend(hop.auth.shared_credential_id());
            self.totps.extend(hop.totp_credential_id.as_deref());
        }
    }
}

impl ConnectionStore {
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let mut store = Self::load_without_side_effects(path)?;
        if store.migrate_legacy_credentials()? {
            store.save()?;
        }
        // A previous publication may have failed its directory sync. Do not
        // retire the previous catalog's credentials until the new entry is durable.
        if !store.data.pending_keychain_cleanup.is_empty() {
            let directory = store
                .path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            if let Err(error) = oxideterm_atomic_file::sync_directory(directory) {
                tracing::warn!(%error, "Connection store cleanup deferred");
                return Ok(store);
            }
        }
        let _ = store.retry_persisted_keychain_cleanup();
        Ok(store)
    }

    pub fn load_read_only(path: impl Into<PathBuf>) -> Result<Self> {
        // CLI and inspection callers need normalized data without triggering
        // legacy keychain migration or rewriting the store on disk.
        Self::load_without_side_effects(path.into())
    }

    fn load_without_side_effects(path: PathBuf) -> Result<Self> {
        Self::read_store(path, None)
    }

    pub fn resolve_current_managed_key(
        path: &Path,
        id: &str,
    ) -> Result<(SecretString, Option<String>)> {
        let store = Self::read_store(path.to_owned(), Some(id))?;
        let private_key = store.resolve_managed_ssh_key_private_key(id)?;
        let certificate = std::sync::Arc::unwrap_or_clone(store.data.0)
            .managed_ssh_keys
            .into_iter()
            .find(|key| key.id == id)
            .and_then(|key| key.certificate);
        Ok((private_key, certificate))
    }

    // A key-only read is private: the partial model must never escape as a writable store.
    fn read_store(path: PathBuf, key_only: Option<&str>) -> Result<Self> {
        let revision = write_coordination::StoreRevision::open(&path);
        let gate = revision.gate.clone();
        let generation = gate.lock();
        let loaded = match fs::read(&path) {
            Ok(bytes) => {
                let bytes = zeroize::Zeroizing::new(bytes);
                generation.observe_file(Some(&bytes));
                if let Some((format, key)) = key_only.and_then(|id| generation.managed_key(id)) {
                    if format == ConnectionStoreStorageFormat::Encrypted {
                        let config_key = load_config_encryption_key()?.ok_or_else(|| anyhow::anyhow!(
                            "encrypted connections require the local config key from the OS keychain"
                        ))?;
                        let envelope = serde_json::from_slice(&bytes)
                            .context("failed to parse encrypted connections envelope")?;
                        drop(decrypt_connection_store_payload(envelope, &config_key)?);
                    }
                    LoadedConnectionStoreData {
                        data: ConnectionStoreData {
                            managed_ssh_keys: vec![key],
                            ..Default::default()
                        },
                        format,
                    }
                } else {
                    decode_connection_store_data(&bytes).map_err(|error| {
                        tracing::warn!(
                            path = %path.display(),
                            error = %format!("{error:#}"),
                            "failed to parse connection store"
                        );
                        error.context(format!("failed to parse {}", path.display()))
                    })?
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                generation.observe_file(None);
                LoadedConnectionStoreData {
                    data: ConnectionStoreData::default(),
                    format: ConnectionStoreStorageFormat::Missing,
                }
            }
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %format!("{error:#}"),
                    "failed to read connection store"
                );
                return Err(error).with_context(|| format!("failed to read {}", path.display()));
            }
        };
        revision.observe(generation.get());
        #[cfg(target_os = "macos")]
        let privilege_keychain = ConnectionKeychain::with_macos_device_owner_authentication(
            PRIVILEGE_CREDENTIAL_KEYCHAIN_SERVICE,
            "OxideTerm needs to access your privilege helper credential",
        );
        #[cfg(not(target_os = "macos"))]
        let privilege_keychain =
            ConnectionKeychain::with_service(PRIVILEGE_CREDENTIAL_KEYCHAIN_SERVICE);

        let mut store = Self {
            revision,
            staged_edits: None,
            path,
            data: StoreSnapshot(loaded.data.into()),
            storage_format: loaded.format,
            keychain: ConnectionKeychain::default(),
            managed_keychain: ConnectionKeychain::with_service(MANAGED_SSH_KEYCHAIN_SERVICE),
            privilege_keychain,
        };
        store.normalize();
        generation.remember_keys(store.storage_format, &store.data.managed_ssh_keys);
        tracing::debug!(
            path = %store.path.display(),
            connections = store.data.connections.len(),
            remote_desktop_profiles = store.data.remote_desktop_profiles.len(),
            "loaded connection store"
        );
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn connections(&self) -> &[SavedConnection] {
        &self.data.connections
    }

    pub fn connection_infos(&self) -> Vec<ConnectionInfo> {
        self.data
            .connections
            .iter()
            .map(ConnectionInfo::from)
            .collect()
    }

    pub fn serial_profiles(&self) -> &[SerialProfile] {
        &self.data.serial_profiles
    }

    pub fn container_profiles(&self) -> &[ContainerProfile] {
        &self.data.container_profiles
    }

    pub fn get_container_profile(&self, id: &str) -> Option<&ContainerProfile> {
        self.data
            .container_profiles
            .iter()
            .find(|profile| profile.id == id)
    }

    pub fn sqlite_profiles(&self) -> &[SqliteProfile] {
        &self.data.sqlite_profiles
    }

    pub fn get_sqlite_profile(&self, id: &str) -> Option<&SqliteProfile> {
        self.data
            .sqlite_profiles
            .iter()
            .find(|profile| profile.id == id)
    }

    pub fn ble_profiles(&self) -> &[BleProfile] {
        &self.data.ble_profiles
    }

    pub fn telnet_profiles(&self) -> &[TelnetProfile] {
        &self.data.telnet_profiles
    }

    pub fn mosh_profiles(&self) -> &[MoshProfile] {
        &self.data.mosh_profiles
    }

    pub fn get_mosh_profile(&self, id: &str) -> Option<&MoshProfile> {
        self.data
            .mosh_profiles
            .iter()
            .find(|profile| profile.id == id)
    }

    pub fn et_profiles(&self) -> &[SavedEtProfile] {
        &self.data.et_profiles
    }

    pub fn get_et_profile(&self, id: &str) -> Option<&SavedEtProfile> {
        self.data
            .et_profiles
            .iter()
            .find(|profile| profile.id == id)
    }

    pub fn list_et_profiles(&self) -> &[SavedEtProfile] {
        self.et_profiles()
    }

    pub fn standalone_sftp_profiles(&self) -> &[StandaloneSftpProfile] {
        &self.data.standalone_sftp_profiles
    }

    pub fn get_standalone_sftp_profile(&self, id: &str) -> Option<&StandaloneSftpProfile> {
        self.data
            .standalone_sftp_profiles
            .iter()
            .find(|profile| profile.id == id)
    }

    pub fn remote_desktop_profiles(&self) -> &[RemoteDesktopProfile] {
        &self.data.remote_desktop_profiles
    }

    pub fn get_remote_desktop_profile(&self, id: &str) -> Option<&RemoteDesktopProfile> {
        self.data
            .remote_desktop_profiles
            .iter()
            .find(|profile| profile.id == id)
    }

    pub fn groups(&self) -> &[String] {
        &self.data.groups
    }

    pub fn get(&self, id: &str) -> Option<&SavedConnection> {
        // The same profile supplies several independent policies when mounting a pane.
        // Recheck the identity so edits and reorderings cannot invalidate this hint.
        let last = &self.revision.last_host;
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(host) = self
            .data
            .connections
            .get(last.load(Relaxed))
            .filter(|c| c.id == id)
        {
            return Some(host);
        }
        let (index, host) = self
            .data
            .connections
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == id)?;
        last.store(index, Relaxed);
        Some(host)
    }

    /// A background launch may read its own profile and credential dependencies, never
    /// publish this partial catalog. In particular don't clone every host on a double click.
    pub fn launch_reader(
        &self,
        profile: LaunchProfile<'_>,
    ) -> impl std::ops::Deref<Target = Self> + Send + use<> {
        let source = &self.data;
        let mut data = ConnectionStoreData {
            global_proxy_credential_revision: source.global_proxy_credential_revision.clone(),
            global_proxy_credential_cleared: source.global_proxy_credential_cleared,
            synced_global_proxy_reference: source.synced_global_proxy_reference.clone(),
            ..Default::default()
        };
        let mut needed = LaunchCredentials::default();
        match profile {
            LaunchProfile::Ssh(id) => {
                if let Some(target) = self.get(id) {
                    let jump = target
                        .options
                        .jump_host
                        .as_deref()
                        .filter(|_| target.proxy_chain.is_empty())
                        .filter(|key| *key != id)
                        .and_then(|key| self.get(key));
                    for saved in std::iter::once(target).chain(jump) {
                        needed.add_route(
                            &saved.auth,
                            saved.options.totp_credential_id.as_deref(),
                            &saved.proxy_chain,
                        );
                        data.connections.push(saved.clone());
                        if let Some(generation) = source.ssh_identity_generations.get(&saved.id) {
                            data.ssh_identity_generations
                                .insert(saved.id.clone(), *generation);
                        }
                    }
                }
            }
            LaunchProfile::Mosh(id) => {
                if let Some(p) = self.get_mosh_profile(id) {
                    needed.add_route(&p.auth, None, &p.proxy_chain);
                    data.mosh_profiles.push(p.clone());
                }
            }
            LaunchProfile::Et(id) => {
                if let Some(p) = self.get_et_profile(id) {
                    needed.add_route(&p.auth, None, &p.proxy_chain);
                    if let Some(jump) = &p.jumphost {
                        needed.logins.extend(jump.auth.shared_credential_id());
                    }
                    data.et_profiles.push(p.clone());
                }
            }
            LaunchProfile::Sftp(id) => {
                if let Some(p) = self.get_standalone_sftp_profile(id) {
                    needed.add_route(&p.auth, None, &p.proxy_chain);
                    if let Some(second) = &p.secondary_endpoint {
                        needed.add_route(&second.auth, None, &second.proxy_chain);
                    }
                    data.standalone_sftp_profiles.push(p.clone());
                }
            }
            LaunchProfile::Desktop(id) => data
                .remote_desktop_profiles
                .extend(self.get_remote_desktop_profile(id).cloned()),
        }
        for record in &source.ssh_login_credentials {
            if needed.logins.is_empty() {
                break;
            }
            if needed.logins.remove(record.id.as_str()) {
                data.ssh_login_credentials.push(record.clone());
            }
        }
        for record in &source.totp_credentials {
            if needed.totps.is_empty() {
                break;
            }
            if needed.totps.remove(record.id.as_str()) {
                data.totp_credentials.push(record.clone());
            }
        }
        Box::new(Self {
            data: StoreSnapshot(data.into()),
            revision: self.revision.clone(),
            staged_edits: None,
            path: self.path.clone(),
            storage_format: self.storage_format,
            keychain: self.keychain.clone(),
            managed_keychain: self.managed_keychain.clone(),
            privilege_keychain: self.privilege_keychain.clone(),
        })
    }

    pub fn save(&self) -> Result<()> {
        if self.staged_edits.is_some() {
            return Ok(());
        }
        self.publish_catalog()?
            .into_result()
            .context("Failed to sync connection store directory")
    }

    fn publish_catalog(&self) -> Result<oxideterm_atomic_file::Published> {
        use std::io::Write as _;

        self.revision.invalidate_catalog();
        let generation = self.revision.gate.lock();
        if generation.get() != self.revision.observed() {
            tracing::warn!(
                path = %self.path.display(),
                "connection store save rejected due to concurrent modification in another window"
            );
            bail!("The connection store changed in another window; reload before saving");
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let data = zeroize::Zeroizing::new(encode_connection_store_data(
            &self.data,
            self.storage_format,
        )?);
        let published = oxideterm_atomic_file::publish_stream(&self.path, |file| {
            file.write_all(&data)?;
            fail_before_atomic_replace_for_tests()
        })
        .inspect_err(|error| {
            tracing::warn!(
                path = %self.path.display(),
                error = %format!("{error:#}"),
                "failed to replace connection store file"
            );
        })
        .with_context(|| format!("failed to replace {}", self.path.display()))?;
        generation.observe_file(Some(&data));
        if !self.data.managed_ssh_keys.is_empty()
            && validate_connection_store_version(&self.data).is_ok()
        {
            generation.remember_keys(self.storage_format, &self.data.managed_ssh_keys);
        }
        self.revision.observe(generation.get());
        tracing::debug!(
            path = %self.path.display(),
            connections = self.data.connections.len(),
            "saved connection store"
        );
        Ok(published)
    }

    fn data_dir(&self) -> Result<&Path> {
        self.path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("invalid connections store path"))
    }

    fn store_managed_ssh_key_secret(
        &self,
        secret_id: &str,
        secret: &SecretString,
    ) -> Result<ManagedSshKeySecretWrite> {
        match self.managed_keychain.store(secret_id, secret) {
            Ok(()) => Ok(ManagedSshKeySecretWrite {
                created_config_key: false,
            }),
            Err(_keychain_error) => {
                let _ = self.managed_keychain.delete(secret_id);
                let (config_key, created_config_key) = get_or_create_config_encryption_key()?;
                write_managed_ssh_key_secret_file(
                    self.data_dir()?,
                    secret_id,
                    secret,
                    &config_key,
                )?;
                Ok(ManagedSshKeySecretWrite { created_config_key })
            }
        }
    }

    fn get_managed_ssh_key_secret(&self, secret_id: &str) -> Result<SecretString> {
        match self.managed_keychain.get_preserving_multiline(secret_id) {
            Ok(secret) => Ok(secret),
            Err(keychain_error) => {
                let config_key = load_config_encryption_key()?.ok_or_else(|| {
                    anyhow::anyhow!(
                        "Managed SSH key secret unavailable from keychain ({keychain_error:#}) and local config key is missing"
                    )
                })?;
                read_managed_ssh_key_secret_file(self.data_dir()?, secret_id, &config_key)
                    .with_context(|| {
                        format!(
                            "managed SSH key secret unavailable from keychain ({keychain_error:#}) or encrypted file"
                        )
                    })
            }
        }
    }

    fn delete_managed_ssh_key_secret(&self, secret_id: &str) -> Result<()> {
        let keychain_result = self.managed_keychain.delete(secret_id);
        let file_result = delete_managed_ssh_key_secret_file(self.data_dir()?, secret_id);

        match (keychain_result, file_result) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(_keychain_error), Ok(())) => Ok(()),
            (Ok(()), Err(file_error)) => Err(file_error),
            (Err(keychain_error), Err(file_error)) => Err(anyhow::anyhow!(
                "failed to delete managed SSH key secret from keychain ({keychain_error:#}) and encrypted file ({file_error:#})"
            )),
        }
    }

    fn retry_persisted_keychain_cleanup(&mut self) -> Result<()> {
        if self.staged_edits.is_some() {
            return Ok(());
        }
        if self.cleanup_queued_keychain_entries() {
            self.save()?;
        }
        Ok(())
    }

    fn cleanup_queued_keychain_entries(&mut self) -> bool {
        let connection_count = self.data.pending_keychain_cleanup.len();
        let privilege_count = self.data.pending_privilege_keychain_cleanup.len();
        if connection_count == 0 && privilege_count == 0 {
            return false;
        }
        // Imports can reuse a slot whose earlier deletion was deferred. A live
        // reference retires that cleanup request rather than its current secret.
        let mut active_ids = self.credential_reference_ids();
        // Proxy commands are deliberately excluded from sync credential bindings.
        active_ids.extend(
            self.data
                .connections
                .iter()
                .filter_map(|p| p.proxy_command.as_ref()?.keychain_id.clone()),
        );
        for profile in &self.data.standalone_sftp_profiles {
            active_ids.extend(
                profile
                    .proxy_command
                    .as_ref()
                    .and_then(|p| p.keychain_id.clone()),
            );
            active_ids.extend(
                profile
                    .secondary_endpoint
                    .as_ref()
                    .and_then(|s| s.proxy_command.as_ref())
                    .and_then(|p| p.keychain_id.clone()),
            );
        }
        let active_privilege_ids = collect_active_privilege_keychain_ids(&self.data);
        self.data
            .pending_keychain_cleanup
            .retain(|id| !active_ids.contains(id) && self.keychain.delete(id).is_err());
        self.data.pending_privilege_keychain_cleanup.retain(|id| {
            !active_privilege_ids.contains(id) && self.privilege_keychain.delete(id).is_err()
        });
        connection_count != self.data.pending_keychain_cleanup.len()
            || privilege_count != self.data.pending_privilege_keychain_cleanup.len()
    }

    pub fn upsert(
        &mut self,
        request: SaveConnectionRequest<impl SftpOnConnectUpdate>,
    ) -> Result<ConnectionInfo> {
        self.upsert_with_runtime_secrets(request)
            .map(|(connection, _secrets)| connection)
    }

    /// CLI and MCP edits copy options from a previously read profile. Keep
    /// revision validation and the write under the same reentrant writer gate.
    pub fn update_ssh_at_revision(
        &mut self,
        request: SaveConnectionRequest<impl SftpOnConnectUpdate>,
        expected: DateTime<Utc>,
    ) -> Result<ConnectionInfo> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let current = request.id.as_deref().and_then(|id| self.get(id));
        anyhow::ensure!(
            current.is_some_and(|profile| {
                profile.profile_revision() == expected
                    && profile.options.disable_remote_env_detection
                        == request.disable_remote_env_detection
            }),
            "The saved connection changed after the supplied revision"
        );
        self.upsert(request)
    }

    pub fn upsert_with_runtime_secrets(
        &mut self,
        request: SaveConnectionRequest<impl SftpOnConnectUpdate>,
    ) -> Result<(ConnectionInfo, SavedConnectionRuntimeSecrets)> {
        self.upsert_with_runtime_secrets_and_login_actions(request, None)
    }

    pub fn upsert_with_runtime_secrets_and_login_actions(
        &mut self,
        request: SaveConnectionRequest<impl SftpOnConnectUpdate>,
        login_edit: Option<LoginActions>,
    ) -> Result<(ConnectionInfo, SavedConnectionRuntimeSecrets)> {
        self.upsert_ssh(request, Default::default(), login_edit)
    }

    /// A live temporary node changes owners only after its entire profile is durable.
    pub fn save_temporary_ssh_profile(
        &mut self,
        request: SaveConnectionRequest<impl SftpOnConnectUpdate>,
        overrides: oxideterm_settings::HostToolOverrides,
    ) -> Result<(ConnectionInfo, SavedConnectionRuntimeSecrets)> {
        self.save_temporary_ssh_profile_with_login_actions(request, overrides, None)
    }

    pub fn save_temporary_ssh_profile_with_login_actions(
        &mut self,
        request: SaveConnectionRequest<impl SftpOnConnectUpdate>,
        overrides: oxideterm_settings::HostToolOverrides,
        login_edit: Option<LoginActions>,
    ) -> Result<(ConnectionInfo, SavedConnectionRuntimeSecrets)> {
        anyhow::ensure!(request.id.is_none(), "Expected a new SSH profile");
        let mut candidate = self.clone();
        let saved = candidate.upsert_ssh(request, overrides, login_edit)?;
        *self = candidate;
        Ok(saved)
    }

    pub(super) fn upsert_ssh(
        &mut self,
        request: SaveConnectionRequest<impl SftpOnConnectUpdate>,
        initial_overrides: oxideterm_settings::HostToolOverrides,
        login_edit: Option<LoginActions>,
    ) -> Result<(ConnectionInfo, SavedConnectionRuntimeSecrets)> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        self.validate_ssh_login_route(&request.auth, &request.proxy_chain)?;
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let notes = request.notes.and_then(|notes| {
                let notes = notes.trim().to_string();
                (!notes.is_empty()).then_some(notes)
            });
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Connection(id.clone()));
            let old_keychain_ids = self
                .get(&id)
                .map(collect_connection_keychain_ids)
                .unwrap_or_default();
            let original_identity = self.saved_ssh_identity(&id);
            let secret_replaced = request.auth.has_secret_draft()
                || request
                    .proxy_chain
                    .iter()
                    .any(|hop| hop.auth.has_secret_draft());
            let existing = self.get(&id).cloned();
            let previous_last_used_at = existing.as_ref().and_then(|conn| conn.last_used_at);
            let existing_auth = existing.as_ref().map(|conn| conn.auth.clone());
            let mut options = existing
                .as_ref()
                .map(|conn| conn.options.clone())
                .unwrap_or_else(|| ConnectionOptions {
                    host_tool_overrides: initial_overrides,
                    ..Default::default()
                });
            // Tauri preserves saved per-connection SSH options on edit and only
            // overwrites fields carried by the current form. This keeps imported
            // Tauri config tails such as compression/term_type from being dropped.
            options.connect_timeout_seconds = (request.connect_timeout_seconds
                != DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS)
                .then_some(request.connect_timeout_seconds.max(1));
            options.keep_alive_interval =
                if request.keep_alive_interval_seconds == DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS {
                    0
                } else {
                    request.keep_alive_interval_seconds.max(1)
                };
            options.keep_alive_count_max = (request.keep_alive_count_max
                != DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX)
                .then_some(request.keep_alive_count_max.max(1));
            options.agent_forwarding = request.agent_forwarding;
            options.identity_agent = request.identity_agent;
            options.agent_forwarding_socket = request.agent_forwarding_socket;
            options.legacy_ssh_compatibility = request.legacy_ssh_compatibility;
            request.ssh_algorithms.validate()?;
            options.compression = request
                .ssh_algorithms
                .compression
                .first()
                .is_some_and(|name| name != "none");
            options.ssh_algorithms = request.ssh_algorithms;
            options.totp_credential_id = request.totp_credential_id;
            options.dedicated_new_terminal_connection = request.dedicated_new_terminal_connection;
            if existing.is_none() {
                options.ssh_config_auth = request
                    .open_sftp_on_connect
                    .ssh_config_auth()
                    .cloned()
                    .map(Box::new);
            }
            if let Some(ssh_tools) = request.open_sftp_on_connect.ssh_tools() {
                options.ssh_tools = ssh_tools;
            }
            let policy = request
                .open_sftp_on_connect
                .policy_on_save(options.sftp_on_connect_policy());
            options.set_sftp_on_connect_policy(policy);
            options.ssh_channel_strategy = request.ssh_channel_strategy;
            options.x11_forwarding = request.x11_forwarding;
            if options.ssh_channel_strategy.requires_dedicated_consumers() {
                // Shared forwarding channels are outside the single-channel contract.
                options.agent_forwarding = false;
                options.x11_forwarding = Default::default();
            }
            if let Some(actions) = login_edit {
                options.login_actions = (!actions.steps.is_empty()).then_some(actions);
            } else if existing.as_ref().is_some_and(|old| {
                old.host != request.host.trim()
                    || old.username != request.username.trim()
                    || old.port != request.port
            }) {
                options.login_actions = None;
            }
            options.terminal = request.terminal;
            if let Some(term) = options.terminal.term_type.take() {
                options.term_type = normalize_terminal_type(Some(&term));
            }
            let (auth, auth_secret) =
                self.materialize_auth_with_runtime_secret(request.auth, existing_auth.as_ref())?;
            let (proxy_chain, proxy_chain_secrets) =
                self.materialize_proxy_chain_with_runtime_secrets(request.proxy_chain)?;
            if let (Some(old), Some(policy)) = (existing.as_ref(), options.ssh_config_auth.as_mut())
            {
                policy.edited(old, &auth, options.identity_agent.as_deref(), &proxy_chain);
            }
            if !proxy_chain.is_empty() {
                // A modern embedded route supersedes the legacy saved-connection reference.
                options.jump_host = None;
            }
            let (upstream_proxy, upstream_proxy_secret) = self
                .materialize_upstream_proxy_policy_with_runtime_secret(
                    request.upstream_proxy,
                    existing.as_ref().map(|conn| &conn.upstream_proxy),
                )?;
            let (proxy_command, proxy_command_secret) = self
                .materialize_proxy_command_with_runtime_secret(
                    request.proxy_command,
                    existing
                        .as_ref()
                        .and_then(|connection| connection.proxy_command.as_ref()),
                )?;
            let next_keychain_ids = collect_keychain_ids_for_parts(
                &auth,
                &proxy_chain,
                &upstream_proxy,
                proxy_command.as_ref(),
            );
            let post_connect_command = request.post_connect_command.and_then(|command| {
                let command = command.trim().to_string();
                (!command.is_empty()).then_some(command)
            });
            let icon = request.icon.and_then(|icon| {
                let icon = icon.trim().to_string();
                (!icon.is_empty()).then_some(icon)
            });
            // Tauri stores this command under options; the top-level field remains
            // readable for old native plaintext stores but is no longer emitted.
            options.post_connect_command = post_connect_command;
            options.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            options.default_project_directory =
                normalize_optional_text(request.default_project_directory);
            options.disable_remote_env_detection = request.disable_remote_env_detection;
            let connection = SavedConnection {
                id: id.clone(),
                version: existing
                    .as_ref()
                    .map(|conn| conn.version)
                    .unwrap_or(CONFIG_VERSION),
                name: non_empty(request.name.trim(), "Connection name")?.to_string(),
                group: group.clone(),
                notes,
                host: non_empty(request.host.trim(), "Host")?.to_string(),
                port: request.port.max(1),
                username: non_empty(request.username.trim(), "Username")?.to_string(),
                auth,
                proxy_chain,
                upstream_proxy,
                proxy_command,
                options,
                created_at: self.get(&id).map(|conn| conn.created_at).unwrap_or(now),
                // Editing metadata must not change recent-connection ordering.
                last_used_at: previous_last_used_at,
                updated_at: Some(now),
                color: request.color,
                icon_background_color: request.icon_background_color,
                icon,
                tags: request.tags,
                post_connect_command: None,
                privilege_credentials: existing
                    .map(|conn| conn.privilege_credentials)
                    .unwrap_or_default(),
            };
            if let Some(index) = self.data.connections.iter().position(|conn| conn.id == id) {
                self.data.connections[index] = connection;
            } else {
                self.data.connections.push(connection);
            }
            if let Some(group) = group {
                self.ensure_group(group)?;
            }
            self.record_cleared_credentials(previous_credentials);
            if original_identity.is_some()
                && (secret_replaced || self.saved_ssh_identity(&id) != original_identity)
            {
                self.data.rotate_ssh_identity(&id);
            }
            self.normalize();
            self.save()?;
            for keychain_id in old_keychain_ids
                .iter()
                .filter(|keychain_id| !next_keychain_ids.contains(*keychain_id))
            {
                self.retire_profile_secret(keychain_id);
            }
            Ok((
                ConnectionInfo::from(self.get(&id).expect("connection saved")),
                SavedConnectionRuntimeSecrets {
                    auth: auth_secret,
                    proxy_chain: proxy_chain_secrets,
                    upstream_proxy: upstream_proxy_secret,
                    proxy_command: proxy_command_secret,
                },
            ))
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Connection, id)])
            .map(|removed| removed[0])
    }

    pub fn set_connection_managed_ssh_key(
        &mut self,
        connection_id: &str,
        managed_key_id: &str,
    ) -> Result<SavedConnection> {
        // Keep key validation and the audited auth replacement on the same store revision.
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        self.managed_ssh_key_metadata(managed_key_id)?;
        let auth = SavedAuth::ManagedKey {
            key_id: managed_key_id.to_owned(),
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        };
        if !self.set_connection_auth_locked(connection_id, auth)? {
            bail!("Saved connection not found");
        }
        self.get(connection_id)
            .cloned()
            .context("Saved connection not found")
    }

    /// Replaces only the chosen authentication policy after its credentials have been confirmed.
    pub fn set_connection_auth(&mut self, id: &str, auth: SavedAuth) -> Result<bool> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        self.set_connection_auth_locked(id, auth)
    }

    fn set_connection_auth_locked(&mut self, id: &str, auth: SavedAuth) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_set",
            Some(id),
            None,
        );
        let audit_result = (|| {
            let Some(connection) = self.get(id) else {
                return Ok(false);
            };
            let old_keychain_ids = collect_connection_keychain_ids(connection);
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Connection(id.to_string()));
            let auth = self.materialize_auth(auth, Some(&connection.auth))?;
            let connection = self
                .data
                .connections
                .iter_mut()
                .find(|connection| connection.id == id)
                .expect("saved connection checked above");
            connection.auth = auth;
            connection.updated_at = Some(Utc::now());
            let next_keychain_ids = collect_connection_keychain_ids(connection);
            self.data.rotate_ssh_identity(id);
            self.record_cleared_credentials(previous_credentials);
            self.save()?;
            for keychain_id in old_keychain_ids
                .iter()
                .filter(|keychain_id| !next_keychain_ids.contains(*keychain_id))
            {
                let _ = self.keychain.delete(keychain_id);
            }
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    /// Stores a new SSH credential in the selected protected slot without touching recency.
    pub fn store_connection_credential(
        &mut self,
        id: &str,
        slot: ConnectionCredentialSlot,
        secret: &SecretString,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_set",
            Some(id),
            None,
        );
        let audit_result = (|| {
            let Some(connection) = self.get(id) else {
                return Ok(false);
            };
            let current_auth = match slot {
                ConnectionCredentialSlot::Primary => connection.auth.clone(),
                ConnectionCredentialSlot::ProxyHop { index } => connection
                    .proxy_chain
                    .get(index)
                    .map(|hop| hop.auth.clone())
                    .ok_or_else(|| anyhow::anyhow!("Proxy hop credential slot not found"))?,
                ConnectionCredentialSlot::UpstreamProxy => {
                    let SavedUpstreamProxyPolicy::Custom { proxy } = &connection.upstream_proxy
                    else {
                        bail!("The connection does not use a custom upstream proxy");
                    };
                    let SavedUpstreamProxyAuth::Password {
                        username,
                        keychain_id,
                        ..
                    } = &proxy.auth
                    else {
                        bail!("The custom upstream proxy is not configured for password auth");
                    };
                    let reference = keychain_id
                        .clone()
                        .unwrap_or_else(new_upstream_proxy_password_keychain_id);
                    let username = username.clone();
                    self.keychain.store(&reference, secret)?;
                    let connection = self
                        .data
                        .connections
                        .iter_mut()
                        .find(|connection| connection.id == id)
                        .expect("saved connection checked above");
                    let SavedUpstreamProxyPolicy::Custom { proxy } = &mut connection.upstream_proxy
                    else {
                        unreachable!("upstream proxy shape changed during one store update");
                    };
                    proxy.auth = SavedUpstreamProxyAuth::Password {
                        username,
                        keychain_id: Some(reference),
                        plaintext_password: None,
                    };
                    connection.updated_at = Some(Utc::now());
                    self.data.rotate_ssh_identity(id);
                    self.save()?;
                    return Ok(true);
                }
            };
            let (next_auth, reference) = auth_with_protected_credential(current_auth)?;
            self.keychain.store(&reference, secret)?;
            let connection = self
                .data
                .connections
                .iter_mut()
                .find(|connection| connection.id == id)
                .expect("saved connection checked above");
            match slot {
                ConnectionCredentialSlot::Primary => connection.auth = next_auth,
                ConnectionCredentialSlot::ProxyHop { index } => {
                    connection.proxy_chain[index].auth = next_auth;
                }
                ConnectionCredentialSlot::UpstreamProxy => unreachable!("handled above"),
            }
            connection.updated_at = Some(Utc::now());
            self.data.rotate_ssh_identity(id);
            self.save()?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    /// Forgets one SSH credential reference and deletes its protected value after persistence.
    pub fn forget_connection_credential(
        &mut self,
        id: &str,
        slot: ConnectionCredentialSlot,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_remove",
            Some(id),
            None,
        );
        let audit_result = (|| {
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Connection(id.to_string()));
            let Some(connection) = self.get(id) else {
                return Ok(false);
            };
            let (next_auth, reference) = match slot {
                ConnectionCredentialSlot::Primary => {
                    auth_without_protected_credential(&connection.auth)
                }
                ConnectionCredentialSlot::ProxyHop { index } => connection
                    .proxy_chain
                    .get(index)
                    .map(|hop| auth_without_protected_credential(&hop.auth))
                    .ok_or_else(|| anyhow::anyhow!("Proxy hop credential slot not found"))?,
                ConnectionCredentialSlot::UpstreamProxy => {
                    let SavedUpstreamProxyPolicy::Custom { proxy } = &connection.upstream_proxy
                    else {
                        bail!("The connection does not use a custom upstream proxy");
                    };
                    let SavedUpstreamProxyAuth::Password {
                        username,
                        keychain_id,
                        ..
                    } = &proxy.auth
                    else {
                        bail!("The custom upstream proxy is not configured for password auth");
                    };
                    let Some(reference) = keychain_id.clone() else {
                        return Ok(false);
                    };
                    let username = username.clone();
                    let connection = self
                        .data
                        .connections
                        .iter_mut()
                        .find(|connection| connection.id == id)
                        .expect("saved connection checked above");
                    let SavedUpstreamProxyPolicy::Custom { proxy } = &mut connection.upstream_proxy
                    else {
                        unreachable!("upstream proxy shape changed during one forget update");
                    };
                    proxy.auth = SavedUpstreamProxyAuth::Password {
                        username,
                        keychain_id: None,
                        plaintext_password: None,
                    };
                    connection.updated_at = Some(Utc::now());
                    self.record_cleared_credentials(previous_credentials);
                    self.save()?;
                    self.delete_or_queue_connection_keychain_entry(reference)?;
                    return Ok(true);
                }
            };
            let Some(reference) = reference else {
                return Ok(false);
            };
            let connection = self
                .data
                .connections
                .iter_mut()
                .find(|connection| connection.id == id)
                .expect("saved connection checked above");
            match slot {
                ConnectionCredentialSlot::Primary => connection.auth = next_auth,
                ConnectionCredentialSlot::ProxyHop { index } => {
                    connection.proxy_chain[index].auth = next_auth;
                }
                ConnectionCredentialSlot::UpstreamProxy => unreachable!("handled above"),
            }
            connection.updated_at = Some(Utc::now());
            self.record_cleared_credentials(previous_credentials);
            self.save()?;
            self.delete_or_queue_connection_keychain_entry(reference)?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    pub fn rename_connection(&mut self, id: &str, name: String) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(id),
            Some(&name),
        );
        let audit_result = (|| {
            let Some(connection) = self
                .data
                .connections
                .iter_mut()
                .find(|connection| connection.id == id)
            else {
                return Ok(false);
            };
            connection.name = non_empty(name.trim(), "Connection name")?.to_string();
            connection.updated_at = Some(Utc::now());
            self.normalize();
            self.save()?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    pub fn ensure_group(&mut self, name: String) -> Result<()> {
        let name = validate_group_name(&name)?;
        if !self.data.groups.contains(&name) {
            self.data.groups.push(name);
            self.normalize();
        }
        Ok(())
    }

    pub fn create_group(&mut self, name: String) -> Result<()> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(&name),
            None,
        );
        let audit_result = (|| {
            self.ensure_group(name)?;
            self.save()
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_group(&mut self, name: &str) -> Result<()> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_delete",
            Some(&name),
            None,
        );
        let audit_result = (|| {
            let name = validate_group_name(name)?;
            self.data
                .groups
                .retain(|group| !group_path_is_within(group, &name));
            let now = Utc::now();
            for profile in &mut self.data.plugin_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for conn in &mut self.data.connections {
                if conn
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    conn.group = None;
                    conn.updated_at = Some(now);
                }
            }
            for profile in &mut self.data.serial_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.local_terminal_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.telnet_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.ftp_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.mosh_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.et_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.standalone_sftp_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.remote_desktop_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            for profile in &mut self.data.sqlite_profiles {
                if profile
                    .group
                    .as_deref()
                    .is_some_and(|group| group_path_is_within(group, &name))
                {
                    profile.group = None;
                    profile.updated_at = now;
                }
            }
            self.save()
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn rename_group(&mut self, old_name: &str, new_name: String) -> Result<usize> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            None,
            Some("group"),
        );
        let audit_result = (|| {
            let old_name = validate_group_name(old_name)?;
            let new_name = validate_group_name(&new_name)?;
            if old_name == new_name {
                return Ok(0);
            }
            if group_path_is_within(&new_name, &old_name) {
                bail!("a group cannot be moved into its own subtree");
            }
            if self.data.groups.iter().any(|group| {
                group_path_is_within(group, &new_name) && !group_path_is_within(group, &old_name)
            }) {
                bail!("the destination group already exists");
            }

            let now = Utc::now();
            let mut updated = 0;
            for group in &mut self.data.groups {
                if let Some(renamed) = rename_group_path(group, &old_name, &new_name) {
                    *group = renamed;
                    updated += 1;
                }
            }
            for connection in &mut self.data.connections {
                if let Some(renamed) = connection
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    connection.group = Some(renamed);
                    connection.updated_at = Some(now);
                    updated += 1;
                }
            }
            for profile in &mut self.data.serial_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.plugin_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.local_terminal_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.telnet_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.ftp_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.mosh_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.et_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.standalone_sftp_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.remote_desktop_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.sqlite_profiles {
                if let Some(renamed) = profile
                    .group
                    .as_deref()
                    .and_then(|group| rename_group_path(group, &old_name, &new_name))
                {
                    profile.group = Some(renamed);
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            if updated > 0 {
                self.normalize();
                self.save()?;
            }
            Ok(updated)
        })();
        audit.finish(
            match &audit_result {
                Ok(0) => oxideterm_audit::AuditOutcome::Unchanged,
                Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        audit_result
    }

    pub fn move_to_group(&mut self, ids: &[String], group: Option<&str>) -> Result<usize> {
        self.move_session_assets_to_group(ids, &[], &[], &[], &[], &[], &[], &[], &[], &[], group)
    }

    pub fn move_sqlite_profiles_to_group(
        &mut self,
        sqlite_profile_ids: &[String],
        group: Option<&str>,
    ) -> Result<usize> {
        let original_groups = self.data.groups.clone();
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            None,
            Some("group_assignment"),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(group)?;
            let id_set = sqlite_profile_ids.iter().collect::<HashSet<_>>();
            let now = Utc::now();
            let mut updated = 0;
            for profile in &mut self.data.sqlite_profiles {
                if id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            if updated > 0 {
                self.normalize();
                self.save()?;
            }
            Ok(updated)
        })();
        if audit_result.is_err() {
            self.data.groups = original_groups;
        }
        audit.finish(
            match &audit_result {
                Ok(0) => oxideterm_audit::AuditOutcome::Unchanged,
                Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        audit_result
    }

    /// Moves container profile group assignments in one metadata save. Kept
    /// separate from move_session_assets_to_group so that call site keeps its
    /// published arity while container profiles join batch group moves.
    pub fn move_container_profiles_to_group(
        &mut self,
        container_profile_ids: &[String],
        group: Option<&str>,
    ) -> Result<usize> {
        let original_groups = self.data.groups.clone();
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            None,
            Some("group_assignment"),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(group)?;
            let id_set = container_profile_ids.iter().collect::<HashSet<_>>();
            let now = Utc::now();
            let mut updated = 0;
            for profile in &mut self.data.container_profiles {
                if id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            if updated > 0 {
                self.normalize();
                self.save()?;
            }
            Ok(updated)
        })();
        if audit_result.is_err() {
            self.data.groups = original_groups;
        }
        audit.finish(
            match &audit_result {
                Ok(0) => oxideterm_audit::AuditOutcome::Unchanged,
                Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        audit_result
    }

    /// Moves all saved Session Manager asset types in one metadata save.
    pub fn move_session_assets_to_group(
        &mut self,
        connection_ids: &[String],
        serial_profile_ids: &[String],
        ble_profile_ids: &[String],
        local_terminal_profile_ids: &[String],
        telnet_profile_ids: &[String],
        mosh_profile_ids: &[String],
        standalone_sftp_profile_ids: &[String],
        remote_desktop_ids: &[String],
        ftp_profile_ids: &[String],
        plugin_profile_ids: &[String],
        group: Option<&str>,
    ) -> Result<usize> {
        self.move_session_assets_to_group_with_et(
            connection_ids,
            serial_profile_ids,
            ble_profile_ids,
            local_terminal_profile_ids,
            telnet_profile_ids,
            mosh_profile_ids,
            &[],
            standalone_sftp_profile_ids,
            remote_desktop_ids,
            ftp_profile_ids,
            plugin_profile_ids,
            group,
        )
    }

    /// Moves all saved Session Manager asset types in one metadata save.
    pub fn move_session_assets_to_group_with_et(
        &mut self,
        connection_ids: &[String],
        serial_profile_ids: &[String],
        ble_profile_ids: &[String],
        local_terminal_profile_ids: &[String],
        telnet_profile_ids: &[String],
        mosh_profile_ids: &[String],
        et_profile_ids: &[String],
        standalone_sftp_profile_ids: &[String],
        remote_desktop_ids: &[String],
        ftp_profile_ids: &[String],
        plugin_profile_ids: &[String],
        group: Option<&str>,
    ) -> Result<usize> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let original_groups = self.data.groups.clone();
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            None,
            Some("group_assignment"),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(group)?;
            let connection_id_set = connection_ids.iter().collect::<HashSet<_>>();
            let local_terminal_profile_id_set =
                local_terminal_profile_ids.iter().collect::<HashSet<_>>();
            let serial_profile_id_set = serial_profile_ids.iter().collect::<HashSet<_>>();
            let ble_profile_id_set = ble_profile_ids.iter().collect::<HashSet<_>>();
            let telnet_profile_id_set = telnet_profile_ids.iter().collect::<HashSet<_>>();
            let mosh_profile_id_set = mosh_profile_ids.iter().collect::<HashSet<_>>();
            let et_profile_id_set = et_profile_ids.iter().collect::<HashSet<_>>();
            let standalone_sftp_profile_id_set =
                standalone_sftp_profile_ids.iter().collect::<HashSet<_>>();
            let remote_desktop_id_set = remote_desktop_ids.iter().collect::<HashSet<_>>();
            let ftp_profile_id_set = ftp_profile_ids.iter().collect::<HashSet<_>>();
            let now = Utc::now();
            let mut updated = 0;
            let plugin_ids = plugin_profile_ids.iter().collect::<HashSet<_>>();
            for profile in &mut self.data.plugin_profiles {
                if plugin_ids.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for conn in &mut self.data.connections {
                if connection_id_set.contains(&conn.id) && conn.group != group {
                    conn.group = group.clone();
                    conn.updated_at = Some(now);
                    updated += 1;
                }
            }
            for profile in &mut self.data.serial_profiles {
                if serial_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.ble_profiles {
                if ble_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.local_terminal_profiles {
                if local_terminal_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.telnet_profiles {
                if telnet_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.mosh_profiles {
                if mosh_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.et_profiles {
                if et_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.standalone_sftp_profiles {
                if standalone_sftp_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.ftp_profiles {
                if ftp_profile_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            for profile in &mut self.data.remote_desktop_profiles {
                if remote_desktop_id_set.contains(&profile.id) && profile.group != group {
                    profile.group = group.clone();
                    profile.updated_at = now;
                    updated += 1;
                }
            }
            if let Some(group) = group {
                self.ensure_group(group)?;
            }
            if updated > 0 {
                self.save()?;
            }
            Ok(updated)
        })();
        audit.finish(
            match &audit_result {
                Ok(0) if self.data.groups == original_groups => {
                    oxideterm_audit::AuditOutcome::Unchanged
                }
                Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        audit_result
    }

    pub fn duplicate(&mut self, id: &str) -> Result<Option<ConnectionInfo>> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_duplicate",
            Some(id),
            None,
        );
        let audit_result = (|| {
            let Some(mut duplicate) = self.get(id).cloned() else {
                return Ok(None);
            };
            duplicate.id = Uuid::new_v4().to_string();
            duplicate.name = format!("{} (Copy)", duplicate.name);
            duplicate.created_at = Utc::now();
            duplicate.updated_at = Some(Utc::now());
            duplicate.last_used_at = None;
            duplicate.auth = self.clone_auth_secret(&duplicate.auth)?;
            for hop in &mut duplicate.proxy_chain {
                hop.auth = self.clone_auth_secret(&hop.auth)?;
            }
            // Unlike SSH auth secrets, sudo/su helper credentials must not be
            // duplicated silently because their scope is an explicit per-connection
            // safety choice.
            duplicate.privilege_credentials.clear();
            let duplicate_id = duplicate.id.clone();
            self.data.connections.push(duplicate);
            self.normalize();
            self.save()?;
            Ok(self.get(&duplicate_id).map(ConnectionInfo::from))
        })();
        audit.finish(
            match &audit_result {
                Ok(Some(_)) => oxideterm_audit::AuditOutcome::Succeeded,
                Ok(None) => oxideterm_audit::AuditOutcome::Unchanged,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        audit_result
    }

    pub fn mark_used(&mut self, id: &str) -> Result<bool> {
        self.mark_used_batch([id])
    }

    pub fn mark_used_batch<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) -> Result<bool> {
        self.mark_used_batch_with(ids, Self::save)
    }

    pub fn queue_usage<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        profiles: &HashSet<(UsageKind, String)>,
        writer: &UsageWriter,
    ) -> Result<bool> {
        let mut changed = false;
        let now = Utc::now();
        let mut by_kind: HashMap<UsageKind, HashSet<&str>> = HashMap::new();
        for (kind, id) in profiles {
            by_kind.entry(*kind).or_default().insert(id);
        }
        // Local and plugin usage is device-only and must not advance sync revisions.
        macro_rules! touch {
            ($kind:ident, $field:ident $(, $stamp:ident)?) => {
                if let Some(ids) = by_kind.get(&UsageKind::$kind) {
                    for p in &mut self.data.$field {
                        if ids.contains(p.id.as_str()) {
                            p.last_used_at = Some(now);
                            $(p.$stamp = now;)?
                            changed = true;
                        }
                    }
                }
            }
        }
        touch!(Local, local_terminal_profiles);
        touch!(Plugin, plugin_profiles);
        touch!(Sqlite, sqlite_profiles);
        touch!(Serial, serial_profiles, updated_at);
        touch!(Telnet, telnet_profiles, updated_at);
        touch!(Mosh, mosh_profiles, updated_at);
        touch!(Et, et_profiles, updated_at);
        touch!(Ble, ble_profiles, updated_at);
        touch!(Container, container_profiles, updated_at);
        touch!(Sftp, standalone_sftp_profiles, updated_at);
        touch!(Ftp, ftp_profiles, updated_at);
        touch!(Desktop, remote_desktop_profiles, updated_at);
        let ssh = self.mark_used_batch_with(ids, |_| Ok(()))?;
        if changed || ssh {
            writer.enqueue(self);
        }
        Ok(changed || ssh)
    }

    fn mark_used_batch_with<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        save: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<bool> {
        let mut touched = Vec::new();
        let mut recent = None;
        let ids = ids.into_iter().collect::<Vec<_>>();
        let mut indices = std::collections::HashMap::new();
        if ids.len() > 1 {
            // Index only requested profiles, retaining caller order and repeated touches.
            indices.extend(ids.iter().map(|id| (*id, None)));
            for (index, conn) in self.data.connections.iter().enumerate() {
                if let Some(slot) = indices.get_mut(conn.id.as_str()) {
                    slot.get_or_insert(index);
                }
            }
        }
        for id in ids {
            let index = if indices.is_empty() {
                self.data.connections.iter().position(|conn| conn.id == id)
            } else {
                indices.get(id).copied().flatten()
            };
            let Some(index) = index else {
                continue;
            };
            recent.get_or_insert_with(|| self.data.recent.clone());
            let conn = &mut self.data.connections[index];
            touched.push((index, conn.last_used_at, conn.updated_at));
            conn.touch();
            self.data.recent.retain(|recent_id| recent_id != id);
            self.data.recent.insert(0, id.to_owned());
            self.data.recent.truncate(10);
        }
        let Some(recent) = recent else {
            return Ok(false);
        };
        if let Err(error) = save(self) {
            self.data.recent = recent;
            // The same profile can be opened more than once in a single delivery.
            for (index, last_used, updated) in touched.into_iter().rev() {
                let conn = &mut self.data.connections[index];
                conn.last_used_at = last_used;
                conn.updated_at = updated;
            }
            return Err(error);
        }
        Ok(true)
    }

    /// The live profile may have been edited or removed by another window.
    /// Never resurrect it or publish an in-memory value before the write commits.
    pub fn set_host_tool_override(
        &mut self,
        id: &str,
        tool: oxideterm_settings::HostToolId,
        change: oxideterm_settings::HostToolChange,
    ) -> Result<bool> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let mut overrides = self
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Saved connection no longer exists"))?
            .options
            .host_tool_overrides
            .clone();
        if !overrides.set(tool, change)? {
            return Ok(false);
        }
        let mut candidate = self.clone();
        let connection = candidate
            .data
            .connections
            .iter_mut()
            .find(|connection| connection.id == id)
            .expect("saved connection checked under writer lock");
        connection.options.host_tool_overrides = overrides;
        connection.updated_at = Some(Utc::now());
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(id),
            Some("host_tool_overrides"),
        );
        let result = candidate.save();
        audit.result(&result);
        result?;
        self.data = candidate.data;
        self.revision.observe(candidate.revision.observed());
        Ok(true)
    }

    pub fn set_terminal_highlight_rule_set(
        &mut self,
        id: &str,
        rule_set_id: Option<String>,
    ) -> Result<bool> {
        let previous = self
            .get(id)
            .map(|connection| connection.options.terminal.highlight_rule_set.clone())
            .or_else(|| {
                self.data
                    .telnet_profiles
                    .iter()
                    .find(|profile| profile.id == id)
                    .map(|profile| profile.terminal.highlight_rule_set.clone())
            });
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(id),
            Some("terminal_highlight_rule_set"),
        );
        let audit_result = (|| {
            let rule_set_id = rule_set_id.and_then(|id| {
                let id = id.trim();
                (!id.is_empty()).then(|| id.to_string())
            });

            if let Some(connection) = self
                .data
                .connections
                .iter_mut()
                .find(|connection| connection.id == id)
            {
                if connection.options.terminal.highlight_rule_set == rule_set_id {
                    return Ok(true);
                }
                connection.options.terminal.highlight_rule_set = rule_set_id;
                connection.updated_at = Some(Utc::now());
                self.save()?;
                return Ok(true);
            }

            // Telnet profiles own the same terminal presentation options without an SSH node.
            let Some(profile) = self
                .data
                .telnet_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
            else {
                return Ok(false);
            };
            if profile.terminal.highlight_rule_set == rule_set_id {
                return Ok(true);
            }
            profile.terminal.highlight_rule_set = rule_set_id;
            profile.updated_at = Utc::now();
            self.save()?;
            Ok(true)
        })();
        let current = self
            .get(id)
            .map(|connection| connection.options.terminal.highlight_rule_set.clone())
            .or_else(|| {
                self.data
                    .telnet_profiles
                    .iter()
                    .find(|profile| profile.id == id)
                    .map(|profile| profile.terminal.highlight_rule_set.clone())
            });
        audit.finish(
            match &audit_result {
                Ok(true) if previous != current => oxideterm_audit::AuditOutcome::Succeeded,
                Ok(_) => oxideterm_audit::AuditOutcome::Unchanged,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        audit_result
    }

    pub fn upsert_serial_profile(
        &mut self,
        request: SaveSerialProfileRequest,
    ) -> Result<SerialProfile> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let mut profile = self
                .data
                .serial_profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .unwrap_or_else(|| {
                    let mut profile =
                        SerialProfile::new(request.name.trim(), request.port_path.trim());
                    profile.id = id.clone();
                    profile
                });

            profile.name = request.name.trim().to_string();
            profile.group = group;
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.port_path = request.port_path.trim().to_string();
            profile.baud_rate = request.baud_rate.unwrap_or(115_200);
            profile.data_bits = request.data_bits.unwrap_or(8);
            profile.stop_bits = request.stop_bits.unwrap_or(1);
            profile.parity = request.parity.unwrap_or(SerialParity::None);
            profile.flow_control = request.flow_control.unwrap_or(SerialFlowControl::None);
            if let Some(line_ending) = request.input_line_ending {
                profile.input_line_ending = line_ending;
            }
            if let Some(line_ending) = request.output_line_ending {
                profile.output_line_ending = line_ending;
            }
            profile.terminal = request.terminal;
            profile.terminal.normalize();
            profile.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            profile.connect_on_open = request.connect_on_open.unwrap_or(false);
            if !self
                .data
                .serial_profiles
                .iter()
                .any(|existing| existing.id == id)
            {
                profile.created_at = now;
            }
            profile.updated_at = now;
            profile.validate()?;

            if let Some(existing) = self
                .data
                .serial_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                self.data.serial_profiles.push(profile.clone());
            }
            self.data.serial_tombstones.retain(|t| t.id != profile.id);
            self.normalize();
            self.save()?;
            Ok(profile)
        })();
        audit.result(&audit_result);
        audit_result
    }

    /// Persists terminal-side newline handling without replacing unrelated profile fields.
    pub fn set_serial_profile_line_endings(
        &mut self,
        id: &str,
        input_line_ending: Option<SerialLineEnding>,
        output_line_ending: Option<SerialLineEnding>,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(id),
            Some("serial_line_endings"),
        );
        let audit_result = (|| {
            let Some(profile) = self
                .data
                .serial_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
            else {
                return Ok(false);
            };
            let input_changed = input_line_ending
                .is_some_and(|line_ending| profile.input_line_ending != line_ending);
            let output_changed = output_line_ending
                .is_some_and(|line_ending| profile.output_line_ending != line_ending);
            if !input_changed && !output_changed {
                return Ok(false);
            }
            if let Some(line_ending) = input_line_ending {
                profile.input_line_ending = line_ending;
            }
            if let Some(line_ending) = output_line_ending {
                profile.output_line_ending = line_ending;
            }
            profile.updated_at = Utc::now();
            self.save()?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    pub fn delete_serial_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Serial, id)])
            .map(|removed| removed[0])
    }

    pub fn mark_serial_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .serial_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn upsert_container_profile(
        &mut self,
        request: SaveContainerProfileRequest,
    ) -> Result<ContainerProfile> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let mut profile = self
                .data
                .container_profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .unwrap_or_else(|| {
                    ContainerProfile::new(
                        request.name.trim(),
                        request.engine.clone(),
                        request.container_name.trim(),
                        request.namespace.clone(),
                        request.pod_container.clone(),
                        request.launch.clone(),
                    )
                });
            profile.id = id.clone();
            profile.name = request.name.trim().to_string();
            profile.group = group;
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.engine = request.engine;
            profile.container_name = request.container_name.trim().to_string();
            profile.namespace = request.namespace;
            profile.pod_container = request.pod_container;
            profile.user = normalize_optional_text(request.user);
            profile.working_dir = normalize_optional_text(request.working_dir);
            profile.launch = request.launch;
            profile.terminal = request.terminal;
            profile.terminal.normalize();
            if !self
                .data
                .container_profiles
                .iter()
                .any(|existing| existing.id == id)
            {
                profile.created_at = now;
            }
            profile.updated_at = now;
            profile.validate()?;

            if let Some(existing) = self
                .data
                .container_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                self.data.container_profiles.push(profile.clone());
            }
            self.data
                .container_tombstones
                .retain(|t| t.id != profile.id);
            self.normalize();
            self.save()?;
            Ok(profile)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_container_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Container, id)])
            .map(|removed| removed[0])
    }

    pub fn mark_container_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .container_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn upsert_sqlite_profile(
        &mut self,
        request: SaveSqliteProfileRequest,
    ) -> Result<SqliteProfile> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let mut profile = self
                .data
                .sqlite_profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .unwrap_or_else(|| {
                    SqliteProfile::new(request.name.trim(), request.path.trim(), request.read_only)
                });
            profile.id = id.clone();
            profile.name = request.name.trim().to_string();
            profile.group = group;
            profile.path = request.path.trim().to_string();
            profile.read_only = request.read_only;
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.notes = normalize_optional_text(request.notes);
            profile.tags = request
                .tags
                .into_iter()
                .map(|tag| tag.trim().to_string())
                .filter(|tag| !tag.is_empty())
                .collect();
            if !self
                .data
                .sqlite_profiles
                .iter()
                .any(|existing| existing.id == id)
            {
                profile.created_at = now;
            }
            profile.updated_at = now;
            profile.validate()?;

            if let Some(existing) = self
                .data
                .sqlite_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                self.data.sqlite_profiles.push(profile.clone());
            }
            self.data.sqlite_tombstones.retain(|t| t.id != profile.id);
            self.normalize();
            self.save()?;
            Ok(profile)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_sqlite_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Sqlite, id)])
            .map(|removed| removed[0])
    }

    pub fn mark_sqlite_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .sqlite_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        profile.last_used_at = Some(Utc::now());
        self.save()?;
        Ok(true)
    }

    pub fn upsert_ble_profile(&mut self, request: SaveBleProfileRequest) -> Result<BleProfile> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let mut profile = self
                .data
                .ble_profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .unwrap_or_else(|| {
                    let mut profile =
                        BleProfile::new(request.name.trim(), request.service_uuid.trim());
                    profile.id = id.clone();
                    profile
                });

            profile.name = request.name.trim().to_string();
            profile.group = group;
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.adapter_mac = normalize_optional_text(request.adapter_mac);
            profile.device_mac = normalize_optional_text(request.device_mac);
            profile.device_name = normalize_optional_text(request.device_name);
            profile.platform_identifier = normalize_optional_text(request.platform_identifier);
            profile.service_uuid = request.service_uuid.trim().to_string();
            profile.terminal = request.terminal;
            profile.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            if let Some(value) = request.input_line_ending {
                profile.input_line_ending = value;
            }
            if let Some(value) = request.output_line_ending {
                profile.output_line_ending = value;
            }
            if let Some(value) = request.send_mode {
                profile.send_mode = value;
            }
            if let Some(value) = request.display_mode {
                profile.display_mode = value;
            }
            if let Some(value) = request.local_echo {
                profile.local_echo = value;
            }
            if let Some(value) = request.mtu {
                profile.mtu = value.map(|mtu| mtu.clamp(BLE_ATT_MTU_MIN, BLE_ATT_MTU_MAX));
            }
            if let Some(value) = request.write_without_response {
                profile.write_without_response = value;
            }
            profile.connect_on_open = request.connect_on_open.unwrap_or(false);
            if !self
                .data
                .ble_profiles
                .iter()
                .any(|existing| existing.id == id)
            {
                profile.created_at = now;
            }
            profile.updated_at = now;
            profile.validate()?;

            if let Some(existing) = self
                .data
                .ble_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                self.data.ble_profiles.push(profile.clone());
            }
            self.data.ble_tombstones.retain(|t| t.id != profile.id);
            self.normalize();
            self.save()?;
            Ok(profile)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_ble_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Ble, id)])
            .map(|removed| removed[0])
    }

    pub fn mark_ble_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .ble_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn upsert_telnet_profile(
        &mut self,
        request: SaveTelnetProfileRequest,
    ) -> Result<TelnetProfile> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Telnet(id.clone()));
            let mut profile = self
                .data
                .telnet_profiles
                .iter()
                .find(|profile| profile.id == id)
                .cloned()
                .unwrap_or_else(|| {
                    let mut profile =
                        TelnetProfile::new(request.name.trim(), request.host.trim(), request.port);
                    profile.id = id.clone();
                    profile
                });
            let old_proxy_ids = collect_keychain_ids_for_upstream_proxy(&profile.upstream_proxy);
            profile.name = request.name.trim().to_string();
            profile.group = group;
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.host = request.host.trim().to_string();
            profile.port = request.port;
            if let Some(value) = request.input_line_ending {
                profile.input_line_ending = value;
            }
            if let Some(value) = request.output_line_ending {
                profile.output_line_ending = value;
            }
            profile.upstream_proxy = self.materialize_upstream_proxy_policy(
                request
                    .upstream_proxy
                    .unwrap_or_else(|| profile.upstream_proxy.clone()),
                Some(&profile.upstream_proxy),
            )?;
            let next_proxy_ids = collect_keychain_ids_for_upstream_proxy(&profile.upstream_proxy);
            profile.terminal = request.terminal;
            profile.terminal.normalize();
            profile.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            profile.connect_on_open = request.connect_on_open.unwrap_or(false);
            if !self
                .data
                .telnet_profiles
                .iter()
                .any(|existing| existing.id == id)
            {
                profile.created_at = now;
            }
            profile.updated_at = now;
            profile.validate()?;

            if let Some(existing) = self
                .data
                .telnet_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                self.data.telnet_profiles.push(profile.clone());
            }
            self.data.telnet_tombstones.retain(|t| t.id != profile.id);
            self.record_cleared_credentials(previous_credentials);
            self.normalize();
            self.save()?;
            for id in old_proxy_ids
                .into_iter()
                .filter(|id| !next_proxy_ids.contains(id))
            {
                self.delete_or_queue_connection_keychain_entry(id)?;
            }
            Ok(profile)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn set_telnet_profile_line_endings(
        &mut self,
        id: &str,
        input: Option<SerialLineEnding>,
        output: Option<SerialLineEnding>,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(id),
            Some("telnet_line_endings"),
        );
        let result = (|| {
            let Some(profile) = self
                .data
                .telnet_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
            else {
                return Ok(false);
            };
            if !input.is_some_and(|value| profile.input_line_ending != value)
                && !output.is_some_and(|value| profile.output_line_ending != value)
            {
                return Ok(false);
            }
            if let Some(value) = input {
                profile.input_line_ending = value;
            }
            if let Some(value) = output {
                profile.output_line_ending = value;
            }
            profile.updated_at = Utc::now();
            self.save()?;
            Ok(true)
        })();
        audit.changed(&result);
        result
    }

    /// Persists BLE transport runtime options (line endings, send/display mode,
    /// local echo) on the matching profile. Returns `Ok(false)` when the profile
    /// is missing or no field changed so callers can skip downstream work.
    pub fn set_ble_profile_runtime_options(
        &mut self,
        id: &str,
        input_line_ending: Option<SerialLineEnding>,
        output_line_ending: Option<SerialLineEnding>,
        send_mode: Option<SerialSendMode>,
        display_mode: Option<SerialDisplayMode>,
        local_echo: Option<bool>,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(id),
            Some("ble_runtime_options"),
        );
        let result = (|| {
            let Some(profile) = self
                .data
                .ble_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
            else {
                return Ok(false);
            };
            let mut changed = false;
            if let Some(value) = input_line_ending
                && profile.input_line_ending != value
            {
                profile.input_line_ending = value;
                changed = true;
            }
            if let Some(value) = output_line_ending
                && profile.output_line_ending != value
            {
                profile.output_line_ending = value;
                changed = true;
            }
            if let Some(value) = send_mode
                && profile.send_mode != value
            {
                profile.send_mode = value;
                changed = true;
            }
            if let Some(value) = display_mode
                && profile.display_mode != value
            {
                profile.display_mode = value;
                changed = true;
            }
            if let Some(value) = local_echo
                && profile.local_echo != value
            {
                profile.local_echo = value;
                changed = true;
            }
            if !changed {
                return Ok(false);
            }
            profile.updated_at = Utc::now();
            self.save()?;
            Ok(true)
        })();
        audit.changed(&result);
        result
    }

    pub fn delete_telnet_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Telnet, id)])
            .map(|removed| removed[0])
    }

    pub fn mark_telnet_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .telnet_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn upsert_mosh_profile(&mut self, request: SaveMoshProfileRequest) -> Result<MoshProfile> {
        self.upsert_mosh_profile_with_runtime_secrets(request)
            .map(|(profile, _secrets)| profile)
    }

    pub fn upsert_mosh_profile_with_runtime_secrets(
        &mut self,
        request: SaveMoshProfileRequest,
    ) -> Result<(MoshProfile, SavedMoshProfileRuntimeSecrets)> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            self.validate_ssh_login_route(&request.auth, &request.proxy_chain)?;
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Mosh(id.clone()));
            let existing = self.get_mosh_profile(&id).cloned();
            let old_keychain_ids = existing
                .as_ref()
                .map(collect_mosh_keychain_ids)
                .unwrap_or_default();
            let (auth, auth_secret) = self.materialize_auth_with_runtime_secret(
                request.auth,
                existing.as_ref().map(|profile| &profile.auth),
            )?;
            let (proxy_chain, proxy_chain_secrets) =
                self.materialize_proxy_chain_with_runtime_secrets(request.proxy_chain)?;
            let mut next_keychain_ids = collect_keychain_ids_for_auth(&auth);
            for hop in &proxy_chain {
                next_keychain_ids.extend(collect_keychain_ids_for_auth(&hop.auth));
            }
            let mut profile = existing.unwrap_or_else(|| {
                let mut profile = MoshProfile::new(
                    request.name.trim(),
                    request.host.trim(),
                    request.ssh_port,
                    request.username.trim(),
                    auth.clone(),
                );
                profile.id = id.clone();
                profile
            });
            profile.name = request.name.trim().to_string();
            profile.group = group.clone();
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.host = request.host.trim().to_string();
            profile.ssh_port = request.ssh_port;
            profile.username = request.username.trim().to_string();
            profile.auth = auth;
            profile.proxy_chain = proxy_chain;
            profile.server_executable = request.server_executable.trim().to_string();
            profile.udp_host_override = normalize_optional_text(request.udp_host_override);
            profile.udp_port = request.udp_port;
            profile.ip_family = request.ip_family;
            profile.prediction = request.prediction;
            profile.locale = normalize_optional_text(request.locale);
            profile.identity_agent = normalize_optional_text(request.identity_agent);
            profile.legacy_ssh_compatibility = request.legacy_ssh_compatibility;
            profile.terminal = request.terminal;
            profile.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            profile.default_project_directory =
                normalize_optional_text(request.default_project_directory);
            profile.updated_at = now;
            profile.validate()?;

            if let Some(existing) = self
                .data
                .mosh_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                profile.created_at = now;
                self.data.mosh_profiles.push(profile.clone());
            }
            self.data.mosh_tombstones.retain(|t| t.id != profile.id);
            if let Some(group) = group {
                self.ensure_group(group)?;
            }
            self.record_cleared_credentials(previous_credentials);
            self.normalize();
            self.save()?;
            for stale_keychain_id in old_keychain_ids
                .iter()
                .filter(|keychain_id| !next_keychain_ids.contains(*keychain_id))
            {
                self.retire_profile_secret(stale_keychain_id);
            }
            Ok((
                profile,
                SavedMoshProfileRuntimeSecrets {
                    auth: auth_secret,
                    proxy_chain: proxy_chain_secrets,
                },
            ))
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_mosh_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Mosh, id)])
            .map(|removed| removed[0])
    }

    pub fn load_mosh_profile_runtime_secrets(
        &self,
        id: &str,
    ) -> Result<SavedMoshProfileRuntimeSecrets> {
        let profile = self
            .get_mosh_profile(id)
            .ok_or_else(|| anyhow::anyhow!("Mosh profile not found"))?;
        let auth = self.load_saved_auth_runtime_secret(&profile.auth)?;
        let proxy_chain = profile
            .proxy_chain
            .iter()
            .map(|hop| self.load_saved_auth_runtime_secret(&hop.auth))
            .collect::<Result<Vec<_>>>()?;
        Ok(SavedMoshProfileRuntimeSecrets { auth, proxy_chain })
    }

    /// Stores a Mosh primary credential without changing its recent-use timestamp.
    pub fn store_mosh_profile_credential(
        &mut self,
        id: &str,
        secret: &SecretString,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_set",
            Some(id),
            None,
        );
        let audit_result = (|| {
            let Some(profile) = self.get_mosh_profile(id) else {
                return Ok(false);
            };
            let (next_auth, reference) = auth_with_protected_credential(profile.auth.clone())?;
            self.keychain.store(&reference, secret)?;
            let profile = self
                .data
                .mosh_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
                .expect("Mosh profile checked above");
            profile.auth = next_auth;
            profile.updated_at = Utc::now();
            self.save()?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    pub fn store_mosh_proxy_hop_credential(
        &mut self,
        id: &str,
        hop_index: usize,
        secret: &SecretString,
    ) -> Result<bool> {
        let mut audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_set",
            Some(id),
            Some("mosh_proxy_hop"),
        );
        audit.summary(&format!("mosh_proxy_hop:index={hop_index}"));
        let audit_result = (|| {
            let Some(profile) = self.get_mosh_profile(id) else {
                return Ok(false);
            };
            let auth = profile
                .proxy_chain
                .get(hop_index)
                .map(|hop| hop.auth.clone())
                .ok_or_else(|| anyhow::anyhow!("Mosh proxy hop credential slot not found"))?;
            let (next_auth, reference) = auth_with_protected_credential(auth)?;
            self.keychain.store(&reference, secret)?;
            let profile = self
                .data
                .mosh_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
                .expect("Mosh profile checked above");
            profile.proxy_chain[hop_index].auth = next_auth;
            profile.updated_at = Utc::now();
            self.save()?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    /// Forgets a Mosh primary credential without changing its recent-use timestamp.
    pub fn forget_mosh_profile_credential(&mut self, id: &str) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_remove",
            Some(id),
            None,
        );
        let audit_result = (|| {
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Mosh(id.to_string()));
            let Some(profile) = self.get_mosh_profile(id) else {
                return Ok(false);
            };
            let (next_auth, reference) = auth_without_protected_credential(&profile.auth);
            let Some(reference) = reference else {
                return Ok(false);
            };
            let profile = self
                .data
                .mosh_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
                .expect("Mosh profile checked above");
            profile.auth = next_auth;
            profile.updated_at = Utc::now();
            self.record_cleared_credentials(previous_credentials);
            self.save()?;
            self.delete_or_queue_connection_keychain_entry(reference)?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    pub fn forget_mosh_proxy_hop_credential(&mut self, id: &str, hop_index: usize) -> Result<bool> {
        let mut audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_delete",
            Some(id),
            Some("mosh_proxy_hop"),
        );
        audit.summary(&format!("mosh_proxy_hop:index={hop_index}"));
        let audit_result = (|| {
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Mosh(id.to_string()));
            let Some(profile) = self.get_mosh_profile(id) else {
                return Ok(false);
            };
            let auth = profile
                .proxy_chain
                .get(hop_index)
                .map(|hop| &hop.auth)
                .ok_or_else(|| anyhow::anyhow!("Mosh proxy hop credential slot not found"))?;
            let (next_auth, reference) = auth_without_protected_credential(auth);
            let Some(reference) = reference else {
                return Ok(false);
            };
            let profile = self
                .data
                .mosh_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
                .expect("Mosh profile checked above");
            profile.proxy_chain[hop_index].auth = next_auth;
            profile.updated_at = Utc::now();
            self.record_cleared_credentials(previous_credentials);
            self.save()?;
            self.delete_or_queue_connection_keychain_entry(reference)?;
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    pub fn mark_mosh_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .mosh_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn upsert_et_profile(&mut self, request: SaveEtProfileRequest) -> Result<SavedEtProfile> {
        self.upsert_et_profile_with_runtime_secrets(request)
            .map(|(profile, _secrets)| profile)
    }

    pub fn upsert_et_profile_with_runtime_secrets(
        &mut self,
        request: SaveEtProfileRequest,
    ) -> Result<(SavedEtProfile, SavedEtProfileRuntimeSecrets)> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::Et(id.clone()));
            let existing = self.get_et_profile(&id).cloned();
            let old_keychain_ids = existing
                .as_ref()
                .map(collect_et_keychain_ids)
                .unwrap_or_default();
            let mut jumphost = request.jumphost;
            if let Some(jump) = &mut jumphost {
                jump.host = jump.host.trim().to_owned();
                jump.username = jump.username.trim().to_owned();
                jump.server_executable = jump.server_executable.trim().to_owned();
                jump.server_fifo = normalize_optional_text(jump.server_fifo.take());
            }
            let mut profile = existing.clone().unwrap_or_else(|| {
                let mut profile = SavedEtProfile::new(
                    request.name.trim(),
                    request.host.trim(),
                    request.ssh_port,
                    request.username.trim(),
                    SavedAuth::Agent,
                );
                profile.id = id.clone();
                profile
            });
            profile.name = request.name.trim().to_string();
            profile.group = group.clone();
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.host = request.host.trim().to_string();
            profile.ssh_port = request.ssh_port;
            profile.username = request.username.trim().to_string();
            profile.auth = request.auth;
            profile.proxy_chain = request.proxy_chain;
            profile.server_executable = request.server_executable.trim().to_string();
            profile.et_host_override = normalize_optional_text(request.et_host_override);
            profile.et_port = request.et_port;
            profile.server_fifo = normalize_optional_text(request.server_fifo);
            profile.ip_family = request.ip_family;
            profile.disconnect_timeout_secs = request.disconnect_timeout_secs;
            profile.jumphost = jumphost;
            profile.tunnels = request.tunnels;
            profile.reverse_tunnels = request.reverse_tunnels;
            profile.identity_agent = normalize_optional_text(request.identity_agent);
            profile.legacy_ssh_compatibility = request.legacy_ssh_compatibility;
            profile.ssh_algorithms = request.ssh_algorithms;
            profile.terminal = request.terminal;
            profile.terminal.normalize();
            profile.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            profile.post_connect_command = normalize_optional_text(request.post_connect_command);
            profile.default_project_directory =
                normalize_optional_text(request.default_project_directory);
            profile.updated_at = now;
            profile.validate()?;
            let prior_auth = existing
                .as_ref()
                .filter(|old| {
                    old.host == profile.host
                        && old.ssh_port == profile.ssh_port
                        && old.username == profile.username
                })
                .map(|old| &old.auth);
            let (auth, auth_secret) =
                self.materialize_auth_with_runtime_secret(profile.auth, prior_auth)?;
            profile.auth = auth;
            let (proxy_chain, proxy_chain_secrets) =
                self.materialize_proxy_chain_with_runtime_secrets(profile.proxy_chain)?;
            profile.proxy_chain = proxy_chain;
            let jumphost_auth = if let Some(jump) = &mut profile.jumphost {
                let old_auth = existing
                    .as_ref()
                    .and_then(|profile| profile.jumphost.as_ref())
                    .filter(|old| et_jumphost_identity_matches(old, jump))
                    .map(|old| &old.auth);
                let (auth, secret) = self.materialize_auth_with_runtime_secret(
                    std::mem::replace(&mut jump.auth, SavedAuth::Agent),
                    old_auth,
                )?;
                jump.auth = auth;
                secret
            } else {
                None
            };

            if let Some(existing) = self
                .data
                .et_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                profile.created_at = now;
                self.data.et_profiles.push(profile.clone());
            }
            self.data.et_tombstones.retain(|t| t.id != profile.id);
            if let Some(group) = group {
                self.ensure_group(group)?;
            }
            self.record_cleared_credentials(previous_credentials);
            self.normalize();
            self.save()?;
            let retained = self.credential_reference_ids();
            for reference in old_keychain_ids {
                if !retained.contains(&reference) {
                    self.delete_or_queue_connection_keychain_entry(reference)?;
                }
            }
            Ok((
                profile,
                SavedEtProfileRuntimeSecrets {
                    auth: auth_secret,
                    proxy_chain: proxy_chain_secrets,
                    jumphost_auth,
                },
            ))
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_et_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::Et, id)])
            .map(|removed| removed[0])
    }

    pub fn load_et_profile_runtime_secrets(
        &self,
        id: &str,
    ) -> Result<SavedEtProfileRuntimeSecrets> {
        let profile = self
            .get_et_profile(id)
            .ok_or_else(|| anyhow::anyhow!("ET profile not found"))?;
        let auth = self.load_saved_auth_runtime_secret(&profile.auth)?;
        let proxy_chain = profile
            .proxy_chain
            .iter()
            .map(|hop| self.load_saved_auth_runtime_secret(&hop.auth))
            .collect::<Result<Vec<_>>>()?;
        let jumphost_auth = profile
            .jumphost
            .as_ref()
            .map(|jump| self.load_saved_auth_runtime_secret(&jump.auth))
            .transpose()?
            .flatten();
        Ok(SavedEtProfileRuntimeSecrets {
            auth,
            proxy_chain,
            jumphost_auth,
        })
    }

    pub fn store_et_profile_credential(&mut self, id: &str, secret: &SecretString) -> Result<bool> {
        self.update_et_credential(id, CredentialSlot::Primary, Some(secret))
    }

    pub fn store_et_proxy_hop_credential(
        &mut self,
        id: &str,
        hop_index: usize,
        secret: &SecretString,
    ) -> Result<bool> {
        self.update_et_credential(id, CredentialSlot::Hop(hop_index), Some(secret))
    }

    pub fn store_et_jumphost_credential(
        &mut self,
        id: &str,
        secret: &SecretString,
    ) -> Result<bool> {
        self.update_et_credential(id, CredentialSlot::Jumphost, Some(secret))
    }

    pub fn forget_et_profile_credential(&mut self, id: &str) -> Result<bool> {
        self.update_et_credential(id, CredentialSlot::Primary, None)
    }

    pub fn forget_et_proxy_hop_credential(&mut self, id: &str, hop_index: usize) -> Result<bool> {
        self.update_et_credential(id, CredentialSlot::Hop(hop_index), None)
    }

    pub fn forget_et_jumphost_credential(&mut self, id: &str) -> Result<bool> {
        self.update_et_credential(id, CredentialSlot::Jumphost, None)
    }

    fn update_et_credential(
        &mut self,
        id: &str,
        slot: CredentialSlot,
        secret: Option<&SecretString>,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            if secret.is_some() {
                "credential_set"
            } else {
                "credential_remove"
            },
            Some(id),
            Some("et_profile"),
        );
        let result = (|| {
            let previous = self.stored_credential_targets(&CredentialOwner::Et(id.to_owned()));
            let Some(profile) = self
                .data
                .et_profiles
                .iter_mut()
                .find(|profile| profile.id == id)
            else {
                return Ok(false);
            };
            let auth = profile.et_credential_auth_mut(&slot)?;
            let remove = if let Some(secret) = secret {
                let (next, reference) = auth_with_protected_credential(auth.clone())?;
                self.keychain.store(&reference, secret)?;
                *auth = next;
                None
            } else {
                let (next, reference) = auth_without_protected_credential(auth);
                let Some(reference) = reference else {
                    return Ok(false);
                };
                *auth = next;
                Some(reference)
            };
            profile.updated_at = Utc::now();
            self.record_cleared_credentials(previous);
            self.save()?;
            if let Some(reference) = remove
                && !self.credential_reference_ids().contains(&reference)
            {
                self.delete_or_queue_connection_keychain_entry(reference)?;
            }
            Ok(true)
        })();
        audit.changed(&result);
        result
    }

    pub fn mark_et_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .et_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn upsert_standalone_sftp_profile(
        &mut self,
        request: SaveStandaloneSftpProfileRequest,
    ) -> Result<StandaloneSftpProfile> {
        self.upsert_standalone_sftp_profile_with_runtime_secrets(request)
            .map(|(profile, _secrets)| profile)
    }

    pub fn upsert_standalone_sftp_profile_with_runtime_secrets(
        &mut self,
        request: SaveStandaloneSftpProfileRequest,
    ) -> Result<(
        StandaloneSftpProfile,
        SavedStandaloneSftpProfileRuntimeSecrets,
    )> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            self.validate_ssh_login_route(&request.auth, &request.proxy_chain)?;
            if let Some(endpoint) = &request.secondary_endpoint {
                self.validate_ssh_login_route(&endpoint.auth, &endpoint.proxy_chain)?;
            }
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::StandaloneSftp(id.clone()));
            // Validate portable metadata before any temporary credential crosses into keychain.
            non_empty(id.trim(), "Standalone SFTP profile id")?;
            non_empty(request.name.trim(), "Standalone SFTP profile name")?;
            non_empty(request.host.trim(), "Standalone SFTP host")?;
            non_empty(request.username.trim(), "Standalone SFTP username")?;
            if request.port == 0 {
                bail!("Standalone SFTP port must be greater than zero");
            }
            if request.connect_timeout_seconds == 0 {
                bail!("Standalone SFTP connect timeout must be greater than zero");
            }
            if request.transfer_mode == StandaloneSftpTransferMode::RemoteRemote {
                request
                    .secondary_endpoint
                    .as_ref()
                    .ok_or_else(|| {
                        anyhow::anyhow!("Standalone SFTP secondary endpoint is required")
                    })?
                    .validate()?;
            }
            let existing = self.get_standalone_sftp_profile(&id).cloned();
            let old_keychain_ids = existing
                .as_ref()
                .map(collect_standalone_sftp_keychain_ids)
                .unwrap_or_default();
            let (auth, auth_secret) = self.materialize_auth_with_runtime_secret(
                request.auth,
                existing.as_ref().map(|profile| &profile.auth),
            )?;
            let (proxy_chain, proxy_chain_secrets) =
                self.materialize_proxy_chain_with_runtime_secrets(request.proxy_chain)?;
            let (upstream_proxy, upstream_proxy_secret) = self
                .materialize_upstream_proxy_policy_with_runtime_secret(
                    request.upstream_proxy,
                    existing.as_ref().map(|profile| &profile.upstream_proxy),
                )?;
            let (proxy_command, proxy_command_secret) = self
                .materialize_proxy_command_with_runtime_secret(
                    request.proxy_command,
                    existing
                        .as_ref()
                        .and_then(|profile| profile.proxy_command.as_ref()),
                )?;
            let (secondary_endpoint, secondary_endpoint_secrets) = match request.transfer_mode {
                StandaloneSftpTransferMode::LocalRemote => (None, None),
                StandaloneSftpTransferMode::RemoteRemote => {
                    let endpoint = request
                        .secondary_endpoint
                        .expect("secondary endpoint validated above");
                    let existing_endpoint = existing
                        .as_ref()
                        .and_then(|profile| profile.secondary_endpoint.as_ref());
                    let (endpoint, secrets) = self
                        .materialize_standalone_sftp_endpoint_with_runtime_secrets(
                            endpoint,
                            existing_endpoint,
                        )?;
                    (Some(endpoint), Some(secrets))
                }
            };
            let mut next_keychain_ids = collect_keychain_ids_for_parts(
                &auth,
                &proxy_chain,
                &upstream_proxy,
                proxy_command.as_ref(),
            );
            if let Some(endpoint) = &secondary_endpoint {
                next_keychain_ids.extend(collect_keychain_ids_for_parts(
                    &endpoint.auth,
                    &endpoint.proxy_chain,
                    &endpoint.upstream_proxy,
                    endpoint.proxy_command.as_ref(),
                ));
            }
            let mut profile = existing.unwrap_or_else(|| {
                let mut profile = StandaloneSftpProfile::new(
                    request.name.trim(),
                    request.host.trim(),
                    request.port,
                    request.username.trim(),
                    auth.clone(),
                );
                profile.id = id.clone();
                profile
            });
            profile.name = request.name.trim().to_string();
            profile.group = group.clone();
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.host = request.host.trim().to_string();
            profile.port = request.port;
            profile.username = request.username.trim().to_string();
            profile.auth = auth;
            profile.connect_timeout_seconds = request.connect_timeout_seconds;
            profile.proxy_chain = proxy_chain;
            profile.upstream_proxy = upstream_proxy;
            profile.proxy_command = proxy_command;
            profile.identity_agent = normalize_optional_text(request.identity_agent);
            profile.legacy_ssh_compatibility = request.legacy_ssh_compatibility;
            profile.initial_remote_path = normalize_optional_text(request.initial_remote_path);
            profile.transfer_mode = request.transfer_mode;
            profile.secondary_endpoint = secondary_endpoint;
            profile.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            profile.updated_at = now;
            profile.validate()?;

            if let Some(existing) = self
                .data
                .standalone_sftp_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                profile.created_at = now;
                self.data.standalone_sftp_profiles.push(profile.clone());
            }
            self.data
                .standalone_sftp_tombstones
                .retain(|t| t.id != profile.id);
            if let Some(group) = group {
                self.ensure_group(group)?;
            }
            self.record_cleared_credentials(previous_credentials);
            self.normalize();
            self.save()?;
            for stale_keychain_id in old_keychain_ids
                .iter()
                .filter(|keychain_id| !next_keychain_ids.contains(*keychain_id))
            {
                self.retire_profile_secret(stale_keychain_id);
            }
            Ok((
                profile,
                SavedStandaloneSftpProfileRuntimeSecrets {
                    auth: auth_secret,
                    proxy_chain: proxy_chain_secrets,
                    upstream_proxy: upstream_proxy_secret,
                    proxy_command: proxy_command_secret,
                    secondary_endpoint: secondary_endpoint_secrets,
                },
            ))
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn load_standalone_sftp_profile_runtime_secrets(
        &self,
        id: &str,
    ) -> Result<SavedStandaloneSftpProfileRuntimeSecrets> {
        let profile = self
            .get_standalone_sftp_profile(id)
            .ok_or_else(|| anyhow::anyhow!("Standalone SFTP profile not found"))?;
        let primary = self.load_standalone_sftp_endpoint_runtime_secrets(
            &profile.auth,
            &profile.proxy_chain,
            &profile.upstream_proxy,
            profile.proxy_command.as_ref(),
        )?;
        let secondary_endpoint = profile
            .secondary_endpoint
            .as_ref()
            .map(|endpoint| {
                self.load_standalone_sftp_endpoint_runtime_secrets(
                    &endpoint.auth,
                    &endpoint.proxy_chain,
                    &endpoint.upstream_proxy,
                    endpoint.proxy_command.as_ref(),
                )
            })
            .transpose()?;
        Ok(SavedStandaloneSftpProfileRuntimeSecrets {
            auth: primary.auth,
            proxy_chain: primary.proxy_chain,
            upstream_proxy: primary.upstream_proxy,
            proxy_command: primary.proxy_command,
            secondary_endpoint,
        })
    }

    fn load_standalone_sftp_endpoint_runtime_secrets(
        &self,
        auth: &SavedAuth,
        proxy_chain: &[SavedProxyHop],
        upstream_proxy: &SavedUpstreamProxyPolicy,
        proxy_command: Option<&SavedProxyCommand>,
    ) -> Result<SavedStandaloneSftpEndpointRuntimeSecrets> {
        let auth = self.load_saved_auth_runtime_secret(auth)?;
        let proxy_chain = proxy_chain
            .iter()
            .map(|hop| self.load_saved_auth_runtime_secret(&hop.auth))
            .collect::<Result<Vec<_>>>()?;
        let upstream_proxy = match upstream_proxy {
            SavedUpstreamProxyPolicy::Custom { proxy } => {
                self.load_saved_upstream_proxy_runtime_secret(&proxy.auth)?
            }
            SavedUpstreamProxyPolicy::UseGlobal | SavedUpstreamProxyPolicy::Direct => None,
        };
        let proxy_command = proxy_command
            .map(|command| self.get_saved_proxy_command(command))
            .transpose()?;
        Ok(SavedStandaloneSftpEndpointRuntimeSecrets {
            auth,
            proxy_chain,
            upstream_proxy,
            proxy_command,
        })
    }

    pub fn delete_standalone_sftp_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::StandaloneSftp, id)])
            .map(|removed| removed[0])
    }

    pub fn mark_standalone_sftp_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .standalone_sftp_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn upsert_remote_desktop_profile(
        &mut self,
        request: SaveRemoteDesktopProfileRequest,
    ) -> Result<RemoteDesktopProfile> {
        let before = request
            .id
            .as_deref()
            .and_then(|id| self.get_remote_desktop_profile(id))
            .map(|profile| (profile.session_options.clipboard, profile.read_only));
        let mut audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            request.id.as_deref(),
            Some(&request.name),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(request.group.as_deref())?;
            let now = Utc::now();
            let id = request.id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let previous_credentials =
                self.stored_credential_targets(&CredentialOwner::RemoteDesktop(id.clone()));
            let existing = self.get_remote_desktop_profile(&id).cloned();
            let old_proxy_ids = existing
                .as_ref()
                .map(|profile| collect_keychain_ids_for_upstream_proxy(&profile.upstream_proxy))
                .unwrap_or_default();
            let policy = request.upstream_proxy.unwrap_or_else(|| {
                existing
                    .as_ref()
                    .map(|profile| profile.upstream_proxy.clone())
                    .unwrap_or(SavedUpstreamProxyPolicy::Direct)
            });
            let existing_proxy = existing
                .as_ref()
                .map(|profile| profile.upstream_proxy.clone());
            let old_credential_ref = existing
                .as_ref()
                .and_then(|profile| profile.credential_ref.clone());
            if request.clear_credential
                && (request.credential.is_some() || request.credential_ref.is_some())
            {
                bail!("Cannot replace and clear a remote desktop credential in one update");
            }
            let requested_credential_ref = normalize_optional_text(request.credential_ref);
            let empty_password = match &request.credential {
                Some(value) => value.is_empty(),
                None => {
                    !request.clear_credential
                        && requested_credential_ref.is_none()
                        && existing
                            .as_ref()
                            .is_some_and(|profile| profile.empty_password)
                }
            };
            let mut credential_ref = if empty_password || request.clear_credential {
                None
            } else {
                requested_credential_ref.or_else(|| old_credential_ref.clone())
            };
            if !empty_password && request.credential.is_some() && credential_ref.is_none() {
                credential_ref = Some(remote_desktop_credential_ref(&id));
            }

            let mut profile = existing.unwrap_or_else(|| {
                let mut profile = RemoteDesktopProfile::new(
                    request.name.trim(),
                    request.protocol,
                    request.host.trim(),
                    request.port,
                );
                profile.id = id.clone();
                profile
            });
            profile.name = request.name.trim().to_string();
            profile.group = group.clone();
            profile.notes = normalize_optional_text(request.notes);
            profile.icon = normalize_optional_text(request.icon);
            profile.color = normalize_optional_text(request.color);
            profile.icon_background_color = normalize_optional_text(request.icon_background_color);
            profile.protocol = request.protocol;
            profile.host = request.host.trim().to_string();
            profile.port = request.port;
            profile.username = normalize_optional_text(request.username);
            profile.domain = normalize_optional_text(request.domain);
            profile.ssh_gateway_connection_id =
                normalize_optional_text(request.ssh_gateway_connection_id);
            profile.credential_ref = credential_ref.clone();
            profile.empty_password = empty_password;
            profile.upstream_proxy = policy;
            profile.read_only = request.read_only;
            profile.session_options = request.session_options;
            profile.pre_connect_command = normalize_optional_text(request.pre_connect_command);
            profile.updated_at = now;
            profile.validate()?;
            profile.upstream_proxy = self.materialize_upstream_proxy_policy(
                profile.upstream_proxy,
                existing_proxy.as_ref(),
            )?;
            let next_proxy_ids = collect_keychain_ids_for_upstream_proxy(&profile.upstream_proxy);

            if let (Some(credential), Some(reference)) =
                (request.credential.as_ref(), credential_ref.as_deref())
            {
                // Validation runs first; only the protected backend receives a valid asset's secret.
                let fresh = self.write_profile_secret(reference.to_owned(), credential, || {
                    remote_desktop_credential_ref(&Uuid::new_v4().to_string())
                })?;
                profile.credential_ref = Some(fresh.clone());
                credential_ref = Some(fresh);
            }

            if let Some(existing) = self
                .data
                .remote_desktop_profiles
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *existing = profile.clone();
            } else {
                profile.created_at = now;
                self.data.remote_desktop_profiles.push(profile.clone());
            }
            self.data
                .remote_desktop_tombstones
                .retain(|t| t.id != profile.id);
            if let Some(group) = group {
                self.ensure_group(group)?;
            }
            self.record_cleared_credentials(previous_credentials);
            self.normalize();
            self.save()?;

            if old_credential_ref != credential_ref
                && let Some(stale_reference) = old_credential_ref
                && !self.credential_reference_ids().contains(&stale_reference)
            {
                self.delete_or_queue_connection_keychain_entry(stale_reference)?;
            }
            for id in old_proxy_ids
                .into_iter()
                .filter(|id| !next_proxy_ids.contains(id))
            {
                self.delete_or_queue_connection_keychain_entry(id)?;
            }
            Ok(profile)
        })();
        if let Ok(profile) = &audit_result {
            let mut changes = Vec::new();
            for (field, old, new) in [
                (
                    "clipboard.text",
                    before.map(|(options, _)| options.text),
                    profile.session_options.clipboard.text,
                ),
                (
                    "clipboard.images",
                    before.map(|(options, _)| options.images),
                    profile.session_options.clipboard.images,
                ),
                (
                    "clipboard.files",
                    before.map(|(options, _)| options.files),
                    profile.session_options.clipboard.files,
                ),
                (
                    "read_only",
                    before.map(|(_, read_only)| read_only),
                    profile.read_only,
                ),
            ] {
                if old != Some(new) {
                    changes.push(match old {
                        Some(old) => format!("{field}:{old}->{new}"),
                        None => format!("{field}:{new}"),
                    });
                }
            }
            if !changes.is_empty() {
                audit.summary(&changes.join(","));
            }
        }
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_remote_desktop_profile(&mut self, id: &str) -> Result<bool> {
        self.delete_profiles(&[(ProfileKind::RemoteDesktop, id)])
            .map(|removed| removed[0])
    }

    pub fn mark_remote_desktop_profile_used(&mut self, id: &str) -> Result<bool> {
        let Some(profile) = self
            .data
            .remote_desktop_profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return Ok(false);
        };
        let now = Utc::now();
        profile.last_used_at = Some(now);
        profile.updated_at = now;
        self.save()?;
        Ok(true)
    }

    pub fn save_remote_desktop_credential(
        &mut self,
        profile_id: &str,
        credential: &SecretString,
    ) -> Result<String> {
        let mut audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_set",
            Some(profile_id),
            Some("remote_desktop_credential"),
        );
        let audit_result = (|| {
            let existing_ref = self
                .get_remote_desktop_profile(profile_id)
                .ok_or_else(|| anyhow::anyhow!("Remote desktop profile not found"))?
                .credential_ref
                .clone();
            audit.summary(if existing_ref.is_some() {
                "credential:updated"
            } else {
                "credential:created"
            });
            let reference =
                existing_ref.unwrap_or_else(|| remote_desktop_credential_ref(profile_id));
            // Persist the secret before publishing its reference in profile metadata.
            self.keychain.store(&reference, credential)?;
            let profile = self
                .data
                .remote_desktop_profiles
                .iter_mut()
                .find(|profile| profile.id == profile_id)
                .expect("remote desktop profile checked above");
            profile.credential_ref = Some(reference.clone());
            profile.empty_password = false;
            profile.updated_at = Utc::now();
            self.save()?;
            Ok(reference)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn get_remote_desktop_credential(&self, profile_id: &str) -> Result<Option<SecretString>> {
        let Some(profile) = self.get_remote_desktop_profile(profile_id) else {
            return Ok(None);
        };
        if profile.empty_password {
            return Ok(Some(SecretString::default()));
        }
        let Some(reference) = profile.credential_ref.as_deref() else {
            return Ok(None);
        };
        self.keychain.get_optional(reference)
    }

    pub fn delete_remote_desktop_credential(&mut self, profile_id: &str) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_delete",
            Some(profile_id),
            Some("remote_desktop_credential"),
        );
        let audit_result = (|| {
            let previous_credentials = self
                .stored_credential_targets(&CredentialOwner::RemoteDesktop(profile_id.to_string()));
            let Some(profile) = self
                .data
                .remote_desktop_profiles
                .iter_mut()
                .find(|profile| profile.id == profile_id)
            else {
                return Ok(false);
            };
            let reference = profile.credential_ref.take();
            if !std::mem::take(&mut profile.empty_password) && reference.is_none() {
                return Ok(false);
            }
            profile.updated_at = Utc::now();
            self.record_cleared_credentials(previous_credentials);
            self.save()?;
            if let Some(reference) = reference {
                self.delete_or_queue_connection_keychain_entry(reference)?;
            }
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    fn delete_or_queue_connection_keychain_entry(&mut self, reference: String) -> Result<()> {
        if self.staged_edits.is_some() {
            self.data.pending_keychain_cleanup.push(reference);
            return Ok(());
        }
        if self.keychain.delete(&reference).is_err()
            && !self.data.pending_keychain_cleanup.contains(&reference)
        {
            // Durable cleanup metadata lets startup retry without storing the secret itself.
            self.data.pending_keychain_cleanup.push(reference);
            self.save()?;
        }
        Ok(())
    }

    fn delete_or_queue_privilege_keychain_entry(&mut self, reference: String) -> Result<()> {
        if self.privilege_keychain.delete(&reference).is_err()
            && !self
                .data
                .pending_privilege_keychain_cleanup
                .contains(&reference)
        {
            // Retain the request in memory even if persisting it also fails.
            self.data.pending_privilege_keychain_cleanup.push(reference);
            self.save()?;
        }
        Ok(())
    }

    // Only OpenSSH metadata may take this path. No credential materialization or keychain writes.
    pub(crate) fn save_ssh_config_batch(&mut self, changes: Vec<SavedConnection>) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_import",
            None,
            Some("ssh_connection"),
        );
        let mut indexes = self
            .data
            .connections
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect::<std::collections::HashMap<_, _>>();
        let previous = self.data.clone();
        let result = (|| {
            for mut row in changes {
                non_empty(row.name.trim(), "Connection name")?;
                non_empty(row.host.trim(), "Host")?;
                non_empty(row.username.trim(), "Username")?;
                row.options.ssh_algorithms.validate()?;
                for hop in &row.proxy_chain {
                    non_empty(hop.host.trim(), "Proxy host")?;
                    non_empty(hop.username.trim(), "Proxy username")?;
                    hop.ssh_algorithms.validate()?;
                }
                if row.id.is_empty() {
                    anyhow::ensure!(
                        collect_connection_keychain_ids(&row).is_empty(),
                        "Unexpected OpenSSH secret reference"
                    );
                    row.id = Uuid::new_v4().to_string();
                    if let Some(name) = normalize_optional_group_name(row.group.as_deref())?
                        && !self.data.groups.contains(&name)
                    {
                        self.data.groups.push(name);
                    }
                    self.data.connections.push(row);
                } else {
                    let i = indexes
                        .remove(&row.id)
                        .ok_or_else(|| anyhow::anyhow!("OpenSSH connection changed"))?;
                    let old = &self.data.connections[i];
                    anyhow::ensure!(
                        collect_connection_keychain_ids(old)
                            == collect_connection_keychain_ids(&row),
                        "OpenSSH cannot replace saved credentials"
                    );
                    row.created_at = old.created_at;
                    row.last_used_at = old.last_used_at;
                    row.privilege_credentials
                        .clone_from(&old.privilege_credentials);
                    self.data.connections[i] = row;
                }
            }
            self.normalize();
            self.save()
        })();
        if result.is_err() {
            self.data = previous;
        }
        audit.result(&result);
        result
    }

    pub fn import_ssh_connection(
        &mut self,
        mut connection: SavedConnection,
    ) -> Result<ConnectionInfo> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_import",
            None,
            Some("ssh_connection"),
        );
        let audit_result = (|| {
            connection.id = Uuid::new_v4().to_string();
            connection.version = CONFIG_VERSION;
            connection.created_at = Utc::now();
            connection.updated_at = Some(Utc::now());
            connection.auth = self.materialize_auth(connection.auth, None)?;
            connection.proxy_chain = self.materialize_proxy_chain(connection.proxy_chain)?;
            connection.upstream_proxy =
                self.materialize_upstream_proxy_policy(connection.upstream_proxy, None)?;
            connection.proxy_command = self
                .materialize_proxy_command_with_runtime_secret(connection.proxy_command, None)?
                .0;
            // Third-party imports do not carry privilege helper secrets. The user
            // must explicitly create them after import.
            connection.privilege_credentials.clear();
            if let Some(group) = connection.group.clone() {
                self.ensure_group(group)?;
            }
            let id = connection.id.clone();
            self.data.connections.push(connection);
            self.normalize();
            self.save()?;
            Ok(self.get(&id).map(ConnectionInfo::from).expect("imported"))
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn upsert_imported_connection(
        &mut self,
        mut connection: SavedConnection,
    ) -> Result<ConnectionInfo> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_import",
            None,
            Some("ssh_connection"),
        );
        let audit_result = (|| {
            let group = normalize_optional_group_name(connection.group.as_deref())?;
            let now = Utc::now();
            if connection.id.trim().is_empty() {
                connection.id = Uuid::new_v4().to_string();
            }
            let id = connection.id.clone();
            let existing = self.get(&id).cloned();
            let old_keychain_ids = existing
                .as_ref()
                .map(collect_connection_keychain_ids)
                .unwrap_or_default();
            let existing_auth = existing.as_ref().map(|conn| conn.auth.clone());

            connection.version = CONFIG_VERSION;
            connection.name = non_empty(connection.name.trim(), "Connection name")?.to_string();
            connection.group = group.clone();
            connection.host = non_empty(connection.host.trim(), "Host")?.to_string();
            connection.port = connection.port.max(1);
            connection.username = non_empty(connection.username.trim(), "Username")?.to_string();
            connection.auth = self.materialize_auth(connection.auth, existing_auth.as_ref())?;
            connection.proxy_chain = self.materialize_proxy_chain(connection.proxy_chain)?;
            connection.upstream_proxy = self.materialize_upstream_proxy_policy(
                connection.upstream_proxy,
                existing.as_ref().map(|conn| &conn.upstream_proxy),
            )?;
            connection.proxy_command = self
                .materialize_proxy_command_with_runtime_secret(
                    connection.proxy_command,
                    existing
                        .as_ref()
                        .and_then(|connection| connection.proxy_command.as_ref()),
                )?
                .0;
            if let Some(existing) = existing.as_ref() {
                connection.created_at = existing.created_at;
                connection.last_used_at = existing.last_used_at;
                connection.privilege_credentials = existing.privilege_credentials.clone();
            } else if connection.created_at.timestamp() <= 0 {
                connection.created_at = now;
            }
            connection.updated_at = Some(now);

            let next_keychain_ids = collect_keychain_ids_for_parts(
                &connection.auth,
                &connection.proxy_chain,
                &connection.upstream_proxy,
                connection.proxy_command.as_ref(),
            );
            if let Some(index) = self
                .data
                .connections
                .iter()
                .position(|candidate| candidate.id == id)
            {
                self.data.connections[index] = connection;
            } else {
                self.data.connections.push(connection);
            }
            if let Some(group) = group {
                self.ensure_group(group)?;
            }
            self.normalize();
            self.save()?;
            for keychain_id in old_keychain_ids
                .iter()
                .filter(|keychain_id| !next_keychain_ids.contains(*keychain_id))
            {
                let _ = self.keychain.delete(keychain_id);
            }
            Ok(ConnectionInfo::from(
                self.get(&id).expect("connection imported"),
            ))
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn upsert_imported_connections_transaction(
        &mut self,
        connections: Vec<SavedConnection>,
    ) -> Result<Vec<ConnectionInfo>> {
        self.upsert_imported_connections_and_managed_keys_transaction(
            connections,
            Vec::new(),
            Vec::new(),
            |_| Ok(()),
        )
    }

    pub(crate) fn upsert_imported_connections_and_managed_keys_transaction(
        &mut self,
        connections: Vec<SavedConnection>,
        managed_keys: Vec<ImportedManagedSshKey>,
        login_credentials: Vec<SshLoginCredential>,
        stage_profiles: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<Vec<ConnectionInfo>> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_import",
            None,
            Some("connection_bundle"),
        );
        let audit_result = (|| {
            let mut connections = connections;
            for connection in &mut connections {
                if connection.id.trim().is_empty() {
                    // Assign import identities before computing rollback targets so
                    // staged secrets and their snapshots always use the same id.
                    connection.id = Uuid::new_v4().to_string();
                }
            }
            let original_data = self.data.clone();
            let original_keychain = self.snapshot_keychain_entries(&original_data)?;
            let imported_privilege_keychain_ids =
                collect_imported_privilege_keychain_ids(&connections);
            let existing_privilege_keychain_ids =
                collect_active_privilege_keychain_ids(&original_data);
            let overwritten_privilege_keychain_ids = imported_privilege_keychain_ids
                .intersection(&existing_privilege_keychain_ids)
                .cloned()
                .collect::<HashSet<_>>();
            let original_privilege_keychain =
                self.snapshot_privilege_keychain_entries(&overwritten_privilege_keychain_ids)?;
            let original_managed_keychain =
                self.snapshot_managed_keychain_entries(&original_data)?;
            let mut touched_keychain_ids = HashSet::new();
            let mut touched_privilege_keychain_ids = HashSet::new();
            let mut touched_managed_secret_ids = HashSet::new();
            let mut created_managed_secret_config_key = false;
            let mut stale_old_keychain_ids = HashSet::new();
            let mut stale_old_privilege_keychain_ids = HashSet::new();
            let mut imported_ids = Vec::new();

            let result = (|| {
                for managed_key in managed_keys {
                    touched_managed_secret_ids.insert(managed_key.key.secret_id.clone());
                    let secret_write = self.store_managed_ssh_key_secret(
                        &managed_key.key.secret_id,
                        &managed_key.secret,
                    )?;
                    created_managed_secret_config_key |= secret_write.created_config_key;
                    self.data
                        .managed_ssh_keys
                        .retain(|candidate| candidate.id != managed_key.key.id);
                    self.data.managed_ssh_keys.push(managed_key.key);
                }
                for mut item in login_credentials {
                    item.validate()?;
                    anyhow::ensure!(
                        self.ssh_login_credential(&item.id).is_none(),
                        "SSH login credential already exists"
                    );
                    item.auth = self.materialize_auth(item.auth, None)?;
                    touched_keychain_ids.extend(collect_keychain_ids_for_auth(&item.auth));
                    self.data.ssh_login_credentials.push(item);
                }
                stage_profiles(self)?;
                for connection in connections {
                    let staged = self.stage_imported_connection(connection)?;
                    touched_keychain_ids.extend(staged.touched_keychain_ids);
                    touched_privilege_keychain_ids.extend(staged.touched_privilege_keychain_ids);
                    stale_old_keychain_ids.extend(staged.stale_old_keychain_ids);
                    stale_old_privilege_keychain_ids
                        .extend(staged.stale_old_privilege_keychain_ids);
                    imported_ids.push(staged.id);
                }
                for keychain_id in stale_old_privilege_keychain_ids {
                    if !self
                        .data
                        .pending_privilege_keychain_cleanup
                        .contains(&keychain_id)
                    {
                        // Persist cleanup in the same transaction that retires the reference.
                        self.data
                            .pending_privilege_keychain_cleanup
                            .push(keychain_id);
                    }
                }
                self.normalize();
                self.save()?;
                Ok::<(), anyhow::Error>(())
            })();

            if let Err(error) = result {
                self.data = original_data;
                let mut rollback_errors = Vec::new();
                if let Err(rollback_error) = self.save() {
                    rollback_errors.push(format!(
                        "connection file restore failed: {rollback_error:#}"
                    ));
                }
                if let Err(rollback_error) =
                    self.rollback_keychain_entries(&touched_keychain_ids, &original_keychain)
                {
                    rollback_errors.push(format!(
                        "connection credential restore failed: {rollback_error:#}"
                    ));
                }
                if let Err(rollback_error) = self.rollback_privilege_keychain_entries(
                    &touched_privilege_keychain_ids,
                    &original_privilege_keychain,
                ) {
                    rollback_errors.push(format!(
                        "privilege credential restore failed: {rollback_error:#}"
                    ));
                }
                if let Err(rollback_error) = self.rollback_managed_keychain_entries(
                    &touched_managed_secret_ids,
                    &original_managed_keychain,
                ) {
                    rollback_errors.push(format!("managed key restore failed: {rollback_error:#}"));
                }
                if created_managed_secret_config_key {
                    rollback_created_config_key();
                }
                if rollback_errors.is_empty() {
                    return Err(error);
                }
                return Err(anyhow::anyhow!(
                    "connection import failed: {error:#}; rollback also failed: {}",
                    rollback_errors.join("; ")
                ));
            }

            for keychain_id in &stale_old_keychain_ids {
                let _ = self.keychain.delete(keychain_id);
            }
            let _ = self.retry_persisted_keychain_cleanup();

            Ok(imported_ids
                .iter()
                .filter_map(|id| self.get(id).map(ConnectionInfo::from))
                .collect())
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn get_connection_password(&self, id: &str) -> Result<SecretString> {
        let conn = self
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Connection not found"))?;
        self.get_saved_auth_password(&conn.auth)
    }

    pub fn privilege_credential_count(&self, connection_id: &str) -> Result<usize> {
        self.privilege_credentials_for_scope(connection_id)
            .map(Vec::len)
    }

    pub fn list_privilege_credentials(
        &self,
        connection_id: &str,
    ) -> Result<Vec<SavedPrivilegeCredential>> {
        Ok(self
            .privilege_credentials_for_scope(connection_id)?
            .iter()
            .cloned()
            .map(normalize_saved_privilege_credential_for_display)
            .collect())
    }

    pub fn save_privilege_credential(
        &mut self,
        request: SavePrivilegeCredentialRequest,
    ) -> Result<SavedPrivilegeCredential> {
        let mut audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_set",
            Some(&request.connection_id),
            Some("privilege_credential"),
        );
        let audit_result = (|| {
            let connection_id =
                non_empty(request.connection_id.trim(), "Connection id")?.to_string();
            let label = non_empty(request.label.trim(), "Credential label")?.to_string();
            let credential_id = request
                .credential_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let existing = self
                .privilege_credentials_for_scope(&connection_id)?
                .iter()
                .find(|credential| credential.id == credential_id)
                .cloned();
            audit.summary(if existing.is_some() {
                "credential:updated"
            } else {
                "credential:created"
            });
            let host_patterns = if connection_id == SSH_COMMON_PRIVILEGE_SCOPE_ID {
                let mut patterns = normalize_privilege_host_patterns(request.host_patterns);
                // `*` is the canonical all-host marker. Keep click-only shared
                // credentials in that form so a reload does not report an empty
                // scope that the UI renders as `*` anyway.
                if patterns.is_empty() && request.require_click_to_send {
                    patterns.push("*".to_string());
                }
                patterns
            } else {
                // Host patterns only partition the shared SSH scope. A
                // connection-specific credential already has an exact owner.
                Vec::new()
            };
            if connection_id == SSH_COMMON_PRIVILEGE_SCOPE_ID
                && !request.require_click_to_send
                && host_patterns.is_empty()
            {
                bail!("Automatic privilege fill requires a host pattern or a connection scope");
            }
            let second_factor_patterns = normalize_privilege_second_factor_patterns(
                request.response_mode,
                request.second_factor_patterns,
            );
            let second_factor_user_hint = if request.response_mode.waits_for_totp() {
                request
                    .second_factor_user_hint
                    .as_deref()
                    .map(str::trim)
                    .filter(|hint| !hint.is_empty())
                    .map(ToOwned::to_owned)
            } else {
                None
            };
            let totp_credential_id = if request.response_mode.uses_totp() {
                request
                    .totp_credential_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(ToOwned::to_owned)
            } else {
                None
            };
            if request.response_mode.uses_totp() && totp_credential_id.is_none() {
                bail!("TOTP response modes require a verification code credential");
            }
            if let Some(totp_credential_id) = totp_credential_id.as_deref()
                && !self
                    .data
                    .totp_credentials
                    .iter()
                    .any(|credential| credential.id == totp_credential_id)
            {
                bail!("TOTP credential not found");
            }
            let new_reference = request
                .secret
                .as_ref()
                .map(|_| format!("privilege-{}", Uuid::new_v4()));
            if let (Some(secret), Some(reference)) = (&request.secret, &new_reference) {
                // Stage a new slot so failed metadata writes leave the old password usable.
                self.privilege_keychain.store(reference, secret)?;
            }
            let now = Utc::now();
            let credential = SavedPrivilegeCredential {
                id: credential_id,
                connection_id,
                label,
                prompt_type: request.prompt_type,
                response_mode: request.response_mode,
                username_hint: request
                    .username_hint
                    .as_deref()
                    .map(str::trim)
                    .filter(|hint| !hint.is_empty())
                    .map(ToOwned::to_owned),
                prompt_patterns: normalize_privilege_prompt_patterns(
                    request.prompt_type,
                    request.prompt_patterns,
                ),
                host_patterns,
                second_factor_patterns,
                second_factor_user_hint,
                totp_credential_id,
                keychain_id: new_reference
                    .clone()
                    .or_else(|| existing.as_ref().and_then(|old| old.keychain_id.clone())),
                plaintext_secret: None,
                enabled: request.enabled,
                require_click_to_send: request.require_click_to_send,
                created_at: existing.as_ref().map(|old| old.created_at).unwrap_or(now),
                updated_at: now,
            };
            let mut candidate = self.clone();
            let credentials =
                candidate.privilege_credentials_for_scope_mut(&credential.connection_id)?;
            if let Some(index) = credentials.iter().position(|old| old.id == credential.id) {
                credentials[index] = credential.clone();
            } else {
                credentials.push(credential.clone());
            }
            if new_reference.is_some()
                && let Some(reference) = existing.and_then(|old| old.keychain_id)
            {
                candidate
                    .data
                    .pending_privilege_keychain_cleanup
                    .push(reference);
            }
            candidate.touch_privilege_scope(&credential.connection_id);
            if let Err(error) = candidate.save() {
                // A failed cleanup must not replace the metadata persistence error.
                if let Some(reference) = new_reference
                    && let Err(cleanup_error) =
                        self.delete_or_queue_privilege_keychain_entry(reference)
                {
                    return Err(anyhow::anyhow!(
                        "{error:#}; staged privilege secret cleanup remains in memory because its retry record could not be saved: {cleanup_error:#}"
                    ));
                }
                return Err(error);
            }
            self.data = candidate.data;
            self.revision.observe(candidate.revision.observed());
            let _ = self.retry_persisted_keychain_cleanup();
            Ok(credential)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_privilege_credential(
        &mut self,
        connection_id: &str,
        credential_id: &str,
    ) -> Result<bool> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_delete",
            Some(connection_id),
            Some("privilege_credential"),
        );
        let audit_result = (|| {
            let Some(credential) = self
                .privilege_credentials_for_scope(connection_id)?
                .iter()
                .find(|credential| credential.id == credential_id)
                .cloned()
            else {
                return Ok(false);
            };
            let mut candidate = self.clone();
            candidate
                .privilege_credentials_for_scope_mut(connection_id)?
                .retain(|credential| credential.id != credential_id);
            if let Some(reference) = credential.keychain_id {
                candidate
                    .data
                    .pending_privilege_keychain_cleanup
                    .push(reference);
            }
            candidate.touch_privilege_scope(connection_id);
            candidate.save()?;
            self.data = candidate.data;
            self.revision.observe(candidate.revision.observed());
            let _ = self.retry_persisted_keychain_cleanup();
            Ok(true)
        })();
        audit.changed(&audit_result);
        audit_result
    }

    pub fn get_privilege_credential_secret(
        &self,
        connection_id: &str,
        credential_id: &str,
    ) -> Result<SecretString> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Security,
            "credential_read",
            Some(connection_id),
            Some("privilege_credential"),
        );
        let audit_result = (|| {
            let credential = self
                .privilege_credentials_for_scope(connection_id)?
                .iter()
                .find(|credential| credential.id == credential_id)
                .ok_or_else(|| anyhow::anyhow!("Privilege credential not found"))?;
            if !credential.enabled {
                bail!("Privilege credential is disabled");
            }
            let keychain_id = credential
                .keychain_id
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Privilege credential secret is not saved"))?;
            // This read method is only for the UI-confirmed fill path. Callers must
            // immediately write to PTY and drop the returned SecretString.
            self.privilege_keychain.get(keychain_id)
        })();
        audit.result(&audit_result);
        audit_result
    }

    fn privilege_credentials_for_scope(
        &self,
        connection_id: &str,
    ) -> Result<&Vec<SavedPrivilegeCredential>> {
        if connection_id == LOCAL_SHELL_PRIVILEGE_CONNECTION_ID {
            // Local shell credentials are app-scoped, not tied to a saved SSH
            // connection. They still reuse the same metadata shape and
            // keychain-only secret boundary as SSH privilege credentials.
            return Ok(&self.data.local_privilege_credentials);
        }
        if connection_id == SSH_COMMON_PRIVILEGE_SCOPE_ID {
            return Ok(&self.data.ssh_common_privilege_credentials);
        }
        self.get(connection_id)
            .map(|connection| &connection.privilege_credentials)
            .ok_or_else(|| anyhow::anyhow!("Connection not found"))
    }

    fn privilege_credentials_for_scope_mut(
        &mut self,
        connection_id: &str,
    ) -> Result<&mut Vec<SavedPrivilegeCredential>> {
        if connection_id == LOCAL_SHELL_PRIVILEGE_CONNECTION_ID {
            // Local shell has no SavedConnection row, so edits land in a store
            // level list while secrets remain in the dedicated privilege
            // keychain service.
            return Ok(&mut self.data.local_privilege_credentials);
        }
        if connection_id == SSH_COMMON_PRIVILEGE_SCOPE_ID {
            return Ok(&mut self.data.ssh_common_privilege_credentials);
        }
        self.data
            .connections
            .iter_mut()
            .find(|connection| connection.id == connection_id)
            .map(|connection| &mut connection.privilege_credentials)
            .ok_or_else(|| anyhow::anyhow!("Connection not found"))
    }

    fn touch_privilege_scope(&mut self, connection_id: &str) {
        if connection_id == LOCAL_SHELL_PRIVILEGE_CONNECTION_ID {
            return;
        }
        if let Some(connection) = self
            .data
            .connections
            .iter_mut()
            .find(|connection| connection.id == connection_id)
        {
            connection.updated_at = Some(Utc::now());
        }
    }

    pub fn get_saved_auth_password(&self, auth: &SavedAuth) -> Result<SecretString> {
        self.get_saved_auth_password_optional(auth)?
            .ok_or_else(|| anyhow::anyhow!("Password not saved for this connection"))
    }

    /// Distinguishes a missing credential from a locked or unavailable secret store.
    pub fn get_saved_auth_password_optional(
        &self,
        auth: &SavedAuth,
    ) -> Result<Option<SecretString>> {
        let auth = auth.conventional_fallback();
        if auth.uses_empty_password() {
            return Ok(Some(SecretString::default()));
        }
        match auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => self.keychain.get_optional(keychain_id),
            SavedAuth::Password {
                plaintext_password: Some(password),
                ..
            } => Ok(Some(password.clone())),
            SavedAuth::Password {
                keychain_id: None, ..
            } => Ok(None),
            _ => bail!("Connection does not use password auth"),
        }
    }

    fn load_saved_auth_runtime_secret(&self, auth: &SavedAuth) -> Result<Option<SecretString>> {
        let auth = auth.conventional_fallback();
        match auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            }
            | SavedAuth::Key {
                passphrase_keychain_id: Some(keychain_id),
                ..
            }
            | SavedAuth::Certificate {
                passphrase_keychain_id: Some(keychain_id),
                ..
            }
            | SavedAuth::ManagedKey {
                passphrase_keychain_id: Some(keychain_id),
                ..
            } => self.keychain.get(keychain_id).map(Some),
            SavedAuth::Password {
                plaintext_password: Some(secret),
                ..
            }
            | SavedAuth::Key {
                plaintext_passphrase: Some(secret),
                ..
            }
            | SavedAuth::Certificate {
                plaintext_passphrase: Some(secret),
                ..
            }
            | SavedAuth::ManagedKey {
                plaintext_passphrase: Some(secret),
                ..
            } => Ok(Some(secret.clone())),
            SavedAuth::Password { .. }
            | SavedAuth::Key { .. }
            | SavedAuth::Certificate { .. }
            | SavedAuth::ManagedKey { .. }
            | SavedAuth::KeyboardInteractive
            | SavedAuth::Agent
            | SavedAuth::Shared { .. }
            | SavedAuth::KerberosPreferred { .. } => Ok(None),
        }
    }

    pub fn get_connection_passphrase(&self, id: &str) -> Result<Option<SecretString>> {
        let conn = self
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Connection not found"))?;
        self.get_saved_auth_passphrase(&conn.auth)
    }

    pub fn get_saved_auth_passphrase(&self, auth: &SavedAuth) -> Result<Option<SecretString>> {
        let auth = auth.conventional_fallback();
        match auth {
            SavedAuth::Key {
                passphrase_keychain_id: Some(keychain_id),
                ..
            }
            | SavedAuth::Certificate {
                passphrase_keychain_id: Some(keychain_id),
                ..
            } => self.keychain.get(keychain_id).map(Some),
            SavedAuth::ManagedKey {
                passphrase_keychain_id: Some(keychain_id),
                ..
            } => self.keychain.get(keychain_id).map(Some),
            SavedAuth::Key {
                plaintext_passphrase: Some(passphrase),
                ..
            }
            | SavedAuth::Certificate {
                plaintext_passphrase: Some(passphrase),
                ..
            }
            | SavedAuth::ManagedKey {
                plaintext_passphrase: Some(passphrase),
                ..
            } => Ok(Some(passphrase.clone())),
            SavedAuth::Key { .. }
            | SavedAuth::Certificate { .. }
            | SavedAuth::ManagedKey { .. } => Ok(None),
            _ => bail!("Connection does not use key passphrase auth"),
        }
    }

    pub fn copy_saved_auth_for_new_owner(&self, auth: &SavedAuth) -> Result<SavedAuth> {
        if auth.uses_empty_password() {
            return Ok(auth.clone());
        }
        // The destination receives a temporary zeroizing secret and creates its own keychain
        // entry during upsert; sharing the source keychain id would couple deletion lifetimes.
        match auth {
            SavedAuth::Password { .. } => Ok(SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(self.get_saved_auth_password(auth)?),
            }),
            SavedAuth::Key {
                key_path,
                has_passphrase,
                ..
            } => Ok(SavedAuth::Key {
                key_path: key_path.clone(),
                has_passphrase: *has_passphrase,
                passphrase_keychain_id: None,
                plaintext_passphrase: self.get_saved_auth_passphrase(auth)?,
            }),
            SavedAuth::Certificate {
                key_path,
                cert_path,
                has_passphrase,
                ..
            } => Ok(SavedAuth::Certificate {
                key_path: key_path.clone(),
                cert_path: cert_path.clone(),
                has_passphrase: *has_passphrase,
                passphrase_keychain_id: None,
                plaintext_passphrase: self.get_saved_auth_passphrase(auth)?,
            }),
            SavedAuth::ManagedKey { key_id, .. } => Ok(SavedAuth::ManagedKey {
                key_id: key_id.clone(),
                passphrase_keychain_id: None,
                plaintext_passphrase: self.get_saved_auth_passphrase(auth)?,
            }),
            SavedAuth::KeyboardInteractive => Ok(SavedAuth::KeyboardInteractive),
            SavedAuth::Shared { .. } => Ok(auth.clone()),
            SavedAuth::Agent => Ok(SavedAuth::Agent),
            SavedAuth::KerberosPreferred {
                server_identity,
                delegate_credentials,
                fallback,
            } => Ok(SavedAuth::with_kerberos_preferred(
                self.copy_saved_auth_for_new_owner(fallback)?,
                server_identity.clone(),
                *delegate_credentials,
            )),
        }
    }

    pub fn get_saved_upstream_proxy_password(
        &self,
        auth: &SavedUpstreamProxyAuth,
    ) -> Result<SecretString> {
        match auth {
            SavedUpstreamProxyAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => self.keychain.get(keychain_id),
            SavedUpstreamProxyAuth::Password {
                plaintext_password: Some(password),
                ..
            } => Ok(password.clone()),
            SavedUpstreamProxyAuth::Password {
                keychain_id: None, ..
            } => bail!("Upstream proxy password is not saved"),
            SavedUpstreamProxyAuth::None => bail!("Upstream proxy does not use password auth"),
        }
    }

    fn load_saved_upstream_proxy_runtime_secret(
        &self,
        auth: &SavedUpstreamProxyAuth,
    ) -> Result<Option<SecretString>> {
        match auth {
            SavedUpstreamProxyAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => self.keychain.get(keychain_id).map(Some),
            SavedUpstreamProxyAuth::Password {
                plaintext_password: Some(password),
                ..
            } => Ok(Some(password.clone())),
            SavedUpstreamProxyAuth::Password { .. } | SavedUpstreamProxyAuth::None => Ok(None),
        }
    }

    pub fn get_saved_proxy_command(&self, command: &SavedProxyCommand) -> Result<SecretString> {
        let keychain_id = command
            .keychain_id
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("ProxyCommand is not saved"))?;
        self.keychain
            .get(keychain_id)
            .context("failed to load ProxyCommand from protected storage")
    }

    pub fn save_global_upstream_proxy_password(
        &mut self,
        password: &SecretString,
    ) -> Result<String> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_set",
            None,
            Some("global_proxy_credential"),
        );
        let audit_result = (|| {
            // Reuse this device's current slot, including one allocated by cloud restore.
            let reference = self
                .data
                .synced_global_proxy_reference
                .clone()
                .unwrap_or_else(|| GLOBAL_UPSTREAM_PROXY_PASSWORD_KEYCHAIN_ID.to_string());
            self.keychain.store(&reference, password)?;
            self.data.global_proxy_credential_revision = Uuid::new_v4().to_string();
            self.data.global_proxy_credential_cleared = false;
            self.save()?;
            Ok(reference)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn delete_global_upstream_proxy_password(&mut self) -> Result<()> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "credential_delete",
            None,
            Some("global_proxy_credential"),
        );
        let audit_result = (|| {
            self.keychain
                .delete(GLOBAL_UPSTREAM_PROXY_PASSWORD_KEYCHAIN_ID)?;
            if let Some(reference) = self.data.synced_global_proxy_reference.take() {
                self.keychain.delete(&reference)?;
            }
            self.data.global_proxy_credential_revision = Uuid::new_v4().to_string();
            self.data.global_proxy_credential_cleared = true;
            self.save()
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn get_global_upstream_proxy_password(&self, keychain_id: &str) -> Result<SecretString> {
        if keychain_id != GLOBAL_UPSTREAM_PROXY_PASSWORD_KEYCHAIN_ID
            && keychain_id
                .strip_prefix("oxide_global_proxy_")
                .and_then(|id| Uuid::parse_str(id).ok())
                .is_none()
        {
            bail!("Invalid global upstream proxy keychain id");
        }
        self.keychain.get(keychain_id)
    }

    pub fn generate_managed_ssh_key(
        &mut self,
        request: GenerateManagedSshKeyRequest,
    ) -> Result<ManagedSshKeyInfo> {
        let material = generate_openssh_keypair(
            request.algorithm,
            request.comment.as_deref(),
            request.passphrase.as_ref(),
        )?;
        self.create_generated_managed_ssh_key(
            material.private_key,
            request.name,
            request.passphrase,
        )
    }

    pub fn create_generated_managed_ssh_key(
        &mut self,
        private_key: SecretString,
        name: Option<String>,
        passphrase: Option<SecretString>,
    ) -> Result<ManagedSshKeyInfo> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "key_generate",
            None,
            None,
        );
        let result = self.create_managed_ssh_key(
            private_key,
            name,
            passphrase.filter(|value| !value.is_empty()),
            ManagedSshKeyOrigin::Generated,
            "Generated SSH Key",
        );
        audit.result(&result);
        result
    }

    pub fn create_managed_ssh_key_from_text(
        &mut self,
        private_key: SecretString,
        name: Option<String>,
        passphrase: Option<SecretString>,
    ) -> Result<ManagedSshKeyInfo> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "key_import",
            None,
            None,
        );
        let audit_result = self.create_managed_ssh_key(
            private_key,
            name,
            passphrase,
            ManagedSshKeyOrigin::PastedText,
            "Managed SSH Key",
        );
        audit.result(&audit_result);
        audit_result
    }

    pub fn create_managed_ssh_key_from_file(
        &mut self,
        path: impl AsRef<Path>,
        name: Option<String>,
        passphrase: Option<SecretString>,
    ) -> Result<ManagedSshKeyInfo> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "key_import",
            None,
            None,
        );
        let audit_result = (|| {
            let path = path.as_ref();
            let fallback_name = fallback_name_from_path(path);
            let private_key = SecretString::from(fs::read_to_string(path).with_context(|| {
                format!("failed to read SSH private key file {}", path.display())
            })?);
            self.create_managed_ssh_key(
                private_key,
                name,
                passphrase,
                ManagedSshKeyOrigin::ImportedFile,
                &fallback_name,
            )
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn managed_ssh_key_count(&self) -> usize {
        self.data.managed_ssh_keys.len()
    }

    pub fn managed_ssh_keys(&self) -> Vec<ManagedSshKeyInfo> {
        self.data
            .managed_ssh_keys
            .iter()
            .map(ManagedSshKeyInfo::from)
            .collect()
    }

    pub fn managed_ssh_key_metadata(&self, id: &str) -> Result<ManagedSshKey> {
        self.data
            .managed_ssh_keys
            .iter()
            .find(|key| key.id == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Managed SSH key not found"))
    }

    pub fn rename_managed_ssh_key(&mut self, id: &str, name: String) -> Result<ManagedSshKeyInfo> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_save",
            Some(id),
            Some(&name),
        );
        let audit_result = (|| {
            let key = self
                .data
                .managed_ssh_keys
                .iter_mut()
                .find(|key| key.id == id)
                .ok_or_else(|| anyhow::anyhow!("Managed SSH key not found"))?;
            key.name = managed_key_display_name(Some(name), "Managed SSH Key");
            key.updated_at = Utc::now();
            let info = ManagedSshKeyInfo::from(&*key);
            self.save()?;
            Ok(info)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn managed_ssh_key_usage(&self, id: &str) -> Result<ManagedSshKeyUsage> {
        if !self.data.managed_ssh_keys.iter().any(|key| key.id == id) {
            bail!("Managed SSH key not found");
        }
        Ok(managed_key_usage_from_data(&self.data, id))
    }

    pub fn delete_managed_ssh_key(
        &mut self,
        id: &str,
        force: bool,
    ) -> Result<ManagedSshKeyDeleteResult> {
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "key_delete",
            Some(id),
            None,
        );
        let audit_result = (|| {
            let usage = self.managed_ssh_key_usage(id)?;
            if usage.count > 0 && !force {
                bail!(
                    "Managed SSH key is used by {} saved connection entries",
                    usage.count
                );
            }
            let index = self
                .data
                .managed_ssh_keys
                .iter()
                .position(|key| key.id == id)
                .ok_or_else(|| anyhow::anyhow!("Managed SSH key not found"))?;
            let removed = self.data.managed_ssh_keys.remove(index);
            if let Err(error) = self.save() {
                self.data.managed_ssh_keys.push(removed);
                return Err(error);
            }
            self.delete_managed_ssh_key_secret(&removed.secret_id)?;
            Ok(ManagedSshKeyDeleteResult {
                deleted: true,
                key_id: id.to_string(),
                usage,
            })
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn resolve_managed_ssh_key_private_key(&self, id: &str) -> Result<SecretString> {
        let managed_key = self
            .data
            .managed_ssh_keys
            .iter()
            .find(|key| key.id == id)
            .ok_or_else(|| anyhow::anyhow!("Managed SSH key not found"))?;
        let private_key = self.get_managed_ssh_key_secret(&managed_key.secret_id)?;
        let Some(recovery) = recover_legacy_hex_managed_private_key(
            &private_key,
            &managed_key.fingerprint,
            managed_key.requires_passphrase,
        )?
        else {
            // Secret material leaves the managed backend only at the SSH auth boundary.
            // Callers must decode/use it immediately and must not persist this value.
            return Ok(private_key);
        };

        if recovery.safe_to_persist {
            // Older macOS builds could rewrite a multiline Keychain value as hexadecimal text.
            // Persist only fingerprint-validated recovery so later reads use the original bytes.
            self.store_managed_ssh_key_secret(&managed_key.secret_id, &recovery.private_key)
                .context("failed to repair a legacy managed SSH key")?;
        }
        Ok(recovery.private_key)
    }

    fn create_managed_ssh_key(
        &mut self,
        private_key: SecretString,
        name: Option<String>,
        passphrase: Option<SecretString>,
        origin: ManagedSshKeyOrigin,
        fallback_name: &str,
    ) -> Result<ManagedSshKeyInfo> {
        let ImportedManagedSshKey { key, secret } = prepare_managed_ssh_key(
            private_key,
            managed_key_display_name(name, fallback_name),
            passphrase.as_ref(),
            origin,
            false,
        )?;
        if let Some(existing) = self
            .data
            .managed_ssh_keys
            .iter()
            .find(|existing| existing.fingerprint == key.fingerprint)
        {
            bail!("Managed SSH key already exists: {}", existing.name);
        }

        // Private key material crosses into the managed secret backend here;
        // ConnectionStoreData keeps only metadata and the secret id.
        let secret_write = self.store_managed_ssh_key_secret(&key.secret_id, &secret)?;
        let info = ManagedSshKeyInfo::from(&key);
        self.data.managed_ssh_keys.push(key);
        if let Err(error) = self.save() {
            if let Some(removed) = self.data.managed_ssh_keys.pop() {
                let _ = self.delete_managed_ssh_key_secret(&removed.secret_id);
                if secret_write.created_config_key {
                    rollback_created_config_key();
                }
            }
            return Err(error);
        }
        Ok(info)
    }

    fn materialize_auth(
        &self,
        auth: SavedAuth,
        existing_auth: Option<&SavedAuth>,
    ) -> Result<SavedAuth> {
        self.materialize_auth_with_runtime_secret(auth, existing_auth)
            .map(|(auth, _secret)| auth)
    }

    fn materialize_auth_with_runtime_secret(
        &self,
        auth: SavedAuth,
        existing_auth: Option<&SavedAuth>,
    ) -> Result<(SavedAuth, Option<SecretString>)> {
        if let SavedAuth::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
        } = auth
        {
            let (fallback, secret) = self.materialize_auth_with_runtime_secret(
                *fallback,
                existing_auth.map(SavedAuth::conventional_fallback),
            )?;
            return Ok((
                SavedAuth::with_kerberos_preferred(fallback, server_identity, delegate_credentials),
                secret,
            ));
        }
        if matches!(
            &auth,
            SavedAuth::Password {
                empty_password: true,
                ..
            }
        ) {
            return Ok((
                SavedAuth::Password {
                    empty_password: true,
                    keychain_id: None,
                    plaintext_password: None,
                },
                Some(SecretString::default()),
            ));
        }
        match auth {
            SavedAuth::Password {
                keychain_id,
                plaintext_password,
                ..
            } => {
                if let Some(password) = plaintext_password {
                    let keychain_id = existing_password_keychain_id(existing_auth)
                        .or(keychain_id)
                        .unwrap_or_else(new_password_keychain_id);
                    let keychain_id = self.write_profile_secret(
                        keychain_id,
                        &password,
                        new_password_keychain_id,
                    )?;
                    Ok((
                        SavedAuth::Password {
                            empty_password: false,

                            keychain_id: Some(keychain_id),
                            plaintext_password: None,
                        },
                        Some(password),
                    ))
                } else {
                    Ok((
                        SavedAuth::Password {
                            empty_password: false,

                            keychain_id,
                            plaintext_password: None,
                        },
                        None,
                    ))
                }
            }
            SavedAuth::Key {
                key_path,
                has_passphrase,
                passphrase_keychain_id,
                plaintext_passphrase,
            } => {
                let retained_id = matching_key_passphrase_id(existing_auth, &key_path);
                if let Some(passphrase) = plaintext_passphrase {
                    let keychain_id = retained_id
                        .or(passphrase_keychain_id)
                        .unwrap_or_else(new_key_passphrase_keychain_id);
                    let keychain_id = self.write_profile_secret(
                        keychain_id,
                        &passphrase,
                        new_key_passphrase_keychain_id,
                    )?;
                    Ok((
                        SavedAuth::Key {
                            key_path,
                            has_passphrase: true,
                            passphrase_keychain_id: Some(keychain_id),
                            plaintext_passphrase: None,
                        },
                        Some(passphrase),
                    ))
                } else if let Some((has_passphrase, passphrase_keychain_id)) =
                    matching_key_passphrase(existing_auth, &key_path)
                {
                    Ok((
                        SavedAuth::Key {
                            key_path,
                            has_passphrase,
                            passphrase_keychain_id,
                            plaintext_passphrase: None,
                        },
                        None,
                    ))
                } else {
                    let has_passphrase = has_passphrase || passphrase_keychain_id.is_some();
                    Ok((
                        SavedAuth::Key {
                            key_path,
                            has_passphrase,
                            passphrase_keychain_id,
                            plaintext_passphrase: None,
                        },
                        None,
                    ))
                }
            }
            SavedAuth::Certificate {
                key_path,
                cert_path,
                has_passphrase,
                passphrase_keychain_id,
                plaintext_passphrase,
            } => {
                let retained_id =
                    matching_certificate_passphrase_id(existing_auth, &key_path, &cert_path);
                if let Some(passphrase) = plaintext_passphrase {
                    let keychain_id = retained_id
                        .or(passphrase_keychain_id)
                        .unwrap_or_else(new_key_passphrase_keychain_id);
                    let keychain_id = self.write_profile_secret(
                        keychain_id,
                        &passphrase,
                        new_key_passphrase_keychain_id,
                    )?;
                    Ok((
                        SavedAuth::Certificate {
                            key_path,
                            cert_path,
                            has_passphrase: true,
                            passphrase_keychain_id: Some(keychain_id),
                            plaintext_passphrase: None,
                        },
                        Some(passphrase),
                    ))
                } else if let Some((has_passphrase, passphrase_keychain_id)) =
                    matching_certificate_passphrase(existing_auth, &key_path, &cert_path)
                {
                    Ok((
                        SavedAuth::Certificate {
                            key_path,
                            cert_path,
                            has_passphrase,
                            passphrase_keychain_id,
                            plaintext_passphrase: None,
                        },
                        None,
                    ))
                } else {
                    let has_passphrase = has_passphrase || passphrase_keychain_id.is_some();
                    Ok((
                        SavedAuth::Certificate {
                            key_path,
                            cert_path,
                            has_passphrase,
                            passphrase_keychain_id,
                            plaintext_passphrase: None,
                        },
                        None,
                    ))
                }
            }
            SavedAuth::ManagedKey {
                key_id,
                passphrase_keychain_id,
                plaintext_passphrase,
            } => {
                let retained_id = matching_managed_key_passphrase_id(existing_auth, &key_id);
                if let Some(passphrase) = plaintext_passphrase {
                    let keychain_id = retained_id
                        .or(passphrase_keychain_id)
                        .unwrap_or_else(new_key_passphrase_keychain_id);
                    let keychain_id = self.write_profile_secret(
                        keychain_id,
                        &passphrase,
                        new_key_passphrase_keychain_id,
                    )?;
                    Ok((
                        SavedAuth::ManagedKey {
                            key_id,
                            passphrase_keychain_id: Some(keychain_id),
                            plaintext_passphrase: None,
                        },
                        Some(passphrase),
                    ))
                } else if let Some(passphrase_keychain_id) =
                    matching_managed_key_passphrase_id(existing_auth, &key_id)
                {
                    Ok((
                        SavedAuth::ManagedKey {
                            key_id,
                            passphrase_keychain_id: Some(passphrase_keychain_id),
                            plaintext_passphrase: None,
                        },
                        None,
                    ))
                } else {
                    Ok((
                        SavedAuth::ManagedKey {
                            key_id,
                            passphrase_keychain_id,
                            plaintext_passphrase: None,
                        },
                        None,
                    ))
                }
            }
            auth => Ok((auth, None)),
        }
    }

    fn materialize_proxy_chain(
        &self,
        proxy_chain: Vec<SavedProxyHop>,
    ) -> Result<Vec<SavedProxyHop>> {
        self.materialize_proxy_chain_with_runtime_secrets(proxy_chain)
            .map(|(proxy_chain, _secrets)| proxy_chain)
    }

    fn materialize_proxy_chain_with_runtime_secrets(
        &self,
        proxy_chain: Vec<SavedProxyHop>,
    ) -> Result<(Vec<SavedProxyHop>, Vec<Option<SecretString>>)> {
        let mut materialized = Vec::with_capacity(proxy_chain.len());
        let mut runtime_secrets = Vec::with_capacity(proxy_chain.len());
        for hop in proxy_chain {
            hop.ssh_algorithms.validate()?;
            let (auth, runtime_secret) =
                self.materialize_auth_with_runtime_secret(hop.auth, None)?;
            materialized.push(SavedProxyHop {
                saved_connection_id: hop.saved_connection_id,
                totp_credential_id: hop.totp_credential_id,
                host: non_empty(hop.host.trim(), "Proxy host")?.to_string(),
                port: hop.port.max(1),
                username: non_empty(hop.username.trim(), "Proxy username")?.to_string(),
                auth,
                agent_forwarding: hop.agent_forwarding,
                identity_agent: hop.identity_agent,
                agent_forwarding_socket: hop.agent_forwarding_socket,
                legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
                ssh_algorithms: hop.ssh_algorithms,
            });
            runtime_secrets.push(runtime_secret);
        }
        Ok((materialized, runtime_secrets))
    }

    fn materialize_upstream_proxy_policy(
        &self,
        policy: SavedUpstreamProxyPolicy,
        existing_policy: Option<&SavedUpstreamProxyPolicy>,
    ) -> Result<SavedUpstreamProxyPolicy> {
        self.materialize_upstream_proxy_policy_with_runtime_secret(policy, existing_policy)
            .map(|(policy, _secret)| policy)
    }

    fn materialize_upstream_proxy_policy_with_runtime_secret(
        &self,
        policy: SavedUpstreamProxyPolicy,
        existing_policy: Option<&SavedUpstreamProxyPolicy>,
    ) -> Result<(SavedUpstreamProxyPolicy, Option<SecretString>)> {
        match policy {
            SavedUpstreamProxyPolicy::UseGlobal => Ok((SavedUpstreamProxyPolicy::UseGlobal, None)),
            SavedUpstreamProxyPolicy::Direct => Ok((SavedUpstreamProxyPolicy::Direct, None)),
            SavedUpstreamProxyPolicy::Custom { proxy } => {
                let (auth, runtime_secret) = self
                    .materialize_upstream_proxy_auth_with_runtime_secret(
                        proxy.auth,
                        existing_policy,
                    )?;
                Ok((
                    SavedUpstreamProxyPolicy::Custom {
                        proxy: SavedUpstreamProxyConfig {
                            protocol: proxy.protocol,
                            host: non_empty(proxy.host.trim(), "Upstream proxy host")?.to_string(),
                            port: proxy.port.max(1),
                            auth,
                            remote_dns: proxy.remote_dns,
                            no_proxy: proxy.no_proxy.trim().to_string(),
                        },
                    },
                    runtime_secret,
                ))
            }
        }
    }

    fn materialize_upstream_proxy_auth_with_runtime_secret(
        &self,
        auth: SavedUpstreamProxyAuth,
        existing_policy: Option<&SavedUpstreamProxyPolicy>,
    ) -> Result<(SavedUpstreamProxyAuth, Option<SecretString>)> {
        match auth {
            SavedUpstreamProxyAuth::None => Ok((SavedUpstreamProxyAuth::None, None)),
            SavedUpstreamProxyAuth::Password {
                username,
                keychain_id,
                plaintext_password,
            } => {
                let username = non_empty(username.trim(), "Upstream proxy username")?.to_string();
                if let Some(password) = plaintext_password {
                    let keychain_id = existing_upstream_proxy_password_keychain_id(existing_policy)
                        .or(keychain_id)
                        .unwrap_or_else(new_upstream_proxy_password_keychain_id);
                    let keychain_id = self.write_profile_secret(
                        keychain_id,
                        &password,
                        new_upstream_proxy_password_keychain_id,
                    )?;
                    Ok((
                        SavedUpstreamProxyAuth::Password {
                            username,
                            keychain_id: Some(keychain_id),
                            plaintext_password: None,
                        },
                        Some(password),
                    ))
                } else {
                    Ok((
                        SavedUpstreamProxyAuth::Password {
                            username,
                            keychain_id,
                            plaintext_password: None,
                        },
                        None,
                    ))
                }
            }
        }
    }

    fn materialize_proxy_command_with_runtime_secret(
        &self,
        command: Option<SavedProxyCommand>,
        existing_command: Option<&SavedProxyCommand>,
    ) -> Result<(Option<SavedProxyCommand>, Option<SecretString>)> {
        let Some(command) = command else {
            return Ok((None, None));
        };
        if let Some(plaintext_command) = command.plaintext_command {
            let keychain_id = existing_proxy_command_keychain_id(existing_command)
                .or(command.keychain_id)
                .unwrap_or_else(new_proxy_command_keychain_id);
            let keychain_id = self.write_profile_secret(
                keychain_id,
                &plaintext_command,
                new_proxy_command_keychain_id,
            )?;
            return Ok((
                Some(SavedProxyCommand {
                    keychain_id: Some(keychain_id),
                    plaintext_command: None,
                }),
                Some(plaintext_command),
            ));
        }

        let keychain_id = command
            .keychain_id
            .or_else(|| existing_proxy_command_keychain_id(existing_command))
            .ok_or_else(|| anyhow::anyhow!("ProxyCommand value is required"))?;
        Ok((
            Some(SavedProxyCommand {
                keychain_id: Some(keychain_id),
                plaintext_command: None,
            }),
            None,
        ))
    }

    fn materialize_standalone_sftp_endpoint_with_runtime_secrets(
        &self,
        endpoint: StandaloneSftpEndpoint,
        existing_endpoint: Option<&StandaloneSftpEndpoint>,
    ) -> Result<(
        StandaloneSftpEndpoint,
        SavedStandaloneSftpEndpointRuntimeSecrets,
    )> {
        let (auth, auth_secret) = self.materialize_auth_with_runtime_secret(
            endpoint.auth,
            existing_endpoint.map(|existing| &existing.auth),
        )?;
        let (proxy_chain, proxy_chain_secrets) =
            self.materialize_proxy_chain_with_runtime_secrets(endpoint.proxy_chain)?;
        let (upstream_proxy, upstream_proxy_secret) = self
            .materialize_upstream_proxy_policy_with_runtime_secret(
                endpoint.upstream_proxy,
                existing_endpoint.map(|existing| &existing.upstream_proxy),
            )?;
        let (proxy_command, proxy_command_secret) = self
            .materialize_proxy_command_with_runtime_secret(
                endpoint.proxy_command,
                existing_endpoint.and_then(|existing| existing.proxy_command.as_ref()),
            )?;
        let endpoint = StandaloneSftpEndpoint {
            host: endpoint.host.trim().to_string(),
            port: endpoint.port,
            username: endpoint.username.trim().to_string(),
            auth,
            connect_timeout_seconds: endpoint.connect_timeout_seconds,
            proxy_chain,
            upstream_proxy,
            proxy_command,
            identity_agent: normalize_optional_text(endpoint.identity_agent),
            legacy_ssh_compatibility: endpoint.legacy_ssh_compatibility,
            ssh_algorithms: endpoint.ssh_algorithms,
            initial_remote_path: normalize_optional_text(endpoint.initial_remote_path),
        };
        endpoint.validate()?;
        Ok((
            endpoint,
            SavedStandaloneSftpEndpointRuntimeSecrets {
                auth: auth_secret,
                proxy_chain: proxy_chain_secrets,
                upstream_proxy: upstream_proxy_secret,
                proxy_command: proxy_command_secret,
            },
        ))
    }

    fn stage_imported_connection(
        &mut self,
        mut connection: SavedConnection,
    ) -> Result<StagedImportedConnection> {
        let group = normalize_optional_group_name(connection.group.as_deref())?;
        let now = Utc::now();
        if connection.id.trim().is_empty() {
            connection.id = Uuid::new_v4().to_string();
        }
        let id = connection.id.clone();
        let existing = self.get(&id).cloned();
        let old_keychain_ids = existing
            .as_ref()
            .map(collect_connection_keychain_ids)
            .unwrap_or_default();
        let old_privilege_keychain_ids = existing
            .as_ref()
            .map(collect_privilege_keychain_ids)
            .unwrap_or_default();
        let existing_auth = existing.as_ref().map(|conn| conn.auth.clone());

        connection.version = CONFIG_VERSION;
        connection.name = non_empty(connection.name.trim(), "Connection name")?.to_string();
        connection.group = group.clone();
        connection.host = non_empty(connection.host.trim(), "Host")?.to_string();
        connection.port = connection.port.max(1);
        connection.username = non_empty(connection.username.trim(), "Username")?.to_string();
        connection.options.ssh_algorithms.validate()?;
        for hop in &connection.proxy_chain {
            non_empty(hop.host.trim(), "Proxy host")?;
            non_empty(hop.username.trim(), "Proxy username")?;
            hop.ssh_algorithms.validate()?;
        }

        let auth = self.materialize_auth(connection.auth, existing_auth.as_ref())?;
        let mut touched_keychain_ids = collect_keychain_ids_for_auth(&auth);
        let mut proxy_chain = Vec::with_capacity(connection.proxy_chain.len());
        for hop in connection.proxy_chain {
            let hop_auth = self.materialize_auth(hop.auth, None)?;
            touched_keychain_ids.extend(collect_keychain_ids_for_auth(&hop_auth));
            proxy_chain.push(SavedProxyHop {
                saved_connection_id: hop.saved_connection_id,
                totp_credential_id: hop.totp_credential_id,
                host: non_empty(hop.host.trim(), "Proxy host")?.to_string(),
                port: hop.port.max(1),
                username: non_empty(hop.username.trim(), "Proxy username")?.to_string(),
                auth: hop_auth,
                agent_forwarding: hop.agent_forwarding,
                identity_agent: hop.identity_agent,
                agent_forwarding_socket: hop.agent_forwarding_socket,
                legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
                ssh_algorithms: hop.ssh_algorithms,
            });
        }

        let upstream_proxy = self.materialize_upstream_proxy_policy(
            connection.upstream_proxy,
            existing.as_ref().map(|conn| &conn.upstream_proxy),
        )?;
        touched_keychain_ids.extend(collect_keychain_ids_for_upstream_proxy(&upstream_proxy));
        let proxy_command = self
            .materialize_proxy_command_with_runtime_secret(
                connection.proxy_command,
                existing
                    .as_ref()
                    .and_then(|connection| connection.proxy_command.as_ref()),
            )?
            .0;
        touched_keychain_ids.extend(
            proxy_command
                .as_ref()
                .and_then(|command| command.keychain_id.clone()),
        );
        connection.auth = auth;
        connection.proxy_chain = proxy_chain;
        connection.upstream_proxy = upstream_proxy;
        connection.proxy_command = proxy_command;
        if let Some(existing) = existing.as_ref() {
            connection.created_at = existing.created_at;
            connection.last_used_at = existing.last_used_at;
            if connection.privilege_credentials.is_empty() {
                // Transaction imports mirror Tauri's merge semantics: ordinary
                // connection imports leave locally configured privilege helpers
                // attached unless an encrypted import explicitly carries them.
                connection.privilege_credentials = existing.privilege_credentials.clone();
            }
        } else if connection.created_at.timestamp() <= 0 {
            connection.created_at = now;
        }
        for credential in &mut connection.privilege_credentials {
            if credential.plaintext_secret.is_none() && credential.keychain_id.is_none() {
                let credential_connection_id =
                    privilege_credential_connection_id(&credential.connection_id, &connection.id);
                let existing_credential = existing.as_ref().and_then(|existing_connection| {
                    existing_connection
                        .privilege_credentials
                        .iter()
                        .find(|candidate| {
                            candidate.id == credential.id
                                && candidate.prompt_type == credential.prompt_type
                                && candidate.response_mode == credential.response_mode
                                && privilege_credential_connection_id(
                                    &candidate.connection_id,
                                    &existing_connection.id,
                                ) == credential_connection_id
                        })
                });
                if let Some(existing_credential) = existing_credential {
                    // Metadata-only imports do not carry secrets. Reuse a local
                    // reference only when the credential identity and prompt scope
                    // still match; otherwise the old entry must be retired.
                    credential.keychain_id = existing_credential.keychain_id.clone();
                }
            }
        }
        let (privilege_credentials, touched_privilege_keychain_ids) = self
            .materialize_privilege_credentials(&connection.id, connection.privilege_credentials)?;
        connection.privilege_credentials = privilege_credentials;
        let next_privilege_keychain_ids = connection
            .privilege_credentials
            .iter()
            .filter_map(|credential| credential.keychain_id.clone())
            .collect::<HashSet<_>>();
        let stale_old_privilege_keychain_ids = old_privilege_keychain_ids
            .into_iter()
            .filter(|keychain_id| !next_privilege_keychain_ids.contains(keychain_id))
            .collect::<Vec<_>>();
        connection.updated_at = Some(now);

        let next_keychain_ids = collect_keychain_ids_for_parts(
            &connection.auth,
            &connection.proxy_chain,
            &connection.upstream_proxy,
            connection.proxy_command.as_ref(),
        );
        let stale_old_keychain_ids = old_keychain_ids
            .into_iter()
            .filter(|keychain_id| !next_keychain_ids.contains(keychain_id))
            .collect::<Vec<_>>();

        if let Some(index) = self
            .data
            .connections
            .iter()
            .position(|candidate| candidate.id == id)
        {
            self.data.connections[index] = connection;
        } else {
            self.data.connections.push(connection);
        }
        if let Some(group) = group {
            self.ensure_group(group)?;
        }

        Ok(StagedImportedConnection {
            id,
            touched_keychain_ids,
            touched_privilege_keychain_ids,
            stale_old_keychain_ids,
            stale_old_privilege_keychain_ids,
        })
    }

    fn snapshot_keychain_entries(
        &self,
        data: &ConnectionStoreData,
    ) -> Result<HashMap<String, Option<SecretString>>> {
        data.connections
            .iter()
            .flat_map(collect_connection_keychain_ids)
            .chain(
                data.mosh_profiles
                    .iter()
                    .flat_map(|profile| collect_keychain_ids_for_auth(&profile.auth)),
            )
            .chain(data.et_profiles.iter().flat_map(collect_et_keychain_ids))
            .chain(
                data.standalone_sftp_profiles
                    .iter()
                    .flat_map(collect_standalone_sftp_keychain_ids),
            )
            .map(|keychain_id| {
                let value = self.keychain.get_optional(&keychain_id)?;
                Ok((keychain_id, value))
            })
            .collect()
    }

    fn snapshot_privilege_keychain_entries(
        &self,
        keychain_ids: &HashSet<String>,
    ) -> Result<HashMap<String, Option<SecretString>>> {
        if keychain_ids.is_empty() {
            return Ok(HashMap::new());
        }
        // Import rollback needs a snapshot of every protected credential.
        // Authenticate once for the transaction instead of prompting once
        // per keychain item on macOS.
        let keychain_access = self.privilege_keychain.authenticate_batch_access()?;
        keychain_ids
            .iter()
            .map(|keychain_id| {
                let value = keychain_access.get_optional(&keychain_id)?;
                Ok((keychain_id.clone(), value))
            })
            .collect()
    }

    fn snapshot_managed_keychain_entries(
        &self,
        data: &ConnectionStoreData,
    ) -> Result<HashMap<String, Option<SecretString>>> {
        data.managed_ssh_keys
            .iter()
            .map(|key| {
                let value = self.get_managed_ssh_key_secret(&key.secret_id)?;
                Ok((key.secret_id.clone(), Some(value)))
            })
            .collect()
    }

    fn rollback_keychain_entries(
        &self,
        touched_keychain_ids: &HashSet<String>,
        original_keychain: &HashMap<String, Option<SecretString>>,
    ) -> Result<()> {
        let mut errors = Vec::new();
        for keychain_id in touched_keychain_ids {
            let result = match original_keychain.get(keychain_id) {
                Some(Some(secret)) => self.keychain.store(keychain_id, secret),
                Some(None) | None => self.keychain.delete(keychain_id),
            };
            if let Err(error) = result {
                errors.push(error.to_string());
            }
        }
        rollback_keychain_result(errors)
    }

    fn rollback_privilege_keychain_entries(
        &self,
        touched_keychain_ids: &HashSet<String>,
        original_keychain: &HashMap<String, Option<SecretString>>,
    ) -> Result<()> {
        let mut errors = Vec::new();
        for keychain_id in touched_keychain_ids {
            let result = match original_keychain.get(keychain_id) {
                Some(Some(secret)) => self.privilege_keychain.store(keychain_id, secret),
                Some(None) | None => self.privilege_keychain.delete(keychain_id),
            };
            if let Err(error) = result {
                errors.push(error.to_string());
            }
        }
        rollback_keychain_result(errors)
    }

    fn rollback_managed_keychain_entries(
        &self,
        touched_secret_ids: &HashSet<String>,
        original_keychain: &HashMap<String, Option<SecretString>>,
    ) -> Result<()> {
        let mut errors = Vec::new();
        for secret_id in touched_secret_ids {
            let result = match original_keychain.get(secret_id) {
                Some(Some(secret)) => self
                    .store_managed_ssh_key_secret(secret_id, secret)
                    .map(|_| ()),
                Some(None) | None => self.delete_managed_ssh_key_secret(secret_id),
            };
            if let Err(error) = result {
                errors.push(error.to_string());
            }
        }
        rollback_keychain_result(errors)
    }

    fn materialize_privilege_credentials(
        &self,
        connection_id: &str,
        credentials: Vec<SavedPrivilegeCredential>,
    ) -> Result<(Vec<SavedPrivilegeCredential>, Vec<String>)> {
        let mut touched_keychain_ids = Vec::new();
        let mut materialized = Vec::with_capacity(credentials.len());
        for mut credential in credentials {
            if credential.connection_id.trim().is_empty() {
                credential.connection_id = connection_id.to_string();
            }
            if let Some(secret) = credential.plaintext_secret.take() {
                let keychain_id = privilege_keychain_id(&credential.connection_id, &credential.id);
                self.privilege_keychain.store(&keychain_id, &secret)?;
                credential.keychain_id = Some(keychain_id.clone());
                touched_keychain_ids.push(keychain_id);
            }
            materialized.push(credential);
        }
        Ok((materialized, touched_keychain_ids))
    }

    fn clone_auth_secret(&self, auth: &SavedAuth) -> Result<SavedAuth> {
        if auth.uses_empty_password() {
            return Ok(auth.clone());
        }
        match auth {
            SavedAuth::Password {
                keychain_id: Some(keychain_id),
                ..
            } => {
                let password = self.keychain.get(keychain_id)?;
                let next_keychain_id = new_password_keychain_id();
                self.keychain.store(&next_keychain_id, &password)?;
                Ok(SavedAuth::Password {
                    empty_password: false,

                    keychain_id: Some(next_keychain_id),
                    plaintext_password: None,
                })
            }
            SavedAuth::Password {
                keychain_id: None, ..
            } => Ok(SavedAuth::Password {
                keychain_id: None,
                plaintext_password: None,

                empty_password: false,
            }),
            SavedAuth::Key {
                key_path,
                has_passphrase,
                passphrase_keychain_id: Some(passphrase_keychain_id),
                ..
            } => {
                let passphrase = self.keychain.get(passphrase_keychain_id)?;
                let next_keychain_id = new_key_passphrase_keychain_id();
                self.keychain.store(&next_keychain_id, &passphrase)?;
                Ok(SavedAuth::Key {
                    key_path: key_path.clone(),
                    has_passphrase: *has_passphrase,
                    passphrase_keychain_id: Some(next_keychain_id),
                    plaintext_passphrase: None,
                })
            }
            SavedAuth::Certificate {
                key_path,
                cert_path,
                has_passphrase,
                passphrase_keychain_id: Some(passphrase_keychain_id),
                ..
            } => {
                let passphrase = self.keychain.get(passphrase_keychain_id)?;
                let next_keychain_id = new_key_passphrase_keychain_id();
                self.keychain.store(&next_keychain_id, &passphrase)?;
                Ok(SavedAuth::Certificate {
                    key_path: key_path.clone(),
                    cert_path: cert_path.clone(),
                    has_passphrase: *has_passphrase,
                    passphrase_keychain_id: Some(next_keychain_id),
                    plaintext_passphrase: None,
                })
            }
            auth => Ok(auth.clone()),
        }
    }

    fn migrate_legacy_credentials(&mut self) -> Result<bool> {
        let mut migrated = false;
        for conn in &mut self.data.connections {
            migrated |= migrate_legacy_auth_credentials(&mut conn.auth, &self.keychain)?;
            for hop in &mut conn.proxy_chain {
                migrated |= migrate_legacy_auth_credentials(&mut hop.auth, &self.keychain)?;
            }
        }
        for profile in &mut self.data.mosh_profiles {
            migrated |= migrate_legacy_auth_credentials(&mut profile.auth, &self.keychain)?;
        }
        for profile in &mut self.data.et_profiles {
            migrated |= migrate_legacy_auth_credentials(&mut profile.auth, &self.keychain)?;
            for hop in &mut profile.proxy_chain {
                migrated |= migrate_legacy_auth_credentials(&mut hop.auth, &self.keychain)?;
            }
            if let Some(jump) = &mut profile.jumphost {
                migrated |= migrate_legacy_auth_credentials(&mut jump.auth, &self.keychain)?;
            }
        }
        for profile in &mut self.data.standalone_sftp_profiles {
            migrated |= migrate_legacy_auth_credentials(&mut profile.auth, &self.keychain)?;
            for hop in &mut profile.proxy_chain {
                migrated |= migrate_legacy_auth_credentials(&mut hop.auth, &self.keychain)?;
            }
            if let Some(endpoint) = &mut profile.secondary_endpoint {
                migrated |= migrate_legacy_auth_credentials(&mut endpoint.auth, &self.keychain)?;
                for hop in &mut endpoint.proxy_chain {
                    migrated |= migrate_legacy_auth_credentials(&mut hop.auth, &self.keychain)?;
                }
            }
        }
        Ok(migrated)
    }

    fn normalize(&mut self) {
        self.revision.invalidate_catalog();
        self.data.connection_tombstones =
            active_connection_tombstones(&self.data.connection_tombstones);
        self.data.ftp_tombstones = active_connection_tombstones(&self.data.ftp_tombstones);
        self.data.local_terminal_tombstones =
            active_connection_tombstones(&self.data.local_terminal_tombstones);
        if !self.data.recent.is_empty() {
            let data = &mut *self.data;
            let ids = data
                .connections
                .iter()
                .map(|conn| conn.id.as_str())
                .collect::<HashSet<_>>();
            data.recent.retain(|id| ids.contains(id.as_str()));
            data.recent.dedup();
        }
        self.data
            .groups
            .sort_by_cached_key(|left| left.to_lowercase());
        self.data.groups.dedup();
        let mut known = self
            .data
            .groups
            .iter()
            .map(String::as_str)
            .collect::<HashSet<_>>();
        let implicit = self
            .data
            .serial_profiles
            .iter()
            .filter_map(|profile| profile.group.as_deref())
            .chain(
                self.data
                    .container_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .sqlite_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .ftp_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .telnet_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .remote_desktop_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .mosh_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .et_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .standalone_sftp_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .ble_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .local_terminal_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            )
            .chain(
                self.data
                    .plugin_profiles
                    .iter()
                    .filter_map(|profile| profile.group.as_deref()),
            );
        let missing = self
            .data
            .connections
            .iter()
            .filter_map(|conn| conn.group.as_deref())
            .chain(implicit)
            .filter(|group| known.insert(group))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.data.groups.extend(missing);
        for conn in &mut self.data.connections {
            if conn.options.post_connect_command.is_none() {
                conn.options.post_connect_command = conn.post_connect_command.take();
            } else {
                conn.post_connect_command = None;
            }
        }
        self.data
            .connections
            .sort_by_cached_key(|connection| connection.name.to_lowercase());
        self.data
            .local_terminal_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .serial_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .telnet_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .remote_desktop_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .mosh_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .et_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .standalone_sftp_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .ble_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
        self.data
            .ftp_profiles
            .sort_by_cached_key(|profile| profile.name.to_lowercase());
    }

    fn add_connection(&mut self, connection: SavedConnection) {
        self.data
            .connections
            .retain(|candidate| candidate.id != connection.id);
        self.data
            .connection_tombstones
            .retain(|tombstone| tombstone.id != connection.id);
        self.data.connections.push(connection);
    }

    fn remove_connection_without_tombstone(&mut self, id: &str) -> Option<SavedConnection> {
        let position = self
            .data
            .connections
            .iter()
            .position(|connection| connection.id == id)?;
        self.data.recent.retain(|recent_id| recent_id != id);
        Some(self.data.connections.remove(position))
    }

    fn remove_connection_with_tombstone_at(
        &mut self,
        id: &str,
        deleted_at: DateTime<Utc>,
    ) -> Option<SavedConnection> {
        let removed = self.remove_connection_without_tombstone(id)?;
        self.data.ssh_identity_generations.remove(&removed.id);
        self.upsert_connection_tombstone(removed.id.clone(), deleted_at);
        Some(removed)
    }

    fn upsert_connection_tombstone(&mut self, id: String, deleted_at: DateTime<Utc>) -> bool {
        self.data.connection_tombstones =
            active_connection_tombstones(&self.data.connection_tombstones);
        if let Some(existing) = self
            .data
            .connection_tombstones
            .iter_mut()
            .find(|tombstone| tombstone.id == id)
        {
            if existing.deleted_at >= deleted_at {
                return false;
            }
            existing.deleted_at = deleted_at;
            return true;
        }
        self.data
            .connection_tombstones
            .push(DeletedConnectionTombstone { id, deleted_at });
        true
    }
}

#[cfg(test)]
mod persistence_safety_tests {
    use super::*;

    fn persistence_test_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "oxideterm-persistence-{name}-{}.json",
            Uuid::new_v4()
        ))
    }

    #[test]
    fn rejected_store_documents_are_preserved_byte_for_byte() {
        let future = serde_json::to_vec(
            &serde_json::json!({"version": CONFIG_VERSION + 1, "connections":[],"groups":[]}),
        )
        .unwrap();
        for bytes in [b"{ not valid json".to_vec(), future] {
            let path = std::env::temp_dir()
                .join(format!("oxideterm-rejected-{}.json", uuid::Uuid::new_v4()));
            fs::write(&path, &bytes).unwrap();
            let result = ConnectionStore::load(&path);
            let preserved = fs::read(&path).unwrap();
            fs::remove_file(&path).unwrap();
            assert!(result.is_err());
            assert_eq!(preserved, bytes);
        }
    }

    #[test]
    fn failed_atomic_connections_replace_preserves_previous_file() {
        let path = persistence_test_path("atomic");
        let mut store = ConnectionStore::load(&path).unwrap();
        store.save().unwrap();
        let previous = fs::read(&path).unwrap();
        store.data.groups.push("production".to_string());
        inject_atomic_replace_failure();

        assert!(store.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), previous);
        let _ = fs::remove_file(path);
    }
}
