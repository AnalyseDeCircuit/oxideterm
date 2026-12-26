#[derive(Serialize, Deserialize)]
enum SavedConnectionsStoreFileCheckpoint {
    Missing,
    Present(Vec<u8>),
}

fn audit_configuration_snapshot<T>(
    kind: &'static str,
    build: impl FnOnce() -> Result<T>,
    count: impl FnOnce(&T) -> usize,
) -> Result<T> {
    let mut audit = oxideterm_audit::AuditOperation::in_context(
        oxideterm_audit::AuditContext::current_request().as_ref(),
        oxideterm_audit::AuditCategory::Configuration,
        "configuration_snapshot_create",
        Some(kind),
    );
    let result = build();
    if let Ok(snapshot) = &result {
        audit.summary(&format!("{kind}:records={}", count(snapshot)));
    }
    audit.result(&result);
    result
}

/// Opaque rollback state for the complete connection store.
///
/// The checkpoint owns every `ConnectionStoreData` field and the exact
/// persisted bytes, but its debug representation never exposes either value.
/// It deliberately does not read or copy keychain secrets, so operations that
/// create new keychain entries must separately track those entries for cleanup.
#[must_use = "connection store checkpoints should be restored or deliberately discarded"]
#[derive(Serialize, Deserialize)]
pub struct ConnectionStoreCheckpoint {
    store_path: PathBuf,
    original_data: StoreSnapshot,
    original_storage_format: ConnectionStoreStorageFormat,
    original_file: SavedConnectionsStoreFileCheckpoint,
}

impl fmt::Debug for ConnectionStoreCheckpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConnectionStoreCheckpoint")
            .field("store_path", &self.store_path)
            .field(
                "contents",
                &"[redacted complete connection store checkpoint]",
            )
            .finish()
    }
}

/// Opaque rollback state for a prepared saved-connections sync operation.
///
/// Dropping this handle does not perform I/O and therefore does not roll back
/// prepared data. It also never deletes stale keychain entries. Callers must
/// explicitly restore the handle or commit it into a retryable cleanup handle.
#[must_use = "prepared sync changes must be committed or rolled back"]
pub struct PreparedSavedConnectionsSync {
    checkpoint: ConnectionStoreCheckpoint,
    outcome: ApplySavedConnectionsSyncOutcome,
    pending_keychain_ids: Vec<String>,
    pending_privilege_keychain_ids: Vec<String>,
}

impl PreparedSavedConnectionsSync {
    pub fn outcome(&self) -> &ApplySavedConnectionsSyncOutcome {
        &self.outcome
    }
}

impl fmt::Debug for PreparedSavedConnectionsSync {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PreparedSavedConnectionsSync")
            .field("store_path", &self.checkpoint.store_path)
            .field("outcome", &self.outcome)
            .field("pending_keychain_entries", &self.pending_keychain_ids.len())
            .field(
                "pending_privilege_keychain_entries",
                &self.pending_privilege_keychain_ids.len(),
            )
            .field("checkpoint", &"[redacted connection store checkpoint]")
            .finish()
    }
}

/// Retryable cleanup handle created only after prepared data is committed.
///
/// Failed keychain deletions remain pending so callers can retry without
/// rolling back already committed connection data.
#[must_use = "committed sync cleanup should be finalized"]
#[derive(Serialize, Deserialize)]
pub struct SavedConnectionsSyncCleanup {
    store_path: PathBuf,
    outcome: ApplySavedConnectionsSyncOutcome,
    pending_keychain_ids: Vec<String>,
    pending_privilege_keychain_ids: Vec<String>,
}

impl SavedConnectionsSyncCleanup {
    pub fn outcome(&self) -> &ApplySavedConnectionsSyncOutcome {
        &self.outcome
    }

    pub fn pending_keychain_entries(&self) -> usize {
        self.pending_keychain_ids.len() + self.pending_privilege_keychain_ids.len()
    }
}

impl fmt::Debug for SavedConnectionsSyncCleanup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedConnectionsSyncCleanup")
            .field("store_path", &self.store_path)
            .field("outcome", &self.outcome)
            .field("pending_keychain_entries", &self.pending_keychain_ids.len())
            .field(
                "pending_privilege_keychain_entries",
                &self.pending_privilege_keychain_ids.len(),
            )
            .finish()
    }
}

impl ConnectionStore {
    pub fn create_checkpoint(&self) -> Result<ConnectionStoreCheckpoint> {
        Ok(ConnectionStoreCheckpoint {
            store_path: self.path.clone(),
            original_data: self.data.clone(),
            original_storage_format: self.storage_format,
            original_file: self.capture_connection_store_file()?,
        })
    }

    pub fn restore_checkpoint(&mut self, checkpoint: &ConnectionStoreCheckpoint) -> Result<()> {
        self.ensure_saved_connections_sync_store(&checkpoint.store_path)?;
        let generation = self.revision.gate.lock();
        if generation.get() != self.revision.observed() {
            bail!("Cannot roll back over a newer connection store transaction");
        }

        // Restore disk first. If the write fails, the current in-memory model
        // remains aligned with the current file and restoration can retry.
        let restored_bytes = match &checkpoint.original_file {
            SavedConnectionsStoreFileCheckpoint::Missing => {
                if self.path.exists() {
                    durable_remove(&self.path).with_context(|| {
                        format!("failed to remove current store {}", self.path.display())
                    })?;
                }
                None
            }
            SavedConnectionsStoreFileCheckpoint::Present(bytes) => {
                atomic_write_file(&self.path, bytes).with_context(|| {
                    format!("failed to restore connection store {}", self.path.display())
                })?;
                Some(bytes.as_slice())
            }
        };

        // This clone restores connections, groups, all profile types,
        // tombstones, recent entries, managed-key metadata, and local privilege
        // metadata as one in-memory state transition.
        self.data = checkpoint.original_data.clone();
        self.storage_format = checkpoint.original_storage_format;
        generation.observe_file(restored_bytes);
        self.revision.observe(generation.get());
        Ok(())
    }

