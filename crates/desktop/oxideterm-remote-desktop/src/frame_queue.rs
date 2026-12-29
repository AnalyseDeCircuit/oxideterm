// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use crate::{
    REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS, RemoteDesktopFrameFormat,
    RemoteDesktopHelperEvent, RemoteDesktopSize,
};

const DEFAULT_MAX_EVENTS: usize = 256;
// 64 MiB accommodates bursts of HiDPI/4K dirty regions without tripping spurious full-frame recovery.
const DEFAULT_MAX_DIRTY_BYTES: usize = 64 * 1024 * 1024;
const MIN_RECYCLED_FRAME_BUFFER_BYTES: usize = 64 * 1024;
const MAX_POOLED_BYTES: usize = MAX_BASE_FRAME_BYTES;
const MAX_POOLED_BUFFERS: usize = 4;
const MAX_BASE_FRAME_BYTES: usize = RemoteDesktopSize::MAX_DIMENSION as usize
    * RemoteDesktopSize::MAX_DIMENSION as usize
    * RemoteDesktopFrameFormat::Rgba8.bytes_per_pixel();

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteDesktopFrameQueuePush {
    Queued,
    RecoveryRequired,
    AwaitingRecovery,
    Discarded,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RemoteDesktopFrameDeliveryDecision {
    pub frame_ready: bool,
    pub recovery_required: bool,
}

pub struct RemoteDesktopFrameQueue {
    frames: VecDeque<RemoteDesktopHelperEvent>,
    presenting: std::vec::IntoIter<crate::RemoteDesktopFrameUpdate>,
    queued_dirty_bytes: usize,
    active_graphics_epoch: Option<u64>,
    surface_size: Option<RemoteDesktopSize>,
    base_state: BaseState,
    max_events: usize,
    max_dirty_bytes: usize,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum BaseState {
    Streaming,
    AfterReset,
    RecoveryRequested,
}

impl Default for RemoteDesktopFrameQueue {
    fn default() -> Self {
        Self::with_limits(DEFAULT_MAX_EVENTS, DEFAULT_MAX_DIRTY_BYTES)
    }
}

impl RemoteDesktopFrameQueue {
    pub fn with_limits(max_events: usize, max_dirty_bytes: usize) -> Self {
        Self {
            frames: VecDeque::new(),
            presenting: Default::default(),
            queued_dirty_bytes: 0,
            active_graphics_epoch: None,
            surface_size: None,
            base_state: BaseState::Streaming,
            max_events,
            max_dirty_bytes,
        }
    }

    pub fn push(&mut self, event: RemoteDesktopHelperEvent) -> RemoteDesktopFrameQueuePush {
        self.push_recycling(event, &mut VecDeque::new(), false)
    }

    fn push_recycling(
        &mut self,
        event: RemoteDesktopHelperEvent,
        displaced: &mut VecDeque<RemoteDesktopHelperEvent>,
        defer_pixels: bool,
    ) -> RemoteDesktopFrameQueuePush {
        if let RemoteDesktopHelperEvent::FrameStreamReset { graphics_epoch } = &event {
            let graphics_epoch = *graphics_epoch;
            if self
                .active_graphics_epoch
                .is_some_and(|active_epoch| graphics_epoch <= active_epoch)
            {
                return RemoteDesktopFrameQueuePush::Discarded;
            }
            // A reset starts a new graphics lineage while the currently
            // presented frame remains available until its replacement arrives.
            self.retire_pending(displaced);
            self.queued_dirty_bytes = 0;
            self.active_graphics_epoch = Some(graphics_epoch);
            self.base_state = BaseState::AfterReset;
            self.surface_size = None;
            self.frames
                .push_back(RemoteDesktopHelperEvent::FrameStreamReset { graphics_epoch });
            return RemoteDesktopFrameQueuePush::Queued;
        }

        if let RemoteDesktopHelperEvent::Frame { frame } = &event {
            if self
                .active_graphics_epoch
                .is_some_and(|active_epoch| frame.graphics_epoch < active_epoch)
            {
                displaced.push_back(event);
                return RemoteDesktopFrameQueuePush::Discarded;
            }
            let event_bytes = frame_event_bytes(&event);
            if event_bytes > MAX_BASE_FRAME_BYTES {
                self.base_state = BaseState::RecoveryRequested;
                return RemoteDesktopFrameQueuePush::RecoveryRequired;
            }
            // Only an accepted replacement may take ownership of the queued base's pixels.
            self.retire_pending(displaced);
            self.queued_dirty_bytes = 0;
            self.active_graphics_epoch = Some(frame.graphics_epoch);
            self.surface_size = Some(frame.size);
            self.frames.push_back(event);
            self.base_state = BaseState::Streaming;
            return RemoteDesktopFrameQueuePush::Queued;
        }

        let delta = match &event {
            RemoteDesktopHelperEvent::FrameUpdate { update } => Some(update),
            RemoteDesktopHelperEvent::FrameUpdateBatch { batch } if batch.is_complete() => {
                batch.updates.first()
            }
            RemoteDesktopHelperEvent::FrameUpdateBatch { .. } => return self.request_recovery(),
            _ => None,
        };
        if let Some(delta) = delta {
            if self
                .active_graphics_epoch
                .is_some_and(|epoch| delta.graphics_epoch < epoch)
            {
                displaced.push_back(event);
                return RemoteDesktopFrameQueuePush::Discarded;
            }
            let epoch_changed = self
                .active_graphics_epoch
                .is_some_and(|e| e != delta.graphics_epoch);
            let changed = epoch_changed
                || self.surface_size.is_some_and(|s| s != delta.size)
                || (self.surface_size.is_none() && event.has_draw_commands());
            self.active_graphics_epoch = Some(delta.graphics_epoch);
            self.surface_size = Some(delta.size);
            if changed || self.base_state != BaseState::Streaming {
                if let Some(frame) = recovery_frame(event) {
                    return self.push_recycling(
                        RemoteDesktopHelperEvent::Frame { frame },
                        displaced,
                        defer_pixels,
                    );
                }
                if changed {
                    if epoch_changed {
                        self.retire_pending(displaced);
                        self.queued_dirty_bytes = 0;
                    }
                    self.base_state = BaseState::AfterReset;
                }
                return self.request_recovery();
            }
        }

        let incoming_bytes = frame_event_bytes(&event);
        if defer_pixels || event.has_draw_commands() {
            // Visible updates retain their original order and buffer ownership.
            // Their total size is additive; never walk a growing tail here.
            self.queued_dirty_bytes = self.queued_dirty_bytes.saturating_add(incoming_bytes);
            match (self.frames.back_mut(), event) {
                (
                    Some(RemoteDesktopHelperEvent::FrameUpdateBatch { batch }),
                    RemoteDesktopHelperEvent::FrameUpdateBatch { batch: next },
                ) if batch.updates.len() + next.updates.len()
                    <= REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS
                    && batch.updates[0].format == next.updates[0].format
                    && !batch
                        .updates
                        .iter()
                        .chain(&next.updates)
                        .any(|u| u.draw.is_some()) =>
                {
                    batch.updates.extend(next.updates);
                }
                (_, incoming) => self.frames.push_back(incoming),
            }
        } else if let Some(existing) = self.frames.back_mut() {
            let before = dirty_event_bytes(existing);
            if let Some(incoming) = merge_frame_event(existing, event) {
                self.queued_dirty_bytes = self.queued_dirty_bytes.saturating_add(incoming_bytes);
                self.frames.push_back(incoming);
            } else {
                self.queued_dirty_bytes = self
                    .queued_dirty_bytes
                    .saturating_sub(before)
                    .saturating_add(dirty_event_bytes(existing));
            }
        } else {
            self.queued_dirty_bytes = self.queued_dirty_bytes.saturating_add(incoming_bytes);
            self.frames.push_back(event);
        }
        if self.frames.len() <= self.max_events && self.queued_dirty_bytes <= self.max_dirty_bytes {
            return RemoteDesktopFrameQueuePush::Queued;
        }

        // Keep the newest recoverable base while discarding a broken delta tail.
        let recoverable_frame = self
            .frames
            .iter()
            .rposition(|event| matches!(event, RemoteDesktopHelperEvent::Frame { .. }))
            .and_then(|index| self.frames.remove(index));
        self.retire_pending(displaced);
        self.queued_dirty_bytes = 0;
        if let Some(frame) = recoverable_frame {
            self.frames.push_back(frame);
        }
        self.request_recovery()
    }

    fn retire_pending(&mut self, displaced: &mut VecDeque<RemoteDesktopHelperEvent>) {
        displaced.append(&mut self.frames);
        if self.presenting.len() != 0 {
            displaced.push_back(RemoteDesktopHelperEvent::FrameUpdateBatch {
                batch: crate::RemoteDesktopFrameUpdateBatch::new(
                    std::mem::take(&mut self.presenting).collect(),
                ),
            });
        }
    }

    fn request_recovery(&mut self) -> RemoteDesktopFrameQueuePush {
        if self.base_state == BaseState::RecoveryRequested {
            return RemoteDesktopFrameQueuePush::AwaitingRecovery;
        }
        self.base_state = BaseState::RecoveryRequested;
        RemoteDesktopFrameQueuePush::RecoveryRequired
    }

    fn retain_latest_frame_only(
        &mut self,
        displaced: &mut VecDeque<RemoteDesktopHelperEvent>,
    ) -> bool {
        if self.is_empty()
            || (self.frames.len() == 1
                && self
                    .frames
                    .front()
                    .is_some_and(|event| matches!(event, RemoteDesktopHelperEvent::Frame { .. })))
        {
            return false;
        }

        // A hidden surface cannot safely preserve an unbounded sparse-delta
        // history. Drop it and request one new base frame from the live worker.
        self.retire_pending(displaced);
        self.queued_dirty_bytes = 0;
        self.base_state = BaseState::RecoveryRequested;
        true
    }

    pub fn pop_front(&mut self) -> Option<RemoteDesktopHelperEvent> {
        if let Some(update) = self.presenting.next() {
            self.queued_dirty_bytes = self.queued_dirty_bytes.saturating_sub(update.bytes.len());
            return Some(RemoteDesktopHelperEvent::FrameUpdate { update });
        }
        let event = self.frames.pop_front()?;
        if matches!(
            event,
            RemoteDesktopHelperEvent::FrameUpdate { .. }
                | RemoteDesktopHelperEvent::FrameUpdateBatch { .. }
        ) {
            self.queued_dirty_bytes = self
                .queued_dirty_bytes
                .saturating_sub(frame_event_bytes(&event));
        }
        Some(event)
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty() && self.presenting.len() == 0
    }

    #[cfg(test)]
    fn awaiting_base_frame(&self) -> bool {
        self.base_state != BaseState::Streaming
    }
}

#[derive(Clone)]
pub struct RemoteDesktopFrameDeliverySlot {
    queue: Arc<Mutex<RemoteDesktopFrameQueue>>,
    ready_queued: Arc<AtomicBool>,
    visible: Arc<AtomicBool>,
    frame_buffer_pool: Arc<Mutex<Vec<Arc<Vec<u8>>>>>,
    shared_bytes: Arc<AtomicU64>,
}

impl Default for RemoteDesktopFrameDeliverySlot {
    fn default() -> Self {
        Self {
            queue: Arc::new(Mutex::new(RemoteDesktopFrameQueue::default())),
            ready_queued: Arc::new(AtomicBool::new(false)),
            visible: Arc::new(AtomicBool::new(true)),
            frame_buffer_pool: Arc::default(),
            shared_bytes: Arc::default(),
        }
    }
}

impl RemoteDesktopFrameDeliverySlot {
    /// Pixel bytes transferred out of band, excluding descriptors and L0 spill.
    pub fn shared_frame_bytes(&self) -> u64 {
        self.shared_bytes.load(Ordering::Relaxed)
    }

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    pub(crate) fn record_shared_frame(&self, len: usize) {
        self.shared_bytes.fetch_add(len as u64, Ordering::Relaxed);
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Reuses a warm full-frame buffer when its capacity fits `len`, avoiding
    /// repeated multi-megabyte mmap/page-fault/munmap cycles on steady-state frames.
    pub fn take_reusable_frame_buffer(&self, len: usize) -> Vec<u8> {
        if len >= MIN_RECYCLED_FRAME_BUFFER_BYTES {
            let buffer = self.frame_buffer_pool.lock().ok().and_then(|mut pool| {
                let index = pool
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| {
                        Arc::strong_count(b) == 1
                            && (len..=len.saturating_mul(2)).contains(&b.capacity())
                    })
                    .min_by_key(|(_, b)| b.capacity())
                    .map(|(i, _)| i)?;
                Arc::try_unwrap(pool.swap_remove(index)).ok()
            });
            if let Some(mut buffer) = buffer {
                buffer.resize(len, 0);
                return buffer;
            }
        }
        vec![0; len]
    }

    pub fn recycle_frame_buffer(&self, buffer: Vec<u8>) {
        if buffer.capacity() >= MIN_RECYCLED_FRAME_BUFFER_BYTES {
            self.recycle_shared_frame_buffer(Arc::new(buffer));
        }
    }

    /// A renderer may still hold the immutable pixels. The reader skips
    /// these entries until the pool becomes their sole owner.
    pub fn recycle_shared_frame_buffer(&self, buffer: Arc<Vec<u8>>) {
        let cap = buffer.capacity();
        if !(MIN_RECYCLED_FRAME_BUFFER_BYTES..=MAX_BASE_FRAME_BYTES).contains(&cap) {
            return;
        }
        if let Ok(mut pool) = self.frame_buffer_pool.lock() {
            let mut used: usize = pool.iter().map(|buffer| buffer.capacity()).sum();
            let mut retired = Vec::new();
            // The pool must never retain more than one maximum-sized surface in total.
            while !pool.is_empty()
                && (pool.len() >= MAX_POOLED_BUFFERS || used + cap > MAX_POOLED_BYTES)
            {
                let old = pool.remove(0);
                used -= old.capacity();
                retired.push(old);
            }
            pool.push(buffer);
            drop(pool);
            drop(retired);
        }
    }

    fn recycle_events(&self, events: VecDeque<RemoteDesktopHelperEvent>) {
        for event in events {
            match event {
                RemoteDesktopHelperEvent::Frame { frame } => self.recycle_frame_buffer(frame.bytes),
                RemoteDesktopHelperEvent::FrameUpdate { update } => {
                    self.recycle_frame_buffer(update.bytes)
                }
                RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => {
                    for update in batch.updates {
                        self.recycle_frame_buffer(update.bytes);
                    }
                }
                _ => {}
            }
        }
    }

    // The reader is the sole frame producer. Until it supplies a new base, the queue
    // cannot apply a sparse update, even if the UI becomes visible meanwhile.
    pub(crate) fn needs_inline_pixels(&self, event: &RemoteDesktopHelperEvent) -> bool {
        if self.is_visible() {
            return true;
        }
        let Ok(queue) = self.queue.lock() else {
            return true;
        };
        let needed = |epoch, full| {
            !queue
                .active_graphics_epoch
                .is_some_and(|active| epoch < active)
                && (full || queue.base_state == BaseState::Streaming)
        };
        let base = |u: &crate::RemoteDesktopFrameUpdate| {
            u.rect == crate::RemoteDesktopRect::new(0, 0, u.size.width, u.size.height)
        };
        match event {
            RemoteDesktopHelperEvent::Frame { frame } => needed(frame.graphics_epoch, true),
            RemoteDesktopHelperEvent::FrameUpdate { update } => {
                needed(update.graphics_epoch, base(update))
            }
            RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => batch
                .updates
                .iter()
                .any(|u| needed(u.graphics_epoch, base(u))),
            _ => false,
        }
    }

    pub fn push(&self, event: RemoteDesktopHelperEvent) -> RemoteDesktopFrameDeliveryDecision {
        let mut displaced = VecDeque::new();
        // Complete updates supersede the queued surface and can transfer their
        // allocation instead of patching a second frame under the queue lock.
        let event = match event {
            RemoteDesktopHelperEvent::FrameUpdate { update }
                if update.draw.is_none()
                    && update.rect
                        == crate::RemoteDesktopRect::new(
                            0,
                            0,
                            update.size.width,
                            update.size.height,
                        )
                    && update.is_complete()
                    && update.compression == crate::RemoteDesktopFrameCompression::None =>
            {
                RemoteDesktopHelperEvent::Frame {
                    frame: update.into_full_frame().expect("validated full update"),
                }
            }
            RemoteDesktopHelperEvent::FrameUpdateBatch { mut batch } if batch.is_complete() => {
                // A full region is a new base even in a batch. Apply only its
                // ordered suffix on the producer, outside the delivery lock.
                if let Some(index) = batch.updates.iter().rposition(|update| {
                    update.draw.is_none()
                        && update.compression == crate::RemoteDesktopFrameCompression::None
                        && update.rect
                            == crate::RemoteDesktopRect::new(
                                0,
                                0,
                                update.size.width,
                                update.size.height,
                            )
                }) {
                    let mut tail = batch.updates.drain(index..);
                    let mut frame = tail
                        .next()
                        .and_then(|update| update.into_full_frame())
                        .expect("validated complete surface");
                    for update in tail {
                        let applied = frame.apply_update(&update);
                        debug_assert!(applied);
                        frame.trace_id = update.trace_id.or(frame.trace_id);
                        self.recycle_frame_buffer(update.bytes);
                    }
                    for old in batch.updates {
                        self.recycle_frame_buffer(old.bytes);
                    }
                    RemoteDesktopHelperEvent::Frame { frame }
                } else {
                    RemoteDesktopHelperEvent::FrameUpdateBatch { batch }
                }
            }
            event => event,
        };
        let queue_push = {
            let Ok(mut queue) = self.queue.lock() else {
                return RemoteDesktopFrameDeliveryDecision::default();
            };
            let visible = self.is_visible();
            let queue_push = queue.push_recycling(event, &mut displaced, visible);
            if !visible && queue.retain_latest_frame_only(&mut displaced) {
                RemoteDesktopFrameQueuePush::RecoveryRequired
            } else {
                queue_push
            }
        };
        self.recycle_events(displaced);

        let recovery_required = queue_push == RemoteDesktopFrameQueuePush::RecoveryRequired;
        let recovery_has_no_frame = recovery_required && !self.has_queued_frame_events();
        if recovery_has_no_frame {
            // The recovery base must be able to publish a fresh ready notice.
            self.ready_queued.store(false, Ordering::Release);
        }
        if queue_push == RemoteDesktopFrameQueuePush::AwaitingRecovery || recovery_has_no_frame {
            return RemoteDesktopFrameDeliveryDecision {
                frame_ready: false,
                recovery_required,
            };
        }
        if queue_push == RemoteDesktopFrameQueuePush::Discarded {
            return RemoteDesktopFrameDeliveryDecision::default();
        }

        RemoteDesktopFrameDeliveryDecision {
            frame_ready: self.mark_frame_ready_queued(),
            recovery_required,
        }
    }

    pub fn take(&self) -> Option<RemoteDesktopHelperEvent> {
        self.queue.lock().ok()?.pop_front()
    }

    /// Leave the remaining regions in the queue so a newer base or reset
    /// can supersede them between presentation budgets.
    pub fn take_region(&self) -> Option<RemoteDesktopHelperEvent> {
        let mut queue = self.queue.lock().ok()?;
        if queue.presenting.len() == 0
            && matches!(
                queue.frames.front(),
                Some(RemoteDesktopHelperEvent::FrameUpdateBatch { batch }) if !batch.updates.iter().any(|u| u.draw.is_some())
            )
            && let Some(RemoteDesktopHelperEvent::FrameUpdateBatch { batch }) =
                queue.frames.pop_front()
        {
            queue.presenting = batch.updates.into_iter();
        }
        queue.pop_front()
    }

    pub fn has_queued_frame_events(&self) -> bool {
        self.queue
            .lock()
            .map(|queue| !queue.is_empty())
            .unwrap_or(false)
    }

    pub fn set_visible(&self, visible: bool) -> bool {
        self.visible.store(visible, Ordering::Release);
        let mut displaced = VecDeque::new();
        let recovery_required = if visible {
            false
        } else {
            self.queue
                .lock()
                .map(|mut queue| queue.retain_latest_frame_only(&mut displaced))
                .unwrap_or(false)
        };
        self.recycle_events(displaced);
        if !self.has_queued_frame_events() {
            // A dropped hidden delta tail must not suppress the next base-frame wake.
            self.ready_queued.store(false, Ordering::Release);
        }
        recovery_required
    }

    pub fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    pub fn complete_delivery(&self) -> bool {
        self.ready_queued.store(false, Ordering::Release);
        self.has_queued_frame_events()
    }

    pub fn mark_frame_ready_queued(&self) -> bool {
        !self.ready_queued.swap(true, Ordering::AcqRel)
    }
}

pub fn is_remote_desktop_frame_event(event: &RemoteDesktopHelperEvent) -> bool {
    matches!(
        event,
        RemoteDesktopHelperEvent::Frame { .. }
            | RemoteDesktopHelperEvent::FrameUpdate { .. }
            | RemoteDesktopHelperEvent::FrameUpdateBatch { .. }
            | RemoteDesktopHelperEvent::FrameStreamReset { .. }
    )
}

fn recovery_frame(event: RemoteDesktopHelperEvent) -> Option<crate::RemoteDesktopFrame> {
    match event {
        RemoteDesktopHelperEvent::FrameUpdate { update } => update.into_full_frame(),
        RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => {
            let mut base = None;
            for update in batch.updates {
                if let Some(frame) = &mut base {
                    if !crate::RemoteDesktopFrame::apply_update(frame, &update) {
                        return None;
                    }
                    frame.trace_id = update.trace_id.or(frame.trace_id);
                } else {
                    base = update.into_full_frame();
                }
            }
            base
        }
        _ => None,
    }
}

fn frame_event_bytes(event: &RemoteDesktopHelperEvent) -> usize {
    match event {
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        RemoteDesktopHelperEvent::Frame { frame } if frame.native.is_some() => {
            crate::RemoteDesktopFrame::expected_len(frame.size).unwrap_or(usize::MAX)
        }
        RemoteDesktopHelperEvent::Frame { frame } => frame.bytes.len(),
        RemoteDesktopHelperEvent::FrameUpdate { update } => update.bytes.len(),
        RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => batch
            .updates
            .iter()
            .map(|u| {
                if u.draw.is_some() {
                    u.expected_len().unwrap_or_default() / 4
                } else {
                    u.bytes.len()
                }
            })
            .fold(0, usize::saturating_add),
        RemoteDesktopHelperEvent::FrameStreamReset { .. } => 0,
        _ => 0,
    }
}

fn dirty_event_bytes(event: &RemoteDesktopHelperEvent) -> usize {
    if matches!(event, RemoteDesktopHelperEvent::Frame { .. }) {
        0
    } else {
        frame_event_bytes(event)
    }
}

// Return a frame that still needs its own queue slot when merging is not possible.
fn merge_frame_event(
    existing: &mut RemoteDesktopHelperEvent,
    incoming: RemoteDesktopHelperEvent,
) -> Option<RemoteDesktopHelperEvent> {
    match existing {
        RemoteDesktopHelperEvent::Frame { frame } => match incoming {
            RemoteDesktopHelperEvent::FrameUpdate { update } => {
                if !frame.apply_update(&update) {
                    return Some(RemoteDesktopHelperEvent::FrameUpdate { update });
                }
            }
            RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => {
                if !frame.apply_update_batch(&batch) {
                    return Some(RemoteDesktopHelperEvent::FrameUpdateBatch { batch });
                }
            }
            incoming => *existing = incoming,
        },
        RemoteDesktopHelperEvent::FrameUpdate { update } => match incoming {
            RemoteDesktopHelperEvent::FrameUpdate {
                update: mut incoming_update,
            } => {
                if !update.merge_owned(&mut incoming_update) {
                    return Some(RemoteDesktopHelperEvent::FrameUpdate {
                        update: incoming_update,
                    });
                }
            }
            incoming @ RemoteDesktopHelperEvent::FrameUpdateBatch { .. } => {
                return Some(incoming);
            }
            incoming => *existing = incoming,
        },
        RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => match incoming {
            RemoteDesktopHelperEvent::FrameUpdateBatch {
                batch: incoming_batch,
            } => {
                if let Err(incoming_batch) = batch.merge(
                    incoming_batch,
                    REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS,
                ) {
                    return Some(RemoteDesktopHelperEvent::FrameUpdateBatch {
                        batch: incoming_batch,
                    });
                }
            }
            incoming => return Some(incoming),
        },
        slot => *slot = incoming,
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RemoteDesktopFrame, RemoteDesktopFrameUpdate, RemoteDesktopFrameUpdateBatch,
        RemoteDesktopRect,
    };

    fn update_at(x: u32) -> RemoteDesktopHelperEvent {
        RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                RemoteDesktopSize {
                    width: 1024,
                    height: 1,
                },
                RemoteDesktopRect::new(x, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![x as u8, 0, 0, 0xff],
            ),
        }
    }

    fn update_batch_at(x: u32) -> RemoteDesktopHelperEvent {
        let RemoteDesktopHelperEvent::FrameUpdate { update } = update_at(x) else {
            unreachable!();
        };
        RemoteDesktopHelperEvent::FrameUpdateBatch {
            batch: RemoteDesktopFrameUpdateBatch::new(vec![update]),
        }
    }

    #[test]
    fn consecutive_frame_batches_share_one_bounded_queue_entry() {
        let mut queue = RemoteDesktopFrameQueue::with_limits(1, usize::MAX);

        assert_eq!(
            queue.push(update_batch_at(0)),
            RemoteDesktopFrameQueuePush::Queued
        );
        assert_eq!(
            queue.push(update_batch_at(2)),
            RemoteDesktopFrameQueuePush::Queued
        );

        let Some(RemoteDesktopHelperEvent::FrameUpdateBatch { batch }) = queue.pop_front() else {
            panic!("merged frame batch should remain queued");
        };
        assert_eq!(batch.updates.len(), 2);
        assert!(queue.is_empty());
    }

    #[test]
    fn saturation_requests_one_base_frame_before_accepting_more_deltas() {
        let mut queue = RemoteDesktopFrameQueue::with_limits(1, usize::MAX);
        assert_eq!(
            queue.push(update_at(0)),
            RemoteDesktopFrameQueuePush::Queued
        );
        assert_eq!(
            queue.push(update_at(2)),
            RemoteDesktopFrameQueuePush::RecoveryRequired
        );
        assert!(queue.is_empty());
        assert_eq!(
            queue.push(update_at(4)),
            RemoteDesktopFrameQueuePush::AwaitingRecovery
        );
    }

    #[test]
    fn saturation_keeps_a_recoverable_base_frame() {
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        let mut queue = RemoteDesktopFrameQueue::with_limits(1, usize::MAX);
        queue.push(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Rgba8, vec![0; 8]),
        });
        queue.push(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![1, 2, 3, 4],
            ),
        });

        assert_eq!(
            queue.push(update_at(0)),
            RemoteDesktopFrameQueuePush::RecoveryRequired
        );
        let Some(RemoteDesktopHelperEvent::Frame { frame }) = queue.pop_front() else {
            panic!("recoverable base frame should remain queued");
        };
        assert_eq!(&frame.bytes[..4], &[1, 2, 3, 4]);
        assert!(queue.awaiting_base_frame());
    }

    #[test]
    fn resize_recovers_from_full_surface_updates_and_ignores_late_old_frames() {
        let slot = RemoteDesktopFrameDeliverySlot::new();
        let old = RemoteDesktopSize {
            width: 1,
            height: 1,
        };
        let new = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        let old_frame = || RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(old, RemoteDesktopFrameFormat::Bgra8, vec![9; 4]),
        };
        slot.push(old_frame());
        slot.take().unwrap();
        slot.complete_delivery();
        let update = |epoch, width, bytes| {
            RemoteDesktopFrameUpdate::new(
                new,
                RemoteDesktopRect::new(0, 0, width, 1),
                RemoteDesktopFrameFormat::Bgra8,
                bytes,
            )
            .with_graphics_epoch(epoch)
        };
        let sparse = |epoch| RemoteDesktopHelperEvent::FrameUpdate {
            update: update(epoch, 1, vec![7; 4]),
        };
        assert!(slot.push(sparse(0)).recovery_required);
        assert!(!slot.push(sparse(0)).recovery_required);
        slot.push(RemoteDesktopHelperEvent::FrameStreamReset { graphics_epoch: 1 });
        assert!(slot.push(sparse(1)).recovery_required);
        assert!(!slot.push(sparse(1)).recovery_required);
        slot.push(RemoteDesktopHelperEvent::FrameUpdateBatch {
            batch: RemoteDesktopFrameUpdateBatch::new(vec![
                update(1, 2, vec![3; 8]),
                update(1, 1, vec![5; 4]),
            ]),
        });
        slot.push(old_frame());
        let Some(RemoteDesktopHelperEvent::Frame { frame }) = slot.take() else {
            panic!("expected a replacement base at the new resolution");
        };
        assert_eq!((frame.size, frame.graphics_epoch), (new, 1));
        assert_eq!(frame.bytes, [5, 5, 5, 5, 3, 3, 3, 3]);
        slot.complete_delivery();
        assert!(slot.push(sparse(1)).frame_ready);
    }

    #[test]
    fn slot_coalesces_ready_notifications_without_dropping_sparse_updates() {
        let slot = RemoteDesktopFrameDeliverySlot::new();
        assert!(slot.push(update_at(0)).frame_ready);
        assert!(!slot.push(update_at(2)).frame_ready);
        assert!(slot.take().is_some());
        assert!(slot.take().is_some());
        assert!(slot.take().is_none());

        slot.complete_delivery();
        let updates = [0, 2, 4]
            .into_iter()
            .map(|x| {
                let RemoteDesktopHelperEvent::FrameUpdate { update } = update_at(x) else {
                    unreachable!()
                };
                update
            })
            .collect();
        slot.push(RemoteDesktopHelperEvent::FrameUpdateBatch {
            batch: RemoteDesktopFrameUpdateBatch::new(updates),
        });
        assert_eq!(slot.take_region(), Some(update_at(0)));
        assert!(slot.complete_delivery());
        assert_eq!(slot.take_region(), Some(update_at(2)));
        slot.push(RemoteDesktopHelperEvent::FrameStreamReset { graphics_epoch: 1 });
        assert_eq!(
            slot.take_region(),
            Some(RemoteDesktopHelperEvent::FrameStreamReset { graphics_epoch: 1 })
        );
        assert!(!slot.complete_delivery());
    }

    #[test]
    fn hidden_slot_requests_recovery_for_sparse_deltas_and_keeps_one_latest_frame() {
        let slot = RemoteDesktopFrameDeliverySlot::new();
        slot.set_visible(false);

        let decision = slot.push(update_at(0));
        assert!(decision.recovery_required);
        assert!(!decision.frame_ready);
        assert!(!slot.has_queued_frame_events());

        let size = RemoteDesktopSize {
            width: 3,
            height: 1,
        };
        let base = RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Rgba8, vec![0; 12]),
        };
        assert!(slot.push(base).frame_ready);
        assert!(
            !slot
                .push(RemoteDesktopHelperEvent::FrameUpdate {
                    update: RemoteDesktopFrameUpdate::new(
                        size,
                        RemoteDesktopRect::new(2, 0, 1, 1),
                        RemoteDesktopFrameFormat::Rgba8,
                        vec![2, 0, 0, 0xff],
                    ),
                })
                .frame_ready
        );

        let Some(RemoteDesktopHelperEvent::Frame { frame }) = slot.take() else {
            panic!("hidden slot should retain one composed base frame");
        };
        assert_eq!(&frame.bytes[8..12], &[2, 0, 0, 0xff]);
        assert!(slot.take().is_none());
    }

    #[test]
    fn visibility_transition_resets_a_dropped_frame_notice() {
        let slot = RemoteDesktopFrameDeliverySlot::new();
        assert!(slot.push(update_at(0)).frame_ready);

        assert!(slot.set_visible(false));
        assert!(!slot.has_queued_frame_events());
        assert!(
            slot.push(RemoteDesktopHelperEvent::Frame {
                frame: RemoteDesktopFrame::new(
                    RemoteDesktopSize {
                        width: 1,
                        height: 1,
                    },
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![1, 2, 3, 4],
                ),
            })
            .frame_ready
        );
        slot.set_visible(true);
        assert!(slot.is_visible());
    }

    #[test]
    fn delivery_slot_recycles_warm_frame_buffers_matching_size() {
        let slot = RemoteDesktopFrameDeliverySlot::new();
        let buffer = vec![0xabu8; 128 * 1024];
        let original_ptr = buffer.as_ptr();
        slot.recycle_frame_buffer(buffer);

        let reused = slot.take_reusable_frame_buffer(128 * 1024);
        assert_eq!(reused.len(), 128 * 1024);
        assert_eq!(reused.as_ptr(), original_ptr);

        // A smaller payload must not pin a disproportionately large backing.
        slot.recycle_frame_buffer(vec![0u8; 512 * 1024]);
        let smaller = slot.take_reusable_frame_buffer(64 * 1024);
        assert_eq!(smaller.len(), 64 * 1024);
        assert!(smaller.capacity() < 512 * 1024);

        let held = Arc::new(reused);
        slot.recycle_shared_frame_buffer(held.clone());
        let concurrent = slot.take_reusable_frame_buffer(128 * 1024);
        assert_ne!(concurrent.as_ptr(), original_ptr);
        drop(held);
        let released = slot.take_reusable_frame_buffer(128 * 1024);
        assert_eq!(released.as_ptr(), original_ptr);
    }
}
