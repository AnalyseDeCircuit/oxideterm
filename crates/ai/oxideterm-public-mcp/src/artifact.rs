use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom, Write},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use parking_lot::Mutex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use zeroize::Zeroizing;

use crate::handles::{ArtifactRef, ClientRef};

const ARTIFACT_TTL: Duration = Duration::from_secs(15 * 60);
const ARTIFACT_CAPACITY: usize = 256;
const ARTIFACT_CAPACITY_PER_CLIENT: usize = 64;
const ARTIFACT_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const ARTIFACT_BYTES_PER_CLIENT: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ArtifactProjection {
    pub artifact_ref: ArtifactRef,
    pub size: u64,
    pub digest: String,
    pub media_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub expires_at_ms: u128,
}

pub struct ArtifactPage {
    pub projection: ArtifactProjection,
    pub offset: u64,
    pub bytes: Zeroizing<Vec<u8>>,
    pub next_offset: Option<u64>,
}

pub struct ArtifactContent {
    pub projection: ArtifactProjection,
    pub bytes: Zeroizing<Vec<u8>>,
}

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("the temporary artifact store is unavailable")]
    Unavailable,
    #[error("the artifact store capacity has been reached")]
    CapacityReached,
    #[error("the artifact is not available to this client")]
    NotFound,
    #[error("the requested artifact range is invalid")]
    InvalidRange,
    #[error("the artifact exceeds the supported size for this operation")]
    TooLarge,
    #[error("the artifact name is invalid")]
    InvalidName,
    #[error("the artifact media type is invalid")]
    InvalidMediaType,
    #[error("failed to write temporary artifact data: {0}")]
    Write(std::io::Error),
    #[error("failed to read temporary artifact data: {0}")]
    Read(std::io::Error),
}

struct ArtifactRecord {
    client_ref: ClientRef,
    projection: ArtifactProjection,
    private_path: tempfile::TempPath,
    expires_at: Instant,
}

struct ArtifactState {
    root: Option<TempDir>,
    records: HashMap<ArtifactRef, Arc<ArtifactRecord>>,
    pending: HashMap<ArtifactRef, (ClientRef, u64)>,
    total_bytes: u64,
}

pub struct ArtifactStore {
    state: Mutex<ArtifactState>,
}

struct Reservation<'a> {
    store: &'a ArtifactStore,
    id: ArtifactRef,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.store.state.lock().pending.remove(&self.id);
    }
}

/// The file remains private until its caller has rechecked delivery permissions.
pub struct PreparedArtifact<'a> {
    reservation: Reservation<'a>,
    record: ArtifactRecord,
}

impl PreparedArtifact<'_> {
    pub fn publish(self) -> Result<ArtifactProjection, ArtifactError> {
        let Self {
            reservation,
            record,
        } = self;
        let mut state = reservation.store.state.lock();
        if state.pending.remove(&reservation.id).is_none() {
            return Err(ArtifactError::NotFound);
        }
        let projection = record.projection.clone();
        state.total_bytes += projection.size;
        state
            .records
            .insert(reservation.id.clone(), Arc::new(record));
        Ok(projection)
    }
}
impl ArtifactStore {
    pub fn new() -> Self {
        // A failed temporary directory creation disables artifacts without weakening the
        // boundary to an in-memory or caller-selected path fallback.
        let root = tempfile::Builder::new()
            .prefix("oxideterm-public-mcp-")
            .tempdir()
            .ok();
        Self {
            state: Mutex::new(ArtifactState {
                root,
                records: HashMap::new(),
                pending: HashMap::new(),
                total_bytes: 0,
            }),
        }
    }

    pub fn stage(
        &self,
        client_ref: ClientRef,
        bytes: &[u8],
        media_type: String,
        name: Option<String>,
    ) -> Result<ArtifactProjection, ArtifactError> {
        self.prepare(client_ref, bytes, media_type, name)?.publish()
    }

    pub fn prepare(
        &self,
        client_ref: ClientRef,
        bytes: &[u8],
        media_type: String,
        name: Option<String>,
    ) -> Result<PreparedArtifact<'_>, ArtifactError> {
        validate_media_type(&media_type)?;
        if let Some(name) = name.as_deref() {
            validate_name(name)?;
        }

        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.expire();
        let mut state = self.state.lock();
        let root_path = state
            .root
            .as_ref()
            .map(|root| root.path().to_owned())
            .ok_or(ArtifactError::Unavailable)?;
        enforce_capacity(&state, &client_ref, size)?;

