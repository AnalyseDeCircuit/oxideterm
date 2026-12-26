use super::*;
use oxideterm_atomic_file::{durable_remove, durable_write_stream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::{
    collections::{VecDeque, btree_map::Entry},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
};

pub(super) const PERSISTED_CATALOG_DIR: &str = "discovery-catalog";
const MAX_PERSISTED_CATALOG_BYTES: usize = 8 * 1024 * 1024;
const PERSISTED_CATALOG_VERSION: u32 = 1;

// Only the listing fingerprint and display data belong on disk. Stores borrow the
// snapshot; reads own the decoded targets until validation and publication.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PersistedCatalog<T> {
    version: u32,
    source_id: String,
    identity: String,
    generation: Uuid,
    refreshed_at: Option<u64>,
    targets: T,
}

/// Binds a local catalog copy to the exact listing request that produced it. The resolved
/// catalog configuration carries secret references rather than secret values, so replacing
/// a credential or any catalog field makes the previous copy unusable while the
/// configuration itself is never stored.
fn catalog_identity(source: &DiscoverySource, provider: &Provider) -> String {
    let request = serde_json::to_vec(&(
        &source.id,
        &source.plugin_id,
        &source.provider_id,
        &provider.catalog_config(source),
    ))
    .expect("serializing plain JSON values cannot fail");
    format!("sha256:{:x}", Sha256::digest(&request))
}

pub(super) fn validate_targets(
    targets: &mut BTreeMap<String, DiscoveryTarget>,
    page: Vec<DiscoveryTarget>,
) -> Result<(), DiscoveryFailure> {
    for target in page {
        if target.id.is_empty() || target.label.is_empty() {
            return Err(DiscoveryFailure::InvalidResponse);
        }
        match targets.entry(target.id.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(target);
            }
            Entry::Occupied(entry) if entry.get() != &target => {
                return Err(DiscoveryFailure::InvalidResponse);
            }
            Entry::Occupied(_) => {}
        }
    }
    Ok(())
}

struct Store {
    source: DiscoverySource,
    provider: Provider,
    epoch: Uuid,
    targets: Arc<[DiscoveryTarget]>,
    refreshed_at: Option<SystemTime>,
}

enum Job {
    Load {
        owner: Weak<DiscoveryService>,
        token: Uuid,
        epoch: Uuid,
    },
    Store {
        owner: Weak<DiscoveryService>,
        listing: Box<Store>,
    },
    Remove {
        completion: Option<(Arc<AtomicBool>, watch::Sender<()>)>,
    },
}

