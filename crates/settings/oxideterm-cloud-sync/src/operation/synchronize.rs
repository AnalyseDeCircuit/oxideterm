// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::backend::sha256_hex;
use crate::secrets::CloudSyncSecrets;
use crate::sync_v3::{
    ConfigurationView, LocalReplica, PublicationId, PublishedReplica, RecoveryJournal,
    ReplicaStore, SyncConflict, SyncReplica, SyncResource, SyncValues,
};
use std::collections::HashSet;
mod password_change;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncDirection {
    #[default]
    Merge,
    Download,
    Upload,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    #[serde(skip)]
    pub switched_settings: Option<CloudSyncSettings>,
    pub applied: bool,
    pub published: bool,
    pub downloaded: bool,
    pub publication_pending: bool,
    pub recovered: bool,
    pub cleanup_pending: bool,
    pub publication: Option<PublicationId>,
    pub created_remote_id: Option<String>,
    #[serde(skip)]
    pub local_snapshot: CloudSyncLocalSnapshot,
    pub conflicts: Vec<SyncConflict>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SyncPlanSummary {
    pub changed_fields: usize,
    pub conflicts: Vec<SyncConflict>,
    pub upgrading: bool,
    pub direction: SyncDirection,
    pub first_sync: bool,
    pub has_remote: bool,
}

#[derive(Clone)]
pub struct SyncConflictPreview {
    pub name: Option<String>,
    pub candidates: Vec<Option<zeroize::Zeroizing<String>>>,
    pub current: Option<usize>,
}

/// Preparation holds the replica lock without publishing remote data. Callers
/// recover and apply changes on the live configuration owner.
pub struct PreparedSync {
    _permit: CloudSyncOperationPermit,
    store: ReplicaStore,
    local: LocalReplica,
    remote: Option<crate::sync_v3::ReplicaSnapshot>,
    observed: Vec<PublicationId>,
    upgrade: Option<crate::sync_v3::ReplicaSnapshot>,
    backend: CloudSyncBackend,
    settings: CloudSyncSettings,
    secrets: CloudSyncSecrets,
    scope: crate::SyncScope,
    filter: StructuredUploadItemFilter,
    recovered: bool,
    resolutions: Vec<(SyncConflict, usize)>,
    preview_values: SyncValues,
    direction: SyncDirection,
}

impl std::fmt::Debug for PreparedSync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedSync").finish_non_exhaustive()
    }
}

pub struct AppliedSync {
    _permit: CloudSyncOperationPermit,
    store: ReplicaStore,
    local: LocalReplica,
    backend: CloudSyncBackend,
    settings: CloudSyncSettings,
    secrets: CloudSyncSecrets,
    outcome: SyncOutcome,
    direction: SyncDirection,
}

impl CloudSyncOperationService {
    /// None means this device has no replica; the caller can use its remote-state hint.
    pub fn local_sync_password_requires_rotation(
        settings_path: &std::path::Path,
        settings: &CloudSyncSettings,
        provider: &mut impl CloudSyncSecretProvider,
        password: &str,
    ) -> Result<Option<bool>> {
        if RecoveryJournal::has_pending(settings_path)? {
            bail!("sync_cleanup_pending");
        }
        let mut exists = replica_directory(settings_path, settings)?
            .join("replica.oxide")
            .try_exists()?;
        if !exists && settings.backend_type == BackendType::GithubGist {
            let mut bootstrap = settings.clone();
            bootstrap.git_repository.clear();
            exists = replica_directory(settings_path, &bootstrap)?
                .join("replica.oxide")
                .try_exists()?;
        }
        if !exists {
            return Ok(None);
        }
        let store = open_replica(settings_path, settings, provider)?;
        store
            .load()?
            .map(|local| store.sync_password_requires_rotation(&local, password))
            .transpose()
    }
    pub async fn prepare_sync(
        &self,
        connections: &mut ConnectionStore,
        forwards: &ForwardingRegistry,
        settings_store: &mut SettingsStore,
        settings: &CloudSyncSettings,
        provider: &mut impl CloudSyncSecretProvider,
        scope: crate::SyncScope,
        filter: StructuredUploadItemFilter,
    ) -> Result<PreparedSync> {
        self.prepare_sync_with_direction(
            connections,
            forwards,
            settings_store,
            settings,
            provider,
            scope,
            filter,
            SyncDirection::Merge,
        )
        .await
    }

    pub async fn prepare_sync_with_direction(
        &self,
        connections: &mut ConnectionStore,
        forwards: &ForwardingRegistry,
        settings_store: &mut SettingsStore,
        settings: &CloudSyncSettings,
        provider: &mut impl CloudSyncSecretProvider,
        scope: crate::SyncScope,
        filter: StructuredUploadItemFilter,
        direction: SyncDirection,
    ) -> Result<PreparedSync> {
        if settings.local_file_mode {
            bail!(
                "Cloud synchronization requires a remote backend; use .oxide import/export in local-file mode"
            );
        }
        let permit = self
            .guard
            .begin(CloudSyncOperationKind::Upload, false)?
            .ok_or_else(|| anyhow::anyhow!("Cloud sync is already running"))?;
        let store = open_replica(settings_store.path(), settings, provider)?;
        if RecoveryJournal::has_pending(settings_store.path())? {
            bail!(
                "Cloud sync recovery must complete on the configuration owner before preparing a new operation"
            );
        }
        let recovered = false;
        let mut local = store.load()?.unwrap_or_default();
        let mut secrets = get_action_secrets(settings, provider, true, SecretReadMode::Prompt)?;
        self.prepare_action_secrets(settings, provider, &mut secrets)
            .await?;
        let password =
            required_sync_password(secrets.sync_password.as_deref().map(String::as_str))?;
        store.bind_sync_password(&mut local, password)?;
        let mut settings = settings.clone();
        if settings.backend_type == BackendType::GithubGist
            && settings.git_repository.trim().is_empty()
        {
            if let Some(id) = &local.created_gist_id {
                settings.git_repository = id.clone();
            }
        }
        let view = collect(connections, forwards, settings_store, &scope, &filter)?;
        // Keep preview edits in this plan; cancelling must not advance the saved baseline.
        let mut replica = SyncReplica::load(local.snapshot.clone(), local.writer)?;
        let selected = view.selected(replica.resources()?.into_iter(), &scope, &filter);
        replica.capture_scoped(&local.effective, &view.values, &selected, |field| {
            field_enabled(field, &scope)
        })?;
        local.snapshot = replica.snapshot();
        update_effective(&mut local.effective, &view.values, &selected, &scope);

        let new_gist = settings.backend_type == BackendType::GithubGist
            && settings.git_repository.trim().is_empty();
        let mut reads = crate::backend::PublicationReads::default();
        let publications = if new_gist {
            Vec::new()
        } else {
            self.backend
                .list_for_read(&settings, &secrets, &mut reads)
                .await?
        };
        let upgrade = if !new_gist
            && publications.is_empty()
            && (!local.legacy_imported || direction == SyncDirection::Download)
        {
            let metadata = self
                .backend
                .fetch_remote_metadata(&settings, &secrets)
                .await?;
            if metadata.exists {
                Some(
                    self.read_upgrade_snapshot(connections, &settings, &secrets, metadata, &scope)
                        .await?,
                )
            } else {
                None
            }
        } else {
            None
        };
        let latest = latest_publications(publications)?;
        if direction != SyncDirection::Download
            && local.observed.contains_key(&local.writer)
            && !latest.iter().any(|id| id.writer == local.writer)
        {
            local.request_publication();
            store.save(&local)?;
        }
        let password =
            required_sync_password(secrets.sync_password.as_deref().map(String::as_str))?;
        let mut decryption = OxideBatchDecryptionContext::new(password)?;
        let mut remote = SyncReplica::new(local.writer);
        let mut observed = Vec::new();
        for id in latest {
            if let Some(previous) = local.observed.get(&id.writer) {
                if previous == &id && direction == SyncDirection::Merge {
                    continue;
                }
                if previous != &id && previous.sequence >= id.sequence {
                    bail!("Cloud sync publication history moved backwards or changed identity");
                }
            }
            if id.writer == local.writer && id.sequence >= local.next_sequence {
                bail!(
                    "Cloud sync writer identity is already used by another copy of this data directory"
                );
            }
            observed.push(id);
        }
        // Keep at most two network reads in flight. Decode and merge in canonical
        // writer order, sharing only this operation's decryption context.
        for pair in observed.chunks(2) {
            let first = self
                .backend
                .read_listed(&settings, &secrets, &reads, &pair[0]);
            let second = async {
                match pair.get(1) {
                    Some(id) => self
                        .backend
                        .read_listed(&settings, &secrets, &reads, id)
                        .await
                        .map(Some),
                    None => Ok(None),
                }
            };
            let (first, second) = tokio::try_join!(first, second)?;
            for (id, object) in pair.iter().zip(std::iter::once(first).chain(second)) {
                remote.merge(
                    PublishedReplica::decode(id, &object.bytes, &mut decryption)?.snapshot,
                )?;
            }
        }
        Ok(PreparedSync {
            _permit: permit,
            store,
            local,
            remote: (!observed.is_empty()).then(|| remote.snapshot()),
            upgrade,
            observed,
            backend: self.backend.clone(),
            settings,
            secrets,
            scope,
            filter,
            recovered,
            resolutions: Vec::new(),
            preview_values: view.values,
            direction,
        })
    }

