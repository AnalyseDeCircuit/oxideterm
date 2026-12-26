use crate::{DiscoveryFailure, DiscoveryPage, DiscoveryProvider, DiscoverySource, DiscoveryTarget};
mod persistence;
use persistence::{PERSISTED_CATALOG_DIR, validate_targets};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{
    runtime::Runtime,
    sync::{Notify, watch},
    time::{Instant, timeout_at},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const ENUMERATION_TIMEOUT: Duration = Duration::from_secs(120);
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
    invalidation: Weak<watch::Sender<()>>,
}

impl DiscoveredTargetBinding {
    pub fn is_current(&self) -> bool {
        self.generation.strong_count() > 0
    }

    pub async fn invalidated(&self) {
        let Some(mut receiver) = self.invalidation.upgrade().map(|tx| tx.subscribe()) else {
            return;
        };
        let _ = receiver.changed().await;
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
    pub targets: Arc<[DiscoveredTargetBinding]>,
}

/// Held by an open request until its last provider cleanup reply or process termination.
pub struct DiscoveryPendingOpen {
    _owner: watch::Sender<()>,
}

type Rows = Arc<[Arc<CatalogEntry>]>;
type SourceRows = Arc<std::sync::OnceLock<Rows>>;
#[derive(Default)]
struct VisibleRows {
    sources: Vec<Weak<std::sync::OnceLock<Rows>>>,
    entries: Rows,
}
struct Slot {
    saved_copy: Option<(Weak<[DiscoveryTarget]>, Uuid, String)>,
    rows: SourceRows,
    bindings: Option<Arc<[DiscoveredTargetBinding]>>,
    source: DiscoverySource,
    provider: Option<Provider>,
    snapshot: CatalogSnapshot,
    directory_targets: HashMap<String, DirectoryTarget>,
    cancel: CancellationToken,
    catalog_authority: CancellationToken,
    authority: CancellationToken,
    pending: Option<watch::Sender<()>>,
    drained: watch::Receiver<()>,
    copy_removed: Arc<AtomicBool>,
    keep_copy: bool,
    live_listing: bool,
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
    alive: Arc<watch::Sender<()>>,
    generation: Arc<()>,
    revision: Option<String>,
}

impl Default for DirectoryTarget {
    fn default() -> Self {
        Self {
            incarnation: Uuid::new_v4(),
            alive: Arc::new(watch::channel(()).0),
            generation: Arc::new(()),
            revision: None,
        }
    }
}

impl DirectoryTarget {
    fn invalidate(&mut self) {
        self.incarnation = Uuid::new_v4();
        self.generation = Arc::new(());
        self.alive = Arc::new(watch::channel(()).0);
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

    /// Only a waiting tree needs a replacement request when the read is abandoned.
    fn abandon_catalog_restore(&mut self) {
        let pending = self.catalog_restore.take().is_some();
        let deferred = std::mem::take(&mut self.catalog_restore_deferred);
        if pending
            && deferred
            && self.source.enabled
            && !self.suspended
            && self.provider.is_some()
            && self.snapshot.failure.is_none()
        {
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
    visible: Mutex<VisibleRows>,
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
    owner: Weak<Self>,
}

static SERVICES: LazyLock<Mutex<HashMap<PathBuf, Weak<DiscoveryService>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl DiscoveryService {
    pub fn shared(path: &Path, runtime: &Arc<Runtime>) -> Arc<Self> {
        // The library file may not exist yet. Resolve its parent so aliases still share a worker.
        let path = path.canonicalize().unwrap_or_else(|_| {
            let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
            match (
                absolute.parent().and_then(|p| p.canonicalize().ok()),
                absolute.file_name(),
            ) {
                (Some(parent), Some(name)) => parent.join(name),
                _ => absolute,
            }
        });
        let mut services = SERVICES.lock().unwrap();
        if let Some(owner) = services.get(&path).and_then(Weak::upgrade) {
            return owner;
        }
        services.retain(|_, owner| owner.strong_count() > 0);
        let service = Arc::new_cyclic(|owner| Self {
            runtime: runtime.clone(),
            sources: Mutex::new(BTreeMap::new()),
            visible: Default::default(),
            changes: watch::channel(0).0,
            leases: Mutex::new(HashMap::new()),
            global_proxy: Default::default(),
            catalog_dir: path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(PERSISTED_CATALOG_DIR),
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
            .directory_targets
            .get(target)
            .map(|t| t.revision.clone())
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
                && s.directory_targets.contains_key(target)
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
        slot.keep_copy = false;
        slot.directory_targets.clear();
        slot.rows = Default::default();
        slot.bindings = None;
        slot.epoch = Uuid::new_v4();
        slot.suspended = true;
        slot.source.enabled = false;
        slot.source.removal_pending = true;
        slot.snapshot.refreshing = false;
        slot.cancel.cancel();
        self.start_copy_removal(slot);
        let drained = slot.drained.clone();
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
        let mut slots = self.sources.lock().unwrap();
        let slot = slots
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Unknown source"))?;
        anyhow::ensure!(
            slot.source.removal_pending && slot.drained.has_changed().is_err(),
            "Source cleanup is still in progress"
        );
        anyhow::ensure!(
            slot.copy_removed.load(Ordering::Acquire),
            "Local catalog cleanup failed"
        );
        let mut updated = settings.settings().discovery_sources.clone();
        updated.retain(|s| s.id != id);
        settings.replace_discovery_sources(updated)?;
        slots.remove(id);
        drop(slots);
        self.leases.lock().unwrap().remove(id);
        self.changed();
        Ok(())
    }

    pub fn visible_entries(&self) -> Arc<[Arc<CatalogEntry>]> {
        let mut cached = self.visible.lock().unwrap();
        let slots = self.sources.lock().unwrap();
        let visible = slots
            .values()
            .filter(|s| s.source.enabled && !s.suspended && s.provider.is_some());
        if visible
            .clone()
            .map(|slot| Arc::as_ptr(&slot.rows))
            .eq(cached.sources.iter().map(Weak::as_ptr))
        {
            return cached.entries.clone();
        }
        let sources: Vec<_> = visible
            .map(|s| {
                (
                    s.source.id.clone(),
                    s.source.name.clone(),
                    s.snapshot.targets.clone(),
                    s.rows.clone(),
                )
            })
            .collect();
        drop(slots);
        cached.sources = sources
            .iter()
            .map(|(_, _, _, r)| Arc::downgrade(r))
            .collect();
        cached.entries = sources
            .iter()
            .flat_map(|(id, name, targets, rows)| {
                rows.get_or_init(|| {
                    targets
                        .iter()
                        .map(|target| {
                            Arc::new(CatalogEntry {
                                row_id: format!("discovery:{}:{}{}", id.len(), id, target.id),
                                source_id: id.clone(),
                                target_id: target.id.clone(),
                                source_name: name.clone(),
                                label: target.label.clone(),
                                detail: target.detail.clone(),
                                scope: target.scope.clone(),
                                tags: target.tags.clone(),
                                group_paths: target.group_paths.clone(),
                            })
                        })
                        .collect()
                })
                .iter()
                .cloned()
            })
            .collect();
        cached.entries.clone()
    }

    /// Capture labels and target generations under the same lock so a replacement
    /// cannot inherit a reference originally presented for a different asset.
    pub fn directory_snapshot(&self) -> Vec<DirectorySourceSnapshot> {
        self.sources
            .lock()
            .unwrap()
            .values_mut()
            .filter(|s| s.source.enabled)
            .map(|slot| {
                let available = slot.provider.is_some() && !slot.suspended;
                let targets = if available {
                    slot.bindings
                        .get_or_insert_with(|| {
                            slot.snapshot
                                .targets
                                .iter()
                                .filter_map(|t| {
                                    let grant = slot.directory_targets.get(&t.id)?;
                                    Some(DiscoveredTargetBinding {
                                        source_id: slot.source.id.clone(),
                                        source_name: slot.source.name.clone(),
                                        target_id: t.id.clone(),
                                        label: t.label.clone(),
                                        group_paths: t
                                            .group_paths
                                            .iter()
                                            .map(|path| {
                                                path.iter().map(|s| s.label.clone()).collect()
                                            })
                                            .collect(),
                                        incarnation: grant.incarnation,
                                        generation: Arc::downgrade(&grant.generation),
                                        invalidation: Arc::downgrade(&grant.alive),
                                    })
                                })
                                .collect()
                        })
                        .clone()
                } else {
                    Arc::default()
                };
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
        let mut changed = false;
        slots.retain(|id, _| {
            let keep = ids.contains(id);
            changed |= !keep;
            if !keep {
                self.discard_persisted_catalog(id);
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
            let keep_copy =
                source.enabled && source.persist_catalog && !source.removal_pending && approved;
            if !keep_copy
                && !source.removal_pending
                && slots.get(&source.id).is_none_or(|old| old.keep_copy)
            {
                self.discard_persisted_catalog(&source.id);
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
                slot.keep_copy = keep_copy;
                if same_provider && slot.source == source {
                    continue;
                }
                if same_provider
                    && !source.removal_pending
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
                    if slot.source.name != source.name {
                        slot.rows = Default::default();
                        slot.bindings = None;
                    }
                    slot.source = source;
                    if !slot.source.persist_catalog {
                        // A read started for a copy this source no longer keeps must not
                        // publish it, even if the source is opted back in before it returns.
                        slot.saved_copy = None;
                        slot.abandon_catalog_restore();
                    }
                    if changed_config || changed_open_preferences {
                        slot.epoch = Uuid::new_v4();
                        slot.bindings = None;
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
                        && keep_copy
                        && slot.live_listing
                        && !slot.suspended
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
                saved_copy: None,
                rows: Default::default(),
                bindings: None,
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
                keep_copy,
                live_listing: false,
                copy_removed: Arc::default(),
                catalog_restore: None,
                catalog_restore_deferred: false,
                refresh: Arc::new(Notify::new()),
                reschedule: Arc::new(Notify::new()),
                epoch: Uuid::new_v4(),
            };
            if slot.source.removal_pending {
                self.start_copy_removal(&mut slot);
            } else if keep_copy && !slot.suspended && slot.provider.is_some() {
                self.restore_catalog(&mut slot);
            }
            if slot.source.enabled && slot.provider.is_some() {
                self.start_directory(&slot);
            }
            slots.insert(slot.source.id.clone(), slot);
            changed = true;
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
                slot.catalog_restore_deferred = false;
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
                        if slot.snapshot.targets.as_ref() != listing.targets.as_slice() {
                            slot.rows = Default::default();
                            slot.bindings = None;
                            slot.directory_targets = listing
                                .targets
                                .iter()
                                .map(|entry| {
                                    let mut target = slot
                                        .directory_targets
                                        .remove(&entry.id)
                                        .unwrap_or_default();
                                    if target.revision != entry.target_revision {
                                        target.invalidate();
                                        target.revision.clone_from(&entry.target_revision);
                                    }
                                    (entry.id.clone(), target)
                                })
                                .collect();
                            slot.snapshot.targets = listing.targets.into();
                        }
                        slot.snapshot.complete = true;
                        slot.live_listing = true;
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
                        if slot.keep_copy {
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
        slot.rows = Default::default();
        slot.bindings = None;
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
            validate_targets(&mut targets, page)?;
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