// Membership means a blocking worker owns the path, including while its last job
// is executing. Submission and idle retirement share one lock, never held for I/O.
static QUEUES: LazyLock<Mutex<HashMap<PathBuf, VecDeque<Job>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl DiscoveryService {
    fn submit(&self, id: &str, job: Job) {
        let path = self
            .catalog_dir
            .join(format!("{:x}.json", Sha256::digest(id.as_bytes())));
        let mut queues = QUEUES.lock().unwrap();
        if let Some(queue) = queues.get_mut(&path) {
            // Reads and removals must still see the preceding write.
            let superseded = if matches!(job, Job::Store { .. })
                && matches!(queue.back(), Some(Job::Store { .. }))
            {
                queue.pop_back()
            } else {
                None
            };
            queue.push_back(job);
            drop(queues);
            // Releasing a large snapshot must not stall submissions for other paths.
            drop(superseded);
            return;
        }
        queues.insert(path.clone(), VecDeque::from([job]));
        let id = id.to_owned();
        self.runtime.spawn_blocking(move || drain(path, &id));
    }

    pub(super) fn discard_persisted_catalog(&self, id: &str) {
        self.submit(id, Job::Remove { completion: None });
    }

    pub(super) fn start_copy_removal(&self, slot: &mut Slot) {
        // The last sender closes only after both provider opens and disk cleanup
        // have finished. A failed attempt may be retried with a fresh watch.
        let sender = if let Some(sender) = slot.pending.take() {
            sender
        } else if slot.drained.has_changed().is_err() && !slot.copy_removed.load(Ordering::Acquire)
        {
            let (sender, drained) = watch::channel(());
            slot.drained = drained;
            sender
        } else {
            return;
        };
        self.submit(
            &slot.source.id,
            Job::Remove {
                completion: Some((slot.copy_removed.clone(), sender)),
            },
        );
    }

    pub(super) fn restore_catalog(&self, slot: &mut Slot) {
        let token = Uuid::new_v4();
        slot.catalog_restore = Some(token);
        self.submit(
            &slot.source.id,
            Job::Load {
                owner: self.owner.clone(),
                token,
                epoch: slot.epoch,
            },
        );
    }

    pub(super) fn persist_catalog(
        &self,
        source: &DiscoverySource,
        provider: &Provider,
        epoch: Uuid,
        targets: Arc<[DiscoveryTarget]>,
        refreshed_at: Option<SystemTime>,
    ) {
        self.submit(
            &source.id,
            Job::Store {
                owner: self.owner.clone(),
                listing: Box::new(Store {
                    source: source.clone(),
                    provider: provider.clone(),
                    epoch,
                    targets,
                    refreshed_at,
                }),
            },
        );
    }

    fn land_catalog_restore(
        &self,
        id: &str,
        token: Uuid,
        epoch: Uuid,
        record: io::Result<Option<PersistedCatalog<Vec<DiscoveryTarget>>>>,
    ) -> bool {
        let mut slots = self.sources.lock().unwrap();
        let Some(slot) = slots.get_mut(id) else {
            return false;
        };
        if slot.catalog_restore != Some(token) {
            return false;
        }
        slot.catalog_restore = None;
        let deferred = std::mem::take(&mut slot.catalog_restore_deferred);
        let mut discard = false;
        if slot.epoch == epoch
            && slot.keep_copy
            && !slot.suspended
            && let Some(provider) = &slot.provider
        {
            match record {
                Ok(Some(record)) if record.identity == catalog_identity(&slot.source, provider) => {
                    slot.directory_targets = record
                        .targets
                        .iter()
                        .map(|target| {
                            (
                                target.id.clone(),
                                DirectoryTarget {
                                    revision: target.target_revision.clone(),
                                    ..DirectoryTarget::default()
                                },
                            )
                        })
                        .collect();
                    slot.snapshot.targets = record.targets.into();
                    slot.saved_copy = Some((
                        Arc::downgrade(&slot.snapshot.targets),
                        record.generation,
                        record.identity,
                    ));
                    slot.rows = Default::default();
                    slot.bindings = None;
                    slot.snapshot.complete = true;
                    slot.snapshot.refreshed_at = record.refreshed_at.and_then(|seconds| {
                        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
                    });
                    drop(slots);
                    self.changed();
                    return false;
                }
                Ok(None) => {}
                Ok(Some(_)) | Err(_) => discard = true,
            }
        }
        let queued = deferred
            && slot.source.enabled
            && !slot.suspended
            && slot.provider.is_some()
            && slot.snapshot.failure.is_none()
            && slot.queue_refresh();
        drop(slots);
        if queued {
            self.changed();
        }
        discard
    }
}

fn drain(path: PathBuf, id: &str) {
    // Absence of this independent active-generation grant is durable revocation,
    // even if neither unlink nor truncation is possible inside the catalog directory.
    let grant = path.parent().unwrap().parent().unwrap().join(format!(
        ".discovery-{}.generation",
        path.file_stem().unwrap().to_string_lossy()
    ));
    loop {
        let job = {
            let mut queues = QUEUES.lock().unwrap();
            let Some(job) = queues.get_mut(&path).unwrap().pop_front() else {
                queues.remove(&path);
                return;
            };
            job
        };
        match job {
            Job::Load {
                owner,
                token,
                epoch,
            } => {
                if let Some(host) = owner.upgrade() {
                    let record = read_catalog(&path, &grant, id);
                    if host.land_catalog_restore(id, token, epoch, record) {
                        discard(&path, &grant);
                    }
                }
            }
            Job::Store { owner, listing } => {
                if let Some(host) = owner.upgrade()
                    && let Err(error) = store(&host, &path, &grant, &listing)
                {
                    tracing::warn!(%error, "failed to store local catalog");
                }
            }
            Job::Remove { completion } => {
                let removed = discard(&path, &grant);
                if let Some((result, sender)) = completion {
                    result.store(removed, Ordering::Release);
                    drop(sender);
                }
            }
        }
    }
}

