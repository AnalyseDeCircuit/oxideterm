use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use parking_lot::{Mutex, ReentrantMutex};
use sha2::{Digest, Sha256};

use super::{ConnectionStore, ConnectionStoreStorageFormat, ManagedSshKey, Result};

#[derive(Debug)]
pub(super) struct Gate {
    writer: ReentrantMutex<FileRevision>,
}

#[derive(Default)]
pub(super) struct FileRevision {
    generation: Cell<u64>,
    digest: Cell<Option<[u8; 32]>>,
    managed: RefCell<Option<(ConnectionStoreStorageFormat, Vec<ManagedSshKey>)>>,
}

impl std::fmt::Debug for FileRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileRevision")
            .field("generation", &self.get())
            .finish_non_exhaustive()
    }
}

impl FileRevision {
    pub(super) fn get(&self) -> u64 {
        self.generation.get()
    }

    /// Filesystem notifications for the same persisted bytes share one generation.
    pub(super) fn observe_file(&self, bytes: Option<&[u8]>) {
        let digest = bytes.map(|bytes| Sha256::digest(bytes).into());
        if self.digest.replace(digest) != digest {
            self.managed.take();
            self.generation.set(self.get() + 1);
        }
    }

    // Only validated public metadata belongs to this exact file revision. Keychain
    // access, config authentication and legacy secret recovery remain per use.
    pub(super) fn remember_keys(
        &self,
        format: ConnectionStoreStorageFormat,
        keys: &[ManagedSshKey],
    ) {
        if !keys.is_empty() && self.managed.borrow().is_none() {
            self.managed.replace(Some((format, keys.to_vec())));
        }
    }

    pub(super) fn managed_key(
        &self,
        id: &str,
    ) -> Option<(ConnectionStoreStorageFormat, ManagedSshKey)> {
        let cache = self.managed.borrow();
        let (format, keys) = cache.as_ref()?;
        Some((*format, keys.iter().find(|key| key.id == id)?.clone()))
    }

    fn invalidate(&self) {
        self.managed.take();
        self.digest.set(None);
        self.generation.set(self.get() + 1);
    }
}

impl Gate {
    pub(super) fn lock(&self) -> parking_lot::ReentrantMutexGuard<'_, FileRevision> {
        self.writer.lock()
    }
}
static STORES: LazyLock<Mutex<HashMap<PathBuf, Weak<Gate>>>> = LazyLock::new(Default::default);

#[derive(Debug)]
pub(super) struct StoreRevision {
    pub(super) gate: Arc<Gate>,
    pub(super) last_host: std::sync::atomic::AtomicUsize,
    generation: Arc<AtomicU64>,
    catalog: Arc<AtomicU64>,
}

impl Clone for StoreRevision {
    fn clone(&self) -> Self {
        Self {
            gate: self.gate.clone(),
            last_host: Default::default(),
            generation: Arc::new(self.observed().into()),
            catalog: Arc::new(self.catalog.load(Ordering::Relaxed).into()),
        }
    }
}

impl StoreRevision {
    pub(super) fn open(path: &Path) -> Self {
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| {
            path.parent()
                .and_then(|dir| dir.canonicalize().ok())
                .and_then(|dir| path.file_name().map(|name| dir.join(name)))
                .unwrap_or_else(|| path.to_path_buf())
        });
        let mut stores = STORES.lock();
        stores.retain(|_, gate| gate.strong_count() != 0);
        let gate = stores.get(&key).and_then(Weak::upgrade).unwrap_or_else(|| {
            let gate = Arc::new(Gate {
                writer: Default::default(),
            });
            stores.insert(key, Arc::downgrade(&gate));
            gate
        });
        Self {
            gate,
            last_host: Default::default(),
            generation: Arc::default(),
            catalog: Arc::default(),
        }
    }

    pub(super) fn observed(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    pub(super) fn observe(&self, generation: u64) {
        self.invalidate_catalog();
        self.generation.store(generation, Ordering::Relaxed);
    }

    pub(super) fn invalidate_catalog(&self) {
        // File generation alone can restart when a store is closed and reopened.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.catalog
            .store(NEXT.fetch_add(1, Ordering::Relaxed), Ordering::Relaxed);
    }
}

/// A later ordinary save supersedes the queued snapshot. The per-file gate
/// still rejects edits by another window; only the owning store advances.
#[derive(Default)]
pub struct UsageWriter {
    pending: Mutex<Option<UsageWrite>>,
    serial: Mutex<()>,
}
struct UsageWrite {
    snapshot: ConnectionStore,
    catalog: Arc<AtomicU64>,
    generation: Arc<AtomicU64>,
    revision: u64,
}
impl UsageWriter {
    pub(super) fn enqueue(&self, store: &ConnectionStore) {
        store.revision.invalidate_catalog();
        self.pending.lock().replace(UsageWrite {
            snapshot: store.clone(),
            catalog: store.revision.catalog.clone(),
            generation: store.revision.generation.clone(),
            revision: store.catalog_revision(),
        });
    }
    pub fn flush(&self) -> Result<()> {
        let _serial = self.serial.lock();
        let Some(write) = self.pending.lock().take() else {
            return Ok(());
        };
        let gate = write.snapshot.revision.gate.clone();
        let _guard = gate.lock();
        if write.catalog.load(Ordering::Relaxed) != write.revision {
            return Ok(());
        }
        write
            .snapshot
            .revision
            .observe(write.generation.load(Ordering::Relaxed));
        if let Err(error) = write.snapshot.save() {
            self.pending.lock().get_or_insert(write);
            return Err(error);
        }
        write
            .generation
            .store(write.snapshot.revision.observed(), Ordering::Relaxed);
        Ok(())
    }
}

impl ConnectionStore {
    /// In-memory snapshot identity, including reloads and attempted saves.
    pub fn catalog_revision(&self) -> u64 {
        self.revision.catalog.load(Ordering::Relaxed)
    }

    pub fn refresh_if_changed(&mut self) -> Result<()> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())
    }

    pub fn reload_after_external_change(&self) -> Result<Self> {
        let gate = &self.revision.gate;
        let generation = gate.lock();
        let loaded = Self::load(self.path());
        let current = loaded
            .as_ref()
            .ok()
            .filter(|s| Arc::ptr_eq(gate, &s.revision.gate));
        if current.is_none() {
            // An unreadable or replaced store can no longer vouch for the previous identity.
            generation.invalidate();
        }
        loaded
    }
    // Readers live in independent windows. Reload while holding the file's writer
    // gate before deciding ownership, conflicts, or which fields to replace.
    pub(super) fn refresh_for_write(&mut self, generation: u64) -> Result<()> {
        if self.revision.observed() != generation {
            let current = Self::load_without_side_effects(self.path.clone())?;
            self.data = current.data;
            self.storage_format = current.storage_format;
            self.revision.observe(current.revision.observed());
        }
        Ok(())
    }
}