    pub fn export_saved_connections_snapshot(&self) -> Result<SavedConnectionsSyncSnapshot> {
        audit_configuration_snapshot(
            "saved_connections",
            || build_saved_connections_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_serial_profiles_snapshot(&self) -> Result<SerialProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "serial_profiles",
            || build_serial_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_container_profiles_snapshot(&self) -> Result<ContainerProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "container_profiles",
            || build_container_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_ble_profiles_snapshot(&self) -> Result<BleProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "ble_profiles",
            || build_ble_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_telnet_profiles_snapshot(&self) -> Result<TelnetProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "telnet_profiles",
            || build_telnet_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_mosh_profiles_snapshot(&self) -> Result<MoshProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "mosh_profiles",
            || build_mosh_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_et_profiles_snapshot(&self) -> Result<EtProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "et_profiles",
            || build_et_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_standalone_sftp_profiles_snapshot(
        &self,
    ) -> Result<StandaloneSftpProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "sftp_profiles",
            || build_standalone_sftp_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn export_remote_desktop_profiles_snapshot(
        &self,
    ) -> Result<RemoteDesktopProfilesSyncSnapshot> {
        audit_configuration_snapshot(
            "remote_desktop_profiles",
            || build_remote_desktop_profiles_sync_snapshot(&self.data),
            |snapshot| snapshot.records.len(),
        )
    }

    pub fn local_sync_metadata(&self) -> Result<LocalSyncMetadata> {
        let snapshot = build_saved_connections_sync_snapshot(&self.data)?;
        let saved_connections_updated_at = snapshot
            .records
            .iter()
            .map(|record| record.updated_at.clone())
            .chain(
                snapshot
                    .local_terminal_profiles
                    .iter()
                    .map(|p| p.updated_at.to_rfc3339()),
            )
            .chain(
                snapshot
                    .local_terminal_tombstones
                    .iter()
                    .map(|p| p.deleted_at.to_rfc3339()),
            )
            .chain(
                snapshot
                    .plugin_profiles
                    .iter()
                    .map(|p| p.updated_at.to_rfc3339()),
            )
            .chain(
                snapshot
                    .plugin_tombstones
                    .iter()
                    .map(|p| p.deleted_at.to_rfc3339()),
            )
            .chain(
                snapshot
                    .totp_credentials
                    .iter()
                    .map(|p| p.updated_at.to_rfc3339()),
            )
            .max()
            .unwrap_or_else(|| snapshot.exported_at.clone());

        Ok(LocalSyncMetadata {
            saved_connections_revision: snapshot.revision,
            saved_connections_updated_at,
        })
    }

    pub fn apply_saved_connections_snapshot(
        &mut self,
        snapshot: SavedConnectionsSyncSnapshot,
        strategy: SavedConnectionsConflictStrategy,
    ) -> Result<ApplySavedConnectionsSyncOutcome> {
        let mut audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Configuration,
            "configuration_snapshot_apply",
            None,
            Some("saved_connections"),
        );
        let audit_result = (|| {
            let prepared = self.prepare_saved_connections_snapshot(snapshot, strategy)?;
            let mut cleanup = self.commit_prepared_saved_connections_snapshot(prepared)?;
            let outcome = cleanup.outcome().clone();

            // Preserve the legacy one-shot API's best-effort cleanup semantics.
            // Transaction coordinators should use the explicit prepare/rollback/
            // commit/finalize API so failed cleanup remains available for retry.
            let _ = self.finalize_saved_connections_sync_cleanup(&mut cleanup);
            Ok(outcome)
        })();
        let outcome = match &audit_result {
            Ok(outcome) => {
                audit.summary(&format!(
                    "saved_connections:applied={},deleted={}",
                    outcome.result.applied,
                    outcome.deleted_connection_ids.len(),
                ));
                if outcome.result.applied == 0 && outcome.deleted_connection_ids.is_empty() {
                    oxideterm_audit::AuditOutcome::Unchanged
                } else {
                    oxideterm_audit::AuditOutcome::Succeeded
                }
            }
            Err(_) => oxideterm_audit::AuditOutcome::Failed,
        };
        audit.finish(
            outcome,
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        audit_result
    }

    pub fn prepare_saved_connections_snapshot(
        &mut self,
        snapshot: SavedConnectionsSyncSnapshot,
        strategy: SavedConnectionsConflictStrategy,
    ) -> Result<PreparedSavedConnectionsSync> {
        self.prepare_saved_connections_snapshot_with_credentials(snapshot, strategy, &[])
    }

    fn validate_ssh_login_replacements(
        &self,
        incoming: &[SshLoginCredential],
        credentials: &[crate::oxide_file::EncryptedPortableSecret],
    ) -> Result<()> {
        for next in incoming.iter().filter(|item| item.expects_secret) {
            if self.ssh_login_credential(&next.id).is_some_and(|old| {
                old.revision != next.revision
                    && !collect_keychain_ids_for_auth(&old.auth).is_empty()
            }) {
                // A split metadata/secret download must not retire a still-usable local revision.
                let target = serde_json::to_string(&CredentialTarget {
                    owner: CredentialOwner::SshLogin(next.id.clone()),
                    slot: CredentialSlot::Primary,
                    identity: next.revision.clone(),
                })?;
                anyhow::ensure!(
                    credentials.iter().any(|s| s.kind == PROFILE_CREDENTIAL_KIND
                        && s.id == target
                        && !s.secret.is_empty()),
                    "sync_ssh_login_material_pending"
                );
            }
        }
        Ok(())
    }

    pub fn prepare_saved_connections_snapshot_with_credentials(
        &mut self,
        snapshot: SavedConnectionsSyncSnapshot,
        strategy: SavedConnectionsConflictStrategy,
        credentials: &[crate::oxide_file::EncryptedPortableSecret],
    ) -> Result<PreparedSavedConnectionsSync> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        if strategy == SavedConnectionsConflictStrategy::Replace {
            self.validate_ssh_login_replacements(&snapshot.ssh_login_credentials, credentials)?;
        }
        let checkpoint = self.create_checkpoint()?;
        let mut result = ApplySavedConnectionsSyncSnapshotResult::default();
        let mut deleted_connection_ids = Vec::new();
        let mut keychain_ids_to_delete = Vec::new();
        let mut privilege_keychain_ids_to_delete = Vec::new();

        let apply_result = (|| {
            let existing_by_id: HashMap<String, SavedConnection> = self
                .data
                .connections
                .iter()
                .cloned()
                .map(|connection| (connection.id.clone(), connection))
                .collect();
            let tombstones_by_id: HashMap<String, DeletedConnectionTombstone> =
                active_connection_tombstones(&self.data.connection_tombstones)
                    .into_iter()
                    .map(|tombstone| (tombstone.id.clone(), tombstone))
                    .collect();

            for record in snapshot.records {
                let record_updated_at = parse_connection_sync_timestamp(
                    &record.updated_at,
                    "saved connection sync updated_at",
                )?;

                if record.deleted {
                    if existing_by_id.get(&record.id).is_some_and(|existing| {
                        connection_sync_updated_at(existing) > record_updated_at
                    }) {
                        result.skipped += 1;
                        result.conflicts += 1;
                        continue;
                    }

                    if let Some(removed) =
                        self.remove_connection_with_tombstone_at(&record.id, record_updated_at)
                    {
                        deleted_connection_ids.push(removed.id.clone());
                        keychain_ids_to_delete.extend(collect_connection_keychain_ids(&removed));
                        privilege_keychain_ids_to_delete
                            .extend(collect_privilege_keychain_ids(&removed));
                        result.applied += 1;
                    } else if self.upsert_connection_tombstone(record.id.clone(), record_updated_at)
                    {
                        result.applied += 1;
                    } else {
                        result.skipped += 1;
                    }
                    continue;
                }

                let Some(payload) = record.payload else {
                    result.skipped += 1;
                    result.conflicts += 1;
                    continue;
                };

                if tombstones_by_id
                    .get(&record.id)
                    .is_some_and(|tombstone| tombstone.deleted_at >= record_updated_at)
                {
                    result.skipped += 1;
                    result.conflicts += 1;
                    continue;
                }

                let existing_by_id = self.get(&record.id).cloned();
                let existing_by_name = if existing_by_id.is_none() {
                    self.data
                        .connections
                        .iter()
                        .find(|candidate| {
                            candidate.name == payload.name && candidate.id != record.id
                        })
                        .cloned()
                } else {
                    None
                };

                if existing_by_id.is_none()
                    && existing_by_name.is_some()
                    && strategy == SavedConnectionsConflictStrategy::Skip
                {
                    result.skipped += 1;
                    result.conflicts += 1;
                    continue;
                }

                if let Some(existing_same_name) = existing_by_name.as_ref() {
                    if let Some(removed) =
                        self.remove_connection_without_tombstone(&existing_same_name.id)
                    {
                        self.data.ssh_identity_generations.remove(&removed.id);
                        deleted_connection_ids.push(removed.id);
                    }
                }

                let baseline = existing_by_id.as_ref().or(existing_by_name.as_ref());
                let next_connection = build_saved_connection_from_sync_payload(
                    &payload,
                    record.options.as_ref(),
                    record_updated_at,
                    baseline,
                    baseline.is_some() && strategy.preserves_local_auth(),
                )?;

                if let Some(existing) = baseline {
                    let existing_keychain_ids: HashSet<String> =
                        collect_connection_keychain_ids(existing)
                            .into_iter()
                            .collect();
                    let next_keychain_ids: HashSet<String> =
                        collect_connection_keychain_ids(&next_connection)
                            .into_iter()
                            .collect();
                    keychain_ids_to_delete.extend(
                        existing_keychain_ids
                            .difference(&next_keychain_ids)
                            .cloned(),
                    );
                }

                if let Some(group) = next_connection.group.clone() {
                    self.ensure_group(group)?;
                }
                self.add_connection(next_connection);
                result.applied += 1;
            }
            self.apply_local_terminal_profiles(
                snapshot.local_terminal_profiles,
                snapshot.local_terminal_tombstones,
                strategy,
                &mut result,
            )?;
            let old_plugin_refs = self
                .data
                .plugin_profiles
                .iter()
                .flat_map(|p| p.credential_refs.values().flatten().cloned())
                .collect::<HashSet<_>>();
            self.apply_plugin_profiles(
                snapshot.plugin_profiles,
                snapshot.plugin_tombstones,
                strategy,
                &mut result,
            )?;
            let next_plugin_refs = self
                .data
                .plugin_profiles
                .iter()
                .flat_map(|p| p.credential_refs.values().flatten().cloned())
                .collect::<HashSet<_>>();
            keychain_ids_to_delete.extend(old_plugin_refs.difference(&next_plugin_refs).cloned());
            for item in snapshot.ssh_login_credentials {
                let existing = self
                    .data
                    .ssh_login_credentials
                    .iter()
                    .position(|p| p.id == item.id);
                if existing
                    .is_some_and(|i| self.data.ssh_login_credentials[i].revision != item.revision)
                    && strategy != SavedConnectionsConflictStrategy::Replace
                {
                    anyhow::bail!("Conflicting SSH login credential revisions");
                }
                let item =
                    item.accept_portable(existing.map(|i| &self.data.ssh_login_credentials[i]))?;
                if let Some(i) = existing {
                    if self.data.ssh_login_credentials[i] == item {
                        continue;
                    }
                    keychain_ids_to_delete.extend(collect_keychain_ids_for_auth(
                        &self.data.ssh_login_credentials[i].auth,
                    ));
                    self.data.ssh_login_credentials[i] = item;
                } else {
                    self.data.ssh_login_credentials.push(item);
                }
                result.applied += 1;
            }
            result.applied += self.merge_totp_credentials(
                snapshot.totp_credentials,
                strategy == SavedConnectionsConflictStrategy::Replace,
            )?;
            self.normalize();
            if result.applied > 0 {
                self.save()?;
            }
            Ok::<(), anyhow::Error>(())
        })();

        if let Err(error) = apply_result {
            self.restore_checkpoint(&checkpoint)
                .context("failed to restore saved connections after sync preparation failed")?;
            return Err(error.context("failed to prepare saved connections sync"));
        }

        keychain_ids_to_delete.sort();
        keychain_ids_to_delete.dedup();
        privilege_keychain_ids_to_delete.sort();
        privilege_keychain_ids_to_delete.dedup();

        Ok(PreparedSavedConnectionsSync {
            checkpoint,
            outcome: ApplySavedConnectionsSyncOutcome {
                result,
                deleted_connection_ids,
            },
            pending_keychain_ids: keychain_ids_to_delete,
            pending_privilege_keychain_ids: privilege_keychain_ids_to_delete,
        })
    }

    pub fn rollback_prepared_saved_connections_snapshot(
        &mut self,
        prepared: &PreparedSavedConnectionsSync,
    ) -> Result<()> {
        self.restore_checkpoint(&prepared.checkpoint)
    }

    pub fn commit_prepared_saved_connections_snapshot(
        &self,
        prepared: PreparedSavedConnectionsSync,
    ) -> Result<SavedConnectionsSyncCleanup> {
        self.ensure_saved_connections_sync_store(&prepared.checkpoint.store_path)?;
        // Cleanup is safe only after the selected material has actually been restored.
        for old in &prepared.checkpoint.original_data.ssh_login_credentials {
            if !collect_keychain_ids_for_auth(&old.auth).is_empty()
                && let Some(next) = self.ssh_login_credential(&old.id)
                && next.revision != old.revision
                && next.expects_secret
            {
                anyhow::ensure!(
                    !collect_keychain_ids_for_auth(&next.auth).is_empty(),
                    "sync_ssh_login_material_pending"
                );
            }
        }
        Ok(SavedConnectionsSyncCleanup {
            store_path: prepared.checkpoint.store_path,
            outcome: prepared.outcome,
            pending_keychain_ids: prepared.pending_keychain_ids,
            pending_privilege_keychain_ids: prepared.pending_privilege_keychain_ids,
        })
    }

    pub fn finalize_saved_connections_sync_cleanup(
        &mut self,
        cleanup: &mut SavedConnectionsSyncCleanup,
    ) -> Result<()> {
        self.ensure_saved_connections_sync_store(&cleanup.store_path)?;
        let mut pending_keychain_ids = std::mem::take(&mut cleanup.pending_keychain_ids);
        pending_keychain_ids.append(&mut self.data.pending_keychain_cleanup);
        pending_keychain_ids.sort();
        pending_keychain_ids.dedup();
        let mut failed_keychain_ids = Vec::new();

        let active = self.credential_reference_ids();
        for keychain_id in pending_keychain_ids {
            if !active.contains(&keychain_id) && self.keychain.delete(&keychain_id).is_err() {
                failed_keychain_ids.push(keychain_id);
            }
        }

        let mut pending_privilege_keychain_ids =
            std::mem::take(&mut cleanup.pending_privilege_keychain_ids);
        pending_privilege_keychain_ids.append(&mut self.data.pending_privilege_keychain_cleanup);
        pending_privilege_keychain_ids.sort();
        pending_privilege_keychain_ids.dedup();
        let active_privilege_ids = collect_active_privilege_keychain_ids(&self.data);
        let mut failed_privilege_keychain_ids = Vec::new();
        for keychain_id in pending_privilege_keychain_ids {
            if !active_privilege_ids.contains(&keychain_id)
                && self.privilege_keychain.delete(&keychain_id).is_err()
            {
                failed_privilege_keychain_ids.push(keychain_id);
            }
        }

        self.data.pending_keychain_cleanup = failed_keychain_ids.clone();
        self.data.pending_privilege_keychain_cleanup = failed_privilege_keychain_ids.clone();
        cleanup.pending_keychain_ids = failed_keychain_ids;
        cleanup.pending_privilege_keychain_ids = failed_privilege_keychain_ids;
        self.save()
            .context("failed to persist connection keychain cleanup state")?;
        if cleanup.pending_keychain_ids.is_empty()
            && cleanup.pending_privilege_keychain_ids.is_empty()
        {
            Ok(())
        } else {
            bail!(
                "failed to delete {} stale connection keychain entries",
                cleanup.pending_keychain_entries()
            )
        }
    }

    fn capture_connection_store_file(&self) -> Result<SavedConnectionsStoreFileCheckpoint> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(SavedConnectionsStoreFileCheckpoint::Present(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(SavedConnectionsStoreFileCheckpoint::Missing)
            }
            Err(error) => {
                Err(error).with_context(|| format!("failed to checkpoint {}", self.path.display()))
            }
        }
    }