#[derive(Default)]
struct CappedBytes(Vec<u8>);

impl Write for CappedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_PERSISTED_CATALOG_BYTES - self.0.len() {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn store(host: &DiscoveryService, path: &Path, grant: &Path, listing: &Store) -> io::Result<()> {
    let current = || {
        let slots = host.sources.lock().unwrap();
        slots.get(&listing.source.id).is_some_and(|slot| {
            slot.epoch == listing.epoch && slot.keep_copy && !slot.suspended
                // A newer adjacent store supersedes this one, but never across a barrier.
                && !matches!(QUEUES.lock().unwrap()[path].front(), Some(Job::Store { .. }))
        })
    };
    if !current() {
        return Ok(());
    }
    let identity = catalog_identity(&listing.source, &listing.provider);
    let refreshed_at = listing.refreshed_at.and_then(|time| {
        time.duration_since(SystemTime::UNIX_EPOCH)
            .ok()
            .map(|since| since.as_secs())
    });
    let saved_generation = host
        .sources
        .lock()
        .unwrap()
        .get(&listing.source.id)
        .and_then(|slot| slot.saved_copy.as_ref())
        .filter(|(targets, _, saved_identity)| {
            targets.ptr_eq(&Arc::downgrade(&listing.targets)) && saved_identity == &identity
        })
        .map(|(_, generation, _)| *generation);

