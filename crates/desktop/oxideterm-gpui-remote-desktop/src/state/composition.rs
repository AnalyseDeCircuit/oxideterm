// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_remote_desktop::RemoteDesktopFrameDeliverySlot;
use std::time::{Duration, Instant};

/// One writer per session. The window owns the renderer and published packets;
/// only the background writer edits the CPU backing.
pub(crate) struct FrameComposition {
    state: RemoteDesktopViewState,
    pub stats: RemoteDesktopFrameApplyStats,
    pub elapsed: Duration,
    pub budget_hit: bool,
    pub(crate) lineage_changed: bool,
    // A complete base or a collapsed backlog supersedes the previous GPU tail.
    replaces: bool,
    refresh: bool,
}

impl RemoteDesktopViewState {
    pub(crate) fn new_stream(&self) -> FrameComposition {
        // A replacement helper cannot write through the frozen image of its predecessor.
        let mut state = Self::new("", self.protocol);
        state.frame_generation = self.frame_generation;
        state.texture_generation = self.texture_generation;
        state.begin_composition()
    }

    pub(crate) fn begin_composition(&self) -> FrameComposition {
        // Don't clone the session, clipboard, cursor or recycled pixel buffers.
        let mut state = Self::new("", self.protocol);
        // A reset can arrive alone while an earlier base is still in the mailbox.
        state.status = self.status;
        state.size = self.size;
        state.corrupted_frame = self.corrupted_frame;
        state.active_graphics_epoch = self.active_graphics_epoch;
        state.awaiting_graphics_epoch = self.awaiting_graphics_epoch;
        state.frame_generation = self.frame_generation;
        state.texture_generation = self.texture_generation;
        state.frame_image = self
            .frame_image
            .as_ref()
            .map(|image| CachedRemoteDesktopFrameImage {
                pending_texture_updates: Default::default(),
                prepared_texture_uploads: Default::default(),
                ..image.clone()
            });
        FrameComposition {
            state,
            stats: Default::default(),
            elapsed: Duration::ZERO,
            budget_hit: false,
            lineage_changed: false,
            replaces: false,
            refresh: false,
        }
    }

    pub(crate) fn publish_composition(&mut self, composition: FrameComposition) {
        let mut next = composition.state;
        self.awaiting_graphics_epoch = next.awaiting_graphics_epoch;
        if next.frame_generation == self.frame_generation
            && next.texture_generation == self.texture_generation
        {
            return;
        }
        if let Some(old) = &self.frame_image {
            if let Some(new) = &mut next.frame_image
                && Arc::ptr_eq(&old.texture, &new.texture)
            {
                if composition.refresh || (!composition.replaces && !new.prepend_unpainted(old)) {
                    new.surface().invalidate_renderer();
                }
            } else {
                // Intermediate textures may never have been seen by the renderer.
                self.retired_textures.push(old.texture.clone());
            }
        }
        self.frame_image = next.frame_image.take();
        self.active_graphics_epoch = next.active_graphics_epoch;
        self.texture_generation = next.texture_generation;
        self.frame_generation = next.frame_generation;
        self.corrupted_frame = next.corrupted_frame;
        self.status = next.status;
        self.size = next.size;
        self.message = None;
        self.error_category = None;
        self.pending_resize = None;
    }
}

impl FrameComposition {
    pub(crate) fn route_surface_failure(&self, input: &Arc<tokio::sync::Notify>) {
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        if let Some(native) = self
            .state
            .frame_image
            .as_ref()
            .and_then(|i| i.native.as_ref())
        {
            native.route(input);
        }
    }

    pub(crate) fn successor(&self) -> Self {
        self.state.begin_composition()
    }

    pub(crate) fn snapshot(
        &self,
        after_generation: Option<u64>,
    ) -> Option<RemoteDesktopFrameSnapshot> {
        self.state.frame_snapshot_where(|generation, size| {
            after_generation != Some(generation)
                && u64::from(size.width) * u64::from(size.height)
                    <= oxideterm_public_mcp::calls::DESKTOP_MAX_FRAME_PIXELS
        })
    }

    pub(crate) fn generation(&self) -> u64 {
        self.state.frame_generation
    }

    fn lineage(&self) -> (Option<u64>, Option<u64>, Option<RemoteDesktopSize>) {
        (
            self.state.active_graphics_epoch,
            self.state.awaiting_graphics_epoch,
            self.state.frame_size(),
        )
    }