    fn ensure_saved_connections_sync_store(&self, expected_path: &Path) -> Result<()> {
        if self.path == expected_path {
            Ok(())
        } else {
            bail!("saved connections sync handle belongs to a different store")
        }
    }

    pub fn apply_serial_profiles_snapshot(
        &mut self,
        snapshot: SerialProfilesSyncSnapshot,
    ) -> Result<usize> {
        // Validate the complete batch before mutating store data so a bad late
        // record cannot leave earlier profiles applied in memory.
        for profile in &snapshot.records {
            profile.validate()?;
        }
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in snapshot.tombstones {
            if let Some(local) = self
                .data
                .serial_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.serial_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.serial_profiles.len();
        let data = &mut *self.data;
        data.serial_profiles.retain(|profile| {
            !data
                .serial_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
        });
        changed |= self.data.serial_profiles.len() != record_count;
        for mut profile in snapshot.records {
            profile.pre_connect_command = None;
            // A deletion that postdates the incoming record suppresses it; a
            // record re-created after the deletion keeps its newer timestamp
            // and must survive.
            if self
                .data
                .serial_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
            {
                continue;
            }
            if let Some(existing) = self
                .data
                .serial_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile.updated_at >= existing.updated_at {
                    profile.pre_connect_command = existing.pre_connect_command.take();
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.serial_profiles.push(profile);
                applied += 1;
            }
        }
        changed |= applied > 0;
        if changed {
            self.normalize();
            self.save()?;
        }
        Ok(applied)
    }

    pub fn apply_container_profiles_snapshot(
        &mut self,
        snapshot: ContainerProfilesSyncSnapshot,
    ) -> Result<usize> {
        // Validate the complete batch before mutating store data so a bad late
        // record cannot leave earlier profiles applied in memory.
        for profile in &snapshot.records {
            profile.validate()?;
        }
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in snapshot.tombstones {
            if let Some(local) = self
                .data
                .container_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.container_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.container_profiles.len();
        let data = &mut *self.data;
        data.container_profiles.retain(|profile| {
            !data
                .container_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
        });
        changed |= self.data.container_profiles.len() != record_count;
        for profile in snapshot.records {
            // A deletion that postdates the incoming record suppresses it; a
            // record re-created after the deletion keeps its newer timestamp
            // and must survive.
            if self
                .data
                .container_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
            {
                continue;
            }
            if let Some(existing) = self
                .data
                .container_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile.updated_at >= existing.updated_at {
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.container_profiles.push(profile);
                applied += 1;
            }
        }
        changed |= applied > 0;
        if changed {
            self.normalize();
            self.save()?;
        }
        Ok(applied)
    }

    pub fn apply_ble_profiles_snapshot(
        &mut self,
        snapshot: BleProfilesSyncSnapshot,
    ) -> Result<usize> {
        // Validate the complete batch before mutating store data so a bad late
        // record cannot leave earlier profiles applied in memory.
        for profile in &snapshot.records {
            profile.validate()?;
        }
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in snapshot.tombstones {
            if let Some(local) = self
                .data
                .ble_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.ble_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.ble_profiles.len();
        let data = &mut *self.data;
        data.ble_profiles.retain(|profile| {
            !data
                .ble_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
        });
        changed |= self.data.ble_profiles.len() != record_count;
        for mut profile in snapshot.records {
            profile.pre_connect_command = None;
            if self
                .data
                .ble_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
            {
                continue;
            }
            if let Some(existing) = self
                .data
                .ble_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile.updated_at >= existing.updated_at {
                    profile.pre_connect_command = existing.pre_connect_command.take();
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.ble_profiles.push(profile);
                applied += 1;
            }
        }
        changed |= applied > 0;
        if changed {
            self.normalize();
            self.save()?;
        }
        Ok(applied)
    }

    pub fn apply_telnet_profiles_snapshot(
        &mut self,
        snapshot: TelnetProfilesSyncSnapshot,
    ) -> Result<usize> {
        // Validate the complete batch before changing the shared connection store.
        for profile in &snapshot.records {
            profile.validate()?;
        }
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in snapshot.tombstones {
            if let Some(local) = self
                .data
                .telnet_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.telnet_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.telnet_profiles.len();
        let data = &mut *self.data;
        data.telnet_profiles.retain(|profile| {
            !data
                .telnet_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
        });
        changed |= self.data.telnet_profiles.len() != record_count;
        for mut profile in snapshot.records {
            profile.pre_connect_command = None;
            if self
                .data
                .telnet_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
            {
                continue;
            }
            profile.upstream_proxy = portable_upstream_proxy(&profile.upstream_proxy);
            if let Some(existing) = self
                .data
                .telnet_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile.updated_at >= existing.updated_at {
                    preserve_standalone_sftp_upstream_proxy_secret(
                        &mut profile.upstream_proxy,
                        &existing.upstream_proxy,
                    );
                    profile.pre_connect_command = existing.pre_connect_command.take();
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.telnet_profiles.push(profile);
                applied += 1;
            }
        }
        changed |= applied > 0;
        if changed {
            self.normalize();
            self.save()?;
        }
        Ok(applied)
    }

    pub fn apply_remote_desktop_profiles_snapshot(
        &mut self,
        snapshot: RemoteDesktopProfilesSyncSnapshot,
    ) -> Result<usize> {
        // Validate the complete asset batch before changing the shared store file.
        for profile in &snapshot.records {
            profile.validate()?;
        }
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in snapshot.tombstones {
            if let Some(local) = self
                .data
                .remote_desktop_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.remote_desktop_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.remote_desktop_profiles.len();
        let data = &mut *self.data;
        data.remote_desktop_profiles.retain(|profile| {
            !data
                .remote_desktop_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
        });
        changed |= self.data.remote_desktop_profiles.len() != record_count;
        let mut replaced_credentials = Vec::new();
        for mut profile in snapshot.records {
            profile.pre_connect_command = None;
            if self
                .data
                .remote_desktop_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
            {
                continue;
            }
            // Protected-store references are device-local and cannot be imported as credentials.
            profile.credential_ref = None;
            profile.upstream_proxy = portable_upstream_proxy(&profile.upstream_proxy);
            if let Some(existing) = self
                .data
                .remote_desktop_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile.updated_at >= existing.updated_at {
                    // Updating portable metadata must not disconnect a valid local credential.
                    if profile.empty_password {
                        replaced_credentials.extend(existing.credential_ref.take());
                    } else {
                        profile.credential_ref = existing.credential_ref.clone();
                    }
                    preserve_standalone_sftp_upstream_proxy_secret(
                        &mut profile.upstream_proxy,
                        &existing.upstream_proxy,
                    );
                    profile.pre_connect_command = existing.pre_connect_command.take();
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.remote_desktop_profiles.push(profile);
                applied += 1;
            }
        }
        changed |= applied > 0;
        if changed {
            self.normalize();
            self.save()?;
        }
        if !replaced_credentials.is_empty() {
            let retained = self.credential_reference_ids();
            for reference in replaced_credentials {
                if !retained.contains(&reference) {
                    self.delete_or_queue_connection_keychain_entry(reference)?;
                }
            }
        }
        Ok(applied)
    }

    pub(crate) fn accepts_mosh_profile_update(
        &self,
        profile: &MoshProfile,
        pending: &[DeletedConnectionTombstone],
    ) -> bool {
        !profile_deleted_by(
            &profile.id,
            profile.updated_at,
            self.data.mosh_tombstones.iter().chain(pending),
        ) && self.get_mosh_profile(&profile.id).is_none_or(|existing| {
            profile_update_is_current(profile.updated_at, existing.updated_at)
        })
    }

    pub fn apply_mosh_profiles_snapshot(
        &mut self,
        snapshot: MoshProfilesSyncSnapshot,
    ) -> Result<usize> {
        let (applied, changed) = self.stage_mosh_profiles(snapshot)?;
        if changed {
            self.normalize();
            self.save()?;
        }
        Ok(applied)
    }

    pub(crate) fn stage_mosh_profiles(
        &mut self,
        snapshot: MoshProfilesSyncSnapshot,
    ) -> Result<(usize, bool)> {
        check_profile_login_bindings(
            snapshot.records.iter().flat_map(|p| p.ssh_auths()),
            self.ssh_login_credentials(),
        )?;

        // Mosh snapshots carry portable metadata only; local keychain references stay local.
        for profile in &snapshot.records {
            profile.validate()?;
        }
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in snapshot.tombstones {
            if let Some(local) = self
                .data
                .mosh_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.mosh_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.mosh_profiles.len();
        let data = &mut *self.data;
        data.mosh_profiles.retain(|profile| {
            !profile_deleted_by(&profile.id, profile.updated_at, data.mosh_tombstones.iter())
        });
        changed |= self.data.mosh_profiles.len() != record_count;
        for mut profile in snapshot.records {
            make_mosh_profile_portable(&mut profile);
            if profile_deleted_by(
                &profile.id,
                profile.updated_at,
                self.data.mosh_tombstones.iter(),
            ) {
                continue;
            }
            if let Some(existing) = self
                .data
                .mosh_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile_update_is_current(profile.updated_at, existing.updated_at) {
                    preserve_local_auth_secret(&mut profile.auth, &existing.auth);
                    preserve_proxy_chain_local_secrets(
                        &mut profile.proxy_chain,
                        &existing.proxy_chain,
                    );
                    profile.pre_connect_command = existing.pre_connect_command.take();
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.mosh_profiles.push(profile);
                applied += 1;
            }
        }
        Ok((applied, changed || applied > 0))
    }

    pub fn apply_et_profiles_snapshot(
        &mut self,
        snapshot: EtProfilesSyncSnapshot,
    ) -> Result<usize> {
        // ET snapshots carry portable metadata only; local keychain references stay local.
        for profile in &snapshot.records {
            profile.validate()?;
        }
        let old_references = self
            .data
            .et_profiles
            .iter()
            .flat_map(collect_et_keychain_ids)
            .collect::<HashSet<_>>();
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in snapshot.tombstones {
            if let Some(local) = self
                .data
                .et_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.et_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.et_profiles.len();
        let data = &mut *self.data;
        data.et_profiles.retain(|profile| {
            !data
                .et_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
        });
        changed |= self.data.et_profiles.len() != record_count;
        for mut profile in snapshot.records {
            make_et_profile_portable(&mut profile);
            if self
                .data
                .et_tombstones
                .iter()
                .any(|t| t.id == profile.id && t.deleted_at >= profile.updated_at)
            {
                continue;
            }
            if let Some(existing) = self
                .data
                .et_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile.updated_at >= existing.updated_at {
                    preserve_et_profile_local_details(&mut profile, existing);
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.et_profiles.push(profile);
                applied += 1;
            }
        }
        changed |= applied > 0;
        if changed {
            self.normalize();
            self.save()?;
            let retained = self.credential_reference_ids();
            for reference in old_references.difference(&retained) {
                self.delete_or_queue_connection_keychain_entry(reference.clone())?;
            }
        }
        Ok(applied)
    }

    pub(crate) fn accepts_sftp_profile_update(
        &self,
        profile: &StandaloneSftpProfile,
        pending: &[DeletedConnectionTombstone],
    ) -> bool {
        !profile_deleted_by(
            &profile.id,
            profile.updated_at,
            self.data.standalone_sftp_tombstones.iter().chain(pending),
        ) && self
            .get_standalone_sftp_profile(&profile.id)
            .is_none_or(|existing| {
                profile_update_is_current(profile.updated_at, existing.updated_at)
            })
    }

    pub fn apply_standalone_sftp_profiles_snapshot(
        &mut self,
        snapshot: StandaloneSftpProfilesSyncSnapshot,
    ) -> Result<usize> {
        if let Some(ftp) = &snapshot.ftp {
            for profile in &ftp.records {
                profile.validate()?;
            }
        }
        let (mut applied, changed) =
            self.stage_standalone_sftp_profiles(snapshot.records, snapshot.tombstones)?;
        if let Some(ftp) = snapshot.ftp {
            applied += self.apply_ftp_profiles_snapshot(ftp)?;
        }
        if changed || applied > 0 {
            self.normalize();
            self.save()?;
        }
        Ok(applied)
    }

    pub(crate) fn stage_standalone_sftp_profiles(
        &mut self,
        records: Vec<StandaloneSftpProfile>,
        tombstones: Vec<DeletedConnectionTombstone>,
    ) -> Result<(usize, bool)> {
        check_profile_login_bindings(
            records.iter().flat_map(|p| p.ssh_auths()),
            self.ssh_login_credentials(),
        )?;
        // Treat every incoming snapshot as portable metadata, even when it came from a .oxide file.
        let mut applied = 0usize;
        let mut changed = false;
        for tombstone in tombstones {
            if let Some(local) = self
                .data
                .standalone_sftp_tombstones
                .iter_mut()
                .find(|t| t.id == tombstone.id)
            {
                if tombstone.deleted_at > local.deleted_at {
                    local.deleted_at = tombstone.deleted_at;
                    changed = true;
                }
            } else {
                self.data.standalone_sftp_tombstones.push(tombstone);
                changed = true;
            }
        }
        let record_count = self.data.standalone_sftp_profiles.len();
        let data = &mut *self.data;
        data.standalone_sftp_profiles.retain(|profile| {
            !profile_deleted_by(
                &profile.id,
                profile.updated_at,
                data.standalone_sftp_tombstones.iter(),
            )
        });
        changed |= self.data.standalone_sftp_profiles.len() != record_count;
        for mut profile in records {
            profile.pre_connect_command = None;
            if profile_deleted_by(
                &profile.id,
                profile.updated_at,
                self.data.standalone_sftp_tombstones.iter(),
            ) {
                continue;
            }
            make_standalone_sftp_profile_portable(&mut profile);
            profile.validate()?;
            if let Some(existing) = self
                .data
                .standalone_sftp_profiles
                .iter_mut()
                .find(|existing| existing.id == profile.id)
            {
                if profile_update_is_current(profile.updated_at, existing.updated_at) {
                    preserve_standalone_sftp_local_secrets(&mut profile, existing);
                    profile.pre_connect_command = existing.pre_connect_command.take();
                    *existing = profile;
                    applied += 1;
                }
            } else {
                self.data.standalone_sftp_profiles.push(profile);
                applied += 1;
            }
        }
        Ok((applied, changed || applied > 0))
    }
}

fn profile_deleted_by<'a>(
    id: &str,
    updated_at: DateTime<Utc>,
    mut deletions: impl Iterator<Item = &'a DeletedConnectionTombstone>,
) -> bool {
    deletions.any(|t| t.id == id && t.deleted_at >= updated_at)
}

fn profile_update_is_current(incoming: DateTime<Utc>, local: DateTime<Utc>) -> bool {
    incoming >= local
}

fn build_saved_connection_from_sync_payload(
    payload: &ConnectionInfo,
    synced_options: Option<&ConnectionOptions>,
    record_updated_at: DateTime<Utc>,
    existing: Option<&SavedConnection>,
    preserve_auth: bool,
) -> Result<SavedConnection> {
    let mut auth = saved_auth_from_connection_info(payload);
    if preserve_auth && let Some(existing) = existing {
        preserve_local_auth_secret(&mut auth, &existing.auth);
    }
    let proxy_chain = build_synced_proxy_chain(&payload.proxy_chain, existing, preserve_auth);
    for hop in &proxy_chain {
        hop.ssh_algorithms.validate()?;
    }
    let mut options = synced_options
        .cloned()
        .unwrap_or_else(|| ConnectionOptions {
            // Older snapshots exposed only these option fields through
            // ConnectionInfo, so retain that wire-compatible fallback.
            agent_forwarding: payload.agent_forwarding,
            legacy_ssh_compatibility: payload.legacy_ssh_compatibility,
            ssh_algorithms: payload.ssh_algorithms.clone(),
            ssh_tools: existing
                .map(|profile| profile.options.ssh_tools)
                .unwrap_or_default(),
            host_tool_overrides: existing
                .map(|profile| profile.options.host_tool_overrides.clone())
                .unwrap_or_default(),
            post_connect_command: payload.post_connect_command.clone(),
            default_project_directory: payload.default_project_directory.clone(),
            ..Default::default()
        });
    options.default_project_directory = normalize_optional_text(options.default_project_directory);
    // A remote snapshot can update metadata, never authorize a local process.
    options.login_actions = existing
        .filter(|c| {
            c.id == payload.id
                && c.host == payload.host
                && c.port == payload.port
                && c.username == payload.username
        })
        .and_then(|c| c.options.login_actions.clone());
    options.pre_connect_command = existing
        .filter(|connection| connection.id == payload.id)
        .and_then(|connection| connection.options.pre_connect_command.clone());
    options.ssh_algorithms.validate()?;

    Ok(SavedConnection {
        id: payload.id.clone(),
        version: CONFIG_VERSION,
        name: non_empty(payload.name.trim(), "Connection name")?.to_string(),
        group: normalize_optional_group_name(payload.group.as_deref())?,
        notes: payload.notes.clone(),
        host: non_empty(payload.host.trim(), "Host")?.to_string(),
        port: payload.port.max(1),
        username: non_empty(payload.username.trim(), "Username")?.to_string(),
        auth,
        proxy_chain,
        upstream_proxy: build_synced_upstream_proxy(
            &payload.upstream_proxy,
            existing,
            preserve_auth,
        ),
        // ProxyCommand text is device-local protected data and never enters cloud snapshots.
        proxy_command: existing.and_then(|connection| connection.proxy_command.clone()),
        options,
        created_at: parse_connection_sync_timestamp(&payload.created_at, "connection created_at")?,
        last_used_at: payload
            .last_used_at
            .as_deref()
            .map(|value| parse_connection_sync_timestamp(value, "connection last_used_at"))
            .transpose()?,
        updated_at: Some(record_updated_at),
        color: payload.color.clone(),
        icon_background_color: payload.icon_background_color.clone(),
        icon: payload.icon.clone(),
        tags: payload.tags.clone(),
        post_connect_command: None,
        privilege_credentials: existing
            .map(|connection| connection.privilege_credentials.clone())
            .unwrap_or_default(),
    })
}

fn build_saved_connections_sync_snapshot(
    data: &ConnectionStoreData,
) -> Result<SavedConnectionsSyncSnapshot> {
    let mut records: Vec<SavedConnectionSyncRecord> = data
        .connections
        .iter()
        .map(build_saved_connection_sync_record)
        .collect::<Result<_, _>>()?;
    records.extend(
        active_connection_tombstones(&data.connection_tombstones)
            .iter()
            .map(build_saved_connection_tombstone_record)
            .collect::<Result<Vec<_>>>()?,
    );
    records.sort_by(|left, right| left.id.cmp(&right.id));

    let mut local_terminal_profiles = data.local_terminal_profiles.clone();
    local_terminal_profiles.sort_by(|a, b| a.id.cmp(&b.id));
    for profile in &mut local_terminal_profiles {
        profile.last_used_at = None;
        profile.pre_connect_command = None;
    }
    let mut local_terminal_tombstones =
        active_connection_tombstones(&data.local_terminal_tombstones);
    local_terminal_tombstones.sort_by(|a, b| a.id.cmp(&b.id));
    let mut ssh_login_credentials = data
        .ssh_login_credentials
        .iter()
        .map(SshLoginCredential::portable)
        .collect::<Vec<_>>();
    ssh_login_credentials.sort_by(|a, b| a.id.cmp(&b.id));
    let mut totp_credentials = data
        .totp_credentials
        .iter()
        .map(crate::totp::TotpCredential::portable)
        .collect::<Vec<_>>();
    totp_credentials.sort_by(|a, b| a.id.cmp(&b.id));
    let mut plugin_profiles = data
        .plugin_profiles
        .iter()
        .map(PluginConnectionProfile::portable)
        .collect::<Vec<_>>();
    plugin_profiles.sort_by(|a, b| a.id.cmp(&b.id));
    let mut plugin_tombstones = active_connection_tombstones(&data.plugin_tombstones);
    plugin_tombstones.sort_by(|a, b| a.id.cmp(&b.id));
    let revision = sha256_hex(&(
        &records,
        &local_terminal_profiles,
        &local_terminal_tombstones,
        &totp_credentials,
        &ssh_login_credentials,
        &plugin_profiles,
        &plugin_tombstones,
    ))?;
    Ok(SavedConnectionsSyncSnapshot {
        plugin_profiles,
        plugin_tombstones,
        totp_credentials,
        ssh_login_credentials,
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        local_terminal_profiles,
        local_terminal_tombstones,
    })
}

fn build_serial_profiles_sync_snapshot(
    data: &ConnectionStoreData,
) -> Result<SerialProfilesSyncSnapshot> {
    let mut records = data.serial_profiles.clone();
    for profile in &mut records {
        profile.pre_connect_command = None;
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.serial_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;

    Ok(SerialProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
    })
}

fn build_container_profiles_sync_snapshot(
    data: &ConnectionStoreData,
) -> Result<ContainerProfilesSyncSnapshot> {
    // Container profiles carry no local-only secrets, so records export as-is.
    let mut records = data.container_profiles.clone();
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.container_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;

    Ok(ContainerProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
    })
}

fn build_ble_profiles_sync_snapshot(data: &ConnectionStoreData) -> Result<BleProfilesSyncSnapshot> {
    let mut records = data.ble_profiles.clone();
    for profile in &mut records {
        profile.pre_connect_command = None;
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.ble_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;

    Ok(BleProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
    })
}

fn build_telnet_profiles_sync_snapshot(
    data: &ConnectionStoreData,
) -> Result<TelnetProfilesSyncSnapshot> {
    let mut records = data.telnet_profiles.clone();
    for profile in &mut records {
        profile.pre_connect_command = None;
        profile.upstream_proxy = portable_upstream_proxy(&profile.upstream_proxy);
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.telnet_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;

    Ok(TelnetProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
    })
}

pub(crate) fn make_mosh_profile_portable(profile: &mut MoshProfile) {
    profile.default_project_directory =
        normalize_optional_text(profile.default_project_directory.take());
    profile.pre_connect_command = None;
    for auth in profile.ssh_auths_mut() {
        *auth = portable_mosh_auth(auth);
    }
}

fn check_profile_login_bindings<'a>(
    auths: impl Iterator<Item = &'a SavedAuth>,
    current: &[SshLoginCredential],
) -> Result<()> {
    for id in auths.filter_map(SavedAuth::shared_credential_id) {
        anyhow::ensure!(
            current.iter().any(|p| p.id == id),
            "Shared SSH login credential is missing"
        );
    }
    Ok(())
}

fn build_mosh_profiles_sync_snapshot(
    data: &ConnectionStoreData,
) -> Result<MoshProfilesSyncSnapshot> {
    let mut records = data.mosh_profiles.clone();
    for profile in &mut records {
        make_mosh_profile_portable(profile);
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.mosh_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;
    Ok(MoshProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
    })
}

fn build_et_profiles_sync_snapshot(data: &ConnectionStoreData) -> Result<EtProfilesSyncSnapshot> {
    let mut records = data.et_profiles.clone();
    for profile in &mut records {
        make_et_profile_portable(profile);
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.et_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;
    Ok(EtProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
    })
}

pub(crate) fn make_et_profile_portable(profile: &mut SavedEtProfile) {
    profile.default_project_directory =
        normalize_optional_text(profile.default_project_directory.take());
    profile.pre_connect_command = None;
    profile.post_connect_command = None;
    profile.auth = portable_mosh_auth(&profile.auth);
    for hop in &mut profile.proxy_chain {
        hop.auth = portable_mosh_auth(&hop.auth);
    }
    if let Some(jump) = &mut profile.jumphost {
        jump.auth = portable_mosh_auth(&jump.auth);
    }
}

fn preserve_et_profile_local_details(profile: &mut SavedEtProfile, old: &SavedEtProfile) {
    if profile.host == old.host
        && profile.ssh_port == old.ssh_port
        && profile.username == old.username
    {
        preserve_local_auth_secret(&mut profile.auth, &old.auth);
    }
    preserve_proxy_chain_local_secrets(&mut profile.proxy_chain, &old.proxy_chain);
    if let (Some(jump), Some(old_jump)) = (&mut profile.jumphost, &old.jumphost) {
        if et_jumphost_identity_matches(jump, old_jump) {
            preserve_local_auth_secret(&mut jump.auth, &old_jump.auth);
        }
    }
    // Imported profiles must not schedule commands on someone else's machine or shell.
    profile
        .pre_connect_command
        .clone_from(&old.pre_connect_command);
    profile
        .post_connect_command
        .clone_from(&old.post_connect_command);
}

fn build_standalone_sftp_profiles_sync_snapshot(
    data: &ConnectionStoreData,
) -> Result<StandaloneSftpProfilesSyncSnapshot> {
    let mut records = data.standalone_sftp_profiles.clone();
    for profile in &mut records {
        profile.pre_connect_command = None;
        make_standalone_sftp_profile_portable(profile);
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.standalone_sftp_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;
    let ftp = if data.ftp_profiles.is_empty() && data.ftp_tombstones.is_empty() {
        None
    } else {
        Some(build_ftp_profiles_sync_snapshot(data)?)
    };
    let revision = if let Some(ftp) = &ftp {
        sha256_hex(&(revision, &ftp.revision))?
    } else {
        revision
    };
    Ok(StandaloneSftpProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
        ftp,
    })
}

pub(crate) fn make_standalone_sftp_profile_portable(profile: &mut StandaloneSftpProfile) {
    if profile.transfer_mode == StandaloneSftpTransferMode::LocalRemote {
        profile.secondary_endpoint = None;
    }
    profile.auth = portable_mosh_auth(&profile.auth);
    for hop in &mut profile.proxy_chain {
        hop.auth = portable_mosh_auth(&hop.auth);
    }
    profile.upstream_proxy = portable_upstream_proxy(&profile.upstream_proxy);
    if profile.proxy_command.is_some() {
        profile.proxy_command = Some(SavedProxyCommand {
            keychain_id: None,
            plaintext_command: None,
        });
    }
    if let Some(endpoint) = &mut profile.secondary_endpoint {
        make_standalone_sftp_endpoint_portable(endpoint);
    }
}

fn make_standalone_sftp_endpoint_portable(endpoint: &mut StandaloneSftpEndpoint) {
    endpoint.auth = portable_mosh_auth(&endpoint.auth);
    for hop in &mut endpoint.proxy_chain {
        hop.auth = portable_mosh_auth(&hop.auth);
    }
    endpoint.upstream_proxy = portable_upstream_proxy(&endpoint.upstream_proxy);
    if endpoint.proxy_command.is_some() {
        endpoint.proxy_command = Some(SavedProxyCommand {
            keychain_id: None,
            plaintext_command: None,
        });
    }
}

impl SshLoginCredential {
    pub fn portable(&self) -> Self {
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            revision: self.revision.clone(),
            expects_secret: self.expects_protected_material(),
            auth: portable_mosh_auth(&self.auth),
            identity_agent: self.identity_agent.clone(),
        }
    }

    fn accept_portable(mut self, local: Option<&Self>) -> Result<Self> {
        self.validate()?;
        self.auth = portable_mosh_auth(&self.auth);
        if let Some(old) = local.filter(|p| p.revision == self.revision) {
            anyhow::ensure!(
                portable_mosh_auth(&old.auth) == self.auth
                    && old.identity_agent == self.identity_agent,
                "Conflicting SSH login credential revision"
            );
            preserve_local_auth_secret(&mut self.auth, &old.auth);
        }
        Ok(self)
    }
}

fn portable_mosh_auth(auth: &SavedAuth) -> SavedAuth {
    match auth {
        SavedAuth::Shared { .. } => auth.clone(),
        SavedAuth::Password { .. } => SavedAuth::Password {
            empty_password: auth.uses_empty_password(),

            keychain_id: None,
            plaintext_password: None,
        },
        SavedAuth::Key { key_path, .. } => SavedAuth::Key {
            key_path: key_path.clone(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        SavedAuth::ManagedKey { key_id, .. } => SavedAuth::ManagedKey {
            key_id: key_id.clone(),
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        SavedAuth::Certificate {
            key_path,
            cert_path,
            ..
        } => SavedAuth::Certificate {
            key_path: key_path.clone(),
            cert_path: cert_path.clone(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        SavedAuth::KeyboardInteractive => SavedAuth::KeyboardInteractive,
        SavedAuth::Agent => SavedAuth::Agent,
        SavedAuth::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
        } => SavedAuth::with_kerberos_preferred(
            portable_mosh_auth(fallback),
            server_identity.clone(),
            *delegate_credentials,
        ),
    }
}

fn conventional_auth_target_matches(left: &SavedAuth, right: &SavedAuth) -> bool {
    let left = left.conventional_fallback();
    let right = right.conventional_fallback();
    match (left, right) {
        (SavedAuth::Password { .. }, SavedAuth::Password { .. })
        | (SavedAuth::KeyboardInteractive, SavedAuth::KeyboardInteractive)
        | (SavedAuth::Agent, SavedAuth::Agent) => true,
        (
            SavedAuth::Key { key_path: left, .. },
            SavedAuth::Key {
                key_path: right, ..
            },
        ) => left == right,
        (
            SavedAuth::ManagedKey { key_id: left, .. },
            SavedAuth::ManagedKey { key_id: right, .. },
        ) => left == right,
        (
            SavedAuth::Certificate {
                key_path: left_key,
                cert_path: left_cert,
                ..
            },
            SavedAuth::Certificate {
                key_path: right_key,
                cert_path: right_cert,
                ..
            },
        ) => left_key == right_key && left_cert == right_cert,
        _ => false,
    }
}

fn conventional_fallback_mut(auth: &mut SavedAuth) -> &mut SavedAuth {
    match auth {
        SavedAuth::KerberosPreferred { fallback, .. } => conventional_fallback_mut(fallback),
        auth => auth,
    }
}

fn preserve_local_auth_secret(incoming: &mut SavedAuth, existing: &SavedAuth) {
    if !conventional_auth_target_matches(incoming, existing) {
        return;
    }
    let incoming = conventional_fallback_mut(incoming);
    let existing = existing.conventional_fallback();
    // Only device-local protected references and zeroizing legacy owners cross this boundary.
    match (incoming, existing) {
        (
            SavedAuth::Password {
                empty_password: false,

                keychain_id: incoming_keychain_id,
                plaintext_password: incoming_plaintext,
            },
            SavedAuth::Password {
                empty_password: false,

                keychain_id: existing_keychain_id,
                plaintext_password: existing_plaintext,
            },
        ) => {
            *incoming_keychain_id = existing_keychain_id.clone();
            *incoming_plaintext = existing_plaintext.clone();
        }
        (
            SavedAuth::Key {
                has_passphrase: incoming_has_passphrase,
                passphrase_keychain_id: incoming_keychain_id,
                plaintext_passphrase: incoming_plaintext,
                ..
            },
            SavedAuth::Key {
                has_passphrase: existing_has_passphrase,
                passphrase_keychain_id: existing_keychain_id,
                plaintext_passphrase: existing_plaintext,
                ..
            },
        )
        | (
            SavedAuth::Certificate {
                has_passphrase: incoming_has_passphrase,
                passphrase_keychain_id: incoming_keychain_id,
                plaintext_passphrase: incoming_plaintext,
                ..
            },
            SavedAuth::Certificate {
                has_passphrase: existing_has_passphrase,
                passphrase_keychain_id: existing_keychain_id,
                plaintext_passphrase: existing_plaintext,
                ..
            },
        ) => {
            *incoming_has_passphrase = *existing_has_passphrase;
            *incoming_keychain_id = existing_keychain_id.clone();
            *incoming_plaintext = existing_plaintext.clone();
        }
        (
            SavedAuth::ManagedKey {
                passphrase_keychain_id: incoming_keychain_id,
                plaintext_passphrase: incoming_plaintext,
                ..
            },
            SavedAuth::ManagedKey {
                passphrase_keychain_id: existing_keychain_id,
                plaintext_passphrase: existing_plaintext,
                ..
            },
        ) => {
            *incoming_keychain_id = existing_keychain_id.clone();
            *incoming_plaintext = existing_plaintext.clone();
        }
        _ => {}
    }
}

fn preserve_proxy_chain_local_secrets(
    incoming_proxy_chain: &mut [SavedProxyHop],
    existing_proxy_chain: &[SavedProxyHop],
) {
    for hop in incoming_proxy_chain {
        if let Some(existing_hop) = existing_proxy_chain.iter().find(|candidate| {
            candidate.host == hop.host
                && candidate.port == hop.port
                && candidate.username == hop.username
                && conventional_auth_target_matches(&candidate.auth, &hop.auth)
        }) {
            preserve_local_auth_secret(&mut hop.auth, &existing_hop.auth);
        }
    }
}

fn preserve_standalone_sftp_local_secrets(
    incoming: &mut StandaloneSftpProfile,
    existing: &StandaloneSftpProfile,
) {
    preserve_standalone_sftp_endpoint_local_secrets(
        &mut incoming.auth,
        &mut incoming.proxy_chain,
        &mut incoming.upstream_proxy,
        &mut incoming.proxy_command,
        &existing.auth,
        &existing.proxy_chain,
        &existing.upstream_proxy,
        existing.proxy_command.as_ref(),
    );
    if let (Some(incoming_endpoint), Some(existing_endpoint)) = (
        &mut incoming.secondary_endpoint,
        &existing.secondary_endpoint,
    ) {
        preserve_standalone_sftp_endpoint_local_secrets(
            &mut incoming_endpoint.auth,
            &mut incoming_endpoint.proxy_chain,
            &mut incoming_endpoint.upstream_proxy,
            &mut incoming_endpoint.proxy_command,
            &existing_endpoint.auth,
            &existing_endpoint.proxy_chain,
            &existing_endpoint.upstream_proxy,
            existing_endpoint.proxy_command.as_ref(),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn preserve_standalone_sftp_endpoint_local_secrets(
    incoming_auth: &mut SavedAuth,
    incoming_proxy_chain: &mut [SavedProxyHop],
    incoming_upstream_proxy: &mut SavedUpstreamProxyPolicy,
    incoming_proxy_command: &mut Option<SavedProxyCommand>,
    existing_auth: &SavedAuth,
    existing_proxy_chain: &[SavedProxyHop],
    existing_upstream_proxy: &SavedUpstreamProxyPolicy,
    existing_proxy_command: Option<&SavedProxyCommand>,
) {
    preserve_local_auth_secret(incoming_auth, existing_auth);
    for hop in incoming_proxy_chain {
        if let Some(existing_hop) = existing_proxy_chain.iter().find(|candidate| {
            candidate.host == hop.host
                && candidate.port == hop.port
                && candidate.username == hop.username
                && conventional_auth_target_matches(&candidate.auth, &hop.auth)
        }) {
            preserve_local_auth_secret(&mut hop.auth, &existing_hop.auth);
        }
    }
    preserve_standalone_sftp_upstream_proxy_secret(
        incoming_upstream_proxy,
        existing_upstream_proxy,
    );
    if incoming_proxy_command.is_some() && existing_proxy_command.is_some() {
        *incoming_proxy_command = existing_proxy_command.cloned();
    }
}

fn preserve_standalone_sftp_upstream_proxy_secret(
    incoming: &mut SavedUpstreamProxyPolicy,
    existing: &SavedUpstreamProxyPolicy,
) {
    let (
        SavedUpstreamProxyPolicy::Custom {
            proxy: incoming_proxy,
        },
        SavedUpstreamProxyPolicy::Custom {
            proxy: existing_proxy,
        },
    ) = (incoming, existing)
    else {
        return;
    };
    if incoming_proxy.protocol == existing_proxy.protocol
        && incoming_proxy.host == existing_proxy.host
        && incoming_proxy.port == existing_proxy.port
        && matches!(
            (&incoming_proxy.auth, &existing_proxy.auth),
            (
                SavedUpstreamProxyAuth::Password { username: left, .. },
                SavedUpstreamProxyAuth::Password { username: right, .. }
            ) if left == right
        )
    {
        incoming_proxy.auth = existing_proxy.auth.clone();
    }
}

fn build_remote_desktop_profiles_sync_snapshot(
    data: &ConnectionStoreData,
) -> Result<RemoteDesktopProfilesSyncSnapshot> {
    let mut records = data.remote_desktop_profiles.clone();
    for profile in &mut records {
        profile.pre_connect_command = None;
        // Snapshots are portable asset metadata, never a transport for local credential handles.
        profile.credential_ref = None;
        profile.upstream_proxy = portable_upstream_proxy(&profile.upstream_proxy);
    }
    records.sort_by(|left, right| left.id.cmp(&right.id));
    let mut tombstones = data.remote_desktop_tombstones.clone();
    tombstones.sort_by(|left, right| left.id.cmp(&right.id));
    let revision = sha256_hex(&(
        records
            .iter()
            .map(|profile| (&profile.id, profile.updated_at.to_rfc3339()))
            .collect::<Vec<_>>(),
        &tombstones,
    ))?;

    Ok(RemoteDesktopProfilesSyncSnapshot {
        revision,
        exported_at: Utc::now().to_rfc3339(),
        records,
        tombstones,
    })
}

fn build_saved_connection_sync_record(
    connection: &SavedConnection,
) -> Result<SavedConnectionSyncRecord> {
    let mut payload = ConnectionInfo::from(connection);
    // Protected-store references identify one device and must never enter a portable snapshot.
    payload.upstream_proxy = portable_upstream_proxy(&payload.upstream_proxy);
    payload.pre_connect_command = None;
    let mut options = connection.options.clone();
    options.login_actions = None;
    options.pre_connect_command = None;
    Ok(SavedConnectionSyncRecord {
        id: connection.id.clone(),
        revision: sha256_hex(&(&payload, &options))?,
        updated_at: connection_sync_updated_at(connection).to_rfc3339(),
        deleted: false,
        payload: Some(payload),
        options: Some(options),
    })
}

fn build_saved_connection_tombstone_record(
    tombstone: &DeletedConnectionTombstone,
) -> Result<SavedConnectionSyncRecord> {
    Ok(SavedConnectionSyncRecord {
        id: tombstone.id.clone(),
        revision: sha256_hex(&(
            tombstone.id.as_str(),
            tombstone.deleted_at.to_rfc3339(),
            true,
        ))?,
        updated_at: tombstone.deleted_at.to_rfc3339(),
        deleted: true,
        payload: None,
        options: None,
    })
}

fn connection_sync_updated_at(connection: &SavedConnection) -> DateTime<Utc> {
    connection
        .updated_at
        .or(connection.last_used_at)
        .unwrap_or(connection.created_at)
}

fn parse_connection_sync_timestamp(value: &str, field_name: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|time| time.with_timezone(&Utc))
        .with_context(|| format!("Invalid {field_name} '{value}'"))
}

fn saved_auth_from_connection_info(payload: &ConnectionInfo) -> SavedAuth {
    let fallback = match payload.auth_type {
        AuthType::Shared => SavedAuth::Shared {
            credential_id: payload.shared_credential_id.clone().unwrap_or_default(),
        },
        AuthType::Password => SavedAuth::Password {
            empty_password: payload.empty_password,

            keychain_id: None,
            plaintext_password: None,
        },
        AuthType::Key => SavedAuth::Key {
            key_path: payload.key_path.clone().unwrap_or_default(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthType::ManagedKey => SavedAuth::ManagedKey {
            key_id: payload.managed_key_id.clone().unwrap_or_default(),
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthType::Certificate => SavedAuth::Certificate {
            key_path: payload.key_path.clone().unwrap_or_default(),
            cert_path: payload.cert_path.clone().unwrap_or_default(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthType::KeyboardInteractive => SavedAuth::KeyboardInteractive,
        AuthType::Agent => SavedAuth::Agent,
    };
    if payload.gssapi_authentication {
        SavedAuth::with_kerberos_preferred(
            fallback,
            payload.gssapi_server_identity.clone(),
            payload.gssapi_delegate_credentials,
        )
    } else {
        fallback
    }
}

fn saved_auth_from_proxy_hop_info(hop: &ProxyHopInfo) -> SavedAuth {
    let fallback = match hop.auth_type {
        AuthType::Shared => SavedAuth::Shared {
            credential_id: hop.shared_credential_id.clone().unwrap_or_default(),
        },
        AuthType::Password => SavedAuth::Password {
            empty_password: hop.empty_password,

            keychain_id: None,
            plaintext_password: None,
        },
        AuthType::Key => SavedAuth::Key {
            key_path: hop.key_path.clone().unwrap_or_default(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthType::ManagedKey => SavedAuth::ManagedKey {
            key_id: hop.managed_key_id.clone().unwrap_or_default(),
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthType::Certificate => SavedAuth::Certificate {
            key_path: hop.key_path.clone().unwrap_or_default(),
            cert_path: hop.cert_path.clone().unwrap_or_default(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        AuthType::KeyboardInteractive => SavedAuth::KeyboardInteractive,
        AuthType::Agent => SavedAuth::Agent,
    };
    if hop.gssapi_authentication {
        SavedAuth::with_kerberos_preferred(
            fallback,
            hop.gssapi_server_identity.clone(),
            hop.gssapi_delegate_credentials,
        )
    } else {
        fallback
    }
}

fn build_synced_proxy_chain(
    proxy_chain: &[ProxyHopInfo],
    existing: Option<&SavedConnection>,
    preserve_auth: bool,
) -> Vec<SavedProxyHop> {
    proxy_chain
        .iter()
        .map(|hop| {
            let mut auth = saved_auth_from_proxy_hop_info(hop);
            if preserve_auth
                && let Some(existing_auth) = existing.and_then(|connection| {
                    connection
                        .proxy_chain
                        .iter()
                        .find(|candidate| {
                            candidate.host == hop.host
                                && candidate.port == hop.port
                                && candidate.username == hop.username
                        })
                        .map(|candidate| &candidate.auth)
                })
            {
                preserve_local_auth_secret(&mut auth, existing_auth);
            }
            SavedProxyHop {
                saved_connection_id: hop.saved_connection_id.clone(),
                totp_credential_id: hop.totp_credential_id.clone(),
                host: hop.host.clone(),
                port: hop.port,
                username: hop.username.clone(),
                auth,
                agent_forwarding: hop.agent_forwarding,
                identity_agent: hop.identity_agent.clone(),
                agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
                legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
                ssh_algorithms: hop.ssh_algorithms.clone(),
            }
        })
        .collect()
}

fn portable_upstream_proxy(policy: &SavedUpstreamProxyPolicy) -> SavedUpstreamProxyPolicy {
    match policy {
        SavedUpstreamProxyPolicy::Custom { proxy } => {
            let mut proxy = proxy.clone();
            if let SavedUpstreamProxyAuth::Password { username, .. } = &proxy.auth {
                proxy.auth = SavedUpstreamProxyAuth::Password {
                    username: username.clone(),
                    keychain_id: None,
                    plaintext_password: None,
                };
            }
            SavedUpstreamProxyPolicy::Custom { proxy }
        }
        SavedUpstreamProxyPolicy::UseGlobal => SavedUpstreamProxyPolicy::UseGlobal,
        SavedUpstreamProxyPolicy::Direct => SavedUpstreamProxyPolicy::Direct,
    }
}

fn build_synced_upstream_proxy(
    incoming: &SavedUpstreamProxyPolicy,
    existing: Option<&SavedConnection>,
    preserve_auth: bool,
) -> SavedUpstreamProxyPolicy {
    let mut synced_policy = portable_upstream_proxy(incoming);
    if !preserve_auth {
        return synced_policy;
    }
    let (
        SavedUpstreamProxyPolicy::Custom {
            proxy: incoming_proxy,
        },
        Some(SavedUpstreamProxyPolicy::Custom {
            proxy: existing_proxy,
        }),
    ) = (
        &mut synced_policy,
        existing.map(|connection| &connection.upstream_proxy),
    )
    else {
        return synced_policy;
    };
    let (
        SavedUpstreamProxyAuth::Password {
            username: incoming_username,
            keychain_id: incoming_keychain_id,
            ..
        },
        SavedUpstreamProxyAuth::Password {
            username: existing_username,
            keychain_id: existing_keychain_id,
            ..
        },
    ) = (&mut incoming_proxy.auth, &existing_proxy.auth)
    else {
        return synced_policy;
    };
    if incoming_proxy.protocol == existing_proxy.protocol
        && incoming_proxy.host == existing_proxy.host
        && incoming_proxy.port == existing_proxy.port
        && incoming_username == existing_username
    {
        *incoming_keychain_id = existing_keychain_id.clone();
    }
    synced_policy
}

fn active_connection_tombstones(
    tombstones: &[DeletedConnectionTombstone],
) -> Vec<DeletedConnectionTombstone> {
    let cutoff = Utc::now() - Duration::days(CONNECTION_TOMBSTONE_RETENTION_DAYS);
    tombstones
        .iter()
        .filter(|tombstone| tombstone.deleted_at >= cutoff)
        .cloned()
        .collect()
}

fn sha256_hex<T: Serialize>(value: &T) -> Result<String> {
    let bytes = serde_json::to_vec(value).context("Failed to serialize sync payload")?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[cfg(test)]
mod mosh_tests {
    use super::*;

    fn password_profile(keychain_id: Option<&str>) -> MoshProfile {
        MoshProfile::new(
            "Mobile shell",
            "example.test",
            22,
            "alice",
            SavedAuth::Password {
                empty_password: false,

                keychain_id: keychain_id.map(str::to_string),
                plaintext_password: None,
            },
        )
    }

    #[test]
    fn mosh_snapshot_strips_device_local_credential_references() {
        let mut profile = password_profile(Some("local-keychain-entry"));
        profile.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.test".to_string(),
            port: 22,
            username: "jump".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: Some("local-proxy-keychain-entry".to_string()),
                plaintext_password: None,
            },
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        });
        let data = ConnectionStoreData {
            mosh_profiles: vec![profile],
            ..ConnectionStoreData::default()
        };

        let snapshot = build_mosh_profiles_sync_snapshot(&data).expect("snapshot must build");

        assert_eq!(snapshot.records.len(), 1);
        assert!(matches!(
            snapshot.records[0].auth,
            SavedAuth::Password {
                keychain_id: None,
                plaintext_password: None,
                ..
            }
        ));
        let json = serde_json::to_string(&snapshot).expect("snapshot must serialize");
        assert!(!json.contains("local-keychain-entry"));
        assert!(!json.contains("local-proxy-keychain-entry"));
    }

    #[test]
    fn mosh_snapshot_apply_preserves_matching_local_credential() {
        let path =
            std::env::temp_dir().join(format!("oxideterm-mosh-sync-{}.json", uuid::Uuid::new_v4()));
        let mut store = ConnectionStore::load(&path).expect("store must load");
        let mut local = password_profile(Some("local-keychain-entry"));
        local.proxy_chain.push(SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.test".to_string(),
            port: 22,
            username: "jump".to_string(),
            auth: SavedAuth::Password {
                empty_password: false,

                keychain_id: Some("local-proxy-keychain-entry".to_string()),
                plaintext_password: None,
            },
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
        });
        let mut incoming = local.clone();
        incoming.name = "Renamed mobile shell".to_string();
        incoming.default_project_directory = Some("/srv/mobile".into());
        incoming.updated_at = local.updated_at + chrono::Duration::seconds(1);
        incoming.auth = SavedAuth::with_kerberos_preferred(
            portable_mosh_auth(&incoming.auth),
            Some("host/mosh.example.test".to_string()),
            true,
        );
        for hop in &mut incoming.proxy_chain {
            hop.auth = SavedAuth::with_kerberos_preferred(
                portable_mosh_auth(&hop.auth),
                Some("host/jump.example.test".to_string()),
                false,
            );
        }
        store.data.mosh_profiles.push(local);

        let applied = store
            .apply_mosh_profiles_snapshot(MoshProfilesSyncSnapshot {
                revision: "remote-revision".to_string(),
                exported_at: Utc::now().to_rfc3339(),
                records: vec![incoming],
                tombstones: Vec::new(),
            })
            .expect("snapshot must apply");

        assert_eq!(applied, 1);
        let profile = &store.mosh_profiles()[0];
        assert_eq!(profile.name, "Renamed mobile shell");
        assert_eq!(
            profile.default_project_directory.as_deref(),
            Some("/srv/mobile")
        );
        assert!(matches!(
                    &profile.auth,
                    SavedAuth::KerberosPreferred {
                        server_identity: Some(server_identity),
                        delegate_credentials: true,
                        fallback,
                    } if server_identity == "host/mosh.example.test"
                        && matches!(
                            fallback.as_ref(),
                            SavedAuth::Password {
                                keychain_id: Some(keychain_id),
                                plaintext_password: None,

                    ..
        } if keychain_id == "local-keychain-entry"
                        )
                ));
        assert!(matches!(
                    &profile.proxy_chain[0].auth,
                    SavedAuth::KerberosPreferred {
                        server_identity: Some(server_identity),
                        delegate_credentials: false,
                        fallback,
                    } if server_identity == "host/jump.example.test"
                        && matches!(
                            fallback.as_ref(),
                            SavedAuth::Password {
                                keychain_id: Some(keychain_id),
                                plaintext_password: None,

                    ..
        } if keychain_id == "local-proxy-keychain-entry"
                        )
                ));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn mosh_runtime_secret_debug_is_redacted() {
        let secret = "mosh-bootstrap-password";
        let runtime = SavedMoshProfileRuntimeSecrets {
            auth: Some(SecretString::from(secret)),
            proxy_chain: vec![Some(SecretString::from("proxy-secret"))],
        };

        let debug = format!("{runtime:?}");
        assert!(!debug.contains(secret));
        assert!(!debug.contains("proxy-secret"));
        assert!(debug.contains("redacted secret"));
    }
}