    // A timestamp is presentation data, never a grant. Keep the v1 JSON and
    // generation grant untouched on identical live listings.
    if let (Some(generation), Some(seconds)) = (saved_generation, refreshed_at)
        && check_directory(path.parent().unwrap()).is_ok()
        && regular_file(path)?.is_some()
        && read_bytes(grant, 16).is_ok_and(|bytes| bytes.as_slice() == generation.as_bytes())
    {
        let mut stamp = [0u8; 24];
        stamp[..16].copy_from_slice(generation.as_bytes());
        stamp[16..].copy_from_slice(&seconds.to_be_bytes());
        if current() {
            private_write(&grant.with_extension("refreshed"), &stamp, &current)?;
        }
        return Ok(());
    }
    let record = PersistedCatalog {
        version: PERSISTED_CATALOG_VERSION,
        source_id: listing.source.id.clone(),
        identity,
        generation: Uuid::new_v4(),
        refreshed_at,
        targets: listing.targets.as_ref(),
    };
    let mut bytes = CappedBytes::default();
    if let Err(error) = serde_json::to_writer(&mut bytes, &record) {
        if error.io_error_kind() != Some(io::ErrorKind::FileTooLarge) {
            return Err(error.into());
        }
        // Never append a removal behind a newer store.
        if current() {
            discard(path, grant);
        }
        return Ok(());
    }
    if !current() {
        return Ok(());
    }
    prepare_directory(path.parent().unwrap())?;
    private_write(path, &bytes.0, &current)?;
    // Only a complete live listing may issue a new grant. A crash between
    // replacements leaves mismatched generations and therefore a cache miss.
    if current() {
        private_write(grant, record.generation.as_bytes(), &current)?;
        if let Some(slot) = host.sources.lock().unwrap().get_mut(&listing.source.id)
            && slot.epoch == listing.epoch
            && slot.keep_copy
            && !slot.suspended
        {
            slot.saved_copy = Some((
                Arc::downgrade(&listing.targets),
                record.generation,
                record.identity,
            ));
        }
    }
    Ok(())
}

fn prepare_directory(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    builder.recursive(true).create(dir)?;
    check_directory(dir)?;
    #[cfg(unix)]
    if dir.metadata()?.permissions().mode() & 0o777 != 0o700 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn check_directory(dir: &Path) -> io::Result<()> {
    match dir.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::other("invalid catalog directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn regular_file(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(Some(meta)),
        Ok(_) => Err(io::Error::other("invalid catalog file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn private_write(path: &Path, bytes: &[u8], current: impl Fn() -> bool) -> io::Result<()> {
    regular_file(path)?;
    durable_write_stream(path, |file| {
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(bytes)?;
        if !current() {
            return Err(io::Error::other("catalog store superseded"));
        }
        Ok(())
    })
}

// Open without truncating. Verify the handle before reading or changing its contents.
fn open_regular(path: &Path, write: bool) -> io::Result<File> {
    let expected = regular_file(path)?.ok_or(io::ErrorKind::NotFound)?;
    let file = OpenOptions::new().read(!write).write(write).open(path)?;
    let opened = file.metadata()?;
    if opened.file_type() != expected.file_type() {
        return Err(io::Error::other("invalid catalog file"));
    }
    #[cfg(unix)]
    if opened.nlink() != 1 || opened.dev() != expected.dev() || opened.ino() != expected.ino() {
        return Err(io::Error::other("catalog file changed or linked"));
    }
    Ok(file)
}

fn read_bytes(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_regular(path, false)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge));
    }
    Ok(bytes)
}

fn read_catalog(
    path: &Path,
    grant: &Path,
    id: &str,
) -> io::Result<Option<PersistedCatalog<Vec<DiscoveryTarget>>>> {
    check_directory(path.parent().unwrap())?;
    if regular_file(path)?.is_none() {
        return Ok(None);
    }
    let generation = read_bytes(grant, size_of::<uuid::Bytes>())?;
    let mut record: PersistedCatalog<Vec<DiscoveryTarget>> =
        serde_json::from_slice(&read_bytes(path, MAX_PERSISTED_CATALOG_BYTES)?)?;
    if record.version != PERSISTED_CATALOG_VERSION
        || record.source_id != id
        || generation.as_slice() != record.generation.as_bytes()
    {
        return Err(io::Error::other("unverified catalog copy"));
    }
    if let Ok(stamp) = read_bytes(&grant.with_extension("refreshed"), 24)
        && stamp.len() == 24
        && stamp[..16] == generation[..]
    {
        let seconds = u64::from_be_bytes(stamp[16..].try_into().unwrap());
        if SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_secs(seconds))
            .is_some()
        {
            record.refreshed_at = Some(seconds);
        }
    }
    let mut targets = BTreeMap::new();
    validate_targets(&mut targets, record.targets)
        .map_err(|_| io::Error::other("invalid catalog targets"))?;
    record.targets = targets.into_values().collect();
    Ok(Some(record))
}

fn discard(path: &Path, grant: &Path) -> bool {
    // Try both even when one location is inaccessible. Truncation invalidates
    // contents but does not count as completed source deletion.
    let revoked = remove_file(grant);
    let removed = check_directory(path.parent().unwrap()).and_then(|()| remove_file(path));
    let timestamp = remove_file(&grant.with_extension("refreshed"));
    if let Err(error) = revoked.and(removed).and(timestamp) {
        tracing::warn!(%error, "local catalog cleanup incomplete");
        return false;
    }
    true
}

fn remove_file(path: &Path) -> io::Result<()> {
    if regular_file(path)?.is_none() {
        return Ok(());
    }
    if let Err(error) = durable_remove(path) {
        // A failed parent sync can follow a successful unlink.
        let file = match open_regular(path, true) {
            Ok(file) => file,
            Err(missing) if missing.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(other) => return Err(other),
        };
        file.set_len(0)?;
        file.sync_all()?;
        return Err(error);
    }
    Ok(())
}
