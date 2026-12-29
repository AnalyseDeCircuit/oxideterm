// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use fs2::FileExt;
use oxideterm_atomic_file::{durable_remove, durable_write};
use oxideterm_connections::oxide_file::{
    OxideDocumentKind, open_local_oxide_document, seal_local_oxide_document,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{PublicationId, PublishedReplica, ReplicaSnapshot, SyncReplica, SyncValues};
use crate::secrets::{CloudSyncSecretProvider, SecretReadMode};

#[derive(Clone, Serialize, Deserialize)]
pub struct PendingPublication {
    pub path: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LocalReplica {
    schema: u32,
    pub writer: Uuid,
    pub snapshot: ReplicaSnapshot,
    pub effective: SyncValues,
    pub next_sequence: u64,
    pub pending: Option<PendingPublication>,
    published_document: Option<String>,
    pending_document: Option<String>,
    pub observed: std::collections::BTreeMap<Uuid, PublicationId>,
    publications: Vec<(PublicationId, i64)>,
    sync_password_tag: Option<Vec<u8>>,
    pub legacy_imported: bool,
    pub created_gist_id: Option<String>,
    pub pending_password_change: Option<crate::CloudSyncSettings>,
}

impl LocalReplica {
    pub fn new() -> Self {
        let writer = Uuid::new_v4();
        Self {
            schema: 3,
            writer,
            snapshot: SyncReplica::new(writer).snapshot(),
            effective: SyncValues::new(),
            next_sequence: 1,
            pending: None,
            published_document: None,
            pending_document: None,
            observed: Default::default(),
            publications: Vec::new(),
            sync_password_tag: None,
            legacy_imported: false,
            created_gist_id: None,
            pending_password_change: None,
        }
    }

    pub fn needs_publication(&self) -> bool {
        self.pending.is_some()
            || self.published_document.as_ref() != Some(&self.snapshot.document_digest())
    }

    pub fn request_publication(&mut self) {
        self.published_document = None;
    }

    /// A newly joined device adopts cloud history without publishing its defaults.
    pub(crate) fn accept_download(&mut self) {
        self.published_document = Some(self.snapshot.document_digest());
    }

    pub fn superseded_publications(&self, now_ms: i64) -> Vec<PublicationId> {
        // A V3 reader still needs this writer's last compatible causal history.
        let last_v3 = self.publications.iter().rev().find_map(|(id, _)| {
            (id.writer == self.writer && id.schema == super::publication::PublicationSchema::V3)
                .then_some(id)
        });
        let retained = self.publications.len().saturating_sub(5);
        self.publications
            .iter()
            .take(retained)
            .filter(|(id, time)| {
                id.writer == self.writer
                    && Some(id) != last_v3
                    && now_ms.saturating_sub(*time) > 24 * 60 * 60 * 1000
            })
            .map(|(id, _)| id.clone())
            .collect()
    }
}

impl Default for LocalReplica {
    fn default() -> Self {
        Self::new()
    }
}

/// Holding the store holds the process lock. The native/portable secret provider
/// owns the persistent key; only a zeroizing copy lives for this operation.
pub struct ReplicaStore {
    directory: PathBuf,
    key: Zeroizing<[u8; 32]>,
    _lock: File,
}

impl ReplicaStore {
    fn password_mac(&self, password: &str) -> Result<hmac::Hmac<sha2::Sha256>> {
        use hmac::{Hmac, Mac};
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(self.key.as_slice())
            .map_err(|_| anyhow::anyhow!("Invalid local sync key"))?;
        mac.update(b"oxide-sync-v3-password");
        mac.update(password.as_bytes());
        Ok(mac)
    }

    pub fn sync_password_requires_rotation(
        &self,
        record: &LocalReplica,
        password: &str,
    ) -> Result<bool> {
        use hmac::Mac;
        // Staged uploads can already exist remotely even if acknowledgement failed.
        // Downloaded history also belongs to the existing namespace's password.
        let bound = record.pending.is_some()
            || record.next_sequence > 1
            || !record.observed.is_empty()
            || record.published_document.is_some()
            || record.legacy_imported
            || record.pending_password_change.is_some();
        if !bound {
            return Ok(false);
        }
        match &record.sync_password_tag {
            Some(tag) => Ok(self.password_mac(password)?.verify_slice(tag).is_err()),
            None => Ok(false),
        }
    }

    pub fn bind_sync_password(&self, record: &mut LocalReplica, password: &str) -> Result<()> {
        use hmac::Mac;
        if self.sync_password_requires_rotation(record, password)? {
            bail!("sync_password_mismatch");
        }
        // Preparation remains cancellable; apply/staging persists this with the data it protects.
        record.sync_password_tag = Some(
            self.password_mac(password)?
                .finalize()
                .into_bytes()
                .to_vec(),
        );
        Ok(())
    }

    pub(super) fn read_recovery(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let bytes = match fs::read(self.directory.join("recovery.oxide")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("Cannot read cloud sync recovery record"),
        };
        Ok(Some(open_local_oxide_document(
            &bytes,
            OxideDocumentKind::Recovery,
            &self.key,
        )?))
    }

    pub(super) fn write_recovery(&self, plaintext: &[u8]) -> Result<()> {
        let bytes = seal_local_oxide_document(OxideDocumentKind::Recovery, plaintext, &self.key)?;
        durable_write(&self.directory.join("recovery.oxide"), &bytes)
            .context("Cannot persist cloud sync recovery record")
    }

    pub(super) fn clear_recovery(&self) -> Result<()> {
        durable_remove(&self.directory.join("recovery.oxide"))
            .context("Cannot remove completed cloud sync recovery record")
    }

    pub fn open(directory: &Path, secrets: &mut impl CloudSyncSecretProvider) -> Result<Self> {
        fs::create_dir_all(directory).context("Cannot create cloud sync replica directory")?;
        let directory = directory
            .canonicalize()
            .context("Cannot locate cloud sync replica directory")?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("replica.lock"))
            .context("Cannot open cloud sync lock")?;
        lock.try_lock_exclusive()
            .context("Cloud sync replica is already in use")?;
        // The reference travels with the replica so moving a portable data
        // directory does not change which protected key it owns.
        let reference_path = directory.join("local-key-id");
        let (key_id, new_reference) = match fs::read_to_string(&reference_path) {
            Ok(reference) => (
                Uuid::parse_str(reference.trim())
                    .map_err(|_| anyhow::anyhow!("Invalid cloud sync key reference"))?,
                false,
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if contains_encrypted_state(&directory)? {
                    bail!("Cloud sync key reference is missing; existing replica was preserved");
                }
                (Uuid::new_v4(), true)
            }
            Err(error) => return Err(error).context("Cannot read cloud sync key reference"),
        };
        let account = format!("sync-v3-local-key-{key_id}");
        let secret = secrets.get_secret(&account, SecretReadMode::Prompt)?;
        let key = if let Some(secret) = secret {
            let decoded = Zeroizing::new(
                STANDARD
                    .decode(secret.as_bytes())
                    .map_err(|_| anyhow::anyhow!("Invalid cloud sync local key"))?,
            );
            Zeroizing::new(
                decoded
                    .as_slice()
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("Invalid cloud sync local key"))?,
            )
        } else {
            if contains_encrypted_state(&directory)? {
                bail!("Cloud sync local key is unavailable; existing replica was preserved");
            }
            let mut key = Zeroizing::new([0; 32]);
            rand::rngs::OsRng.fill_bytes(key.as_mut());
            let encoded = Zeroizing::new(STANDARD.encode(key.as_slice()));
            secrets.store_secret(&account, Some(encoded.as_str()))?;
            key
        };
        if new_reference {
            durable_write(&reference_path, key_id.to_string().as_bytes())
                .context("Cannot persist cloud sync key reference")?;
        }
        Ok(Self {
            directory,
            key,
            _lock: lock,
        })
    }

    pub fn load(&self) -> Result<Option<LocalReplica>> {
        let bytes = match fs::read(self.directory.join("replica.oxide")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("Cannot read cloud sync replica"),
        };
        let plaintext =
            open_local_oxide_document(&bytes, OxideDocumentKind::LocalReplica, &self.key)?;
        let record: LocalReplica = rmp_serde::from_slice(&plaintext)
            .map_err(|_| anyhow::anyhow!("Invalid encrypted cloud sync replica"))?;
        validate_record(&record)?;
        Ok(Some(record))
    }

    pub fn save(&self, record: &LocalReplica) -> Result<()> {
        self.persist_encoded(&self.encode_record(record)?)
    }

    pub(crate) fn encode_record(&self, record: &LocalReplica) -> Result<Vec<u8>> {
        validate_record(record)?;
        let plaintext = Zeroizing::new(
            rmp_serde::to_vec_named(record)
                .map_err(|_| anyhow::anyhow!("Cannot encode cloud sync replica"))?,
        );
        let bytes =
            seal_local_oxide_document(OxideDocumentKind::LocalReplica, &plaintext, &self.key)?;
        Ok(bytes)
    }

    pub(crate) fn persist_encoded(&self, bytes: &[u8]) -> Result<()> {
        durable_write(&self.directory.join("replica.oxide"), bytes)
            .context("Cannot persist cloud sync replica")
    }

    pub fn stage_publication(
        &self,
        record: &mut LocalReplica,
        context: &oxideterm_connections::oxide_file::OxideBatchEncryptionContext,
    ) -> Result<()> {
        if record.pending.is_some() {
            return Ok(());
        }
        let next_sequence = record
            .next_sequence
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("Cloud sync publication sequence exhausted"))?;
        let pending = PublishedReplica::encode(
            record.writer,
            record.next_sequence,
            record.snapshot.clone(),
            context,
        )?;
        let previous_document = record
            .pending_document
            .replace(record.snapshot.document_digest());
        record.next_sequence = next_sequence;
        record.pending = Some(pending);
        if let Err(error) = self.save(record) {
            record.next_sequence -= 1;
            record.pending = None;
            record.pending_document = previous_document;
            return Err(error);
        }
        Ok(())
    }

    pub fn confirm_publication(&self, record: &mut LocalReplica, path: &str) -> Result<()> {
        if record
            .pending
            .as_ref()
            .is_none_or(|pending| pending.path != path)
        {
            bail!("Cloud sync acknowledgement does not match the pending publication");
        }
        let id = PublicationId::parse(path)?;
        // Roll back only the acknowledgement metadata; keep the exact encrypted bytes for retry.
        let pending = record.pending.take();
        let published = std::mem::replace(
            &mut record.published_document,
            record.pending_document.take(),
        );
        let previous = record.observed.insert(record.writer, id.clone());
        record
            .publications
            .push((id, chrono::Utc::now().timestamp_millis()));
        if let Err(error) = self.save(record) {
            record.publications.pop();
            if let Some(previous) = previous {
                record.observed.insert(record.writer, previous);
            } else {
                record.observed.remove(&record.writer);
            }
            record.pending_document = std::mem::replace(&mut record.published_document, published);
            record.pending = pending;
            return Err(error);
        }
        Ok(())
    }

    pub fn confirm_removal(&self, record: &mut LocalReplica, id: &PublicationId) -> Result<()> {
        if id.writer != record.writer {
            bail!("Cannot remove another device's publication");
        }
        let previous = record.publications.clone();
        record
            .publications
            .retain(|(publication, _)| publication != id);
        if let Err(error) = self.save(record) {
            record.publications = previous;
            return Err(error);
        }
        Ok(())
    }
}