    /// The producer alone folds packets that have not been acquired by a window.
    /// Carry every source-dependent operation, or replace the chain with a checkpoint.
    pub(crate) fn absorb(&mut self, older: Self) {
        // Removing a packet for folding is not an acknowledgement from the
        // window. Even a replacement base must preserve an undelivered change.
        self.lineage_changed |= older.lineage_changed;
        if !self.replaces
            && let (Some(new), Some(old)) = (&mut self.state.frame_image, &older.state.frame_image)
        {
            if Arc::ptr_eq(&new.texture, &old.texture) {
                if !older.refresh {
                    new.discard_covered_pixels(old);
                }
                self.refresh = older.refresh || !new.prepend_unpainted(old);
                self.replaces = older.replaces || self.refresh;
            } else {
                self.refresh = true;
                self.replaces = true;
            }
        }
        self.elapsed = self.elapsed.saturating_add(older.elapsed);
        self.budget_hit |= older.budget_hit;
        self.stats.first_trace_id = older.stats.first_trace_id.or(self.stats.first_trace_id);
        self.stats.last_trace_id = self.stats.last_trace_id.or(older.stats.last_trace_id);
        // Pending counts describe the latest packet; other counters span all consumed input.
        macro_rules! accumulate {
            ($($field:ident),+) => { $(self.stats.$field = self.stats.$field.saturating_add(older.stats.$field);)+ };
        }
        accumulate!(
            events,
            full_frames,
            frame_updates,
            dirty_updates_applied,
            dirty_updates_rejected,
            full_update_recoveries,
            corrupted_frames,
            dirty_rect_pixels,
            dirty_frame_pixels,
            dirty_tiles_refreshed,
            frame_tiles_created,
            frame_tiles_reused
        );
    }

    pub(crate) fn compose_latest(
        self,
        slot: &RemoteDesktopFrameDeliverySlot,
        unread: &async_channel::Receiver<Self>,
    ) -> Self {
        self.compose_over(slot, !unread.is_empty(), || unread.try_recv().ok())
    }

    /// While a display owns the mailbox, fold only the producer's private tail.
    pub(crate) fn compose_deferred(
        self,
        slot: &RemoteDesktopFrameDeliverySlot,
        deferred: &mut Option<Self>,
    ) -> Self {
        self.compose_over(slot, deferred.is_some(), || deferred.take())
    }

    fn compose_over(
        mut self,
        slot: &RemoteDesktopFrameDeliverySlot,
        backlogged: bool,
        mut take_previous: impl FnMut() -> Option<Self>,
    ) -> Self {
        // Only a shared backing can require a full-frame COW. Otherwise leave
        // the last packet available to the display throughout composition.
        let shared = backlogged
            && self.state.frame_image.as_ref().is_some_and(|image| {
                image
                    .bytes
                    .lock()
                    .is_ok_and(|bytes| Arc::strong_count(&bytes) > 1)
            });
        let mut previous = if shared { take_previous() } else { None };
        if let Some(older) = &mut previous
            && let (Some(new), Some(old)) = (&mut self.state.frame_image, &mut older.state.frame_image)
            && Arc::ptr_eq(&new.bytes, &old.bytes)
            && old.pending_texture_updates.lock().is_ok_and(|updates| {
                matches!(updates.as_slice(), [u] if u.draw.is_none() && is_full_frame_rect(old.size, u.rect))
            })
        {
            // Only an exclusively owned, unpublished base is reusable.
            // apply_update can now release its own upload before Arc::make_mut
            // and replace it with the final CPU image, including any copies.
            std::mem::swap(&mut new.pending_texture_updates, &mut old.pending_texture_updates);
            std::mem::swap(&mut new.prepared_texture_uploads, &mut old.prepared_texture_uploads);
            self.replaces = true;
        }
        let mut packet = self.compose(slot, backlogged);
        if let Some(old) = previous.or_else(|| {
            if packet.stats.events != 0 {
                take_previous()
            } else {
                None
            }
        }) {
            packet.absorb(old);
        }
        packet
    }

    /// A collapsed tail normally refreshes from the backing during paint.
    /// Keep that checkpoint immutable if the producer will advance ahead of it.
    pub(crate) fn reserve_refresh(&mut self) {
        if self.refresh
            && let Some(image) = self.state.frame_image.as_ref()
        {
            image.pin_checkpoint();
            self.refresh = false;
            self.replaces = true;
        }
    }