    pub async fn synchronize(
        &self,
        connections: &mut ConnectionStore,
        forwards: &ForwardingRegistry,
        settings_store: &mut SettingsStore,
        settings: &CloudSyncSettings,
        provider: &mut impl CloudSyncSecretProvider,
        scope: crate::SyncScope,
        filter: StructuredUploadItemFilter,
    ) -> Result<SyncOutcome> {
        self.prepare_sync(
            connections,
            forwards,
            settings_store,
            settings,
            provider,
            scope,
            filter,
        )
        .await?
        .apply(connections, forwards, settings_store)?
        .publish()
        .await
    }
}

impl PreparedSync {
    pub fn set_direction(&mut self, direction: SyncDirection) {
        self.direction = direction;
        self.resolutions.clear();
    }

    pub fn first_sync(&self) -> bool {
        self.local.observed.is_empty()
            && self.local.next_sequence == 1
            && !self.local.legacy_imported
    }

    pub fn has_remote(&self) -> bool {
        self.remote.is_some() || self.upgrade.is_some()
    }

    fn remote_replica(&self) -> Result<SyncReplica> {
        let mut replica = match &self.remote {
            Some(remote) => SyncReplica::load(remote.clone(), self.local.writer)?,
            None => SyncReplica::new(self.local.writer),
        };
        if let Some(upgrade) = &self.upgrade {
            replica.merge(upgrade.clone())?;
        }
        Ok(replica)
    }