        let artifact_ref = ArtifactRef::new();
        state
            .pending
            .insert(artifact_ref.clone(), (client_ref.clone(), size));
        drop(state);
        let reservation = Reservation {
            store: self,
            id: artifact_ref.clone(),
        };
        let mut file = tempfile::NamedTempFile::new_in(root_path).map_err(ArtifactError::Write)?;
        file.write_all(bytes).map_err(ArtifactError::Write)?;
        let private_path = file.into_temp_path();
        let digest = hex_digest(bytes);
        let expires_at = Instant::now() + ARTIFACT_TTL;
        let projection = ArtifactProjection {
            artifact_ref: artifact_ref.clone(),
            size,
            digest,
            media_type,
            name,
            expires_at_ms: unix_time_ms() + ARTIFACT_TTL.as_millis(),
        };
        Ok(PreparedArtifact {
            reservation,
            record: ArtifactRecord {
                client_ref,
                projection,
                private_path,
                expires_at,
            },
        })
    }

    pub fn read(
        &self,
        client_ref: &ClientRef,
        artifact_ref: &ArtifactRef,
        offset: u64,
        length: u32,
    ) -> Result<ArtifactPage, ArtifactError> {
        let record = self
            .live_record(client_ref, artifact_ref)
            .ok_or(ArtifactError::NotFound)?;
        if offset > record.projection.size {
            return Err(ArtifactError::InvalidRange);
        }
        let remaining = record.projection.size - offset;
        let read_length = remaining.min(u64::from(length));
        let buffer_length =
            usize::try_from(read_length).map_err(|_| ArtifactError::InvalidRange)?;
        let mut file = OpenOptions::new()
            .read(true)
            .open(&record.private_path)
            .map_err(ArtifactError::Read)?;
        file.seek(SeekFrom::Start(offset))
            .map_err(ArtifactError::Read)?;
        let mut bytes = Zeroizing::new(vec![0; buffer_length]);
        file.read_exact(&mut bytes).map_err(ArtifactError::Read)?;
        if !self.is_available(client_ref, artifact_ref) {
            return Err(ArtifactError::NotFound);
        }
        let next = offset.saturating_add(read_length);
        Ok(ArtifactPage {
            projection: record.projection.clone(),
            offset,
            bytes,
            next_offset: (next < record.projection.size).then_some(next),
        })
    }

    /// Reads an owned artifact for a bounded internal product operation.
    pub fn read_all(
        &self,
        client_ref: &ClientRef,
        artifact_ref: &ArtifactRef,
        maximum_size: u64,
    ) -> Result<ArtifactContent, ArtifactError> {
        let record = self
            .live_record(client_ref, artifact_ref)
            .ok_or(ArtifactError::NotFound)?;
        if record.projection.size > maximum_size {
            return Err(ArtifactError::TooLarge);
        }
        let buffer_length =
            usize::try_from(record.projection.size).map_err(|_| ArtifactError::TooLarge)?;
        let mut file = OpenOptions::new()
            .read(true)
            .open(&record.private_path)
            .map_err(ArtifactError::Read)?;
        let mut bytes = Zeroizing::new(vec![0; buffer_length]);
        file.read_exact(&mut bytes).map_err(ArtifactError::Read)?;
        if !self.is_available(client_ref, artifact_ref) {
            return Err(ArtifactError::NotFound);
        }
        Ok(ArtifactContent {
            projection: record.projection.clone(),
            bytes,
        })
    }

    pub fn revoke_client(&self, client_ref: &ClientRef) {
        let mut state = self.state.lock();
        state.pending.retain(|_, (owner, _)| owner != client_ref);
        let removed = state
            .records
            .extract_if(|_, record| &record.client_ref == client_ref)
            .map(|(_, record)| record)
            .collect::<Vec<_>>();
        state.total_bytes -= removed.iter().map(|r| r.projection.size).sum::<u64>();
        drop(state);
    }

    pub fn revoke(&self, client_ref: &ClientRef, artifact_ref: &ArtifactRef) -> bool {
        let mut state = self.state.lock();
        let Some(record) = state
            .records
            .get(artifact_ref)
            .filter(|record| &record.client_ref == client_ref)
        else {
            return false;
        };
        let private_ref = record.projection.artifact_ref.clone();
        let Some(record) = state.records.remove(&private_ref) else {
            return false;
        };
        // Individual revocation is used by resource-scoped handles such as
        // remote desktop frames without invalidating unrelated client artifacts.
        state.total_bytes -= record.projection.size;
        drop(state);
        true
    }

    /// Reports whether a client-scoped artifact is still live after TTL cleanup.
    pub fn is_available(&self, client_ref: &ClientRef, artifact_ref: &ArtifactRef) -> bool {
        self.live_record(client_ref, artifact_ref).is_some()
    }

    fn live_record(
        &self,
        client_ref: &ClientRef,
        artifact_ref: &ArtifactRef,
    ) -> Option<Arc<ArtifactRecord>> {
        self.state
            .lock()
            .records
            .get(artifact_ref)
            .filter(|record| &record.client_ref == client_ref && record.expires_at > Instant::now())
            .cloned()
    }

    /// Removes expired content independently of client traffic.
    pub fn expire(&self) {
        let now = Instant::now();
        let mut state = self.state.lock();
        let expired = state
            .records
            .extract_if(|_, record| record.expires_at <= now)
            .map(|(_, record)| record)
            .collect::<Vec<_>>();
        state.total_bytes -= expired.iter().map(|r| r.projection.size).sum::<u64>();
        drop(state);
    }
}

