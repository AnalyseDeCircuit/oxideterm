// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::{sync::Weak, time::Instant};

const MAX_DIRECTORIES: usize = 8;
const MAX_ENTRIES: usize = 4096;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(30);

type Owner = Weak<dyn Send + Sync>;
type Delivery = delivery::ActiveDeliverySender<SftpWorkerResult>;

struct CachedDirectory {
    listing: RemoteSftpListing,
    bytes: usize,
    fetched: Instant,
}

#[derive(Default)]
struct DirectoryCache {
    owner: Option<Owner>,
    owner_changed: bool,
    directories: VecDeque<CachedDirectory>,
    invalidation: u64,
}

impl DirectoryCache {
    fn use_owner(&mut self, owner: &Owner) {
        // Compare the exact shared subsystem or elevated login, not a host,
        // username or logical node that might now refer to a new transport.
        if !self.owner.as_ref().is_some_and(|old| old.ptr_eq(owner)) {
            self.directories.clear();
            self.owner = Some(owner.clone());
            self.owner_changed = true;
        }
        self.directories
            .retain(|entry| entry.fetched.elapsed() < TTL);
    }

    fn weight(listing: &RemoteSftpListing) -> Option<usize> {
        if listing.files.len() > MAX_ENTRIES || !listing.cwd.starts_with('/') {
            return None;
        }
        let mut bytes = listing.cwd.len() + std::mem::size_of_val(listing.files.as_slice());
        for file in listing.files.iter() {
            bytes += file.name.len()
                + file.path.len()
                + [
                    &file.owner,
                    &file.group,
                    &file.permissions,
                    &file.symlink_target,
                ]
                .into_iter()
                .flatten()
                .map(String::len)
                .sum::<usize>();
        }
        (bytes <= MAX_BYTES).then_some(bytes)
    }

    fn save(&mut self, listing: &RemoteSftpListing, bytes: usize) {
        let mut total = bytes;
        let mut count = listing.files.len();
        self.directories.truncate(MAX_DIRECTORIES - 1);
        let keep = self
            .directories
            .iter()
            .take_while(|d| {
                total += d.bytes;
                count += d.listing.files.len();
                total <= MAX_BYTES && count <= MAX_ENTRIES
            })
            .count();
        self.directories.truncate(keep);
        self.directories.push_front(CachedDirectory {
            listing: listing.clone(),
            bytes,
            fetched: Instant::now(),
        });
    }
}

/// Only the live pane holds a strong ticket. Starting another request revokes
/// both queued UI updates and the previous worker's next directory RPC.
#[derive(Default)]
pub(crate) struct BrowseSlot {
    active: Option<Arc<()>>,
    cache: Option<Arc<parking_lot::Mutex<DirectoryCache>>>,
    pub(crate) delayed: bool,
    pub(crate) preview: Option<Arc<Vec<SftpFileEntry>>>,
    pub(crate) preview_order: crate::file_list::FileOrder,
}

impl BrowseSlot {
    pub(crate) fn invalidate_directory(&mut self, path: &str) {
        if let Some(cache) = &self.cache {
            let mut cache = cache.lock();
            cache.directories.retain(|entry| entry.listing.cwd != path);
            // An older response can still finish navigation but must not refill stale previews.
            cache.invalidation = cache.invalidation.wrapping_add(1);
        }
    }

    pub(crate) fn take_owner_change(&self) -> bool {
        self.cache
            .as_ref()
            .is_some_and(|cache| std::mem::take(&mut cache.lock().owner_changed))
    }

    pub(crate) fn begin(&mut self, pane: SftpPane) -> BrowseTicket {
        self.delayed = false;
        self.preview = None;
        self.preview_order = Default::default();
        let active = self.active.insert(Arc::new(()));
        let cache = self.cache.get_or_insert_with(Default::default).clone();
        let invalidation = cache.lock().invalidation;
        BrowseTicket {
            invalidation,
            pane,
            live: Arc::downgrade(active),
            cache,
        }
    }

    pub(crate) fn stop(&mut self) -> bool {
        self.preview = None;
        self.preview_order = Default::default();
        self.delayed = false;
        self.active.take().is_some()
    }
}

pub(crate) struct BrowseTicket {
    invalidation: u64,
    pane: SftpPane,
    live: Weak<()>,
    cache: Arc<parking_lot::Mutex<DirectoryCache>>,
}

#[derive(Debug)]
pub enum BrowseUpdate {
    Delayed,
    Preview(Arc<Vec<SftpFileEntry>>),
    Finished(Box<SftpWorkerResult>),
}

impl BrowseTicket {
    pub(super) fn observe_owner(&self, owner: &Owner) {
        let mut cache = self.cache.lock();
        if self.current() {
            cache.use_owner(owner);
        }
    }

    pub(super) fn current(&self) -> bool {
        self.live.strong_count() != 0
    }

    fn send(&self, tx: &Delivery, update: BrowseUpdate) {
        if self.current() {
            let _ = tx.send(SftpWorkerResult::Browse {
                pane: self.pane,
                ticket: self.live.clone(),
                update,
            });
        }
    }

    pub(super) fn finish(&self, tx: &Delivery, result: SftpWorkerResult) {
        self.send(tx, BrowseUpdate::Finished(Box::new(result)));
    }

    pub(super) async fn run<T>(
        &self,
        tx: &Delivery,
        future: impl std::future::Future<Output = T>,
    ) -> T {
        tokio::pin!(future);
        tokio::select! {
            biased;
            result = &mut future => result,
            _ = tokio::time::sleep(Duration::from_millis(150)) => {
                self.send(tx, BrowseUpdate::Delayed);
                future.await
            }
        }
    }

    pub(super) fn preview(&self, tx: &Delivery, owner: &Owner, path: &str) {
        let mut cache = self.cache.lock();
        if !self.current() {
            return;
        }
        cache.use_owner(owner);
        let preview = cache
            .directories
            .iter()
            .find(|d| d.listing.cwd == path)
            .map(|d| d.listing.files.clone());
        drop(cache);
        if let Some(files) = preview {
            self.send(tx, BrowseUpdate::Preview(files));
        }
    }

    pub(super) fn provisional(&self, tx: &Delivery, listing: RemoteSftpListing) {
        // Preview rows never enter the authoritative selection, transfer or directory cache.
        self.send(tx, BrowseUpdate::Preview(listing.files));
    }

    pub(super) fn remember(
        &self,
        owner: &Owner,
        path: &str,
        result: &Result<RemoteSftpListing, SftpError>,
    ) {
        if !self.current() {
            return;
        }
        let weight = result.as_ref().ok().and_then(DirectoryCache::weight);
        let mut cache = self.cache.lock();
        if !self.current() {
            return;
        }
        if cache.invalidation != self.invalidation {
            return;
        }
        cache.use_owner(owner);
        cache.directories.retain(|d| d.listing.cwd != path);
        if let Ok(listing) = result {
            cache.directories.retain(|d| d.listing.cwd != listing.cwd);
            if let Some(bytes) = weight {
                cache.save(listing, bytes);
            }
        }
    }
}