fn contains_encrypted_state(directory: &Path) -> Result<bool> {
    for entry in fs::read_dir(directory)? {
        if entry?
            .path()
            .extension()
            .is_some_and(|extension| extension == "oxide")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn validate_record(record: &LocalReplica) -> Result<()> {
    if record.schema != 3 || record.writer.is_nil() || record.next_sequence == 0 {
        bail!("Invalid cloud sync local replica identity");
    }
    record.snapshot.validate()?;
    if let Some(pending) = &record.pending {
        let id = PublicationId::parse(&pending.path)?;
        if id.writer != record.writer
            || id.sequence.checked_add(1) != Some(record.next_sequence)
            || super::model::content_digest(&pending.bytes) != id.digest
        {
            bail!("Invalid cloud sync pending publication");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_login_publication_cleanup_preserves_the_last_v3_snapshot() {
        let mut record = LocalReplica::new();
        for (index, suffix) in [
            ".oxide",
            ".oxide",
            ".oxide-v4",
            ".oxide-v4",
            ".oxide-v4",
            ".oxide-v4",
            ".oxide-v4",
            ".oxide-v4",
        ]
        .into_iter()
        .enumerate()
        {
            let path = format!(
                "sync-v3/{}/{}-{}{suffix}",
                record.writer,
                index + 1,
                "a".repeat(64)
            );
            record
                .publications
                .push((PublicationId::parse(&path).unwrap(), 0));
        }
        let removable = record
            .superseded_publications(i64::MAX)
            .into_iter()
            .map(|id| id.sequence)
            .collect::<Vec<_>>();
        assert_eq!(removable, [1, 3]);
    }
}