impl Default for ArtifactStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_revocation_cancels_only_the_owners_unpublished_files() {
        let store = ArtifactStore::new();
        let owner = ClientRef::new();
        let peer = ClientRef::new();
        let pending = store
            .prepare(owner.clone(), b"private", "text/plain".into(), None)
            .unwrap();
        let other = store
            .prepare(peer.clone(), b"other", "text/plain".into(), None)
            .unwrap();
        store.revoke_client(&owner);
        assert!(matches!(pending.publish(), Err(ArtifactError::NotFound)));
        let id = other.publish().unwrap().artifact_ref;
        assert!(matches!(
            store.read(&owner, &id, 0, 5),
            Err(ArtifactError::NotFound)
        ));
        assert_eq!(
            store.read(&peer, &id, 1, 3).unwrap().bytes.as_slice(),
            b"the"
        );
    }
}

fn enforce_capacity(
    state: &ArtifactState,
    client_ref: &ClientRef,
    incoming_bytes: u64,
) -> Result<(), ArtifactError> {
    let mut count = 0;
    let mut client_bytes = incoming_bytes;
    let mut total = state.total_bytes.saturating_add(incoming_bytes);
    for (owner, size) in state.pending.values() {
        total = total.saturating_add(*size);
        if owner == client_ref {
            count += 1;
            client_bytes = client_bytes.saturating_add(*size);
        }
    }
    for record in state
        .records
        .values()
        .filter(|record| &record.client_ref == client_ref)
    {
        count += 1;
        client_bytes = client_bytes.saturating_add(record.projection.size);
    }
    if state.records.len() + state.pending.len() >= ARTIFACT_CAPACITY
        || count >= ARTIFACT_CAPACITY_PER_CLIENT
        || total > ARTIFACT_TOTAL_BYTES
        || client_bytes > ARTIFACT_BYTES_PER_CLIENT
    {
        return Err(ArtifactError::CapacityReached);
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<(), ArtifactError> {
    if name.is_empty()
        || name.len() > 255
        || name.chars().any(char::is_control)
        || name.contains('/')
        || name.contains('\\')
        || matches!(name, "." | "..")
    {
        return Err(ArtifactError::InvalidName);
    }
    Ok(())
}

fn validate_media_type(media_type: &str) -> Result<(), ArtifactError> {
    if media_type.is_empty()
        || media_type.len() > 255
        || !media_type.contains('/')
        || media_type.chars().any(char::is_control)
    {
        return Err(ArtifactError::InvalidMediaType);
    }
    Ok(())
}

fn hex_digest(value: &[u8]) -> String {
    Sha256::digest(value)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn unix_time_ms() -> u128 {
    SystemTime::UNIX_EPOCH
        .elapsed()
        .map_or(0, |elapsed| elapsed.as_millis())
}
