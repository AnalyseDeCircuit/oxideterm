use crate::{DiscoveryFailure, DiscoveryPage, DiscoveryProvider, DiscoverySource, DiscoveryTarget};
use oxideterm_atomic_file::{durable_remove, durable_write_with_before_replace};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{
    runtime::Runtime,
    sync::{Notify, mpsc, watch},
    time::{Instant, timeout_at},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const ENUMERATION_TIMEOUT: Duration = Duration::from_secs(120);
// Bounds the blocking-pool read and rewrite of a local catalog copy; larger catalogs stay
// in memory only.
const MAX_PERSISTED_CATALOG_BYTES: usize = 8 * 1024 * 1024;
const PERSISTED_CATALOG_VERSION: u32 = 1;
const PERSISTED_CATALOG_DIR: &str = "discovery-catalog";
#[cfg(test)]
mod tests;
type Provider = Arc<dyn DiscoveryProvider>;

pub enum ProviderAvailability {
    Active(Arc<dyn DiscoveryProvider>),
    AwaitingActivation,
    Unavailable,
}

/// Every consumer of a discovered instance keeps a clone until it releases its channel.
#[derive(Clone, Debug)]
pub struct DiscoveryLease {
    _ownership: Arc<()>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CatalogEntry {
    pub row_id: String,
    pub source_id: String,
    pub target_id: String,
    pub source_name: String,
    pub label: String,
    pub detail: Option<String>,
    pub scope: Option<String>,
    pub tags: Vec<String>,
    pub group_paths: Vec<Vec<crate::DiscoveryGroupSegment>>,
}

impl CatalogEntry {
    pub fn key(&self) -> (String, String) {
        (self.source_id.clone(), self.target_id.clone())
    }
    pub fn subtitle(&self) -> String {
        self.scope.as_ref().map_or_else(
            || self.source_name.clone(),
            |scope| format!("{} · {scope}", self.source_name),
        )
    }
    pub fn display_detail(&self) -> String {
        let mut parts = vec![self.subtitle()];
        parts.extend(self.detail.iter().cloned());
        parts.extend(self.tags.iter().cloned());
        for path in &self.group_paths {
            parts.push(
                path.iter()
                    .map(|segment| segment.label.as_str())
                    .collect::<Vec<_>>()
                    .join(" › "),
            );
        }
        parts.join(" · ")
    }

    pub fn search_text(&self) -> String {
        let mut text = format!("{} {} {}", self.label, self.subtitle(), self.tags.join(" "));
        for term in self.detail.iter().chain(
            self.group_paths
                .iter()
                .flatten()
                .map(|segment| &segment.label),
        ) {
            text.push(' ');
            text.push_str(term);
        }
        text
    }
}

#[derive(Clone, Default)]
pub struct CatalogSnapshot {
    pub targets: Arc<[DiscoveryTarget]>,
    pub complete: bool,
    pub refreshing: bool,
    pub refreshed_at: Option<SystemTime>,
    pub failure: Option<DiscoveryFailure>,
}

/// Device-local copy of the last complete catalog. It holds only the display fields the
/// directory already publishes and a fingerprint of the listing request, never the source
/// configuration, secret references or open parameters.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PersistedCatalog {
    version: u32,
    source_id: String,
    identity: String,
    refreshed_at: Option<u64>,
    targets: Vec<DiscoveryTarget>,
}

/// Directory projections hold no provider configuration or ownership of the target.
#[derive(Clone)]
pub struct DiscoveredTargetBinding {
    pub source_id: String,
    pub target_id: String,
    pub source_name: String,
    pub label: String,
    pub group_paths: Vec<Vec<String>>,
    pub incarnation: Uuid,
    generation: Weak<()>,
    invalidation: watch::Receiver<()>,
}

impl DiscoveredTargetBinding {
    pub fn is_current(&self) -> bool {
        self.generation.strong_count() > 0
    }

    pub async fn invalidated(&self) {
        let _ = self.invalidation.clone().changed().await;
    }

    pub fn same_instance(&self, other: &Self) -> bool {
        self.generation.ptr_eq(&other.generation)
    }
}

pub struct DirectorySourceSnapshot {
    pub name: String,
    pub available: bool,
    pub complete: bool,
    pub refreshing: bool,
    pub failed: bool,
    pub targets: Vec<DiscoveredTargetBinding>,
}

/// Held by an open request until its last provider cleanup reply or process termination.
pub struct DiscoveryPendingOpen {
    _owner: watch::Sender<()>,
}

struct Slot {
    source: DiscoverySource,
    provider: Option<Provider>,
    snapshot: CatalogSnapshot,
    directory_targets: HashMap<String, DirectoryTarget>,
    cancel: CancellationToken,
    catalog_authority: CancellationToken,
    authority: CancellationToken,
    pending: Option<watch::Sender<()>>,
    drained: watch::Receiver<()>,
    refresh: Arc<Notify>,
    reschedule: Arc<Notify>,
    suspended: bool,
    epoch: Uuid,
    // Identifies the pending read of the local copy; a replaced slot, an opted-out source or
    // a completed round clears it so a late result cannot publish state that no longer
    // belongs to the source.
    catalog_restore: Option<Uuid>,
    // Visibility was requested while the copy was still being read.
    catalog_restore_deferred: bool,
}

struct DirectoryTarget {
    incarnation: Uuid,
    alive: watch::Sender<()>,
    generation: Arc<()>,
    revision: Option<String>,
}

impl Default for DirectoryTarget {
    fn default() -> Self {
        Self {
            incarnation: Uuid::new_v4(),
            alive: watch::channel(()).0,
            generation: Arc::new(()),
            revision: None,
        }
    }
}

impl DirectoryTarget {
    fn invalidate(&mut self) {
        self.incarnation = Uuid::new_v4();
        self.generation = Arc::new(());
        self.alive = watch::channel(()).0;
    }
}

impl Slot {
    fn queue_refresh(&mut self) -> bool {
        if self.snapshot.refreshing {
            return false;
        }
        self.snapshot.refreshing = true;
        self.refresh.notify_one();
        true
    }

    /// Drops a copy read that is no longer allowed to publish. The tree was waiting for that
    /// read, so the source lists instead of staying empty.
    fn abandon_catalog_restore(&mut self) {
        let pending = self.catalog_restore.take().is_some();
        std::mem::take(&mut self.catalog_restore_deferred);
        if pending && self.source.enabled && !self.suspended && self.provider.is_some() {
            self.queue_refresh();
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub struct DiscoveryService {
    runtime: Arc<Runtime>,
    sources: Mutex<BTreeMap<String, Slot>>,
    leases: Mutex<HashMap<String, Weak<()>>>,
    global_proxy: Mutex<(
        Option<oxideterm_settings::SettingsUpstreamProxyConfig>,
        CancellationToken,
    )>,
    changes: watch::Sender<u64>,
    // Local catalog copies stay beside the library this service schedules and never leave the device.
    catalog_dir: PathBuf,
    // Copy jobs of one source run in submission order; entries are never removed because a
    // removal may still be pending for a source that already left the settings.
    catalog_copies: Mutex<HashMap<String, CatalogCopyQueue>>,
    owner: Weak<Self>,
}

/// Disk work for one source's local catalog copy. Jobs of a source run in submission
/// order, so a removal submitted after a copy can never be overtaken by that copy.
enum CatalogCopyJob {
    Load {
        path: PathBuf,
        token: Uuid,
        // Generation the read was started for; a reconfigured source rejects the result.
        epoch: Uuid,
    },
    Store {
        path: PathBuf,
        source: DiscoverySource,
        provider: Provider,
        epoch: Uuid,
        targets: Arc<[DiscoveryTarget]>,
        refreshed_at: Option<SystemTime>,
    },
    Remove {
        path: PathBuf,
    },
}

#[derive(Clone)]
struct CatalogCopyQueue {
    jobs: mpsc::UnboundedSender<CatalogCopyJob>,
    // The storage refused to remove or empty the copy; it must stay unusable until a
    // removal succeeds or a newer copy is stored.
    revoked: Arc<AtomicBool>,
    // Stores submitted so far. A read that saw fewer stores read a copy a later store
    // has superseded, so it must not remove the file.
    stores: Arc<AtomicU64>,
}

static SERVICES: LazyLock<Mutex<HashMap<PathBuf, Weak<DiscoveryService>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl DiscoveryService {
    pub fn shared(path: &Path, runtime: &Arc<Runtime>) -> Arc<Self> {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let mut services = SERVICES.lock().unwrap();
        if let Some(owner) = services.get(&path).and_then(Weak::upgrade) {
            return owner;
        }
        services.retain(|_, owner| owner.strong_count() > 0);
        let service = Arc::new_cyclic(|owner| Self {
            runtime: runtime.clone(),
            sources: Mutex::new(BTreeMap::new()),
            changes: watch::channel(0).0,
            leases: Mutex::new(HashMap::new()),
            global_proxy: Default::default(),
            catalog_dir: path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(PERSISTED_CATALOG_DIR),
            catalog_copies: Mutex::new(HashMap::new()),
            owner: owner.clone(),
        });
        services.insert(path, Arc::downgrade(&service));
        service
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub fn set_global_proxy(
        &self,
        config: &Option<oxideterm_settings::SettingsUpstreamProxyConfig>,
    ) {
        let mut current = self.global_proxy.lock().unwrap();
        if &current.0 != config {
            current.1.cancel();
            *current = (config.clone(), CancellationToken::new());
        }
    }

    pub(crate) fn global_proxy_authority(
        &self,
        config: &Option<oxideterm_settings::SettingsUpstreamProxyConfig>,
    ) -> Option<CancellationToken> {
        let current = self.global_proxy.lock().unwrap();
        (&current.0 == config).then(|| current.1.clone())
    }
    fn changed(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub fn source(&self, id: &str) -> Option<DiscoverySource> {
        self.sources
            .lock()
            .unwrap()
            .get(id)
            .map(|slot| slot.source.clone())
    }

    pub(crate) fn permits_ssh_login(
        &self,
        source: &str,
        epoch: Uuid,
        credential: Option<&str>,
    ) -> bool {
        self.sources
            .lock()
            .unwrap()
            .get(source)
            .is_some_and(|slot| {
                slot.epoch == epoch
                    && slot.source.enabled
                    && !slot.source.removal_pending
                    && slot.source.ssh_preferences.shared_credential_id.as_deref() == credential
            })
    }

    pub fn matches_sources(&self, sources: &[DiscoverySource]) -> bool {
        let slots = self.sources.lock().unwrap();
        slots.len() == sources.len()
            && sources
                .iter()
                .all(|s| slots.get(&s.id).is_some_and(|slot| &slot.source == s))
    }

    pub fn snapshot(&self, id: &str) -> Option<CatalogSnapshot> {
        self.sources
            .lock()
            .unwrap()
            .get(id)
            .map(|slot| slot.snapshot.clone())
    }

    pub fn target_revision(&self, id: &str, target: &str) -> Option<Option<String>> {
        let slots = self.sources.lock().unwrap();
        slots
            .get(id)?
            .snapshot
            .targets
            .iter()
            .find(|t| t.id == target)
            .map(|t| t.target_revision.clone())
    }

    pub fn directory_target_generation(
        &self,
        id: &str,
        epoch: Uuid,
        target: &str,
    ) -> Option<Weak<()>> {
        let slots = self.sources.lock().unwrap();
        let slot = slots.get(id).filter(|s| s.epoch == epoch)?;
        Some(Arc::downgrade(
            &slot.directory_targets.get(target)?.generation,
        ))
    }

    pub(crate) fn is_current_target(
        &self,
        id: &str,
        epoch: Uuid,
        target: &str,
        revision: Option<&str>,
    ) -> bool {
        self.sources.lock().unwrap().get(id).is_some_and(|slot| {
            slot.epoch == epoch
                && slot.source.enabled
                && !slot.suspended
                && slot.provider.is_some()
                && slot
                    .directory_targets
                    .get(target)
                    .is_some_and(|entry| entry.revision.as_deref() == revision)
        })
    }

    pub fn can_open(&self, id: &str, target: &str) -> bool {
        self.sources.lock().unwrap().get(id).is_some_and(|s| {
            s.source.enabled
                && !s.suspended
                && s.provider.is_some()
                && s.snapshot.targets.iter().any(|t| t.id == target)
        })
    }

    pub fn provider_available(&self, id: &str) -> bool {
        self.sources
            .lock()
            .unwrap()
            .get(id)
            .is_some_and(|s| s.provider.is_some())
    }

    pub fn epoch(&self, id: &str) -> Option<Uuid> {
        self.sources
            .lock()
            .unwrap()
            .get(id)
            .filter(|s| s.source.enabled && !s.suspended && s.provider.is_some())
            .map(|s| s.epoch)
    }

    pub fn authority(&self, id: &str, epoch: Uuid) -> Option<CancellationToken> {
        let slots = self.sources.lock().unwrap();
        let slot = slots.get(id)?;
        (slot.epoch == epoch && !slot.suspended && slot.source.enabled)
            .then(|| slot.authority.clone())
    }

    pub fn acquire(&self, id: &str, epoch: Uuid) -> Option<DiscoveryLease> {
        let slots = self.sources.lock().unwrap();
        let slot = slots.get(id)?;
        if slot.epoch != epoch || slot.suspended || !slot.source.enabled {
            return None;
        }
        let mut leases = self.leases.lock().unwrap();
        let ownership = leases.get(id).and_then(Weak::upgrade).unwrap_or_else(|| {
            let value = Arc::new(());
            leases.insert(id.into(), Arc::downgrade(&value));
            value
        });
        Some(DiscoveryLease {
            _ownership: ownership,
        })
    }

    pub fn occupied(&self, id: &str) -> bool {
        self.leases
            .lock()
            .unwrap()
            .get(id)
            .is_some_and(|l| l.strong_count() > 0)
    }

    pub fn track_open(&self, id: &str, epoch: Uuid) -> Option<DiscoveryPendingOpen> {
        let slots = self.sources.lock().unwrap();
        let slot = slots.get(id)?;
        if slot.epoch != epoch || slot.suspended || !slot.source.enabled {
            return None;
        }
        Some(DiscoveryPendingOpen {
            _owner: slot.pending.clone()?,
        })
    }

    pub fn begin_remove(
        &self,
        id: &str,
        settings: &mut oxideterm_settings::SettingsStore,
    ) -> anyhow::Result<Option<watch::Receiver<()>>> {
        let mut slots = self.sources.lock().unwrap();
        if self.occupied(id) {
            return Ok(None);
        }
        let slot = slots
            .get_mut(id)
            .ok_or_else(|| anyhow::anyhow!("Unknown source"))?;
        let mut sources = settings.settings().discovery_sources.clone();
        let record = sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or_else(|| anyhow::anyhow!("Unknown source"))?;
        if !record.removal_pending || record.enabled {
            record.enabled = false;
            record.removal_pending = true;
            // Keep acquisition serialized with the durable transition. A failed write must
            // leave active grants, workers and the caller's settings intact.
            settings.replace_discovery_sources(sources)?;
        }
        slot.pending.take();
        slot.directory_targets.clear();
        slot.epoch = Uuid::new_v4();
        slot.suspended = true;
        slot.source.enabled = false;
        slot.source.removal_pending = true;
        slot.snapshot.refreshing = false;
        slot.cancel.cancel();
        let drained = slot.drained.clone();
        // A removed source must not leave its catalog behind, even before cleanup finishes.
        self.discard_persisted_catalog(id);
        drop(slots);
        self.changed();
        Ok(Some(drained))
    }

    pub fn finish_remove(
        &self,
        id: &str,
        settings: &mut oxideterm_settings::SettingsStore,
    ) -> anyhow::Result<()> {
        let Some(source) = settings
            .settings()
            .discovery_sources
            .iter()
            .find(|s| s.id == id)
        else {
            anyhow::ensure!(
                self.source(id).is_none(),
                "Source cleanup record is missing"
            );
            return Ok(());
        };
        anyhow::ensure!(
            source.removal_pending && !source.enabled,
            "Source deletion has not started"
        );
        let drained =
            self.sources.lock().unwrap().get(id).is_some_and(|slot| {
                slot.source.removal_pending && slot.drained.has_changed().is_err()
            });
        anyhow::ensure!(drained, "Provider cleanup is still in progress");
        let mut updated = settings.settings().discovery_sources.clone();
        updated.retain(|s| s.id != id);
        settings.replace_discovery_sources(updated)?;
        self.sources.lock().unwrap().remove(id);
        self.leases.lock().unwrap().remove(id);
        self.changed();
        Ok(())
    }

    pub fn visible_entries(&self) -> Vec<CatalogEntry> {
        let slots = self.sources.lock().unwrap();
        let mut entries = Vec::new();
        for slot in slots
            .values()
            .filter(|s| s.source.enabled && s.provider.is_some())
        {
            entries.extend(slot.snapshot.targets.iter().map(|target| CatalogEntry {
                row_id: format!(
                    "discovery:{}:{}{}",
                    slot.source.id.len(),
                    slot.source.id,
                    target.id
                ),
                source_id: slot.source.id.clone(),
                target_id: target.id.clone(),
                source_name: slot.source.name.clone(),
                label: target.label.clone(),
                detail: target.detail.clone(),
                scope: target.scope.clone(),
                tags: target.tags.clone(),
                group_paths: target.group_paths.clone(),
            }));
        }
        entries
    }

    /// Capture labels and target generations under the same lock so a replacement
    /// cannot inherit a reference originally presented for a different asset.
    pub fn directory_snapshot(&self) -> Vec<DirectorySourceSnapshot> {
        self.sources
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.source.enabled)
            .map(|slot| {
                let available = slot.provider.is_some() && !slot.suspended;
                let targets = slot
                    .snapshot
                    .targets
                    .iter()
                    .filter(|_| available)
                    .filter_map(|target| {
                        Some(DiscoveredTargetBinding {
                            source_id: slot.source.id.clone(),
                            target_id: target.id.clone(),
                            source_name: slot.source.name.clone(),
                            label: target.label.clone(),
                            group_paths: target
                                .group_paths
                                .iter()
                                .map(|path| path.iter().map(|g| g.label.clone()).collect())
                                .collect(),
                            invalidation: slot.directory_targets.get(&target.id)?.alive.subscribe(),
                            incarnation: slot.directory_targets.get(&target.id)?.incarnation,
                            generation: Arc::downgrade(
                                &slot.directory_targets.get(&target.id)?.generation,
                            ),
                        })
                    })
                    .collect();
                DirectorySourceSnapshot {
                    name: slot.source.name.clone(),
                    available,
                    complete: slot.snapshot.complete,
                    refreshing: slot.snapshot.refreshing,
                    failed: slot.snapshot.failure.is_some(),
                    targets,
                }
            })
            .collect()
    }

    /// Reconcile each installed declaration with the locally approved fields before scheduling.
    pub fn configure_saved(
        self: &Arc<Self>,
        settings: &oxideterm_settings::SettingsStore,
        mut resolve: impl FnMut(&DiscoverySource) -> ProviderAvailability,
    ) {
        self.set_global_proxy(&settings.settings().network.upstream_proxy);
        let sources = settings
            .settings()
            .discovery_sources
            .iter()
            .map(|source| {
                if source.removal_pending {
                    return (source.clone(), ProviderAvailability::Unavailable);
                }
                (source.clone(), resolve(source))
            })
            .collect();
        self.configure(sources);
    }

    fn configure(self: &Arc<Self>, sources: Vec<(DiscoverySource, ProviderAvailability)>) {
        let ids: HashSet<_> = sources.iter().map(|(s, _)| s.id.clone()).collect();
        let mut slots = self.sources.lock().unwrap();
        let mut discarded: Vec<String> = Vec::new();
        let mut changed = false;
        slots.retain(|id, _| {
            let keep = ids.contains(id);
            changed |= !keep;
            if !keep {
                discarded.push(id.clone());
            }
            keep
        });
        for (mut source, availability) in sources {
            // A window without a running process may still confirm the declaration is approved.
            let approved = !matches!(availability, ProviderAvailability::Unavailable);
            let mut provider = match availability {
                ProviderAvailability::Active(provider) => Some(provider),
                _ => None,
            };
            if source.removal_pending {
                source.enabled = false;
            }
            // A local copy belongs only to an opted-in source whose provider is still approved.
            if !source.persist_catalog || source.removal_pending || !approved {
                discarded.push(source.id.clone());
            }
            if let Some(slot) = slots.get_mut(&source.id) {
                if slot.source.removal_pending {
                    continue;
                }
                if slot.source.provider_id == source.provider_id
                    && slot.source.plugin_id == source.plugin_id
                    && slot.provider.as_ref().is_some_and(|p| p.is_live())
                    && approved
                {
                    provider = slot.provider.clone();
                }
                let same_provider = slot.provider.as_ref().map(|p| p.generation())
                    == provider.as_ref().map(|p| p.generation());
                if same_provider && slot.source == source {
                    continue;
                }
                if same_provider
                    && slot.source.plugin_id == source.plugin_id
                    && slot.source.provider_id == source.provider_id
                    && slot.source.enabled == source.enabled
                    && provider
                        .as_ref()
                        .is_none_or(|p| p.catalog_config(&slot.source) == p.catalog_config(&source))
                {
                    let changed_config = slot.source.config != source.config;
                    let changed_open_preferences =
                        slot.source.ssh_preferences != source.ssh_preferences;
                    let changed_interval = slot.source.refresh_minutes != source.refresh_minutes;
                    let newly_copied = source.persist_catalog && !slot.source.persist_catalog;
                    slot.source = source;
                    if !slot.source.persist_catalog {
                        // A read started for a copy this source no longer keeps must not
                        // publish it, even if the source is opted back in before it returns.
                        slot.abandon_catalog_restore();
                    }
                    if changed_config || changed_open_preferences {
                        slot.epoch = Uuid::new_v4();
                        for target in slot.directory_targets.values_mut() {
                            target.invalidate();
                        }
                        slot.authority.cancel();
                        slot.authority = slot.cancel.child_token();
                    }
                    if changed_interval {
                        slot.reschedule.notify_one();
                    }
                    changed = true;
                    if newly_copied
                        && slot.snapshot.complete
                        && let Some(provider) = provider.as_ref()
                    {
                        // The live catalog already is the latest complete success for this request.
                        self.persist_catalog(
                            &slot.source,
                            provider,
                            slot.epoch,
                            Arc::clone(&slot.snapshot.targets),
                            slot.snapshot.refreshed_at,
                        );
                    }
                    continue;
                }
            }
            let cancel = CancellationToken::new();
            // A canceled open may still own provider cleanup across a source reconfiguration.
            let (pending, drained) = slots
                .get(&source.id)
                .map(|old| (old.pending.clone(), old.drained.clone()))
                .unwrap_or_else(|| {
                    let (tx, rx) = watch::channel(());
                    (Some(tx), rx)
                });
            // Replacing the provider or its configuration cannot prove that listing works again.
            let suspended = slots.get(&source.id).is_some_and(|old| old.suspended);
            let failure = slots
                .get(&source.id)
                .filter(|old| old.suspended)
                .and_then(|old| old.snapshot.failure.clone());
            let mut slot = Slot {
                source,
                provider,
                pending,
                drained,
                catalog_authority: cancel.child_token(),
                authority: cancel.child_token(),
                cancel,
                snapshot: CatalogSnapshot {
                    failure,
                    ..Default::default()
                },
                directory_targets: HashMap::new(),
                suspended,
                catalog_restore: None,
                catalog_restore_deferred: false,
                refresh: Arc::new(Notify::new()),
                reschedule: Arc::new(Notify::new()),
                epoch: Uuid::new_v4(),
            };
            if slot.source.persist_catalog && slot.source.enabled && !slot.suspended {
                // The copy is read on the blocking pool; the tree appears once it lands.
                let token = Uuid::new_v4();
                let epoch = slot.epoch;
                let queued = self.enqueue_catalog_copy_job(
                    &slot.source.id,
                    CatalogCopyJob::Load {
                        path: self.persisted_catalog_path(&slot.source.id),
                        token,
                        epoch,
                    },
                );
                slot.catalog_restore = queued.then_some(token);
            }
            if slot.source.enabled && slot.provider.is_some() {
                self.start_directory(&slot);
            }
            slots.insert(slot.source.id.clone(), slot);
            changed = true;
        }
        for id in discarded {
            self.discard_persisted_catalog(&id);
        }
        drop(slots);
        if changed {
            self.changed();
        }
    }

    pub fn request_directory(&self, source_id: &str, force: bool) {
        let mut slots = self.sources.lock().unwrap();
        let mut changed = false;
        if let Some(slot) = slots.get_mut(source_id)
            && slot.source.enabled
            && slot.provider.is_some()
        {
            if !force && slot.catalog_restore.is_some() {
                // The copy satisfies this request unless it turns out unusable, in which
                // case landing it queues the listing that was deferred here.
                slot.catalog_restore_deferred = true;
            } else if force
                || (!slot.snapshot.complete
                    && !slot.snapshot.refreshing
                    && !slot.suspended
                    && slot.snapshot.failure.is_none())
            {
                changed = slot.queue_refresh();
            }
        }
        drop(slots);
        if changed {
            self.changed();
        }
    }

    pub fn source_action(
        &self,
        source_id: &str,
        action_id: &str,
    ) -> Option<(
        CancellationToken,
        tokio::task::JoinHandle<Result<(), DiscoveryFailure>>,
    )> {
        let slots = self.sources.lock().unwrap();
        let slot = slots.get(source_id)?;
        let provider = slot
            .provider
            .as_ref()
            .filter(|provider| {
                slot.source.enabled
                    && provider.is_live()
                    && provider.supports_source_action(action_id)
            })?
            .clone();
        let source = slot.source.clone();
        let cancel = slot.authority.child_token();
        drop(slots);
        let action_id = action_id.to_owned();
        let request_cancel = cancel.clone();
        let task = self.runtime.spawn(async move {
            provider
                .source_action(&source, &action_id, request_cancel)
                .await
        });
        Some((cancel, task))
    }

    pub fn report_failure(&self, id: &str, epoch: Uuid, error: DiscoveryFailure) {
        let mut slots = self.sources.lock().unwrap();
        if let Some(slot) = slots.get_mut(id)
            && slot.epoch == epoch
        {
            if error.suspends_source() {
                apply_failure(slot, error);
                // Revoked access invalidates the local copy at once.
                self.discard_persisted_catalog(id);
            } else if slot.suspended || !error.target_changed() || !slot.queue_refresh() {
                return;
            }
            drop(slots);
            self.changed();
        }
    }

    pub fn ensure_visible(&self) {
        let sources: Vec<_> = self
            .sources
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.source.enabled && s.provider.is_some())
            .map(|s| s.source.id.clone())
            .collect();
        for id in sources {
            self.request_directory(&id, false);
        }
    }

    fn start_directory(self: &Arc<Self>, slot: &Slot) {
        let owner = Arc::downgrade(self);
        let id = slot.source.id.clone();
        let trigger = slot.refresh.clone();
        let reschedule = slot.reschedule.clone();
        let cancel = slot.cancel.clone();
        self.runtime.spawn(async move {
            loop {
                let Some((source, _, suspended)) = current(&owner, &id, &cancel) else {
                    return;
                };
                let period = source
                    .refresh_minutes
                    .filter(|_| !suspended)
                    .map(|n| Duration::from_secs(u64::from(n.get()) * 60));
                let requested = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return,
                    _ = trigger.notified() => true,
                    _ = reschedule.notified() => continue,
                    _ = wait_period(period) => false,
                };
                let Some((source, provider, authority)) = owner.upgrade().and_then(|host| {
                    let mut slots = host.sources.lock().unwrap();
                    let slot = slots.get_mut(&id)?;
                    // A timer may have served a queued request before its wakeup was consumed.
                    if cancel.is_cancelled()
                        || (requested && !slot.snapshot.refreshing)
                        || (!requested && slot.suspended)
                    {
                        return None;
                    }
                    let was_refreshing = slot.snapshot.refreshing;
                    slot.snapshot.refreshing = true;
                    let round = (
                        slot.source.clone(),
                        slot.provider.clone()?,
                        slot.catalog_authority.clone(),
                    );
                    drop(slots);
                    if !was_refreshing {
                        host.changed();
                    }
                    Some(round)
                }) else {
                    if cancel.is_cancelled() {
                        return;
                    }
                    continue;
                };
                let result =
                    enumerate(&source, &provider, &authority, Uuid::new_v4().to_string()).await;
                let Some(host) = owner.upgrade() else { return };
                let mut slots = host.sources.lock().unwrap();
                if cancel.is_cancelled() {
                    return;
                }
                let Some(slot) = slots.get_mut(&id) else {
                    return;
                };
                if authority.is_cancelled() {
                    continue;
                }
                slot.snapshot.refreshing = false;
                match result {
                    Ok(listing) => {
                        // A removed target drops its generation even when a later refresh
                        // introduces the same ID. Display-only edits keep the original grant.
                        slot.directory_targets = listing
                            .targets
                            .iter()
                            .map(|entry| {
                                let mut target =
                                    slot.directory_targets.remove(&entry.id).unwrap_or_default();
                                if target.revision != entry.target_revision {
                                    target.invalidate();
                                    target.revision.clone_from(&entry.target_revision);
                                }
                                (entry.id.clone(), target)
                            })
                            .collect();
                        slot.snapshot.targets = listing.targets.into();
                        slot.snapshot.complete = true;
                        slot.snapshot.refreshed_at = Some(SystemTime::now());
                        slot.snapshot.failure = None;
                        slot.suspended = false;
                        // A completed round holds newer data than any copy still being read.
                        slot.catalog_restore = None;
                        slot.catalog_restore_deferred = false;
                        tracing::debug!(
                            source_id = %slot.source.id,
                            targets = slot.snapshot.targets.len(),
                            "discovery catalog refreshed"
                        );
                        if slot.source.persist_catalog {
                            // Only a complete success replaces the device-local copy.
                            host.persist_catalog(
                                &slot.source,
                                &provider,
                                slot.epoch,
                                Arc::clone(&slot.snapshot.targets),
                                slot.snapshot.refreshed_at,
                            );
                        }
                    }
                    Err(failure) => {
                        apply_failure(slot, failure);
                        if slot.suspended {
                            host.discard_persisted_catalog(&id);
                        }
                    }
                }
                drop(slots);
                host.changed();
            }
        });
    }

    fn persisted_catalog_path(&self, source_id: &str) -> PathBuf {
        // Hashing keeps arbitrary persisted IDs from escaping the cache directory.
        self.catalog_dir
            .join(format!("{:x}.json", Sha256::digest(source_id.as_bytes())))
    }

    fn discard_persisted_catalog(&self, source_id: &str) {
        self.remove_catalog_copy(source_id, &self.persisted_catalog_path(source_id));
    }

    /// Removes the copy through the durable primitive. Callers hold the source lock, so the
    /// removal is submitted in the same order as the state change that invalidates the copy.
    fn remove_catalog_copy(&self, source_id: &str, path: &Path) {
        self.enqueue_catalog_copy_job(
            source_id,
            CatalogCopyJob::Remove {
                path: path.to_owned(),
            },
        );
    }

    /// Only buffers the job: the disk work runs on the blocking pool inside the source's
    /// serialized queue, so no caller touches the disk while holding the source lock.
    /// Returns whether the worker accepted it.
    fn enqueue_catalog_copy_job(&self, source_id: &str, job: CatalogCopyJob) -> bool {
        let queue = self.catalog_copy_queue(source_id);
        if matches!(job, CatalogCopyJob::Store { .. }) {
            queue.stores.fetch_add(1, Ordering::AcqRel);
        }
        if queue.jobs.send(job).is_err() {
            tracing::debug!(source_id, "the local catalog copy worker is gone");
            return false;
        }
        true
    }

    /// Returns the serialized queue of a source's copy jobs and starts its worker on first
    /// use. One worker per source keeps a slow disk for one source from stalling the others.
    fn catalog_copy_queue(&self, source_id: &str) -> CatalogCopyQueue {
        let mut queues = self.catalog_copies.lock().unwrap();
        if let Some(queue) = queues.get(source_id) {
            return queue.clone();
        }
        let (jobs, mut receiver) = mpsc::unbounded_channel();
        let queue = CatalogCopyQueue {
            jobs: jobs.clone(),
            revoked: Arc::default(),
            stores: Arc::default(),
        };
        queues.insert(source_id.to_owned(), queue.clone());
        let owner = self.owner.clone();
        let worker_source = source_id.to_owned();
        self.runtime.spawn(async move {
            while let Some(job) = receiver.recv().await {
                let owner = owner.clone();
                let source_id = worker_source.clone();
                // Each job owns a blocking pool slot until its disk work is complete.
                let outcome = tokio::task::spawn_blocking(move || {
                    run_catalog_copy_job(&owner, &source_id, job)
                })
                .await;
                if let Err(error) = outcome {
                    tracing::warn!(
                        source_id = %worker_source,
                        error = %error,
                        "local catalog copy job panicked"
                    );
                }
            }
        });
        queue
    }

    /// Stores a copy of the latest complete success behind every earlier job of the source.
    fn persist_catalog(
        &self,
        source: &DiscoverySource,
        provider: &Provider,
        epoch: Uuid,
        targets: Arc<[DiscoveryTarget]>,
        refreshed_at: Option<SystemTime>,
    ) {
        self.enqueue_catalog_copy_job(
            &source.id,
            CatalogCopyJob::Store {
                path: self.persisted_catalog_path(&source.id),
                source: source.clone(),
                provider: provider.clone(),
                epoch,
                targets,
                refreshed_at,
            },
        );
    }

    /// Encodes and writes the copy on the blocking pool. The previous copy is replaced only
    /// while the slot that produced this catalog still owns the source.
    fn store_catalog_copy(
        &self,
        source_id: &str,
        path: &Path,
        source: &DiscoverySource,
        provider: &Provider,
        epoch: Uuid,
        targets: Arc<[DiscoveryTarget]>,
        refreshed_at: Option<SystemTime>,
    ) {
        let record = PersistedCatalog {
            version: PERSISTED_CATALOG_VERSION,
            source_id: source.id.clone(),
            identity: catalog_identity(source, provider),
            refreshed_at: refreshed_at.and_then(|time| {
                time.duration_since(SystemTime::UNIX_EPOCH)
                    .ok()
                    .map(|since| since.as_secs())
            }),
            targets: targets.to_vec(),
        };
        let Ok(bytes) = serde_json::to_vec(&record) else {
            tracing::warn!(source_id, "failed to encode the local catalog copy");
            return;
        };
        if bytes.len() > MAX_PERSISTED_CATALOG_BYTES {
            // The copy must describe the latest success, so an oversized catalog is not kept.
            tracing::debug!(
                source_id,
                bytes = bytes.len(),
                "local catalog copy exceeds the size limit"
            );
            self.remove_catalog_copy(source_id, path);
            return;
        }
        let mut superseded = false;
        let result = durable_write_with_before_replace(path, &bytes, || {
            // The source may have been reconfigured, suspended or removed while the copy
            // was written. A later removal cannot run concurrently: it is queued behind.
            let current = self
                .sources
                .lock()
                .unwrap()
                .get(source_id)
                .is_some_and(|slot| {
                    slot.epoch == epoch && slot.source.persist_catalog && !slot.suspended
                });
            if !current {
                superseded = true;
            }
            current
                .then_some(())
                .ok_or_else(|| io::Error::other("local catalog copy superseded"))
        });
        match result {
            // A stored latest success makes the copy usable again after a refused removal.
            Ok(()) => self
                .catalog_copy_queue(source_id)
                .revoked
                .store(false, Ordering::Release),
            Err(_) if superseded => {
                tracing::debug!(source_id, "skipped a superseded local catalog copy")
            }
            Err(error) => tracing::warn!(
                source_id,
                error = %error,
                "failed to store the local catalog copy"
            ),
        }
    }

    /// Fills the slot that requested the copy. Visibility and opening stay gated by the
    /// live provider; a copy read for another generation, a suspended, disabled or no longer
    /// kept source, or a copy marked revoked is ignored, and a visibility request deferred
    /// while the copy was read is honoured once the copy proves unusable.
    fn land_catalog_restore(
        &self,
        source_id: &str,
        token: Uuid,
        epoch: Uuid,
        record: io::Result<Option<PersistedCatalog>>,
        revoked: bool,
        stores: u64,
    ) {
        let mut slots = self.sources.lock().unwrap();
        let Some(slot) = slots.get_mut(source_id) else {
            return;
        };
        if slot.catalog_restore != Some(token) {
            return;
        }
        slot.catalog_restore = None;
        let deferred = std::mem::take(&mut slot.catalog_restore_deferred);
        // The bytes belong to the generation that started the read. A source reconfigured,
        // opted out, disabled or suspended meanwhile must not publish them.
        let current = slot.epoch == epoch
            && !slot.suspended
            && slot.source.enabled
            && slot.source.persist_catalog
            && slot.provider.is_some();
        let mut restored = false;
        if current {
            // A store submitted since this read started has replaced the file it read.
            let superseded_store = self
                .catalog_copies
                .lock()
                .unwrap()
                .get(source_id)
                .is_some_and(|queue| queue.stores.load(Ordering::Acquire) != stores);
            match record {
                Ok(Some(record))
                    if !revoked
                        && record.version == PERSISTED_CATALOG_VERSION
                        && record.source_id == slot.source.id
                        && slot.provider.as_ref().is_some_and(|provider| {
                            record.identity == catalog_identity(&slot.source, provider)
                        }) =>
                {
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
                    slot.snapshot.complete = true;
                    slot.snapshot.refreshed_at = record.refreshed_at.and_then(|seconds| {
                        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
                    });
                    restored = true;
                }
                _ if superseded_store => {}
                Ok(Some(_)) => self.discard_persisted_catalog(source_id),
                Ok(None) => {}
                Err(error) => {
                    tracing::debug!(
                        source_id,
                        error = %error,
                        "discarding an unreadable local catalog copy"
                    );
                    self.discard_persisted_catalog(source_id);
                }
            }
        }
        let queued = !restored
            && deferred
            && slot.source.enabled
            && !slot.suspended
            && slot.provider.is_some()
            && slot.queue_refresh();
        drop(slots);
        if restored || queued {
            self.changed();
        }
    }
}

/// Runs one copy job on the blocking pool. The source lock is only taken while the job
/// checks or updates slot state, never while the disk is touched.
fn run_catalog_copy_job(owner: &Weak<DiscoveryService>, source_id: &str, job: CatalogCopyJob) {
    match (job, owner.upgrade()) {
        (CatalogCopyJob::Load { path, token, epoch }, Some(host)) => {
            let queue = host.catalog_copy_queue(source_id);
            let stores = queue.stores.load(Ordering::Acquire);
            let record = read_persisted_catalog(&path);
            let revoked = queue.revoked.load(Ordering::Acquire);
            host.land_catalog_restore(source_id, token, epoch, record, revoked, stores);
        }
        (
            CatalogCopyJob::Store {
                path,
                source,
                provider,
                epoch,
                targets,
                refreshed_at,
            },
            Some(host),
        ) => host.store_catalog_copy(
            source_id,
            &path,
            &source,
            &provider,
            epoch,
            targets,
            refreshed_at,
        ),
        (CatalogCopyJob::Remove { path }, host) => {
            // A removal submitted last must still run after the service is gone.
            let removed = remove_or_empty_catalog_copy(&path, source_id);
            if let Some(host) = host {
                host.catalog_copy_queue(source_id)
                    .revoked
                    .store(!removed, Ordering::Release);
            }
        }
        (_, None) => {}
    }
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

fn read_persisted_catalog(path: &Path) -> io::Result<Option<PersistedCatalog>> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // Bound the read so a replaced or corrupt file cannot load an unbounded catalog at startup.
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_PERSISTED_CATALOG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PERSISTED_CATALOG_BYTES {
        return Err(io::Error::other(
            "local catalog copy exceeds the size limit",
        ));
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// Removes the copy, or empties it in place when its directory entry cannot be removed,
/// so a refused deletion cannot bring a revoked catalog back after a restart. Returns
/// whether the copy is gone or unreadable.
fn remove_or_empty_catalog_copy(path: &Path, source_id: &str) -> bool {
    let Err(error) = durable_remove(path) else {
        return true;
    };
    // Truncation needs write access to the file only, which a directory refusing removal
    // does not take away.
    match OpenOptions::new().write(true).open(path).and_then(|file| {
        file.set_len(0)?;
        file.sync_all()
    }) {
        Ok(()) => {
            tracing::debug!(
                source_id,
                error = %error,
                "emptied the local catalog copy in place"
            );
            true
        }
        Err(empty_error) => {
            tracing::warn!(
                source_id,
                error = %error,
                empty_error = %empty_error,
                "failed to remove the local catalog copy"
            );
            false
        }
    }
}

fn current(
    owner: &Weak<DiscoveryService>,
    id: &str,
    cancel: &CancellationToken,
) -> Option<(DiscoverySource, Provider, bool)> {
    let owner = owner.upgrade()?;
    let slots = owner.sources.lock().unwrap();
    let slot = slots.get(id)?;
    if cancel.is_cancelled() {
        return None;
    }
    Some((slot.source.clone(), slot.provider.clone()?, slot.suspended))
}

fn apply_failure(slot: &mut Slot, failure: DiscoveryFailure) {
    let suspends = failure.suspends_source();
    tracing::warn!(
        source_id = %slot.source.id,
        suspends,
        failure = ?failure,
        "discovery source failed"
    );
    if suspends {
        slot.snapshot = CatalogSnapshot::default();
        slot.directory_targets.clear();
        slot.suspended = true;
        slot.epoch = Uuid::new_v4();
        slot.catalog_authority.cancel();
        slot.catalog_authority = slot.cancel.child_token();
        slot.authority.cancel();
        slot.authority = slot.cancel.child_token();
    }
    slot.snapshot.failure = Some(failure);
}

async fn wait_period(period: Option<Duration>) {
    match period {
        Some(delay) => tokio::time::sleep(delay).await,
        None => std::future::pending().await,
    }
}

async fn enumerate(
    source: &DiscoverySource,
    provider: &Provider,
    cancel: &CancellationToken,
    refresh_id: String,
) -> Result<DiscoveryPage, DiscoveryFailure> {
    let deadline = Instant::now() + ENUMERATION_TIMEOUT;
    let pages = async {
        let mut cursors = HashSet::new();
        let mut targets = BTreeMap::new();
        let mut cursor = None;
        loop {
            let listing = provider.list(source, &refresh_id, cursor, cancel).await?;
            let DiscoveryPage {
                targets: page,
                next_cursor,
            } = listing;
            for target in page {
                if target.id.is_empty() || target.label.is_empty() {
                    return Err(DiscoveryFailure::InvalidResponse);
                }
                if let Some(previous) = targets.insert(target.id.clone(), target.clone())
                    && previous != target
                {
                    return Err(DiscoveryFailure::InvalidResponse);
                }
            }
            match next_cursor {
                None => {
                    return Ok(DiscoveryPage {
                        targets: targets.into_values().collect(),
                        next_cursor: None,
                    });
                }
                Some(next) if !next.is_empty() && cursors.insert(next.clone()) => {
                    cursor = Some(next)
                }
                Some(_) => return Err(DiscoveryFailure::InvalidResponse),
            }
            // A provider can immediately produce another page without yielding to Tokio's timer.
            if Instant::now() >= deadline {
                return Err(DiscoveryFailure::Unavailable);
            }
            tokio::task::yield_now().await;
        }
    };
    let result = tokio::select! {
        biased;
        _=cancel.cancelled()=>Err(DiscoveryFailure::Unavailable),
        r=timeout_at(deadline,pages)=>r.unwrap_or(Err(DiscoveryFailure::Unavailable)),
    };
    if result.is_err() {
        provider.cancel_list(source, &refresh_id).await;
    }
    result
}