    fn planned_replica(&self, values: &SyncValues, mut remote: SyncReplica) -> Result<SyncReplica> {
        if self.direction == SyncDirection::Download {
            if self.remote.is_none() && self.upgrade.is_none() {
                bail!("sync_remote_empty");
            }
            for (conflict, index) in &self.resolutions {
                let choice = remote
                    .candidate_value(&conflict.candidates[*index])
                    .cloned();
                remote.resolve(conflict, choice.as_ref())?;
            }
            return Ok(remote);
        }
        let mut replica = SyncReplica::load(self.local.snapshot.clone(), self.local.writer)?;
        let selected = ConfigurationView::select_values(
            values,
            replica.resources()?.into_iter().chain(remote.resources()?),
            &self.scope,
            &self.filter,
        );
        if self.direction == SyncDirection::Merge {
            replica.capture_scoped(&self.local.effective, values, &selected, |field| {
                field_enabled(field, &self.scope)
            })?;
        }
        replica.merge_replica(remote)?;
        if self.direction == SyncDirection::Merge {
            for (conflict, index) in &self.resolutions {
                let choice = replica
                    .candidate_value(&conflict.candidates[*index])
                    .cloned();
                replica.resolve(conflict, choice.as_ref())?;
            }
        } else {
            let fields = replica
                .fields()?
                .into_iter()
                .chain(values.keys().cloned())
                .filter(|field| {
                    selected.contains(&field.resource) && field_enabled(field, &self.scope)
                })
                .collect();
            replica.replace_fields(values, &fields)?;
        }
        Ok(replica)
    }
    pub fn matches_settings(&self, settings: &CloudSyncSettings) -> bool {
        let mut expected = settings.clone();
        if expected.backend_type == BackendType::GithubGist
            && expected.git_repository.trim().is_empty()
        {
            if let Some(id) = &self.local.created_gist_id {
                expected.git_repository = id.clone();
            }
        }
        self.settings == expected
    }
    pub fn preview(&self) -> Result<(SyncPlanSummary, Vec<SyncConflictPreview>)> {
        use crate::sync_v3::{ResourceKind, SyncField};
        let (replica, summary) = self.preview_plan()?;
        let previews = summary
            .conflicts
            .iter()
            .map(|conflict| {
                let name_field = SyncField {
                    resource: conflict.field.resource.clone(),
                    group: "name".into(),
                };
                let name = self
                    .local
                    .effective
                    .get(&name_field)
                    .or(replica.unambiguous_value(&name_field)?)
                    .and_then(|value| value.decode::<String>().ok());
                let current = conflict.candidates.iter().position(|candidate| {
                    replica.candidate_value(candidate) == self.preview_values.get(&conflict.field)
                });
                let sensitive = matches!(
                    conflict.field.resource.kind,
                    ResourceKind::Credential
                        | ResourceKind::ManagedKey
                        | ResourceKind::AiCredential
                        | ResourceKind::PluginCredential
                        | ResourceKind::PrivilegeCredential
                        | ResourceKind::PluginSettings
                ) || conflict.field.group.contains("customEnvVars");
                let candidates = conflict
                    .candidates
                    .iter()
                    .map(|candidate| {
                        if sensitive {
                            return Ok(None);
                        }
                        let Some(value) = replica.candidate_value(candidate) else {
                            return Ok(Some(zeroize::Zeroizing::new(String::new())));
                        };
                        let owned = crate::sync_v3::PrivateJson(value.decode()?);
                        let value = &owned.0;
                        let text = if let Some(value) = value.as_str() {
                            value.to_owned()
                        } else if let Some(object) = value.as_object() {
                            [
                                "host",
                                "username",
                                "port",
                                "port_path",
                                "baud_rate",
                                "cwd",
                                "shell_id",
                                "body",
                            ]
                            .iter()
                            .filter_map(|key| object.get(*key))
                            .map(|value| {
                                value
                                    .as_str()
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| value.to_string())
                            })
                            .collect::<Vec<_>>()
                            .join(" · ")
                        } else {
                            value.to_string()
                        };
                        let text = zeroize::Zeroizing::new(text);
                        Ok(Some(zeroize::Zeroizing::new(
                            text.chars().take(400).collect(),
                        )))
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(SyncConflictPreview {
                    name,
                    candidates,
                    current,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((summary, previews))
    }

    pub fn summary(&self) -> Result<SyncPlanSummary> {
        self.preview_plan().map(|(_, summary)| summary)
    }

    fn preview_plan(&self) -> Result<(SyncReplica, SyncPlanSummary)> {
        let remote = self.remote_replica()?;
        let remote_values;
        let before = if self.direction == SyncDirection::Upload {
            remote_values = remote.materialize(&SyncValues::new(), &remote.resources()?)?;
            &remote_values
        } else {
            &self.preview_values
        };
        let replica = self.planned_replica(&self.preview_values, remote)?;
        let resources = replica.resources()?;
        let effective = replica.materialize(&self.preview_values, &resources)?;
        let selected = ConfigurationView::select_values(
            &effective,
            resources.into_iter(),
            &self.scope,
            &self.filter,
        );
        let conflicts = replica
            .conflicts()?
            .into_iter()
            .filter(|conflict| {
                selected.contains(&conflict.field.resource)
                    && field_enabled(&conflict.field, &self.scope)
            })
            .collect();
        let changed_fields = effective
            .keys()
            .chain(before.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|field| {
                selected.contains(&field.resource)
                    && field_enabled(field, &self.scope)
                    && effective.get(*field) != before.get(*field)
            })
            .count();
        Ok((
            replica,
            SyncPlanSummary {
                changed_fields,
                conflicts,
                upgrading: self.upgrade.is_some(),
                direction: self.direction,
                first_sync: self.first_sync(),
                has_remote: self.has_remote(),
            },
        ))
    }

    pub fn choose_candidate(&mut self, conflict: SyncConflict, index: usize) -> Result<()> {
        if index >= conflict.candidates.len() {
            bail!("Invalid conflict candidate");
        }
        self.resolutions
            .retain(|(previous, _)| previous.field != conflict.field);
        self.resolutions.push((conflict, index));
        Ok(())
    }

    pub fn choose_local_conflicts(&mut self) -> Result<()> {
        let (replica, summary) = self.preview_plan()?;
        for conflict in summary.conflicts {
            let local = self.local.effective.get(&conflict.field);
            if let Some(index) = conflict
                .candidates
                .iter()
                .position(|candidate| replica.candidate_value(candidate) == local)
            {
                self.choose_candidate(conflict, index)?;
            }
        }
        Ok(())
    }
    pub fn apply(
        mut self,
        connections: &mut ConnectionStore,
        forwards: &ForwardingRegistry,
        settings_store: &mut SettingsStore,
    ) -> Result<AppliedSync> {
        // Re-read values from the live owner after network work, before observing
        // remote history. These edits must remain concurrent with remote edits.
        let current = collect(
            connections,
            forwards,
            settings_store,
            &self.scope,
            &self.filter,
        )?;
        self.preview_values = current.values.clone();
        self.plan_apply()?
            .commit_current(current, connections, forwards, settings_store)?
            .finish()
    }

    pub fn plan_apply(self) -> Result<SyncApplyPlan> {
        let values = &self.preview_values;
        let upgraded = self.upgrade.is_some();
        let first_sync = self.first_sync();
        let mut replica = self.planned_replica(values, self.remote_replica()?)?;
        let resources = replica.resources()?;
        let mut desired = replica.materialize(values, &resources)?;
        let selected = ConfigurationView::select_values(
            &desired,
            resources.into_iter(),
            &self.scope,
            &self.filter,
        );
        // Dependency selection needs the merged view, but unselected records must stay local.
        desired.retain(|field, _| {
            selected.contains(&field.resource) && field_enabled(field, &self.scope)
        });
        desired.extend(
            values
                .iter()
                .filter(|(field, _)| {
                    !selected.contains(&field.resource) && field_enabled(field, &self.scope)
                })
                .map(|(field, value)| (field.clone(), value.clone())),
        );
        let conflicts = replica
            .conflicts()?
            .into_iter()
            .filter(|conflict| {
                selected.contains(&conflict.field.resource)
                    && field_enabled(&conflict.field, &self.scope)
            })
            .collect::<Vec<_>>();
        if self.direction == SyncDirection::Download && !conflicts.is_empty() {
            bail!("sync_download_conflicts");
        }
        if self.direction == SyncDirection::Download && !self.first_sync() {
            // Preserve causal history outside the downloaded scope, including pending local edits.
            let mut combined = SyncReplica::load(self.local.snapshot.clone(), self.local.writer)?;
            combined.merge_replica(replica)?;
            let fields = combined
                .fields()?
                .into_iter()
                .chain(desired.keys().cloned())
                .filter(|field| {
                    selected.contains(&field.resource) && field_enabled(field, &self.scope)
                })
                .collect();
            combined.replace_fields(&desired, &fields)?;
            replica = combined;
        }
        let mut next = self.local.clone();
        next.legacy_imported |= upgraded;
        next.observed
            .extend(self.observed.iter().cloned().map(|id| (id.writer, id)));
        next.snapshot = replica.snapshot();
        update_effective(&mut next.effective, &desired, &selected, &self.scope);
        // Legacy cloud data still needs a later normal sync to publish its converted history.
        if self.direction == SyncDirection::Download && first_sync && !upgraded {
            next.accept_download();
        }

        let encoded = self.store.encode_record(&next)?;
        Ok(SyncApplyPlan {
            prepared: self,
            next,
            encoded,
            desired,
            conflicts,
        })
    }
}

pub struct SyncApplyPlan {
    prepared: PreparedSync,
    next: LocalReplica,
    encoded: Vec<u8>,
    desired: SyncValues,
    conflicts: Vec<SyncConflict>,
}

impl std::fmt::Debug for SyncApplyPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncApplyPlan").finish_non_exhaustive()
    }
}

pub enum ApplyDecision {
    Replan(PreparedSync),
    Committed(SyncCommit),
}

pub struct SyncCommit {
    applied: AppliedSync,
    baseline: Option<Vec<u8>>,
}

impl SyncCommit {
    pub fn finish(self) -> Result<AppliedSync> {
        if let Some(encoded) = self.baseline {
            self.applied.store.persist_encoded(&encoded)?;
        }
        Ok(self.applied)
    }
}

impl SyncApplyPlan {
    pub fn commit(
        mut self,
        connections: &mut ConnectionStore,
        forwards: &ForwardingRegistry,
        settings: &mut SettingsStore,
    ) -> Result<ApplyDecision> {
        let current = collect(
            connections,
            forwards,
            settings,
            &self.prepared.scope,
            &self.prepared.filter,
        )?;
        // Originals always come from the owner, even if only excluded fields changed.
        if current.values != self.prepared.preview_values {
            self.prepared.preview_values = current.values;
            return Ok(ApplyDecision::Replan(self.prepared));
        }
        self.commit_current(current, connections, forwards, settings)
            .map(ApplyDecision::Committed)
    }

    fn commit_current(
        self,
        current: ConfigurationView,
        connections: &mut ConnectionStore,
        forwards: &ForwardingRegistry,
        settings_store: &mut SettingsStore,
    ) -> Result<SyncCommit> {
        let Self {
            prepared: plan,
            next,
            encoded,
            desired,
            conflicts,
        } = self;
        let changed = desired != current.values;
        let mut cleanup_pending = false;
        if changed {
            // All decoding and domain-independent validation precede checkpointing.
            let configuration = current.resolved_connections(&desired)?;
            let owners = configuration
                .connections
                .records
                .iter()
                .filter(|record| !record.deleted)
                .map(|record| record.id.clone())
                .collect::<HashSet<_>>();
            let forward_records = current.resolved_forwards(&desired)?;
            if forward_records.iter().any(|record| {
                record
                    .owner_connection_id
                    .as_ref()
                    .is_none_or(|id| !owners.contains(id))
            }) {
                bail!("A synchronized forward references an unavailable connection");
            }
            let commands = current.resolved_commands(&desired)?;
            let settings = current.resolved_settings(&desired, settings_store.settings())?;
            let plugins = current.resolved_plugins(&desired)?;
            let mut credentials = current.resolved_credentials(&desired)?;
            let secret_changes = desired
                .iter()
                .filter(|(field, value)| current.values.get(*field) != Some(*value))
                .map(|(field, value)| (field.clone(), value.clone()))
                .collect();
            let auxiliary = crate::sync_v3::auxiliary_secrets::auxiliary_values(&secret_changes)?;
            let managed = crate::sync_v3::auxiliary_secrets::managed_values(&secret_changes)?;
            let privileges = crate::sync_v3::auxiliary_secrets::privilege_values(&desired)?;
            let providers = oxideterm_ai::provider_views(&settings.ai.providers);
            if auxiliary.iter().any(|secret| {
                secret.kind == "ai_provider_key"
                    && (secret.id.starts_with("plugin-secret:")
                        || !providers.iter().any(|provider| provider.id == secret.id))
            }) {
                bail!("Synchronized AI key has no matching provider");
            }
            if credentials
                .iter()
                .any(|secret| !oxideterm_connections::is_profile_credential(secret))
            {
                bail!(
                    "A synchronized credential requires its application owner before it can be applied"
                );
            }
            let mut journal = RecoveryJournal::begin(
                &plan.store,
                &plan.local,
                connections,
                forwards,
                settings_store,
            )?;
            let audit = oxideterm_audit::AuditOperation::begin(
                oxideterm_audit::AuditCategory::Configuration,
                "cloud_sync_apply",
                None,
                Some("causal"),
            );
            let result = (|| -> Result<()> {
                journal.checkpoint_auxiliary(&plan.store, &auxiliary)?;
                for key in managed {
                    if let Some(old) = connections.prepare_managed_key_sync(key, |reference| {
                        journal.record_managed_creation(&plan.store, reference)
                    })? {
                        journal.defer_managed_cleanup(old);
                    }
                }
                let prepared = connections.prepare_resolved_configuration(
                    configuration,
                    &credentials,
                    |id| settings_store.discovery_uses_login_credential(id),
                )?;
                forwards.replace_resolved_forwards(forward_records, &owners)?;
                oxideterm_quick_commands::save_snapshot(settings_store.path(), &commands)
                    .map_err(anyhow::Error::msg)?;
                settings_store.replace_and_save(settings)?;
                crate::plugin_settings::replace_resolved_plugin_settings(
                    settings_store.path(),
                    plugins,
                )
                .map_err(anyhow::Error::msg)?;
                let credential_cleanup = if plan.scope.sync_sensitive_credentials {
                    let selection = crate::credentials::credential_selection(
                        connections,
                        &plan.scope,
                        &plan.filter,
                    );
                    let mut privilege_owners = selection.connection_ids.clone();
                    if plan.scope.sync_connections && plan.filter.connection_ids.is_none() {
                        privilege_owners.insert(
                            oxideterm_connections::SSH_COMMON_PRIVILEGE_SCOPE_ID.to_string(),
                        );
                    }
                    let stale = connections.prepare_privilege_sync(
                        privileges,
                        &privilege_owners,
                        |reference| journal.record_privilege_creation(&plan.store, reference),
                    )?;
                    journal.defer_privilege_cleanup(stale);
                    let mut proxy = crate::credentials::global_proxy(settings_store.settings());
                    let prepared = connections.prepare_profile_credentials_with_journal(
                        &credentials,
                        &selection,
                        &mut proxy,
                        |reference| journal.record_credential_creation(&plan.store, reference),
                    )?;
                    let mut settings = settings_store.settings().clone();
                    crate::credentials::apply_global_proxy_reference(&mut settings, proxy.as_ref());
                    settings_store.replace_and_save(settings)?;
                    connections.save()?;
                    Some(prepared)
                } else {
                    None
                };
                crate::sync_v3::auxiliary_secrets::apply(&auxiliary)?;
                let cleanup = connections.commit_prepared_saved_connections_snapshot(prepared)?;
                journal.commit_encoded(&plan.store, &encoded, Some(cleanup), credential_cleanup)?;
                Ok(())
            })();
            audit.result(&result);
            for secret in &mut credentials {
                zeroize::Zeroize::zeroize(&mut secret.secret);
            }
            if let Err(error) = result {
                RecoveryJournal::recover(&plan.store, connections, forwards, settings_store)
                    .context("Cloud sync apply failed and recovery remains pending")?;
                return Err(error);
            }
            cleanup_pending =
                RecoveryJournal::recover(&plan.store, connections, forwards, settings_store)
                    .is_err();
        }
        let mut local_snapshot =
            build_local_snapshot(connections, forwards, settings_store, None, None)?;
        local_snapshot.scope = plan.scope.clone();
        local_snapshot.dirty.current_state =
            crate::build_structured_local_state(&local_snapshot.metadata, &plan.scope);
        let publication_pending = next.needs_publication();
        Ok(SyncCommit {
            baseline: (!changed).then_some(encoded),
            applied: AppliedSync {
                _permit: plan._permit,
                store: plan.store,
                local: next,
                backend: plan.backend,
                settings: plan.settings,
                secrets: plan.secrets,
                direction: plan.direction,
                outcome: SyncOutcome {
                    switched_settings: None,
                    applied: changed,
                    published: false,
                    downloaded: false,
                    publication_pending,
                    recovered: plan.recovered,
                    cleanup_pending,
                    publication: None,
                    created_remote_id: None,
                    local_snapshot,
                    conflicts,
                },
            },
        })
    }
}

impl AppliedSync {
    /// A download commits the local baseline without making any remote writes.
    fn finish_download(mut self) -> SyncOutcome {
        self.outcome.downloaded = true;
        self.outcome.publication = self.local.observed.values().last().cloned();
        self.outcome
    }

    pub async fn publish(mut self) -> Result<SyncOutcome> {
        if self.direction == SyncDirection::Download {
            return Ok(self.finish_download());
        }
        self.outcome.publication = self.local.observed.get(&self.local.writer).cloned();
        if self.outcome.cleanup_pending {
            return Ok(self.outcome);
        }
        if self.settings.backend_type == BackendType::GithubGist {
            if self.settings.git_repository.trim().is_empty() {
                let id = self
                    .backend
                    .create_github_gist(&self.settings, &self.secrets)
                    .await?;
                // Persist the destination before uploading any configuration. A
                // retry after a failed upload must reuse this same private Gist.
                self.local.created_gist_id = Some(id.clone());
                self.store.save(&self.local)?;
                self.settings.git_repository = id;
            }
            self.outcome.created_remote_id = self.local.created_gist_id.clone();
        }
        while self.local.needs_publication() {
            let password =
                required_sync_password(self.secrets.sync_password.as_deref().map(String::as_str))?;
            let context = OxideBatchEncryptionContext::new(password)?;
            self.store.stage_publication(&mut self.local, &context)?;
            let pending = self
                .local
                .pending
                .as_ref()
                .context("Cloud sync publication was not staged")?;
            self.backend
                .publish_replica(&self.settings, &self.secrets, pending)
                .await?;
            let path = pending.path.clone();
            self.store.confirm_publication(&mut self.local, &path)?;
            self.outcome.published = true;
            self.outcome.publication = Some(PublicationId::parse(&path)?);
        }
        for id in self
            .local
            .superseded_publications(chrono::Utc::now().timestamp_millis())
        {
            if self
                .backend
                .delete_publication(&self.settings, &self.secrets, &id)
                .await
                .is_err()
            {
                self.outcome.cleanup_pending = true;
                break;
            }
            self.store.confirm_removal(&mut self.local, &id)?;
        }
        self.outcome.publication_pending = self.local.needs_publication();
        Ok(self.outcome)
    }
}

fn replica_directory(
    settings_path: &std::path::Path,
    settings: &CloudSyncSettings,
) -> Result<std::path::PathBuf> {
    let target = serde_json::to_vec(&(
        &settings.backend_type,
        &settings.endpoint,
        &settings.namespace,
        &settings.git_repository,
        &settings.git_branch,
        &settings.s3_bucket,
        &settings.s3_region,
    ))?;
    Ok(settings_path
        .parent()
        .context("Settings directory is unavailable")?
        .join("cloud-sync-v3")
        .join(sha256_hex(&target).replace(':', "-")))
}

fn open_replica(
    settings_path: &std::path::Path,
    settings: &CloudSyncSettings,
    provider: &mut impl CloudSyncSecretProvider,
) -> Result<ReplicaStore> {
    let directory = replica_directory(settings_path, settings)?;
    if settings.backend_type == BackendType::GithubGist
        && !settings.git_repository.trim().is_empty()
    {
        let mut initial = settings.clone();
        initial.git_repository.clear();
        let bootstrap = replica_directory(settings_path, &initial)?;
        if bootstrap.join("replica.oxide").try_exists()? {
            let store = ReplicaStore::open(&bootstrap, provider)?;
            if store
                .load()?
                .and_then(|local| local.created_gist_id)
                .as_deref()
                == Some(settings.git_repository.as_str())
            {
                return Ok(store);
            }
        }
    }
    ReplicaStore::open(&directory, provider)
}

fn collect(
    connections: &ConnectionStore,
    forwards: &ForwardingRegistry,
    settings: &SettingsStore,
    scope: &crate::SyncScope,
    filter: &StructuredUploadItemFilter,
) -> Result<ConfigurationView> {
    let mut view = ConfigurationView::collect(connections, forwards, settings, scope)?;
    if scope.sync_sensitive_credentials {
        view.include_credentials(connections.export_sync_credentials(
            &crate::credentials::credential_selection(connections, scope, filter),
            crate::credentials::global_proxy(settings.settings()).as_ref(),
        )?)?;
        crate::sync_v3::auxiliary_secrets::collect(
            &mut view,
            connections,
            settings,
            scope,
            filter,
        )?;
    }
    Ok(view)
}

fn update_effective(
    effective: &mut SyncValues,
    current: &SyncValues,
    selected: &BTreeSet<SyncResource>,
    scope: &crate::SyncScope,
) {
    effective
        .retain(|field, _| !selected.contains(&field.resource) || !field_enabled(field, scope));
    effective.extend(
        current
            .iter()
            .filter(|(field, _)| selected.contains(&field.resource))
            .map(|(field, value)| (field.clone(), value.clone())),
    );
}

fn field_enabled(field: &crate::sync_v3::SyncField, scope: &crate::SyncScope) -> bool {
    if scope.include_local_terminal_env_vars
        || field.resource.kind != crate::sync_v3::ResourceKind::AppSettings
    {
        return true;
    }
    !field
        .group
        .strip_prefix("setting:")
        .and_then(|path| serde_json::from_str::<Vec<String>>(path).ok())
        .is_some_and(|path| {
            path.len() >= 2 && path[0] == "localTerminal" && path[1] == "customEnvVars"
        })
}

fn latest_publications(publications: Vec<PublicationId>) -> Result<Vec<PublicationId>> {
    let mut latest = std::collections::BTreeMap::<uuid::Uuid, PublicationId>::new();
    for publication in publications {
        if let Some(previous) = latest.get(&publication.writer) {
            if previous.sequence == publication.sequence && previous.digest != publication.digest {
                bail!("A cloud sync writer published conflicting sequence identities");
            }
            if previous.sequence > publication.sequence {
                continue;
            }
        }
        latest.insert(publication.writer, publication);
    }
    Ok(latest.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_v3::{FieldValue, ResourceKind, SyncField};
    use oxideterm_connections::SaveLocalTerminalProfileRequest;

    #[tokio::test]
    async fn first_sync_failure_and_cancel_allow_password_retry_then_staging_requires_rotation() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for status in [
                "403 Forbidden",
                "404 Not Found",
                "404 Not Found",
                "404 Not Found",
                "404 Not Found",
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    let size = stream.read(&mut buffer).await.unwrap();
                    assert!(size > 0);
                    request.extend_from_slice(&buffer[..size]);
                }
                let header = String::from_utf8_lossy(&request);
                assert!(header.starts_with("PROPFIND ") || header.starts_with("GET "));
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            }
        });
        let directory = std::env::temp_dir().join(format!(
            "oxide-sync-password-retry-{}",
            uuid::Uuid::new_v4()
        ));
        let mut connections = ConnectionStore::load(directory.join("connections.json")).unwrap();
        let forwards = ForwardingRegistry::new_with_store(
            oxideterm_forwarding::SavedForwardStore::load(directory.join("forwards.json")).unwrap(),
        );
        let mut settings_store =
            SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
        let settings = CloudSyncSettings {
            backend_type: BackendType::Webdav,
            auth_mode: crate::AuthMode::None,
            endpoint,
            namespace: "password-retry".into(),
            ..Default::default()
        };
        let service = CloudSyncOperationService::new();
        let mut provider = crate::sync_v3::tests::Secrets::default();
        for (attempt, password) in ["first-password", "second-password", "third-password"]
            .into_iter()
            .enumerate()
        {
            provider
                .store_secret(secret_keys::SYNC_PASSWORD, Some(password))
                .unwrap();
            let result = service
                .prepare_sync(
                    &mut connections,
                    &forwards,
                    &mut settings_store,
                    &settings,
                    &mut provider,
                    Default::default(),
                    Default::default(),
                )
                .await;
            if attempt == 0 {
                assert!(result.unwrap_err().to_string().contains("403"));
            } else {
                let prepared = result.unwrap();
                let summary = prepared.summary().unwrap();
                assert!(summary.first_sync && !summary.has_remote);
                drop(prepared);
            }
            assert_eq!(
                CloudSyncOperationService::local_sync_password_requires_rotation(
                    settings_store.path(),
                    &settings,
                    &mut provider,
                    "replacement-password",
                )
                .unwrap(),
                None,
                "failed or cancelled preparation must not bind the password"
            );
        }
        tokio::time::timeout(std::time::Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();

        let store = open_replica(settings_store.path(), &settings, &mut provider).unwrap();
        let mut local = LocalReplica::new();
        store
            .bind_sync_password(&mut local, "third-password")
            .unwrap();
        store
            .stage_publication(
                &mut local,
                &OxideBatchEncryptionContext::new("third-password").unwrap(),
            )
            .unwrap();
        let pending = local.pending.clone().unwrap();
        drop(store);
        for (password, expected) in [("third-password", false), ("replacement-password", true)] {
            assert_eq!(
                CloudSyncOperationService::local_sync_password_requires_rotation(
                    settings_store.path(),
                    &settings,
                    &mut provider,
                    password,
                )
                .unwrap(),
                Some(expected)
            );
        }
        let store = open_replica(settings_store.path(), &settings, &mut provider).unwrap();
        let persisted = store.load().unwrap().unwrap().pending.unwrap();
        assert_eq!(persisted.path, pending.path);
        assert_eq!(persisted.bytes, pending.bytes);
        drop(store);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn first_sync_directions_keep_cloud_settings_and_local_defaults_distinct() {
        for direction in [
            SyncDirection::Download,
            SyncDirection::Merge,
            SyncDirection::Upload,
        ] {
            let directory =
                std::env::temp_dir().join(format!("oxide-sync-join-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&directory).unwrap();
            let mut connections =
                ConnectionStore::load(directory.join("connections.json")).unwrap();
            let forwards = ForwardingRegistry::new_with_store(
                oxideterm_forwarding::SavedForwardStore::load(directory.join("forwards.json"))
                    .unwrap(),
            );
            let mut settings =
                SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
            settings.settings_mut().general.language = oxideterm_settings::Language::FrFr;
            settings.save().unwrap();
            let scope = crate::SyncScope {
                sync_app_settings: true,
                app_settings_sections: vec!["appearance".into(), "terminalAppearance".into()],
                ..Default::default()
            };
            let view =
                ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
            let mut source = SettingsStore::load_from_path(directory.join("source.json")).unwrap();
            source.settings_mut().appearance.theme = "github-dark".into();
            source.settings_mut().terminal.font_size = 20;
            let remote_view =
                ConfigurationView::collect(&connections, &forwards, &source, &scope).unwrap();
            let mut local = LocalReplica::new();
            let selected = view.selected(std::iter::empty(), &scope, &Default::default());
            let mut local_replica = SyncReplica::new(local.writer);
            local_replica
                .capture_local(&SyncValues::new(), &view.values, &selected)
                .unwrap();
            local.snapshot = local_replica.snapshot();
            local.effective = view.values.clone();
            let writer = uuid::Uuid::new_v4();
            let mut remote = SyncReplica::new(writer);
            remote
                .capture_local(&SyncValues::new(), &remote_view.values, &selected)
                .unwrap();
            let pending = PublishedReplica::encode(
                writer,
                1,
                remote.snapshot(),
                &OxideBatchEncryptionContext::new("fixture-password").unwrap(),
            )
            .unwrap();
            let id = PublicationId::parse(&pending.path).unwrap();
            let published = PublishedReplica::decode(
                &id,
                &pending.bytes,
                &mut OxideBatchDecryptionContext::new("fixture-password").unwrap(),
            )
            .unwrap();
            let store = ReplicaStore::open(
                &directory.join("replica"),
                &mut crate::sync_v3::tests::Secrets::default(),
            )
            .unwrap();
            let service = CloudSyncOperationService::new();
            let mut prepared = PreparedSync {
                _permit: service
                    .guard
                    .begin(CloudSyncOperationKind::Upload, false)
                    .unwrap()
                    .unwrap(),
                store,
                local,
                remote: Some(published.snapshot),
                observed: vec![id],
                upgrade: None,
                backend: service.backend,
                settings: CloudSyncSettings::default(),
                secrets: CloudSyncSecrets::default(),
                scope: scope.clone(),
                filter: Default::default(),
                recovered: false,
                resolutions: Vec::new(),
                preview_values: view.values,
                direction: SyncDirection::Merge,
            };
            let (plan, previews) = prepared.preview().unwrap();
            for (index, conflict) in plan.conflicts.iter().enumerate() {
                let preview = &previews[index];
                let current = preview.current.unwrap();
                let (local, remote) = match conflict.field.resource.id.as_str() {
                    "appearance" => ("default", "github-dark"),
                    "terminalAppearance" => ("14", "20"),
                    id => panic!("unexpected conflict: {id}"),
                };
                assert_eq!(preview.candidates[current].as_deref().unwrap(), local);
                assert_eq!(preview.candidates[1 - current].as_deref().unwrap(), remote);
            }
            assert_eq!(
                plan.conflicts
                    .iter()
                    .map(|conflict| (
                        conflict.field.resource.id.clone(),
                        conflict.field.group.clone()
                    ))
                    .collect::<BTreeSet<_>>(),
                BTreeSet::from([
                    (
                        "appearance".into(),
                        r#"setting:["appearance","theme"]"#.into()
                    ),
                    (
                        "terminalAppearance".into(),
                        r#"setting:["terminal","fontSize"]"#.into()
                    ),
                ]),
                "a fresh device's defaults must not silently win"
            );
            let before = std::fs::read(directory.join("settings.json")).unwrap();
            prepared.set_direction(direction);
            let summary = prepared.summary().unwrap();
            assert!(summary.first_sync && summary.has_remote);
            assert_eq!(
                summary.conflicts.len(),
                if direction == SyncDirection::Merge {
                    2
                } else {
                    0
                }
            );
            assert_eq!(
                std::fs::read(directory.join("settings.json")).unwrap(),
                before,
                "preview must not modify local configuration"
            );
            let applied = prepared
                .apply(&mut connections, &forwards, &mut settings)
                .unwrap();
            let persisted = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
            assert_eq!(
                persisted.settings().general.language,
                oxideterm_settings::Language::FrFr
            );
            if direction == SyncDirection::Download {
                assert_eq!(persisted.settings().appearance.theme, "github-dark");
                assert_eq!(persisted.settings().terminal.font_size, 20);
                assert!(!applied.local.needs_publication());
                // A later normal sync starts from the adopted cloud baseline, not fresh defaults.
                let current =
                    ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
                let mut replica =
                    SyncReplica::load(applied.local.snapshot.clone(), applied.local.writer)
                        .unwrap();
                replica
                    .capture_local(&applied.local.effective, &current.values, &selected)
                    .unwrap();
                assert_eq!(replica.conflicts().unwrap(), Vec::new());
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                // The download contract must hold at the public completion boundary too.
                let outcome = runtime.block_on(applied.publish()).unwrap();
                assert!(outcome.downloaded && !outcome.published && !outcome.publication_pending);
                let mut state = crate::state::CloudSyncPersistedState::default();
                crate::state_transitions::finish_causal_sync_state(
                    &mut state,
                    &outcome,
                    "2026-10-13T00:00:00Z".into(),
                );
                assert!(state.remote_exists && !state.local_dirty);
            } else {
                assert_eq!(persisted.settings().appearance.theme, "default");
                assert_eq!(persisted.settings().terminal.font_size, 14);
                assert_eq!(
                    applied.outcome.conflicts.len(),
                    if direction == SyncDirection::Merge {
                        2
                    } else {
                        0
                    }
                );
                if direction == SyncDirection::Upload {
                    let replica =
                        SyncReplica::load(applied.local.snapshot.clone(), applied.local.writer)
                            .unwrap();
                    let value = replica.materialize(&SyncValues::new(), &selected).unwrap();
                    assert_eq!(
                        value[&SyncField {
                            resource: SyncResource {
                                kind: ResourceKind::AppSettings,
                                id: "appearance".into()
                            },
                            group: r#"setting:["appearance","theme"]"#.into()
                        }]
                            .decode::<String>()
                            .unwrap(),
                        "default"
                    );
                }
                drop(applied);
            }
            std::fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn created_gist_keeps_pending_history_when_configuration_gains_its_id() {
        let directory =
            std::env::temp_dir().join(format!("oxide-gist-bootstrap-{}", uuid::Uuid::new_v4()));
        let settings_path = directory.join("settings.json");
        let mut provider = crate::sync_v3::tests::Secrets::default();
        let mut config = CloudSyncSettings {
            backend_type: BackendType::GithubGist,
            namespace: "personal".into(),
            ..Default::default()
        };
        let store = open_replica(&settings_path, &config, &mut provider).unwrap();
        let mut local = LocalReplica::new();
        let writer = local.writer;
        local.created_gist_id = Some("created-gist".into());
        local.next_sequence = 7;
        let path = format!("sync-v3/{writer}/6-{:x}.oxide", Sha256::digest([4, 2, 7]));
        local.pending = Some(crate::sync_v3::PendingPublication {
            path: path.clone(),
            bytes: vec![4, 2, 7],
        });
        store.save(&local).unwrap();
        drop(store);
        config.git_repository = "created-gist".into();
        let store = open_replica(&settings_path, &config, &mut provider).unwrap();
        let reopened = store.load().unwrap().unwrap();
        assert_eq!(reopened.writer, writer);
        assert_eq!(reopened.next_sequence, 7);
        let pending = reopened.pending.unwrap();
        assert_eq!(
            (pending.path.as_str(), pending.bytes.as_slice()),
            (path.as_str(), [4, 2, 7].as_slice())
        );
        drop(store);
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn prepared_publication(
        store: ReplicaStore,
        local: LocalReplica,
        pending: &crate::sync_v3::PendingPublication,
        scope: crate::SyncScope,
        preview_values: SyncValues,
    ) -> PreparedSync {
        let id = PublicationId::parse(&pending.path).unwrap();
        let published = PublishedReplica::decode(
            &id,
            &pending.bytes,
            &mut OxideBatchDecryptionContext::new("fixture-password").unwrap(),
        )
        .unwrap();
        let service = CloudSyncOperationService::new();
        PreparedSync {
            _permit: service
                .guard
                .begin(CloudSyncOperationKind::Upload, false)
                .unwrap()
                .unwrap(),
            store,
            local,
            remote: Some(published.snapshot),
            upgrade: None,
            observed: vec![id],
            backend: service.backend,
            settings: CloudSyncSettings::default(),
            secrets: CloudSyncSecrets::default(),
            scope,
            filter: Default::default(),
            recovered: false,
            resolutions: Vec::new(),
            preview_values,
            direction: SyncDirection::Merge,
        }
    }

    #[test]
    fn shared_login_deletion_retries_after_local_discovery_unbinds() {
        let directory =
            std::env::temp_dir().join(format!("oxide-sync-discovery-{}", uuid::Uuid::new_v4()));
        let mut connections = ConnectionStore::load(directory.join("connections.json")).unwrap();
        let login = connections
            .save_ssh_login_credential(None, "Fleet", oxideterm_connections::SavedAuth::Agent, None)
            .unwrap();
        let forwards = ForwardingRegistry::new_with_store(
            oxideterm_forwarding::SavedForwardStore::load(directory.join("forwards.json")).unwrap(),
        );
        let mut settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
        let scope = crate::SyncScope::default();
        let view = ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
        let resource = SyncResource {
            kind: ResourceKind::SshLoginCredential,
            id: login.id.clone(),
        };
        let selected = BTreeSet::from([resource.clone()]);
        let mut local = LocalReplica::new();
        let mut replica = SyncReplica::new(local.writer);
        replica
            .capture_local(&SyncValues::new(), &view.values, &selected)
            .unwrap();
        local.snapshot = replica.snapshot();
        local.effective = view.values.clone();
        let writer = uuid::Uuid::new_v4();
        let mut remote = SyncReplica::load(local.snapshot.clone(), writer).unwrap();
        let mut removed = view.values.clone();
        removed.retain(|f, _| f.resource != resource);
        remote
            .capture_local(&view.values, &removed, &selected)
            .unwrap();
        let pending = PublishedReplica::encode(
            writer,
            1,
            remote.snapshot(),
            &OxideBatchEncryptionContext::new("fixture-password").unwrap(),
        )
        .unwrap();
        let mut secrets = crate::sync_v3::tests::Secrets::default();
        let store = ReplicaStore::open(&directory.join("replica"), &mut secrets).unwrap();
        store.save(&local).unwrap();
        let prepared =
            prepared_publication(store, local, &pending, scope.clone(), view.values.clone());

        let mut editor = SettingsStore::load_from_path(settings.path()).unwrap();
        let mut source = oxideterm_settings::DiscoverySource {
            id: "inventory".into(),
            enabled: false,
            ..Default::default()
        };
        source.ssh_preferences.shared_credential_id = Some(login.id.clone());
        editor.replace_discovery_sources(vec![source]).unwrap();
        let error = prepared
            .apply(&mut connections, &forwards, &mut settings)
            .err()
            .expect("discovery binding blocks deletion");
        assert_eq!(error.to_string(), "sync_ssh_login_in_use");
        assert_eq!(
            ConnectionStore::load(directory.join("connections.json"))
                .unwrap()
                .ssh_login_credential(&login.id),
            Some(&login)
        );
        let store = ReplicaStore::open(&directory.join("replica"), &mut secrets).unwrap();
        let persisted = store.load().unwrap().unwrap();
        assert!(persisted.observed.is_empty());
        assert_eq!(persisted.effective, view.values);
        editor.replace_discovery_sources(vec![]).unwrap();
        let retry = prepared_publication(store, persisted, &pending, scope, view.values);
        let applied = retry
            .apply(&mut connections, &forwards, &mut settings)
            .unwrap();
        let id = PublicationId::parse(&pending.path).unwrap();
        assert_eq!(applied.local.observed.get(&id.writer), Some(&id));
        assert!(
            ConnectionStore::load(directory.join("connections.json"))
                .unwrap()
                .ssh_login_credential(&login.id)
                .is_none()
        );
        drop(applied);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn apply_merges_live_owner_edits_and_preserves_excluded_settings() {
        let directory =
            std::env::temp_dir().join(format!("oxide-sync-apply-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut connections = ConnectionStore::load(directory.join("connections.json")).unwrap();
        connections
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                pre_connect_command: None,
                id: Some("terminal".into()),
                name: "Original".into(),
                cwd: Some("/original".into()),
                ..Default::default()
            })
            .unwrap();
        let forwards = ForwardingRegistry::new_with_store(
            oxideterm_forwarding::SavedForwardStore::load(directory.join("forwards.json")).unwrap(),
        );
        let mut settings = SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
        let scope = crate::SyncScope {
            app_settings_sections: vec!["localTerminal".into()],
            ..Default::default()
        };
        let view = ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
        let resource = SyncResource {
            kind: ResourceKind::LocalTerminal,
            id: "terminal".into(),
        };
        let settings_resource = SyncResource {
            kind: ResourceKind::AppSettings,
            id: "localTerminal".into(),
        };
        let selected = BTreeSet::from([resource.clone(), settings_resource.clone()]);
        let mut local = LocalReplica::new();
        let mut document = SyncReplica::load(local.snapshot.clone(), local.writer).unwrap();
        document
            .capture_local(&SyncValues::new(), &view.values, &selected)
            .unwrap();
        local.snapshot = document.snapshot();
        local.effective = view.values.clone();
        let mut remote = SyncReplica::load(local.snapshot.clone(), uuid::Uuid::new_v4()).unwrap();
        let mut remote_values = view.values.clone();
        remote_values.insert(
            SyncField {
                resource,
                group: "name".into(),
            },
            FieldValue::encode(&"Remote name").unwrap(),
        );
        remote_values.insert(
            SyncField {
                resource: settings_resource,
                group: r#"setting:["localTerminal","customEnvVars","PRIVATE_TOKEN"]"#.into(),
            },
            FieldValue::encode(&"remote-sensitive-fixture").unwrap(),
        );
        remote
            .capture_local(&view.values, &remote_values, &selected)
            .unwrap();
        let encryption = OxideBatchEncryptionContext::new("fixture-password").unwrap();
        let pending =
            PublishedReplica::encode(uuid::Uuid::new_v4(), 1, remote.snapshot(), &encryption)
                .unwrap();
        let store = ReplicaStore::open(
            &directory.join("replica"),
            &mut crate::sync_v3::tests::Secrets::default(),
        )
        .unwrap();
        store.save(&local).unwrap();
        let prepared =
            prepared_publication(store, local, &pending, scope.clone(), view.values.clone());
        assert_eq!(prepared.summary().unwrap().changed_fields, 1);
        let plan = prepared.plan_apply().unwrap();
        // The live owner changes after planning but before the commit.
        connections
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                pre_connect_command: None,
                id: Some("terminal".into()),
                name: "Original".into(),
                cwd: Some("/during-download".into()),
                ..Default::default()
            })
            .unwrap();
        let before_settings = serde_json::to_value(settings.settings()).unwrap();
        let ApplyDecision::Replan(prepared) = plan
            .commit(&mut connections, &forwards, &mut settings)
            .unwrap()
        else {
            panic!("stale plan overwrote a live edit");
        };
        assert!(!directory.join("replica/recovery.oxide").exists());
        let ApplyDecision::Committed(commit) = prepared
            .plan_apply()
            .unwrap()
            .commit(&mut connections, &forwards, &mut settings)
            .unwrap()
        else {
            panic!("unchanged owner should commit the rebased plan");
        };
        let applied = commit.finish().unwrap();
        assert!(applied.outcome.applied);
        assert!(applied.outcome.conflicts.is_empty());
        let persisted = ConnectionStore::load(directory.join("connections.json")).unwrap();
        assert_eq!(persisted.local_terminal_profiles()[0].name, "Remote name");
        assert_eq!(
            persisted.local_terminal_profiles()[0].cwd.as_deref(),
            Some("/during-download")
        );
        assert_eq!(
            serde_json::to_value(settings.settings()).unwrap(),
            before_settings
        );
        let saved = ConfigurationView::collect(&connections, &forwards, &settings, &scope).unwrap();
        for (field, value) in &applied.local.effective {
            assert_eq!(
                saved.values.get(field),
                Some(value),
                "applied field changed during persistence: {field:?}"
            );
        }
        assert!(!directory.join("replica/recovery.oxide").exists());
        connections
            .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
                pre_connect_command: None,
                id: Some("terminal".into()),
                name: "Edited during upload".into(),
                cwd: Some("/during-download".into()),
                ..Default::default()
            })
            .unwrap();
        let mut state = crate::state::CloudSyncPersistedState::default();
        crate::state_transitions::finish_causal_sync_state(
            &mut state,
            &applied.outcome,
            "2026-10-01T00:00:00Z".into(),
        );
        let after = build_local_snapshot(
            &connections,
            &forwards,
            &settings,
            state.last_synced_structured_state.as_ref(),
            None,
        )
        .unwrap();
        assert!(
            after.dirty.dirty_sections.connections,
            "editing during publication must remain unsynchronized"
        );
        drop(applied);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