    pub(crate) fn compose(
        mut self,
        slot: &RemoteDesktopFrameDeliverySlot,
        backlogged: bool,
    ) -> Self {
        // This is a fairness bound on a shared executor, not a display timer.
        const MAX_EVENTS: usize = 64;
        const QUANTUM: Duration = Duration::from_millis(4);
        let start = Instant::now();
        let gate = self
            .state
            .frame_image
            .as_ref()
            .map(|image| image.checkpoint.clone());
        let mut checkpoint = gate
            .as_ref()
            .map(|g| g.lock().unwrap_or_else(|e| e.into_inner()));
        let mut count = 0;
        let events = std::iter::from_fn(|| {
            if !slot.is_visible()
                || count == MAX_EVENTS
                || (count > 0 && start.elapsed() >= QUANTUM)
            {
                return None;
            }
            // Keep ordered command batches intact; only a complete base may supersede them.
            let event = slot.take_region()?;
            count += 1;
            Some(event)
        });
        let previous = self.lineage();
        self.stats = self
            .state
            .apply_delivered_frames(events, Some(slot), backlogged);
        self.lineage_changed = self.lineage() != previous;
        self.replaces |= self.stats.full_frames != 0;
        self.state.retired_textures.clear();
        if let Some(image) = self.state.frame_image.as_mut()
            && let Some(epoch) = self.state.active_graphics_epoch
        {
            let version = Some((epoch, self.state.frame_generation));
            if let Some(lock) = checkpoint.as_mut()
                && gate
                    .as_ref()
                    .is_some_and(|g| Arc::ptr_eq(g, &image.checkpoint))
            {
                **lock = version;
            } else {
                *image.checkpoint.lock().unwrap_or_else(|e| e.into_inner()) = version;
            }
            image.published = version;
            if image.checkpoint_requested.swap(false, Ordering::AcqRel) {
                image.pin_checkpoint();
                self.replaces = true;
            }
        }
        self.elapsed = start.elapsed();
        self.budget_hit = count == MAX_EVENTS || self.elapsed >= QUANTUM;
        self
    }
}

impl CachedRemoteDesktopFrameImage {
    pub(super) fn pin_checkpoint(&self) {
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        if self.native.is_some() {
            return;
        }
        let rect = RemoteDesktopRect::new(0, 0, self.size.width, self.size.height);
        let sequence_ids = vec![self.next_texture_update_sequence - 1];
        let bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner()).clone();
        *self
            .pending_texture_updates
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = vec![RemoteDesktopTextureUpdate {
            draw: None,
            sequence_ids: sequence_ids.clone(),
            rect,
        }];
        *self
            .prepared_texture_uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Arc::new(vec![RemoteDesktopTextureUpload {
            draw: None,
            sequence_ids,
            rect,
            bytes,
            renderer_resource_generation: None,
        }]);
    }

    /// Only the producer can discard writes in an unclaimed pixel packet.
    /// Never move an upload across a copy, even if its destination is covered.
    fn discard_covered_pixels(&self, older: &Self) {
        let new = self
            .pending_texture_updates
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if new.is_empty() || new.iter().any(|u| u.draw.is_some()) {
            return;
        }
        let mut old = older
            .pending_texture_updates
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if old.is_empty() || old.iter().any(|u| u.draw.is_some()) {
            return;
        }
        let mut uploads = older
            .prepared_texture_uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // A previously packed rectangle may now be supplied as adjacent raw strips.
        // Only combine strips whose union has no holes; a bounding box is not proof.
        let mut coverage = Vec::<RemoteDesktopRect>::with_capacity(new.len());
        for update in new.iter() {
            let mut rect = update.rect;
            let mut index = 0;
            while index < coverage.len() {
                let other = coverage[index];
                if ((rect.x == other.x && rect.width == other.width)
                    || (rect.y == other.y && rect.height == other.height))
                    && texture_rects_touch_or_overlap(rect, other)
                {
                    rect = bounding_texture_rect(rect, coverage.swap_remove(index));
                    index = 0;
                } else {
                    index += 1;
                }
            }
            coverage.push(rect);
        }
        let covered = |r: RemoteDesktopRect| coverage.iter().any(|u| u.union(r) == Some(*u));
        old.retain(|u| !covered(u.rect));
        Arc::make_mut(&mut uploads).retain(|u| !covered(u.rect));
    }

    /// A paint may have acknowledged any prefix during composition. Join only
    /// the remaining immutable packets, never a stale snapshot of their IDs.
    fn prepend_unpainted(&mut self, previous: &Self) -> bool {
        let mut old_updates = previous
            .pending_texture_updates
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if old_updates.is_empty() {
            return true;
        }
        let mut old_uploads = previous
            .prepared_texture_uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut updates = self
            .pending_texture_updates
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut uploads = self
            .prepared_texture_uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let limit = oxideterm_remote_desktop::REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS;
        let byte_limit = frame_size_pixels(self.size) as usize * 4;
        // Exclude an immutable leading base from the delta budget. It is
        // needed exactly once, and no longer aliases a backing edited since.
        let base = old_uploads
            .first()
            .is_some_and(|u| u.draw.is_none() && is_full_frame_rect(self.size, u.rect));
        let (bytes, pixels) = old_uploads
            .iter()
            .skip(usize::from(base))
            .chain(uploads.iter())
            .fold((0usize, 0u64), |(bytes, pixels), u| {
                (
                    bytes.saturating_add(u.bytes.len()),
                    pixels.saturating_add(frame_rect_pixels(u.rect)),
                )
            });
        if old_updates.len() + updates.len() > limit
            || bytes >= byte_limit
            || pixels > frame_size_pixels(self.size) * 4
        {
            // The next paint will take a single complete checkpoint. Don't keep
            // a full-frame Arc alive across every offscreen delta (copy-on-write).
            updates.clear();
            *uploads = Arc::default();
            return false;
        }
        old_updates.append(&mut updates);
        std::mem::swap(&mut *old_updates, &mut *updates);
        Arc::make_mut(&mut old_uploads).append(Arc::make_mut(&mut uploads));
        std::mem::swap(&mut *old_uploads, &mut *uploads);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_remote_desktop::RemoteDesktopHelperEvent as Event;

    #[test]
    fn unread_uploads_reuse_backing_and_original_regions_without_mutating_displayed_pixels() {
        let size = RemoteDesktopSize {
            width: 3840,
            height: 2160,
        };
        let format = RemoteDesktopFrameFormat::Bgra8;
        let len = RemoteDesktopFrame::expected_len(size).unwrap();
        let slot = RemoteDesktopFrameDeliverySlot::new();
        let mut state = RemoteDesktopViewState::new("VM", RemoteDesktopProtocol::Vnc);
        let (tx, rx) = async_channel::bounded::<FrameComposition>(1);
        let base = || {
            let bytes = vec![255; len];
            let ptr = bytes.as_ptr();
            slot.push(Event::Frame {
                frame: RemoteDesktopFrame::new(size, format, bytes),
            });
            ptr
        };
        let patch = |x, value| {
            let bytes = [value, 1, 2, 255].repeat(64 * 64);
            let ptr = bytes.as_ptr();
            slot.push(Event::FrameUpdate {
                update: RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(x, 0, 64, 64),
                    format,
                    bytes,
                ),
            });
            ptr
        };
        let mut work = Some(state.new_stream());
        let mut pump = |inputs: &[*const u8]| {
            let mut packed = 0;
            let mut current = std::ptr::null();
            while slot.has_queued_frame_events() {
                let packet = work.take().unwrap().compose_latest(&slot, &rx);
                work = Some(packet.successor());
                let image = packet.state.frame_image.as_ref().unwrap();
                current = image.bytes.lock().unwrap().as_ptr();
                let uploads = image.prepared_texture_uploads.lock().unwrap().clone();
                for upload in uploads.iter() {
                    if upload.bytes.len() != len
                        && !inputs.contains(&upload.bytes.as_ptr())
                        && upload.sequence_ids[0]
                            > image
                                .next_texture_update_sequence
                                .saturating_sub(1 + inputs.len() as u64)
                    {
                        packed += upload.bytes.len();
                    }
                }
                tx.try_send(packet).unwrap();
            }
            (current, packed)
        };
        let original = base();
        pump(&[]);
        let (after, _) = pump(&[patch(0, 5)]);
        let unread_cow = usize::from(after != original) * len;
        state.publish_composition(rx.try_recv().unwrap());
        let surface = state.frame_surface().unwrap();
        let ready = surface.pending_texture_uploads(1);
        assert_eq!(&ready[0].bytes[..4], &[5, 1, 2, 255]);
        surface.acknowledge_texture_uploads(&ready);
        drop(ready);

        let mut packed = 0;
        for i in 0..8 {
            packed += pump(&[patch(0, i), patch(64, i + 8)]).1;
        }
        let latest = rx.try_recv().unwrap();
        let upload_bytes = latest
            .state
            .frame_image
            .as_ref()
            .unwrap()
            .prepared_texture_uploads
            .lock()
            .unwrap()
            .iter()
            .map(|u| u.bytes.len())
            .sum::<usize>();
        state.publish_composition(latest);
        let snapshot = state.frame_snapshot().unwrap();
        assert_eq!(&snapshot.bgra_bytes[..4], &[7, 1, 2, 255]);
        assert_eq!(&snapshot.bgra_bytes[256..260], &[15, 1, 2, 255]);
        drop(snapshot);

        let acquired = base();
        pump(&[]);
        state.publish_composition(rx.try_recv().unwrap());
        let display = state.frame_surface().unwrap().pending_texture_uploads(1);
        let (after, _) = pump(&[patch(0, 99)]);
        let held_cow = usize::from(after != acquired) * len;
        assert_eq!(&display[0].bytes[..4], &[255; 4]);
        assert_eq!(held_cow, len);
        assert_eq!(unread_cow, 0);
        // Only the first turn, when the mailbox was empty, may pack the two strips.
        assert!(packed <= 2 * 64 * 64 * 4);
        assert_eq!(upload_bytes, 2 * 64 * 64 * 4);
        println!(
            "4K: unread_cow={unread_cow}, packed={packed}, queued={upload_bytes}, held_cow={held_cow}"
        );
    }

    #[test]
    fn presentation_during_composition_neither_replays_copies_nor_tears_a_reset() {
        let size = RemoteDesktopSize {
            width: 3,
            height: 1,
        };
        let slot = RemoteDesktopFrameDeliverySlot::new();
        let mut state = RemoteDesktopViewState::new("VM", RemoteDesktopProtocol::Spice);
        slot.push(Event::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Bgra8,
                vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255],
            ),
        });
        state.publish_composition(state.begin_composition().compose(&slot, false));
        let initial = state.frame_surface().unwrap();
        initial.acknowledge_texture_uploads(&initial.pending_texture_uploads(1));

        let copy = Draw::CopyRect { x: 0, y: 0 }.update(size, RemoteDesktopRect::new(1, 0, 2, 1));
        slot.push(Event::FrameUpdate { update: copy });
        state.publish_composition(state.begin_composition().compose(&slot, false));
        let old = state.frame_surface().unwrap();
        let in_flight = old.pending_texture_uploads(1);
        assert_eq!(in_flight[0].draw, Some(Draw::CopyRect { x: 0, y: 0 }));

        let fill = Draw::SolidFill {
            bgra: [9, 0, 0, 255],
        };
        slot.push(Event::FrameUpdate {
            update: fill.update(size, RemoteDesktopRect::new(0, 0, 1, 1)),
        });
        let work = state.begin_composition().compose(&slot, false);
        old.acknowledge_texture_uploads(&in_flight);
        state.publish_composition(work);
        let current = state.frame_surface().unwrap();
        let packet = current.pending_texture_uploads(1);
        assert_eq!(
            packet.iter().map(|u| u.draw).collect::<Vec<_>>(),
            [Some(fill)]
        );

        // The CPU writer has completed but the foreground has not received its
        // result yet. A new renderer must not pair that backing with stale IDs.
        slot.push(Event::FrameUpdate {
            update: Draw::CopyRect { x: 0, y: 0 }.update(size, RemoteDesktopRect::new(2, 0, 1, 1)),
        });
        let work = state.begin_composition().compose(&slot, false);
        assert!(current.pending_texture_uploads(2).is_empty());
        state.publish_composition(work);
        let recovered = state.frame_surface().unwrap();
        let reset = recovered.pending_texture_uploads(2);
        assert_eq!(
            reset[0].bytes.as_slice(),
            [9, 0, 0, 255, 1, 0, 0, 255, 9, 0, 0, 255]
        );
        recovered.acknowledge_texture_uploads(&reset);
        assert!(recovered.pending_texture_uploads(2).is_empty());

        // A CPU snapshot alone would miss an omitted GPU source when the
        // producer replaces an unread fill with a copy that samples it.
        let source = Draw::SolidFill {
            bgra: [4, 5, 6, 255],
        };
        slot.push(Event::FrameUpdate {
            update: source.update(size, RemoteDesktopRect::new(1, 0, 1, 1)),
        });
        let unread = state.begin_composition().compose(&slot, false);
        let copy = Draw::CopyRect { x: 1, y: 0 };
        slot.push(Event::FrameUpdate {
            update: copy.update(size, RemoteDesktopRect::new(2, 0, 1, 1)),
        });
        let mut latest = unread.successor().compose(&slot, false);
        latest.absorb(unread);
        state.publish_composition(latest);
        let ready = state.frame_surface().unwrap().pending_texture_uploads(2);
        assert_eq!(
            ready.iter().map(|u| u.draw).collect::<Vec<_>>(),
            [Some(source), Some(copy)]
        );
    }
}
