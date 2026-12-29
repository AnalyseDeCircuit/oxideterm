// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::HashSet,
    fmt,
    sync::{Arc, Mutex, OnceLock},
};

mod composition;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod native;
pub(crate) use composition::FrameComposition;

use gpui::{DevicePixels, DynamicTexture, RenderImage, size};
use image::{Frame as ImageFrame, RgbaImage};
use oxideterm_remote_desktop::graphics::Draw;
use oxideterm_remote_desktop::{
    NegotiatedCapabilities, RemoteDesktopCursorShape, RemoteDesktopErrorCategory,
    RemoteDesktopFrame, RemoteDesktopFrameCompression, RemoteDesktopFrameFormat,
    RemoteDesktopFrameUpdate, RemoteDesktopHelperEvent, RemoteDesktopPointerMode,
    RemoteDesktopProtocol, RemoteDesktopRect, RemoteDesktopSessionStatus, RemoteDesktopSize,
};
use std::sync::atomic::{AtomicBool, Ordering};

const REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS: usize = 16;
const REMOTE_DESKTOP_TEXTURE_REGION_SIMPLIFY_TRIGGER: usize =
    REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS * 2;
const REMOTE_DESKTOP_TEXTURE_MERGE_AREA_INFLATION_LIMIT: u64 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteDesktopCursorState {
    pub x: u32,
    pub y: u32,
    pub visible: bool,
    pub shape: Option<RemoteDesktopCursorShape>,
}

impl Default for RemoteDesktopCursorState {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            visible: true,
            shape: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteDesktopViewSnapshot {
    pub title: String,
    pub protocol: RemoteDesktopProtocol,
    pub status: RemoteDesktopSessionStatus,
    pub size: Option<RemoteDesktopSize>,
    pub message: Option<String>,
    pub error_category: Option<RemoteDesktopErrorCategory>,
    pub has_frame: bool,
    pub read_only: bool,
    pub pending_resize: Option<RemoteDesktopSize>,
    pub negotiated_capabilities: Option<NegotiatedCapabilities>,
    pub graphics_epoch: Option<u64>,
    pub frame_generation: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteDesktopFrameSnapshot {
    pub size: RemoteDesktopSize,
    pub graphics_epoch: u64,
    pub generation: u64,
    pub bgra_bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct RemoteDesktopViewState {
    pub(crate) stretch_to_fill: bool,
    pub(crate) local_cursor: bool,
    title: String,
    protocol: RemoteDesktopProtocol,
    status: RemoteDesktopSessionStatus,
    size: Option<RemoteDesktopSize>,
    message: Option<String>,
    error_category: Option<RemoteDesktopErrorCategory>,
    frame_image: Option<CachedRemoteDesktopFrameImage>,
    active_graphics_epoch: Option<u64>,
    awaiting_graphics_epoch: Option<u64>,
    texture_generation: u64,
    frame_generation: u64,
    corrupted_frame: Option<CorruptedRemoteDesktopFrame>,
    cursor: RemoteDesktopCursorState,
    cursor_image: Option<Arc<RenderImage>>,
    retired_images: Vec<Arc<RenderImage>>,
    retired_textures: Vec<Arc<DynamicTexture>>,
    recycled_frame_buffers: Vec<Vec<u8>>,
    read_only: bool,
    pending_resize: Option<RemoteDesktopSize>,
    negotiated_capabilities: Option<NegotiatedCapabilities>,
    pointer_mode: RemoteDesktopPointerMode,
    pointer_captured: bool,
}

impl PartialEq for RemoteDesktopViewState {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.stretch_to_fill == other.stretch_to_fill
            && self.local_cursor == other.local_cursor
            && self.protocol == other.protocol
            && self.status == other.status
            && self.size == other.size
            && self.message == other.message
            && self.error_category == other.error_category
            && self.texture_generation == other.texture_generation
            && self.frame_generation == other.frame_generation
            && self.frame_image.as_ref().map(|frame| frame.size)
                == other.frame_image.as_ref().map(|frame| frame.size)
            && self.active_graphics_epoch == other.active_graphics_epoch
            && self.awaiting_graphics_epoch == other.awaiting_graphics_epoch
            && self.corrupted_frame == other.corrupted_frame
            && self.cursor == other.cursor
            && self.cursor_image.as_ref().map(|image| image.id)
                == other.cursor_image.as_ref().map(|image| image.id)
            && self.read_only == other.read_only
            && self.pending_resize == other.pending_resize
            && self.negotiated_capabilities == other.negotiated_capabilities
            && self.pointer_mode == other.pointer_mode
            && self.pointer_captured == other.pointer_captured
    }
}

#[derive(Clone)]
struct CachedRemoteDesktopFrameImage {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    native: Option<Arc<native::NativeDisplay>>,
    size: RemoteDesktopSize,
    generation: u64,
    bytes: Arc<Mutex<Arc<Vec<u8>>>>,
    checkpoint: Arc<Mutex<Option<(u64, u64)>>>,
    published: Option<(u64, u64)>,
    texture: Arc<DynamicTexture>,
    next_texture_update_sequence: u64,
    pending_texture_updates: Arc<Mutex<Vec<RemoteDesktopTextureUpdate>>>,
    prepared_texture_uploads: Arc<Mutex<Arc<Vec<RemoteDesktopTextureUpload>>>>,
    renderer_upload_state: Arc<Mutex<RemoteDesktopRendererUploadState>>,
    checkpoint_requested: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CorruptedRemoteDesktopFrame {
    pub size: RemoteDesktopSize,
    pub format: RemoteDesktopFrameFormat,
    pub byte_len: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RemoteDesktopFrameApplyStats {
    pub native_recovery_required: bool,
    pub events: usize,
    pub full_frames: usize,
    pub frame_updates: usize,
    pub first_trace_id: Option<u64>,
    pub last_trace_id: Option<u64>,
    pub dirty_updates_applied: usize,
    pub dirty_updates_rejected: usize,
    pub full_update_recoveries: usize,
    pub corrupted_frames: usize,
    pub dirty_rect_pixels: u64,
    pub dirty_frame_pixels: u64,
    pub dirty_tiles_refreshed: usize,
    pub frame_tiles_created: usize,
    pub frame_tiles_reused: usize,
    pub pending_texture_updates: usize,
    pub pending_texture_upload_bytes: usize,
}

#[derive(Clone)]
pub(crate) struct RemoteDesktopFrameSurface {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    pub(crate) native: Option<Arc<native::NativeDisplay>>,
    pub(crate) size: RemoteDesktopSize,
    pub(crate) generation: u64,
    pub(crate) texture: Arc<DynamicTexture>,
    backing_bytes: Arc<Mutex<Arc<Vec<u8>>>>,
    checkpoint: Arc<Mutex<Option<(u64, u64)>>>,
    published: Option<(u64, u64)>,
    pub(crate) pending_texture_updates: Arc<Mutex<Vec<RemoteDesktopTextureUpdate>>>,
    prepared_texture_uploads: Arc<Mutex<Arc<Vec<RemoteDesktopTextureUpload>>>>,
    renderer_upload_state: Arc<Mutex<RemoteDesktopRendererUploadState>>,
    checkpoint_requested: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RemoteDesktopRendererUploadState {
    window: Option<gpui::AnyWindowHandle>,
    confirmed_resource_generation: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct RemoteDesktopTextureUpdate {
    draw: Option<Draw>,
    sequence_ids: Vec<u64>,
    pub(crate) rect: RemoteDesktopRect,
}

#[derive(Clone, Debug)]
pub(crate) struct RemoteDesktopTextureUpload {
    pub(crate) draw: Option<Draw>,
    pub(crate) sequence_ids: Vec<u64>,
    pub(crate) rect: RemoteDesktopRect,
    pub(crate) bytes: Arc<Vec<u8>>,
    renderer_resource_generation: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FullFrameApplyOutcome {
    IgnoredStale,
    Created,
    Reused,
    Corrupted,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct CachedRemoteDesktopTextureApplyStats {
    pending_texture_updates: usize,
    pending_texture_upload_bytes: usize,
}

impl RemoteDesktopFrameSurface {
    pub(crate) fn bind_renderer(&self, window: gpui::AnyWindowHandle, cx: &mut gpui::App) {
        let Ok(mut state) = self.renderer_upload_state.lock() else {
            return;
        };
        if state.window == Some(window) {
            return;
        }
        // Atlas generations are window-local (and always zero on Metal).
        state.confirmed_resource_generation = None;
        if let Some(previous) = state.window.replace(window) {
            let owner = self.renderer_upload_state.clone();
            let texture = self.texture.clone();
            cx.defer(move |cx| {
                if owner
                    .lock()
                    .is_ok_and(|state| state.window != Some(previous))
                {
                    let _ =
                        previous.update(cx, |_, window, _| window.drop_dynamic_texture(texture));
                }
            });
        }
    }

    pub(crate) fn invalidate_renderer(&self) {
        if let Ok(mut state) = self.renderer_upload_state.lock() {
            state.confirmed_resource_generation = None;
        }
    }

    pub(crate) fn pending_texture_uploads(
        &self,
        renderer_resource_generation: u64,
    ) -> Arc<Vec<RemoteDesktopTextureUpload>> {
        let Ok(renderer_upload_state) = self.renderer_upload_state.lock() else {
            return Arc::default();
        };
        let renderer_resource_changed = renderer_upload_state.confirmed_resource_generation
            != Some(renderer_resource_generation);
        drop(renderer_upload_state);
        if renderer_resource_changed {
            // A renderer reset may race the next CPU batch. Never wait in paint
            // or upload a newer backing and then replay its scroll a second time.
            let completed = self.checkpoint.try_lock();
            if !matches!(&completed, Ok(version) if **version == self.published) {
                // An immutable base plus its ordered tail is usable even while
                // the next backing is being edited. Otherwise pin the next
                // completed base once so a busy producer cannot starve recovery.
                if let Ok(ready) = self.prepared_texture_uploads.lock()
                    && ready
                        .first()
                        .is_some_and(|u| u.draw.is_none() && is_full_frame_rect(self.size, u.rect))
                {
                    let mut packet = ready.as_ref().clone();
                    packet[0].renderer_resource_generation = Some(renderer_resource_generation);
                    return Arc::new(packet);
                }
                self.checkpoint_requested.store(true, Ordering::Release);
                return Arc::default();
            }
            // Keep the framebuffer, pending queue, and prepared uploads under
            // one consistent lock order while selecting a refresh snapshot.
            let Ok(backing_bytes) = self.backing_bytes.lock() else {
                return Arc::default();
            };
            let Ok(pending_updates) = self.pending_texture_updates.lock() else {
                return Arc::default();
            };
            let Ok(prepared_uploads) = self.prepared_texture_uploads.lock() else {
                return Arc::default();
            };
            if prepared_uploads.len() == 1
                && prepared_uploads[0].draw.is_none()
                && is_full_frame_rect(self.size, prepared_uploads[0].rect)
            {
                // Initial frames are already immutable upload snapshots. Bind
                // that snapshot to the new renderer generation without
                // copying the framebuffer during paint.
                let mut upload = prepared_uploads[0].clone();
                upload.renderer_resource_generation = Some(renderer_resource_generation);
                return Arc::new(vec![upload]);
            }
            drop(prepared_uploads);
            // A renderer resource reset invalidates the complete GPU texture.
            // Snapshot every pending sequence into one full upload so an
            // acknowledgement cannot consume dirty updates that arrive later.
            let rect = RemoteDesktopRect::new(0, 0, self.size.width, self.size.height);
            let sequence_ids = pending_updates
                .iter()
                .flat_map(|update| update.sequence_ids.iter().copied())
                .collect();
            return Arc::new(vec![RemoteDesktopTextureUpload {
                draw: None,
                sequence_ids,
                rect,
                bytes: Arc::clone(&backing_bytes),
                renderer_resource_generation: Some(renderer_resource_generation),
            }]);
        }
        self.prepared_texture_uploads
            .lock()
            .map(|uploads| uploads.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn acknowledge_texture_upload(&self, upload: &RemoteDesktopTextureUpload) {
        self.acknowledge_texture_uploads(std::slice::from_ref(upload));
    }

    pub(crate) fn acknowledge_texture_uploads(&self, uploads: &[RemoteDesktopTextureUpload]) {
        let Ok(mut pending) = self.pending_texture_updates.lock() else {
            return;
        };
        let Ok(mut prepared) = self.prepared_texture_uploads.lock() else {
            return;
        };
        if !uploads.is_empty()
            && uploads.len() == pending.len()
            && uploads
                .iter()
                .zip(pending.iter())
                .all(|(a, b)| a.sequence_ids == b.sequence_ids)
        {
            pending.clear();
            *prepared = Arc::default();
        } else {
            // A partial upload or a stale acknowledgement may retire only
            // the exact sequences selected for that submission.
            let uploaded = uploads
                .iter()
                .flat_map(|upload| upload.sequence_ids.iter().copied())
                .collect::<HashSet<_>>();
            pending.retain(|update| !update.sequence_ids.iter().all(|id| uploaded.contains(id)));
            if !uploaded.is_empty() {
                Arc::make_mut(&mut prepared)
                    .retain(|upload| !upload.sequence_ids.iter().all(|id| uploaded.contains(id)));
            }
        }
        drop(prepared);
        drop(pending);
        let renderer_resource_generation = uploads
            .iter()
            .filter_map(|upload| upload.renderer_resource_generation)
            .max();
        if let Some(renderer_resource_generation) = renderer_resource_generation
            && let Ok(mut renderer_upload_state) = self.renderer_upload_state.lock()
            && renderer_upload_state
                .confirmed_resource_generation
                .is_none_or(|confirmed| renderer_resource_generation >= confirmed)
        {
            // update_dynamic_texture returning success is the synchronization
            // boundary that makes this renderer generation safe to reuse.
            renderer_upload_state.confirmed_resource_generation =
                Some(renderer_resource_generation);
            self.checkpoint_requested.store(false, Ordering::Release);
        }
    }
}

impl fmt::Debug for CachedRemoteDesktopFrameImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CachedRemoteDesktopFrameImage")
            .field("size", &self.size)
            .field("generation", &self.generation)
            .field(
                "pending_texture_updates",
                &self
                    .pending_texture_updates
                    .lock()
                    .map(|updates| updates.len())
                    .ok(),
            )
            .finish()
    }
}

impl CachedRemoteDesktopFrameImage {
    fn from_frame(frame: RemoteDesktopFrame, generation: u64, normalized: bool) -> Option<Self> {
        if !frame.is_presentable() {
            return None;
        }

        let RemoteDesktopFrame {
            size: frame_size,
            format,
            mut bytes,
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            native,
            ..
        } = frame;
        if !normalized || format != RemoteDesktopFrameFormat::Bgra8 {
            convert_framebuffer_bytes_to_gpui_bgra(&mut bytes, format);
        }
        let shared_bytes = Arc::new(bytes);
        let texture = Arc::new(DynamicTexture::new(size(
            DevicePixels(i32::try_from(frame_size.width).ok()?),
            DevicePixels(i32::try_from(frame_size.height).ok()?),
        )));
        let has_pixels = !shared_bytes.is_empty();
        let renderer_upload_state =
            Arc::new(Mutex::new(RemoteDesktopRendererUploadState::default()));
        let image = Self {
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            native: native.map(|ticket| Arc::new(native::NativeDisplay::new(ticket))),
            size: frame_size,
            generation,
            bytes: Arc::new(Mutex::new(shared_bytes)),
            checkpoint: Arc::default(),
            published: None,
            texture,
            next_texture_update_sequence: 1,
            checkpoint_requested: Arc::default(),
            pending_texture_updates: Default::default(),
            prepared_texture_uploads: Default::default(),
            renderer_upload_state,
        };
        if has_pixels {
            image.pin_checkpoint();
        }
        Some(image)
    }

    /// Replaces the complete framebuffer in place while keeping the existing
    /// GPU `DynamicTexture` alive when consecutive full frames have the same
    /// resolution. The pool will wait for outstanding uploads to release
    /// the displaced backing before handing it to the reader.
    fn replace_frame(
        &mut self,
        frame: RemoteDesktopFrame,
        generation: u64,
        normalized: bool,
    ) -> Result<Arc<Vec<u8>>, ()> {
        if frame.size != self.size || !frame.is_complete() {
            return Err(());
        }

        let RemoteDesktopFrame {
            format, mut bytes, ..
        } = frame;
        if !normalized || format != RemoteDesktopFrameFormat::Bgra8 {
            convert_framebuffer_bytes_to_gpui_bgra(&mut bytes, format);
        }
        let shared_bytes = Arc::new(bytes);
        let full_rect = RemoteDesktopRect::new(0, 0, self.size.width, self.size.height);
        let sequence_id = self.next_texture_update_sequence;
        self.next_texture_update_sequence = self.next_texture_update_sequence.saturating_add(1);

        // Preserve the same lock order as `pending_texture_uploads`:
        // backing_bytes -> pending_texture_updates -> prepared_texture_uploads.
        let displaced = {
            let Ok(mut backing_bytes) = self.bytes.lock() else {
                return Err(());
            };
            let Ok(mut pending_updates) = self.pending_texture_updates.lock() else {
                return Err(());
            };
            let Ok(mut prepared_uploads) = self.prepared_texture_uploads.lock() else {
                return Err(());
            };
            let old_backing = std::mem::replace(&mut *backing_bytes, Arc::clone(&shared_bytes));
            pending_updates.clear();
            pending_updates.push(RemoteDesktopTextureUpdate {
                draw: None,
                sequence_ids: vec![sequence_id],
                rect: full_rect,
            });
            *prepared_uploads = Arc::new(vec![RemoteDesktopTextureUpload {
                draw: None,
                sequence_ids: vec![sequence_id],
                rect: full_rect,
                bytes: shared_bytes,
                renderer_resource_generation: None,
            }]);
            old_backing
        };
        self.generation = generation;
        Ok(displaced)
    }

    fn apply_update(
        &mut self,
        update: &mut RemoteDesktopFrameUpdate,
        delivery: &mut FrameDelivery<'_>,
    ) -> Option<()> {
        if update.size != self.size
            || update.compression != RemoteDesktopFrameCompression::None
            || !update.is_complete()
        {
            return None;
        }
        let normalized =
            delivery.slot.is_some() && update.format == RemoteDesktopFrameFormat::Bgra8;
        let mut bytes = self.bytes.lock().ok()?;
        let mut pending = self.pending_texture_updates.lock().ok()?;
        // Release only our own snapshot. A paint already in progress still
        // holds its Arc and therefore keeps true copy-on-write isolation.
        if Arc::strong_count(&bytes) > 1 {
            let mut prepared = self.prepared_texture_uploads.lock().ok()?;
            if prepared.len() == 1 && Arc::ptr_eq(&prepared[0].bytes, &bytes) {
                *prepared = Arc::default();
            }
        }
        let backing = Arc::make_mut(&mut *bytes).as_mut_slice();
        let applied = match update.draw {
            Some(draw) => draw.apply(backing, self.size, update.rect),
            None => copy_update_to_bgra_backing(backing, self.size.width, update, normalized),
        };
        if !applied {
            return None;
        }
        drop(bytes);
        let sequence = self.next_texture_update_sequence;
        self.next_texture_update_sequence = sequence.saturating_add(1);
        if let [full] = pending.as_mut_slice()
            && full.draw.is_none()
            && is_full_frame_rect(self.size, full.rect)
        {
            // A late acknowledgement of the previous full upload must not
            // remove the newly modified base.
            full.sequence_ids.clear();
            full.sequence_ids.push(sequence);
            drop(pending);
            if let Some(slot) = delivery.slot {
                slot.recycle_frame_buffer(std::mem::take(&mut update.bytes));
            }
        } else {
            push_pending_texture_update(
                &mut pending,
                sequence,
                update.size,
                update.rect,
                update.draw,
            );
            if update.draw.is_none()
                && (normalized || update.format == RemoteDesktopFrameFormat::Bgra8)
            {
                if !normalized {
                    convert_framebuffer_bytes_to_gpui_bgra(&mut update.bytes, update.format);
                }
                delivery
                    .regions
                    .push((sequence, std::mem::take(&mut update.bytes)));
            }
        }
        Some(())
    }

    fn prepare_texture_uploads(&self, delivery: &mut FrameDelivery<'_>, backlogged: bool) {
        let Ok(backing) = self.bytes.lock() else {
            return;
        };
        let Ok(mut pending) = self.pending_texture_updates.lock() else {
            return;
        };
        // A small batch from the reader already owns tightly packed BGRA
        // buffers. Keep those in paint order instead of constructing a union
        // that may be superseded in the one-packet mailbox.
        let originals = backlogged
            && pending.len() <= REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS
            && pending.len() == delivery.regions.len()
            && pending
                .iter()
                .zip(&delivery.regions)
                .all(|(update, (id, _))| {
                    update.draw.is_none() && update.sequence_ids.as_slice() == [*id]
                })
            && pending_texture_stats(&pending).pending_texture_upload_bytes
                < frame_size_pixels(self.size) as usize * 4;
        if !originals {
            simplify_pending_texture_regions(&mut pending, self.size);
        }
        let ordered = pending.iter().any(|u| u.draw.is_some());
        let previous = ordered
            .then(|| self.prepared_texture_uploads.lock().ok().map(|p| p.clone()))
            .flatten();
        let mut uploads = Vec::with_capacity(pending.len());
        for index in 0..pending.len() {
            let update = &pending[index];
            let rect = update.rect;
            let Some(&sequence) = update.sequence_ids.iter().max() else {
                continue;
            };
            if originals || ordered {
                // A later copy may sample an earlier upload even if a subsequent
                // fill overwrites it. Only immutable original pixels are safe.
                if let Some(old) = previous
                    .as_ref()
                    .and_then(|list| list.iter().find(|u| u.sequence_ids == update.sequence_ids))
                {
                    uploads.push(old.clone());
                    continue;
                }
                let bytes = if update.draw.is_some() {
                    Arc::default()
                } else if let Some(source) =
                    delivery.regions.iter().position(|(id, _)| *id == sequence)
                {
                    Arc::new(delivery.regions.swap_remove(source).1)
                } else {
                    // Previously coalesced regions no longer have ordered inputs.
                    let sequence = pending
                        .iter()
                        .flat_map(|u| &u.sequence_ids)
                        .copied()
                        .max()
                        .unwrap();
                    let rect = RemoteDesktopRect::new(0, 0, self.size.width, self.size.height);
                    pending.clear();
                    pending.push(RemoteDesktopTextureUpdate {
                        draw: None,
                        sequence_ids: vec![sequence],
                        rect,
                    });
                    uploads.clear();
                    uploads.push(RemoteDesktopTextureUpload {
                        draw: None,
                        sequence_ids: vec![sequence],
                        rect,
                        bytes: backing.clone(),
                        renderer_resource_generation: None,
                    });
                    break;
                };
                uploads.push(RemoteDesktopTextureUpload {
                    draw: update.draw,
                    sequence_ids: vec![sequence],
                    rect,
                    bytes,
                    renderer_resource_generation: None,
                });
                continue;
            }
            // A bounding rectangle can overlap another region after coalescing.
            // In that case only the final backing contains authoritative pixels.
            let direct = update.sequence_ids.len() == 1
                && !delivery.regions.is_empty()
                && !pending.iter().enumerate().any(|(i, other)| {
                    i != index && texture_rects_touch_or_overlap(rect, other.rect)
                });
            let source = direct
                .then(|| delivery.regions.iter().position(|(id, _)| *id == sequence))
                .flatten();
            let bytes = if is_full_frame_rect(self.size, rect) {
                Arc::clone(&backing)
            } else if let Some(source) = source {
                Arc::new(delivery.regions.swap_remove(source).1)
            } else if let Some(bytes) = copy_bgra_rect_from_backing(&backing, self.size, rect) {
                Arc::new(bytes)
            } else {
                continue;
            };
            // A merged upload supersedes its constituent writes. Keep just
            // its newest ID so retries cannot accumulate unbounded history.
            let ids = &mut pending[index].sequence_ids;
            ids.clear();
            ids.push(sequence);
            uploads.push(RemoteDesktopTextureUpload {
                draw: None,
                sequence_ids: vec![sequence],
                rect,
                bytes,
                renderer_resource_generation: None,
            });
        }
        drop(pending);
        drop(backing);
        if let Some(slot) = delivery.slot {
            for upload in uploads.iter().filter(|upload| {
                upload.draw.is_none()
                    && !is_full_frame_rect(self.size, upload.rect)
                    && !previous.as_ref().is_some_and(|list| {
                        list.iter().any(|u| Arc::ptr_eq(&u.bytes, &upload.bytes))
                    })
            }) {
                slot.recycle_shared_frame_buffer(upload.bytes.clone());
            }
        }
        let uploads = Arc::new(uploads);
        if let Ok(mut prepared) = self.prepared_texture_uploads.lock() {
            let old = std::mem::replace(&mut *prepared, uploads);
            drop(prepared);
            drop(old);
        }
    }

    fn surface(&self) -> RemoteDesktopFrameSurface {
        RemoteDesktopFrameSurface {
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            native: self.native.clone(),
            size: self.size,
            generation: self.generation,
            texture: Arc::clone(&self.texture),
            backing_bytes: Arc::clone(&self.bytes),
            checkpoint: self.checkpoint.clone(),
            checkpoint_requested: self.checkpoint_requested.clone(),
            published: self.published,
            pending_texture_updates: Arc::clone(&self.pending_texture_updates),
            prepared_texture_uploads: Arc::clone(&self.prepared_texture_uploads),
            renderer_upload_state: Arc::clone(&self.renderer_upload_state),
        }
    }
}

#[derive(Default)]
struct FrameDelivery<'a> {
    slot: Option<&'a oxideterm_remote_desktop::RemoteDesktopFrameDeliverySlot>,
    regions: Vec<(u64, Vec<u8>)>,
    dirty: bool,
}

impl FrameDelivery<'_> {
    fn supersede(&mut self) {
        self.dirty = false;
        if let Some(slot) = self.slot {
            for (_, buffer) in self.regions.drain(..) {
                slot.recycle_frame_buffer(buffer);
            }
        }
    }
}

pub(crate) struct DesktopPresentation<'a> {
    pub protocol: RemoteDesktopProtocol,
    pub status: RemoteDesktopSessionStatus,
    pub size: Option<RemoteDesktopSize>,
    pub message: Option<&'a str>,
    pub has_frame: bool,
    pub read_only: bool,
    pub pending_resize: Option<RemoteDesktopSize>,
    pub negotiated_capabilities: Option<&'a NegotiatedCapabilities>,
}

impl RemoteDesktopViewState {
    pub(crate) fn capabilities(&self) -> Option<&NegotiatedCapabilities> {
        self.negotiated_capabilities.as_ref()
    }

    pub(crate) fn presentation(&self) -> DesktopPresentation<'_> {
        DesktopPresentation {
            protocol: self.protocol,
            status: self.status,
            size: self.size,
            message: self.message.as_deref(),
            has_frame: self.frame_image.is_some(),
            read_only: self.read_only,
            pending_resize: self.pending_resize,
            negotiated_capabilities: self.capabilities(),
        }
    }

    pub fn new(title: impl Into<String>, protocol: RemoteDesktopProtocol) -> Self {
        Self {
            stretch_to_fill: false,
            local_cursor: false,
            title: title.into(),
            protocol,
            status: RemoteDesktopSessionStatus::Idle,
            size: None,
            message: None,
            error_category: None,
            frame_image: None,
            active_graphics_epoch: None,
            awaiting_graphics_epoch: None,
            texture_generation: 0,
            frame_generation: 0,
            corrupted_frame: None,
            cursor: RemoteDesktopCursorState::default(),
            cursor_image: None,
            retired_images: Vec::new(),
            retired_textures: Vec::new(),
            recycled_frame_buffers: Vec::new(),
            read_only: false,
            pending_resize: None,
            negotiated_capabilities: None,
            pointer_mode: RemoteDesktopPointerMode::Absolute,
            pointer_captured: false,
        }
    }

    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn apply_event(&mut self, event: RemoteDesktopHelperEvent) {
        match event {
            // Playback status is owned by the audio sink; the surface has nothing to render.
            RemoteDesktopHelperEvent::AudioStatus { .. } => {}
            RemoteDesktopHelperEvent::Status { status, message } => {
                if matches!(
                    status,
                    RemoteDesktopSessionStatus::Connecting
                        | RemoteDesktopSessionStatus::Reconnecting
                ) {
                    // A new transport negotiation must not display the previous server report.
                    self.negotiated_capabilities = None;
                }
                if status == RemoteDesktopSessionStatus::Connecting {
                    // Initial connection has no prior frame lineage. A
                    // reconnect keeps the reset barrier until its new base.
                    self.active_graphics_epoch = None;
                    self.awaiting_graphics_epoch = None;
                }
                self.status = status;
                self.message = message;
                self.error_category = None;
            }
            RemoteDesktopHelperEvent::Connected { size } => {
                self.status = RemoteDesktopSessionStatus::Connected;
                self.size = Some(size);
                self.message = None;
                self.error_category = None;
                self.pending_resize = None;
            }
            RemoteDesktopHelperEvent::CapabilitiesNegotiated { capabilities } => {
                // Negotiated support is session-specific and may change after reconnect.
                self.negotiated_capabilities = Some(capabilities);
            }
            RemoteDesktopHelperEvent::FrameStreamReset { graphics_epoch } => {
                if self
                    .active_graphics_epoch
                    .is_some_and(|active_epoch| graphics_epoch <= active_epoch)
                    || self
                        .awaiting_graphics_epoch
                        .is_some_and(|awaiting_epoch| graphics_epoch <= awaiting_epoch)
                {
                    return;
                }
                // Preserve the last complete image until the replacement base
                // frame arrives from the new desktop activation.
                self.awaiting_graphics_epoch = Some(graphics_epoch);
            }
            event @ (RemoteDesktopHelperEvent::Frame { .. }
            | RemoteDesktopHelperEvent::FrameUpdate { .. }
            | RemoteDesktopHelperEvent::FrameUpdateBatch { .. }) => {
                self.apply_frame_events([event]);
            }
            RemoteDesktopHelperEvent::ConnectionFailure { message, category } => {
                self.status = RemoteDesktopSessionStatus::Failed;
                self.message = Some(message);
                self.error_category = category;
                self.retire_frame_image();
                self.retire_cursor_image();
                self.corrupted_frame = None;
                self.active_graphics_epoch = None;
                self.awaiting_graphics_epoch = None;
            }
            RemoteDesktopHelperEvent::Disconnected { reason } => {
                if self.status == RemoteDesktopSessionStatus::Failed && self.message.is_some() {
                    // Preserve a prior ConnectionFailure reason when a helper emits a
                    // trailing Disconnected event while tearing down its session loop.
                    return;
                }
                self.status = RemoteDesktopSessionStatus::Disconnected;
                self.message = reason;
                self.error_category = None;
                self.retire_frame_image();
                self.retire_cursor_image();
                self.corrupted_frame = None;
                self.active_graphics_epoch = None;
                self.awaiting_graphics_epoch = None;
            }
            RemoteDesktopHelperEvent::Terminated { exit_code } => {
                if matches!(
                    self.status,
                    RemoteDesktopSessionStatus::Disconnected | RemoteDesktopSessionStatus::Failed
                ) && self.message.is_some()
                {
                    return;
                }
                self.status = RemoteDesktopSessionStatus::Disconnected;
                self.message = exit_code.map(|code| format!("Helper exited with code {code}."));
                self.error_category = None;
                self.retire_frame_image();
                self.retire_cursor_image();
                self.corrupted_frame = None;
                self.active_graphics_epoch = None;
                self.awaiting_graphics_epoch = None;
            }
            RemoteDesktopHelperEvent::Cursor { x, y, .. } => {
                self.cursor.x = x;
                self.cursor.y = y;
            }
            RemoteDesktopHelperEvent::CursorShape { shape } => {
                if shape.is_complete() {
                    self.retire_cursor_image();
                    self.cursor_image = render_image_for_cursor_shape(&shape);
                    self.cursor.shape = Some(shape);
                    self.cursor.visible = true;
                }
            }
            RemoteDesktopHelperEvent::CursorDefault => {
                self.retire_cursor_image();
                self.cursor.shape = None;
                self.cursor.visible = true;
            }
            RemoteDesktopHelperEvent::CursorHidden => {
                self.cursor.visible = false;
            }
            RemoteDesktopHelperEvent::PointerMode { mode } => {
                self.pointer_mode = mode;
            }
            RemoteDesktopHelperEvent::ClipboardText { .. }
            | RemoteDesktopHelperEvent::ClipboardData { .. }
            | RemoteDesktopHelperEvent::ClipboardFilesReady { .. }
            | RemoteDesktopHelperEvent::ClipboardTransferFailed { .. }
            | RemoteDesktopHelperEvent::VncRemoteFilesListed { .. }
            | RemoteDesktopHelperEvent::VncRemoteFileListFailed { .. }
            | RemoteDesktopHelperEvent::VncFileTransferProgress { .. }
            | RemoteDesktopHelperEvent::VncFileTransferCompleted { .. }
            | RemoteDesktopHelperEvent::VncFileTransferFailed { .. }
            | RemoteDesktopHelperEvent::SpiceIsoStateChanged { .. }
            | RemoteDesktopHelperEvent::SpiceUsbDevicesUpdated { .. }
            | RemoteDesktopHelperEvent::SpiceFileTransferProgress { .. }
            | RemoteDesktopHelperEvent::SpiceFileTransferCompleted { .. }
            | RemoteDesktopHelperEvent::SpiceFileTransferFailed { .. }
            | RemoteDesktopHelperEvent::ServerCertificate { .. }
            | RemoteDesktopHelperEvent::CredentialsRequired { .. }
            | RemoteDesktopHelperEvent::AudioPlaybackState { .. }
            | RemoteDesktopHelperEvent::VncPerformance { .. }
            | RemoteDesktopHelperEvent::VideoDecodeStatus { .. } => {
                // Clipboard changes are handled by the app surface that owns
                // focus, clipboard, certificate prompts, and pointer capture.
            }
        }
    }

    pub fn apply_frame_events(
        &mut self,
        events: impl IntoIterator<Item = RemoteDesktopHelperEvent>,
    ) -> RemoteDesktopFrameApplyStats {
        self.apply_delivered_frames(events, None, false)
    }

    pub(crate) fn apply_delivered_frames(
        &mut self,
        events: impl IntoIterator<Item = RemoteDesktopHelperEvent>,
        slot: Option<&oxideterm_remote_desktop::RemoteDesktopFrameDeliverySlot>,
        backlogged: bool,
    ) -> RemoteDesktopFrameApplyStats {
        let mut delivery = FrameDelivery {
            slot,
            ..Default::default()
        };
        let mut stats = RemoteDesktopFrameApplyStats::default();
        for event in events {
            stats.events += 1;
            match event {
                RemoteDesktopHelperEvent::Frame { frame } => {
                    record_frame_trace(&mut stats, frame.trace_id);
                    let outcome = self.apply_full_frame(frame, slot);
                    if outcome != FullFrameApplyOutcome::IgnoredStale {
                        delivery.supersede();
                    }
                    match outcome {
                        FullFrameApplyOutcome::IgnoredStale => continue,
                        FullFrameApplyOutcome::Created => {
                            stats.full_frames += 1;
                            stats.frame_tiles_created += 1;
                        }
                        FullFrameApplyOutcome::Reused => {
                            stats.full_frames += 1;
                            stats.frame_tiles_reused += 1;
                        }
                        FullFrameApplyOutcome::Corrupted => {
                            stats.full_frames += 1;
                            stats.corrupted_frames += 1;
                        }
                    }
                }
                RemoteDesktopHelperEvent::FrameUpdate { update } => {
                    self.apply_frame_update_with_stats(update, &mut stats, &mut delivery);
                }
                RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => {
                    for update in batch.updates {
                        self.apply_frame_update_with_stats(update, &mut stats, &mut delivery);
                    }
                }
                event => {
                    self.apply_event(event);
                }
            }
        }
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        if self
            .frame_image
            .as_ref()
            .and_then(|i| i.native.as_ref())
            .is_some_and(|n| n.disabled())
            && self.awaiting_graphics_epoch.is_none()
            && !stats.native_recovery_required
        {
            // A renderer can reject the final frame without any subsequent
            // IPC. Republish the same generation as a CPU base on its wake.
            if self.materialize_native(&mut stats) {
                stats.events += 1;
            }
        }
        if delivery.dirty || stats.full_frames > 0 {
            self.record_pending_texture_stats(&mut stats);
        }
        if delivery.dirty
            && let Some(frame_image) = self.frame_image.as_ref()
        {
            frame_image.prepare_texture_uploads(&mut delivery, backlogged);
        }
        delivery.supersede();
        stats
    }

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    fn materialize_native(&mut self, stats: &mut RemoteDesktopFrameApplyStats) -> bool {
        let Some(image) = self.frame_image.as_ref() else {
            return false;
        };
        let Some(native) = &image.native else {
            return false;
        };
        let Some(bytes) = native.pixels() else {
            stats.native_recovery_required = true;
            self.awaiting_graphics_epoch = self.active_graphics_epoch;
            return false;
        };
        let frame = RemoteDesktopFrame::new(image.size, RemoteDesktopFrameFormat::Bgra8, bytes);
        let generation = self.advance_texture_generation();
        // Do not edit the previous scene's immutable native checkpoint. The
        // new CPU base absorbs the entire ordered suffix before its first paint.
        self.frame_image = CachedRemoteDesktopFrameImage::from_frame(frame, generation, true);
        stats.full_frames += 1;
        self.frame_image.is_some()
    }

    fn apply_frame_update_with_stats(
        &mut self,
        mut update: RemoteDesktopFrameUpdate,
        stats: &mut RemoteDesktopFrameApplyStats,
        delivery: &mut FrameDelivery<'_>,
    ) {
        stats.frame_updates += 1;
        record_frame_trace(stats, update.trace_id);
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        if (update.draw.is_some() || !is_full_frame_rect(update.size, update.rect))
            && self.is_current_graphics_epoch(update.graphics_epoch)
            && self
                .frame_image
                .as_ref()
                .is_some_and(|image| image.native.is_some())
            && !self.materialize_native(stats)
        {
            stats.dirty_updates_rejected += 1;
            return;
        }
        if (update.draw.is_some() || !is_full_frame_rect(update.size, update.rect))
            && self.is_current_graphics_epoch(update.graphics_epoch)
            && let Some(frame_image) = self.frame_image.as_mut()
            && frame_image.apply_update(&mut update, delivery).is_some()
        {
            stats.dirty_updates_applied += 1;
            stats.dirty_rect_pixels += frame_rect_pixels(update.rect);
            stats.dirty_frame_pixels += frame_size_pixels(update.size);
            stats.dirty_tiles_refreshed += 1;
            delivery.dirty = true;
            self.status = RemoteDesktopSessionStatus::Connected;
            self.size = Some(update.size);
            self.message = None;
            self.error_category = None;
            self.corrupted_frame = None;
            self.pending_resize = None;
            self.advance_frame_generation();
        } else if self.can_accept_full_update(update.graphics_epoch)
            && let Some(frame) = update.into_full_frame()
        {
            if !self.is_current_graphics_epoch(frame.graphics_epoch)
                || !self
                    .frame_image
                    .as_ref()
                    .is_some_and(|image| image.size == frame.size)
            {
                stats.full_update_recoveries += 1;
            }
            delivery.supersede();
            match self.apply_full_frame(frame, delivery.slot) {
                FullFrameApplyOutcome::IgnoredStale => {}
                FullFrameApplyOutcome::Created => {
                    stats.full_frames += 1;
                    stats.frame_tiles_created += 1;
                }
                FullFrameApplyOutcome::Reused => {
                    stats.full_frames += 1;
                    stats.frame_tiles_reused += 1;
                }
                FullFrameApplyOutcome::Corrupted => {
                    stats.full_frames += 1;
                    stats.corrupted_frames += 1;
                }
            }
        } else {
            stats.dirty_updates_rejected += 1;
        }
    }

    fn apply_full_frame(
        &mut self,
        frame: RemoteDesktopFrame,
        slot: Option<&oxideterm_remote_desktop::RemoteDesktopFrameDeliverySlot>,
    ) -> FullFrameApplyOutcome {
        if self.frame_epoch_is_stale(frame.graphics_epoch) {
            return FullFrameApplyOutcome::IgnoredStale;
        }
        self.active_graphics_epoch = Some(frame.graphics_epoch);
        self.awaiting_graphics_epoch = None;
        self.status = RemoteDesktopSessionStatus::Connected;
        self.size = Some(frame.size);
        self.message = None;
        self.error_category = None;
        self.pending_resize = None;

        if !frame.is_presentable() {
            self.retire_frame_image();
            let _ = self.advance_texture_generation();
            self.corrupted_frame = Some(CorruptedRemoteDesktopFrame {
                size: frame.size,
                format: frame.format,
                byte_len: frame.bytes.len(),
            });
            return FullFrameApplyOutcome::Corrupted;
        }

        let generation = self.advance_texture_generation();
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        let can_reuse = frame.native.is_none()
            && self
                .frame_image
                .as_ref()
                .is_some_and(|image| image.native.is_none());
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        let can_reuse = true;
        if let Some(existing) = self.frame_image.as_mut()
            && can_reuse
            && existing.size == frame.size
        {
            return match existing.replace_frame(frame, generation, slot.is_some()) {
                Ok(displaced) => {
                    if let Some(slot) = slot {
                        slot.recycle_shared_frame_buffer(displaced);
                    } else if let Ok(buffer) = Arc::try_unwrap(displaced) {
                        // Keep at most one warm full-frame buffer to hand back to the reader thread.
                        self.recycled_frame_buffers.clear();
                        self.recycled_frame_buffers.push(buffer);
                    }
                    self.corrupted_frame = None;
                    self.advance_frame_generation();
                    FullFrameApplyOutcome::Reused
                }
                Err(()) => FullFrameApplyOutcome::Corrupted,
            };
        }

        // Different resolution (or first frame): allocate a matching DynamicTexture.
        if let Some(slot) = slot
            && let Some(image) = self.frame_image.as_ref()
        {
            let previous = image.bytes.lock().ok().map(|bytes| bytes.clone());
            if let Some(previous) = previous {
                slot.recycle_shared_frame_buffer(previous);
            }
        }
        self.retire_frame_image();
        let frame_size = frame.size;
        let frame_format = frame.format;
        let frame_byte_len = frame.bytes.len();
        self.frame_image =
            CachedRemoteDesktopFrameImage::from_frame(frame, generation, slot.is_some());
        self.corrupted_frame = self
            .frame_image
            .is_none()
            .then_some(CorruptedRemoteDesktopFrame {
                size: frame_size,
                format: frame_format,
                byte_len: frame_byte_len,
            });
        if self.frame_image.is_some() {
            self.advance_frame_generation();
            FullFrameApplyOutcome::Created
        } else {
            FullFrameApplyOutcome::Corrupted
        }
    }

    fn record_pending_texture_stats(&self, stats: &mut RemoteDesktopFrameApplyStats) {
        if let Some(frame_image) = self.frame_image.as_ref()
            && let Ok(updates) = frame_image.pending_texture_updates.lock()
        {
            let pending = pending_texture_stats(&updates);
            stats.pending_texture_updates = pending.pending_texture_updates;
            stats.pending_texture_upload_bytes = pending.pending_texture_upload_bytes;
        }
    }

    pub fn mark_resize_requested(&mut self, size: RemoteDesktopSize) {
        self.pending_resize = Some(RemoteDesktopSize::clamped(size.width, size.height));
    }

    pub fn begin_transport_reconnect(&mut self) {
        // A transport retry keeps the last complete desktop visible while the
        // new protocol epoch establishes its own frame lineage.
        self.status = RemoteDesktopSessionStatus::Reconnecting;
        self.message = None;
        self.error_category = None;
        self.corrupted_frame = None;
        self.active_graphics_epoch = None;
        self.awaiting_graphics_epoch = None;
        self.pending_resize = None;
        self.negotiated_capabilities = None;
        self.retire_cursor_image();
        self.cursor = RemoteDesktopCursorState::default();
    }

    fn frame_epoch_is_stale(&self, graphics_epoch: u64) -> bool {
        self.active_graphics_epoch
            .is_some_and(|active_epoch| graphics_epoch < active_epoch)
            || self
                .awaiting_graphics_epoch
                .is_some_and(|awaiting_epoch| graphics_epoch < awaiting_epoch)
    }

    pub(crate) fn is_current_graphics_epoch(&self, graphics_epoch: u64) -> bool {
        self.awaiting_graphics_epoch.is_none() && self.active_graphics_epoch == Some(graphics_epoch)
    }

    fn can_accept_full_update(&self, graphics_epoch: u64) -> bool {
        if self.frame_epoch_is_stale(graphics_epoch) {
            return false;
        }
        self.awaiting_graphics_epoch
            .map_or(true, |awaiting_epoch| awaiting_epoch == graphics_epoch)
    }

    pub(crate) fn status(&self) -> RemoteDesktopSessionStatus {
        self.status
    }

    pub fn snapshot(&self) -> RemoteDesktopViewSnapshot {
        RemoteDesktopViewSnapshot {
            title: self.title.clone(),
            protocol: self.protocol,
            status: self.status,
            size: self.size,
            message: self.message.clone(),
            error_category: self.error_category,
            has_frame: self.frame_image.is_some(),
            read_only: self.read_only,
            pending_resize: self.pending_resize,
            negotiated_capabilities: self.negotiated_capabilities.clone(),
            graphics_epoch: self.active_graphics_epoch,
            frame_generation: self.frame_image.as_ref().map(|_| self.frame_generation),
        }
    }

    pub fn frame_snapshot(&self) -> Option<RemoteDesktopFrameSnapshot> {
        self.frame_snapshot_where(|_, _| true)
    }

    fn frame_snapshot_where(
        &self,
        needs_pixels: impl FnOnce(u64, RemoteDesktopSize) -> bool,
    ) -> Option<RemoteDesktopFrameSnapshot> {
        let frame = self.frame_image.as_ref()?;
        let graphics_epoch = self.active_graphics_epoch?;
        // Only explicit snapshots wait for a complete batch. Presentation uses
        // the independent immutable upload packet, never this CPU-side lock.
        let checkpoint = frame.checkpoint.lock().ok()?;
        let (graphics_epoch, generation) =
            checkpoint.unwrap_or((graphics_epoch, self.frame_generation));
        // Decide under the same checkpoint as the snapshot. A metadata-only poll
        // must not retain the backing and force a copy on the next dirty rectangle.
        let capture = needs_pixels(generation, frame.size);
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        if let Some(native) = frame.native.as_ref() {
            drop(checkpoint);
            return Some(RemoteDesktopFrameSnapshot {
                size: frame.size,
                graphics_epoch,
                generation,
                bgra_bytes: if capture {
                    native.pixels()?
                } else {
                    Vec::new()
                },
            });
        }
        let pixels = if capture {
            Some(frame.bytes.lock().ok()?.clone())
        } else {
            None
        };
        drop(checkpoint);
        let bgra_bytes = pixels.map_or_else(Vec::new, |pixels| (*pixels).clone());
        Some(RemoteDesktopFrameSnapshot {
            size: frame.size,
            graphics_epoch,
            generation,
            bgra_bytes,
        })
    }

    pub fn frame_size(&self) -> Option<RemoteDesktopSize> {
        self.frame_image.as_ref().map(|frame| frame.size)
    }

    /// Whether the server owns the pointer position (relative) or consumes
    /// absolute coordinates mapped from the viewport (absolute).
    pub fn pointer_mode(&self) -> RemoteDesktopPointerMode {
        self.pointer_mode
    }

    /// Whether the platform is currently holding the pointer for a relative
    /// server. While captured the hardware pointer cannot be used, so the
    /// session draws its own cursor even if `local_cursor` is enabled.
    pub fn pointer_captured(&self) -> bool {
        self.pointer_captured
    }

    pub fn set_pointer_captured(&mut self, captured: bool) {
        self.pointer_captured = captured;
    }

    pub fn corrupted_frame(&self) -> Option<CorruptedRemoteDesktopFrame> {
        self.corrupted_frame
    }

    pub fn cursor_image(&self) -> Option<Arc<RenderImage>> {
        self.cursor_image.clone()
    }

    pub fn take_retired_images(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired_images)
    }

    pub fn take_retired_textures(&mut self) -> Vec<Arc<DynamicTexture>> {
        std::mem::take(&mut self.retired_textures)
    }

    pub fn take_recycled_frame_buffers(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.recycled_frame_buffers)
    }

    pub(crate) fn frame_renderer_window(&self) -> Option<gpui::AnyWindowHandle> {
        self.frame_image
            .as_ref()?
            .renderer_upload_state
            .lock()
            .ok()?
            .window
    }

    pub fn take_all_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.retire_frame_image();
        self.retire_cursor_image();
        self.take_retired_images()
    }

    pub fn take_all_textures(&mut self) -> Vec<Arc<DynamicTexture>> {
        self.retire_frame_image();
        self.take_retired_textures()
    }

    pub(crate) fn frame_surface(&self) -> Option<RemoteDesktopFrameSurface> {
        self.frame_image.as_ref().map(|cached| cached.surface())
    }

    pub fn texture_generation(&self) -> u64 {
        self.texture_generation
    }

    pub fn cursor(&self) -> &RemoteDesktopCursorState {
        &self.cursor
    }

    fn retire_frame_image(&mut self) {
        if let Some(frame_image) = self.frame_image.take() {
            self.retired_textures.push(frame_image.texture);
        }
    }

    fn retire_cursor_image(&mut self) {
        if let Some(image) = self.cursor_image.take() {
            self.retired_images.push(image);
        }
    }

    fn advance_texture_generation(&mut self) -> u64 {
        // Texture generations are diagnostic and synchronization boundaries,
        // so wrapping would make stale and current surfaces indistinguishable.
        self.texture_generation = self.texture_generation.saturating_add(1);
        self.texture_generation
    }

    fn advance_frame_generation(&mut self) -> u64 {
        // Frame generations are monotonic cursors for external observers and
        // advance for both complete frames and accepted dirty updates.
        self.frame_generation = self.frame_generation.saturating_add(1);
        self.frame_generation
    }
}

/// Cursor arrow painted when the guest exposes no cursor shape of its own.
const FALLBACK_POINTER_ROWS: [&str; 19] = [
    "X           ",
    "XX          ",
    "X#X         ",
    "X##X        ",
    "X###X       ",
    "X####X      ",
    "X#####X     ",
    "X######X    ",
    "X#######X   ",
    "X########X  ",
    "X#####XXXXX ",
    "X##X##X     ",
    "X#X X##X    ",
    "XX  X##X    ",
    "X    X##X   ",
    "     X##X   ",
    "      X##X  ",
    "      X##X  ",
    "       XX   ",
];

/// Size and hotspot of [`fallback_cursor_image`], the arrow drawn for guests
/// that publish no cursor of their own.
pub const FALLBACK_POINTER_SIZE: RemoteDesktopSize = RemoteDesktopSize {
    width: 12,
    height: 19,
};

/// Builds the fallback arrow once; every session shares the same image.
pub fn fallback_cursor_image() -> Arc<RenderImage> {
    static IMAGE: OnceLock<Arc<RenderImage>> = OnceLock::new();
    Arc::clone(IMAGE.get_or_init(|| {
        let width = FALLBACK_POINTER_SIZE.width;
        let height = FALLBACK_POINTER_SIZE.height;
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in FALLBACK_POINTER_ROWS {
            for column in row.chars() {
                let (r, g, b, a) = match column {
                    '#' => (0xff, 0xff, 0xff, 0xff),
                    'X' => (0x00, 0x00, 0x00, 0xff),
                    _ => (0x00, 0x00, 0x00, 0x00),
                };
                pixels.extend_from_slice(&[b, g, r, a]);
            }
        }
        let buffer = RgbaImage::from_raw(width, height, pixels)
            .expect("fallback cursor grid must match its declared size");
        Arc::new(RenderImage::new(vec![ImageFrame::new(buffer)]))
    }))
}

fn render_image_for_cursor_shape(shape: &RemoteDesktopCursorShape) -> Option<Arc<RenderImage>> {
    if !shape.is_complete() {
        return None;
    }

    let mut bytes = shape.bytes.clone();
    if shape.format == RemoteDesktopFrameFormat::Rgba8 {
        // Cursor images carry real transparency, so preserve the alpha channel
        // unlike opaque framebuffer padding.
        oxideterm_pixels::Transform::SwapRedBlue.apply(&mut bytes);
    }
    let buffer = RgbaImage::from_raw(shape.size.width, shape.size.height, bytes)?;
    Some(Arc::new(RenderImage::new(vec![ImageFrame::new(buffer)])))
}

fn pending_texture_stats(
    updates: &[RemoteDesktopTextureUpdate],
) -> CachedRemoteDesktopTextureApplyStats {
    CachedRemoteDesktopTextureApplyStats {
        pending_texture_updates: updates.len(),
        pending_texture_upload_bytes: updates
            .iter()
            .filter(|u| u.draw.is_none())
            .map(|update| {
                usize::try_from(frame_rect_pixels(update.rect))
                    .ok()
                    .and_then(|pixels| pixels.checked_mul(4))
                    .unwrap_or(0)
            })
            .sum::<usize>(),
    }
}

fn push_pending_texture_update(
    pending_updates: &mut Vec<RemoteDesktopTextureUpdate>,
    sequence_id: u64,
    size: RemoteDesktopSize,
    rect: RemoteDesktopRect,
    draw: Option<Draw>,
) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    pending_updates.push(RemoteDesktopTextureUpdate {
        draw,
        sequence_ids: vec![sequence_id],
        rect,
    });
    if pending_updates.len() > REMOTE_DESKTOP_TEXTURE_REGION_SIMPLIFY_TRIGGER {
        simplify_pending_texture_regions(pending_updates, size);
    }
}

fn simplify_pending_texture_regions(
    pending_updates: &mut Vec<RemoteDesktopTextureUpdate>,
    size: RemoteDesktopSize,
) {
    if pending_updates.len() <= 1 {
        return;
    }
    if pending_updates.iter().any(|u| u.draw.is_some()) {
        if pending_updates.len()
            > oxideterm_remote_desktop::REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS
            || pending_texture_stats(pending_updates).pending_texture_upload_bytes
                >= frame_size_pixels(size) as usize * 4
        {
            let sequence = pending_updates
                .iter()
                .flat_map(|u| &u.sequence_ids)
                .copied()
                .max()
                .unwrap();
            pending_updates.clear();
            pending_updates.push(RemoteDesktopTextureUpdate {
                draw: None,
                sequence_ids: vec![sequence],
                rect: RemoteDesktopRect::new(0, 0, size.width, size.height),
            });
        }
        return;
    }
    merge_touching_texture_rects(pending_updates);
    if pending_updates.len() > REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS {
        merge_texture_rects_to_limit(pending_updates, REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS);
    }

    let pending_pixels = pending_updates.iter().fold(0_u64, |pixels, update| {
        pixels.saturating_add(frame_rect_pixels(update.rect))
    });
    let frame_pixels = frame_size_pixels(size);
    if pending_pixels >= frame_pixels {
        // One complete upload is cheaper than multiple regions carrying at least the same pixels.
        let mut sequence_ids = pending_updates
            .iter()
            .flat_map(|update| update.sequence_ids.iter().copied())
            .collect::<Vec<_>>();
        sequence_ids.sort_unstable();
        sequence_ids.dedup();
        pending_updates.clear();
        pending_updates.push(RemoteDesktopTextureUpdate {
            draw: None,
            sequence_ids,
            rect: RemoteDesktopRect::new(0, 0, size.width, size.height),
        });
    }
}

fn merge_touching_texture_rects(updates: &mut Vec<RemoteDesktopTextureUpdate>) {
    sort_texture_updates(updates);
    let mut index = 0;
    while index < updates.len() {
        let mut next_index = index + 1;
        while next_index < updates.len() {
            if can_merge_texture_rects(updates[index].rect, updates[next_index].rect) {
                let next = updates.remove(next_index);
                merge_texture_update(&mut updates[index], next);
                index = 0;
                next_index = 1;
            } else {
                next_index += 1;
            }
        }
        index += 1;
    }
}

fn merge_texture_rects_to_limit(updates: &mut Vec<RemoteDesktopTextureUpdate>, limit: usize) {
    if limit == 0 {
        updates.clear();
        return;
    }
    sort_texture_updates(updates);
    while updates.len() > limit {
        let Some(best_index) = best_neighbor_merge_index(updates) else {
            break;
        };
        let next = updates.remove(best_index + 1);
        merge_texture_update(&mut updates[best_index], next);
        merge_touching_texture_rects(updates);
    }
}

fn best_neighbor_merge_index(updates: &[RemoteDesktopTextureUpdate]) -> Option<usize> {
    updates
        .windows(2)
        .enumerate()
        .min_by_key(|(_, pair)| {
            let merged = bounding_texture_rect(pair[0].rect, pair[1].rect);
            let merged_area = frame_rect_pixels(merged);
            let pair_area =
                frame_rect_pixels(pair[0].rect).saturating_add(frame_rect_pixels(pair[1].rect));
            (
                merged_area.saturating_sub(pair_area),
                merged_area,
                u64::from(merged.y),
                u64::from(merged.x),
            )
        })
        .map(|(index, _)| index)
}

fn sort_texture_updates(updates: &mut [RemoteDesktopTextureUpdate]) {
    updates.sort_by_key(|update| {
        (
            update.rect.y,
            update.rect.x,
            update.rect.height,
            update.rect.width,
        )
    });
}

fn merge_texture_update(a: &mut RemoteDesktopTextureUpdate, b: RemoteDesktopTextureUpdate) {
    a.rect = bounding_texture_rect(a.rect, b.rect);
    a.sequence_ids.extend(b.sequence_ids);
}

fn can_merge_texture_rects(a: RemoteDesktopRect, b: RemoteDesktopRect) -> bool {
    if !texture_rects_touch_or_overlap(a, b) {
        return false;
    }
    let merged = bounding_texture_rect(a, b);
    let merged_area = frame_rect_pixels(merged);
    let source_area = frame_rect_pixels(a).saturating_add(frame_rect_pixels(b));
    merged_area <= source_area.saturating_mul(REMOTE_DESKTOP_TEXTURE_MERGE_AREA_INFLATION_LIMIT)
}

fn texture_rects_touch_or_overlap(a: RemoteDesktopRect, b: RemoteDesktopRect) -> bool {
    let a_right = u64::from(a.x) + u64::from(a.width);
    let b_right = u64::from(b.x) + u64::from(b.width);
    let a_bottom = u64::from(a.y) + u64::from(a.height);
    let b_bottom = u64::from(b.y) + u64::from(b.height);
    u64::from(a.x) <= b_right
        && u64::from(b.x) <= a_right
        && u64::from(a.y) <= b_bottom
        && u64::from(b.y) <= a_bottom
}

fn bounding_texture_rect(a: RemoteDesktopRect, b: RemoteDesktopRect) -> RemoteDesktopRect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = a.x.saturating_add(a.width).max(b.x.saturating_add(b.width));
    let bottom =
        a.y.saturating_add(a.height)
            .max(b.y.saturating_add(b.height));
    RemoteDesktopRect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
}

fn record_frame_trace(stats: &mut RemoteDesktopFrameApplyStats, trace_id: Option<u64>) {
    let Some(trace_id) = trace_id else {
        return;
    };
    if stats.first_trace_id.is_none() {
        stats.first_trace_id = Some(trace_id);
    }
    stats.last_trace_id = Some(trace_id);
}

fn framebuffer_transform(format: RemoteDesktopFrameFormat) -> oxideterm_pixels::Transform {
    match format {
        RemoteDesktopFrameFormat::Rgba8 => oxideterm_pixels::Transform::SwapRedBlue,
        RemoteDesktopFrameFormat::Bgra8 => oxideterm_pixels::Transform::ForceOpaque,
    }
}

fn convert_framebuffer_bytes_to_gpui_bgra(bytes: &mut [u8], format: RemoteDesktopFrameFormat) {
    framebuffer_transform(format).apply(bytes);
}

fn copy_update_to_bgra_backing(
    dst: &mut [u8],
    dst_width: u32,
    update: &RemoteDesktopFrameUpdate,
    normalized: bool,
) -> bool {
    let Ok(dst_width) = usize::try_from(dst_width) else {
        return false;
    };
    let Ok(dst_x) = usize::try_from(update.rect.x) else {
        return false;
    };
    let Ok(dst_y) = usize::try_from(update.rect.y) else {
        return false;
    };
    let Ok(rect_width) = usize::try_from(update.rect.width) else {
        return false;
    };
    let Ok(rect_height) = usize::try_from(update.rect.height) else {
        return false;
    };
    let Some(dst_stride) = dst_width.checked_mul(4) else {
        return false;
    };
    let Some(src_stride) = rect_width.checked_mul(4) else {
        return false;
    };
    let Some(row_len) = rect_width.checked_mul(4) else {
        return false;
    };

    for row in 0..rect_height {
        let Some(dst_offset) = dst_y
            .checked_add(row)
            .and_then(|y| y.checked_mul(dst_stride))
            .and_then(|offset| offset.checked_add(dst_x.checked_mul(4)?))
        else {
            return false;
        };
        let Some(src_offset) = row.checked_mul(src_stride) else {
            return false;
        };
        let Some(dst_end) = dst_offset.checked_add(row_len) else {
            return false;
        };
        let Some(src_end) = src_offset.checked_add(row_len) else {
            return false;
        };
        let Some(dst_row) = dst.get_mut(dst_offset..dst_end) else {
            return false;
        };
        let Some(src_row) = update.bytes.get(src_offset..src_end) else {
            return false;
        };
        if normalized {
            dst_row.copy_from_slice(src_row);
        } else {
            copy_update_row_to_bgra(dst_row, src_row, update.format);
        }
    }
    true
}

fn copy_bgra_rect_from_backing(
    backing: &[u8],
    size: RemoteDesktopSize,
    rect: RemoteDesktopRect,
) -> Option<Vec<u8>> {
    if rect.x.checked_add(rect.width)? > size.width
        || rect.y.checked_add(rect.height)? > size.height
    {
        return None;
    }
    let dst_width = usize::try_from(size.width).ok()?;
    let rect_x = usize::try_from(rect.x).ok()?;
    let rect_y = usize::try_from(rect.y).ok()?;
    let rect_width = usize::try_from(rect.width).ok()?;
    let rect_height = usize::try_from(rect.height).ok()?;
    let backing_stride = dst_width.checked_mul(4)?;
    let row_len = rect_width.checked_mul(4)?;
    let mut bytes = Vec::with_capacity(row_len.checked_mul(rect_height)?);

    for row in 0..rect_height {
        let row_start = rect_y
            .checked_add(row)?
            .checked_mul(backing_stride)?
            .checked_add(rect_x.checked_mul(4)?)?;
        let row_end = row_start.checked_add(row_len)?;
        bytes.extend_from_slice(backing.get(row_start..row_end)?);
    }
    Some(bytes)
}

fn copy_update_row_to_bgra(dst_row: &mut [u8], src_row: &[u8], format: RemoteDesktopFrameFormat) {
    framebuffer_transform(format).copy(src_row, dst_row);
}

fn frame_rect_pixels(rect: RemoteDesktopRect) -> u64 {
    u64::from(rect.width) * u64::from(rect.height)
}

fn frame_size_pixels(size: RemoteDesktopSize) -> u64 {
    u64::from(size.width) * u64::from(size.height)
}

fn is_full_frame_rect(size: RemoteDesktopSize, rect: RemoteDesktopRect) -> bool {
    rect.x == 0 && rect.y == 0 && rect.width == size.width && rect.height == size.height
}

#[cfg(test)]
mod tests {
    use oxideterm_remote_desktop::{
        RemoteDesktopCursorShape, RemoteDesktopFrame, RemoteDesktopFrameFormat,
        RemoteDesktopFrameUpdate, RemoteDesktopFrameUpdateBatch, RemoteDesktopRect,
    };

    use super::*;

    const TEST_RENDERER_RESOURCE_GENERATION: u64 = 7;

    fn frame_bgra_bytes(state: &RemoteDesktopViewState) -> Vec<u8> {
        (**state
            .frame_image
            .as_ref()
            .expect("frame should be cached")
            .bytes
            .lock()
            .expect("frame bytes should not be poisoned"))
        .clone()
    }

    fn frame_texture(state: &RemoteDesktopViewState) -> Arc<DynamicTexture> {
        Arc::clone(
            &state
                .frame_image
                .as_ref()
                .expect("frame should be cached")
                .texture,
        )
    }

    fn frame_generation(state: &RemoteDesktopViewState) -> u64 {
        state
            .frame_image
            .as_ref()
            .expect("frame should be cached")
            .generation
    }

    fn pending_texture_update_count(state: &RemoteDesktopViewState) -> usize {
        state
            .frame_image
            .as_ref()
            .expect("frame should be cached")
            .pending_texture_updates
            .lock()
            .expect("pending texture updates should not be poisoned")
            .len()
    }

    fn drain_pending_texture_updates(
        state: &RemoteDesktopViewState,
    ) -> Vec<RemoteDesktopTextureUpload> {
        drain_pending_texture_updates_for_renderer(state, TEST_RENDERER_RESOURCE_GENERATION)
    }

    fn drain_pending_texture_updates_for_renderer(
        state: &RemoteDesktopViewState,
        renderer_resource_generation: u64,
    ) -> Vec<RemoteDesktopTextureUpload> {
        let surface = state.frame_surface().expect("frame should be cached");
        let updates = surface.pending_texture_uploads(renderer_resource_generation);
        for update in updates.iter() {
            surface.acknowledge_texture_upload(update);
        }
        Arc::unwrap_or_clone(updates)
    }

    #[test]
    fn base_frame_replacement_displays_new_pixels_and_advances_generation() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 1,
            height: 1,
        };
        for (generation, pixels) in [(1, vec![0, 0, 0, 255]), (2, vec![1, 2, 3, 255])] {
            state.apply_event(RemoteDesktopHelperEvent::Frame {
                frame: RemoteDesktopFrame::new(
                    size,
                    RemoteDesktopFrameFormat::Bgra8,
                    pixels.clone(),
                ),
            });
            assert!(state.snapshot().has_frame);
            assert_eq!(state.frame_size(), Some(size));
            assert_eq!(frame_bgra_bytes(&state), pixels);
            assert_eq!(state.texture_generation(), generation);
            assert_eq!(state.frame_surface().unwrap().generation, generation);
        }
    }

    #[test]
    fn corrupted_frame_advances_texture_generation_before_recovery() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 1,
            height: 1,
        };

        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![0, 0, 0, 0xff],
            ),
        });
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Rgba8, vec![0]),
        });
        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![2, 2, 2, 0xff],
            ),
        });

        assert_eq!(state.texture_generation(), 3);
        assert_eq!(frame_generation(&state), 3);
        assert_eq!(state.corrupted_frame(), None);
    }

    #[test]
    fn resize_transition_keeps_old_frame_until_new_epoch_base_arrives() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![1, 1, 1, 0xff, 1, 1, 1, 0xff],
            ),
        });

        state.apply_event(RemoteDesktopHelperEvent::FrameStreamReset { graphics_epoch: 1 });
        state.apply_event(RemoteDesktopHelperEvent::Status {
            status: RemoteDesktopSessionStatus::Reconnecting,
            message: None,
        });
        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![9, 9, 9, 0xff],
            ),
        });
        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(1, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![8, 8, 8, 0xff],
            )
            .with_graphics_epoch(1),
        });

        // Neither stale pixels nor a new-epoch delta may cross the base-frame barrier.
        assert_eq!(state.texture_generation(), 1);
        assert_eq!(frame_bgra_bytes(&state), [1, 1, 1, 0xff].repeat(2));

        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![2, 2, 2, 0xff, 2, 2, 2, 0xff],
            )
            .with_graphics_epoch(1),
        });
        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(1, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![3, 3, 3, 0xff],
            )
            .with_graphics_epoch(1),
        });

        assert_eq!(state.texture_generation(), 2);
        assert_eq!(frame_bgra_bytes(&state), vec![2, 2, 2, 0xff, 3, 3, 3, 0xff]);
    }

    #[test]
    fn transport_reconnect_preserves_frame_and_resets_protocol_epoch() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![1, 1, 1, 0xff, 1, 1, 1, 0xff],
            )
            .with_graphics_epoch(7),
        });
        let texture = frame_texture(&state);

        state.begin_transport_reconnect();
        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![9, 9, 9, 0xff],
            ),
        });

        assert_eq!(
            state.snapshot().status,
            RemoteDesktopSessionStatus::Reconnecting
        );
        assert!(Arc::ptr_eq(&texture, &frame_texture(&state)));
        assert_eq!(frame_bgra_bytes(&state), [1, 1, 1, 0xff].repeat(2));

        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![2, 2, 2, 0xff, 2, 2, 2, 0xff],
            ),
        });

        assert_eq!(
            state.snapshot().status,
            RemoteDesktopSessionStatus::Connected
        );
        assert_eq!(frame_bgra_bytes(&state), [2, 2, 2, 0xff].repeat(2));
    }

    #[test]
    fn full_frame_update_recovers_missing_or_mismatched_base() {
        let new_size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        for has_mismatched_base in [false, true] {
            let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
            if has_mismatched_base {
                state.apply_event(RemoteDesktopHelperEvent::Frame {
                    frame: RemoteDesktopFrame::new(
                        RemoteDesktopSize {
                            width: 1,
                            height: 1,
                        },
                        RemoteDesktopFrameFormat::Rgba8,
                        vec![1, 1, 1, 0xff],
                    ),
                });
            }
            state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
                update: RemoteDesktopFrameUpdate::new(
                    new_size,
                    RemoteDesktopRect::new(0, 0, 2, 1),
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![0x30, 0x20, 0x10, 0xff, 0x60, 0x50, 0x40, 0xff],
                ),
            });
            assert_eq!(
                state.frame_size(),
                Some(new_size),
                "mismatched base: {has_mismatched_base}"
            );
            assert_eq!(state.snapshot().size, Some(new_size));
            assert_eq!(
                frame_bgra_bytes(&state),
                [0x10, 0x20, 0x30, 0xff, 0x40, 0x50, 0x60, 0xff]
            );
        }
    }

    #[test]
    fn frame_update_patches_cached_bgra_backing_locally() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 2,
            height: 2,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![
                    0x30, 0x20, 0x10, 0xff, 0x60, 0x50, 0x40, 0xff, 0x90, 0x80, 0x70, 0xff, 0xc0,
                    0xb0, 0xa0, 0xff,
                ],
            ),
        });
        let before = frame_texture(&state);
        drain_pending_texture_updates(&state);

        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(1, 1, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![0xaa, 0xbb, 0xcc, 0xdd],
            ),
        });

        let after = frame_texture(&state);
        assert!(Arc::ptr_eq(&before, &after));
        assert_eq!(
            state.frame_snapshot(),
            Some(RemoteDesktopFrameSnapshot {
                size,
                graphics_epoch: 0,
                generation: 2,
                bgra_bytes: vec![
                    0x10, 0x20, 0x30, 0xff, 0x40, 0x50, 0x60, 0xff, 0x70, 0x80, 0x90, 0xff, 0xcc,
                    0xbb, 0xaa, 0xdd,
                ],
            })
        );
    }

    #[test]
    fn graphics_commands_keep_original_sources_and_refresh_after_renderer_loss() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Vnc);
        let size = RemoteDesktopSize {
            width: 1,
            height: 3,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Bgra8,
                vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255],
            ),
        });
        drain_pending_texture_updates(&state);
        let top = RemoteDesktopRect::new(0, 0, 1, 1);
        let copy = Draw::CopyRect { x: 0, y: 0 };
        let fill = Draw::SolidFill {
            bgra: [8, 0, 0, 255],
        };
        state.apply_frame_events([RemoteDesktopHelperEvent::FrameUpdateBatch {
            batch: RemoteDesktopFrameUpdateBatch::new(vec![
                RemoteDesktopFrameUpdate::new(
                    size,
                    top,
                    RemoteDesktopFrameFormat::Bgra8,
                    vec![7, 0, 0, 255],
                ),
                copy.update(size, RemoteDesktopRect::new(0, 1, 1, 2)),
                fill.update(size, top),
            ]),
        }]);
        let surface = state.frame_surface().unwrap();
        let pending = surface.pending_texture_uploads(TEST_RENDERER_RESOURCE_GENERATION);
        assert_eq!(
            pending.iter().map(|u| u.draw).collect::<Vec<_>>(),
            [None, Some(copy), Some(fill)]
        );
        assert_eq!(pending[0].bytes.as_slice(), [7, 0, 0, 255]);
        assert!(pending[1].bytes.is_empty() && pending[2].bytes.is_empty());
        let expected = [8, 0, 0, 255, 7, 0, 0, 255, 2, 0, 0, 255];
        assert_eq!(state.frame_snapshot().unwrap().bgra_bytes, expected);
        let reset = surface.pending_texture_uploads(TEST_RENDERER_RESOURCE_GENERATION + 1);
        assert_eq!(reset[0].bytes.as_slice(), expected);
        surface.acknowledge_texture_uploads(&reset);
        assert_eq!(pending_texture_update_count(&state), 0);
    }

    #[test]
    fn batched_dirty_updates_queue_dynamic_texture_uploads() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 300,
            height: 300,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![0; RemoteDesktopFrame::expected_len(size).unwrap()],
            ),
        });
        let before = frame_texture(&state);
        drain_pending_texture_updates(&state);

        let stats = state.apply_frame_events([RemoteDesktopHelperEvent::FrameUpdateBatch {
            batch: RemoteDesktopFrameUpdateBatch::new(vec![
                RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(10, 10, 1, 1),
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![0xaa, 0xbb, 0xcc, 0xdd],
                ),
                RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(20, 20, 1, 1),
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![0x11, 0x22, 0x33, 0x44],
                ),
            ]),
        }]);

        let retired = state.take_retired_images();
        let after = frame_texture(&state);
        assert_eq!(stats.events, 1);
        assert_eq!(stats.frame_updates, 2);
        assert_eq!(stats.dirty_updates_applied, 2);
        assert_eq!(stats.dirty_rect_pixels, 2);
        assert_eq!(stats.dirty_frame_pixels, 180_000);
        assert_eq!(stats.dirty_tiles_refreshed, 2);
        assert_eq!(retired.len(), 0);
        assert!(Arc::ptr_eq(&before, &after));
        assert_eq!(pending_texture_update_count(&state), 2);
    }

    #[test]
    fn dirty_updates_merge_into_pending_full_texture_upload() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![0, 0, 0, 0xff, 1, 1, 1, 0xff],
            ),
        });
        let initial = state
            .frame_image
            .as_ref()
            .unwrap()
            .bytes
            .lock()
            .unwrap()
            .as_ptr();

        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(1, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![0xaa, 0xbb, 0xcc, 0xdd],
            ),
        });

        let updates = drain_pending_texture_updates(&state);
        assert_eq!(updates.len(), 1);
        assert_eq!(initial, updates[0].bytes.as_ptr());
        assert_eq!(updates[0].rect, RemoteDesktopRect::new(0, 0, 2, 1));
        assert_eq!(
            updates[0].bytes.as_ref(),
            &[0, 0, 0, 0xff, 0xcc, 0xbb, 0xaa, 0xdd]
        );
    }

    #[test]
    fn texture_upload_retry_reuses_prepared_pixel_snapshot() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Bgra8,
                vec![0; RemoteDesktopFrame::expected_len(size).unwrap()],
            ),
        });
        drain_pending_texture_updates(&state);
        state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(1, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![0x30, 0x20, 0x10, 0xff],
            ),
        });

        let surface = state.frame_surface().expect("frame should be cached");
        let first_attempt = surface.pending_texture_uploads(TEST_RENDERER_RESOURCE_GENERATION);
        let retry = surface.pending_texture_uploads(TEST_RENDERER_RESOURCE_GENERATION);

        assert_eq!(first_attempt.len(), 1);
        assert_eq!(retry.len(), 1);
        assert!(Arc::ptr_eq(&first_attempt[0].bytes, &retry[0].bytes));

        surface.acknowledge_texture_uploads(&retry);
        let pixels = vec![9, 8, 7, 255];
        let payload = pixels.as_ptr();
        let slot = oxideterm_remote_desktop::RemoteDesktopFrameDeliverySlot::new();
        state.apply_delivered_frames(
            [RemoteDesktopHelperEvent::FrameUpdate {
                update: RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(0, 0, 1, 1),
                    RemoteDesktopFrameFormat::Bgra8,
                    pixels,
                ),
            }],
            Some(&slot),
            false,
        );
        let dirty = surface.pending_texture_uploads(TEST_RENDERER_RESOURCE_GENERATION);
        assert_eq!(dirty[0].bytes.as_ptr(), payload);
        assert_eq!(frame_bgra_bytes(&state), [9, 8, 7, 255, 16, 32, 48, 255]);
    }

    #[test]
    fn upload_acknowledgement_does_not_drop_new_dirty_regions() {
        for (format, renderer_generation, expected_uploaded_rect) in [
            (
                RemoteDesktopFrameFormat::Rgba8,
                30,
                RemoteDesktopRect::new(0, 0, 1, 1),
            ),
            (
                RemoteDesktopFrameFormat::Bgra8,
                31,
                RemoteDesktopRect::new(0, 0, 4, 1),
            ),
        ] {
            let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
            let size = RemoteDesktopSize {
                width: 4,
                height: 1,
            };
            state.apply_event(RemoteDesktopHelperEvent::Frame {
                frame: RemoteDesktopFrame::new(
                    size,
                    format,
                    vec![0; RemoteDesktopFrame::expected_len(size).unwrap()],
                ),
            });
            drain_pending_texture_updates_for_renderer(&state, 30);

            state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
                update: RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(0, 0, 1, 1),
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![0x30, 0x20, 0x10, 0xff],
                ),
            });
            let surface = state.frame_surface().expect("frame should be cached");
            let first_upload = surface.pending_texture_uploads(renderer_generation);
            assert_eq!(
                first_upload.len(),
                1,
                "renderer generation {renderer_generation}"
            );
            assert_eq!(first_upload[0].rect, expected_uploaded_rect);

            state.apply_event(RemoteDesktopHelperEvent::FrameUpdate {
                update: RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(2, 0, 1, 1),
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![0x60, 0x50, 0x40, 0xff],
                ),
            });
            surface.acknowledge_texture_upload(&first_upload[0]);

            let remaining = surface.pending_texture_uploads(renderer_generation);
            assert_eq!(remaining.len(), 1);
            assert_eq!(remaining[0].rect, RemoteDesktopRect::new(2, 0, 1, 1));
            assert_eq!(remaining[0].bytes.as_slice(), [0x40, 0x50, 0x60, 0xff]);
        }
    }

    #[test]
    fn renderer_generation_change_uploads_full_frame_once_without_dirty_updates() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Bgra8,
                vec![1, 2, 3, 0xff, 4, 5, 6, 0xff],
            ),
        });
        drain_pending_texture_updates_for_renderer(&state, 10);
        let surface = state.frame_surface().expect("frame should be cached");
        let texture_generation = state.texture_generation();

        let refresh = surface.pending_texture_uploads(11);
        assert_eq!(refresh.len(), 1);
        assert_eq!(refresh[0].rect, RemoteDesktopRect::new(0, 0, 2, 1));
        assert_eq!(refresh[0].bytes.as_slice(), frame_bgra_bytes(&state));
        assert_eq!(refresh[0].renderer_resource_generation, Some(11));

        surface.acknowledge_texture_upload(&refresh[0]);
        assert!(surface.pending_texture_uploads(11).is_empty());
        assert_eq!(state.texture_generation(), texture_generation);
    }

    #[test]
    fn renderer_generation_refresh_retries_until_upload_is_acknowledged() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 1,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Bgra8,
                vec![1, 2, 3, 0xff],
            ),
        });
        drain_pending_texture_updates_for_renderer(&state, 20);
        let surface = state.frame_surface().expect("frame should be cached");

        let first_attempt = surface.pending_texture_uploads(21);
        let retry = surface.pending_texture_uploads(21);
        assert_eq!(first_attempt.len(), 1);
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0].renderer_resource_generation, Some(21));

        surface.acknowledge_texture_upload(&retry[0]);
        assert!(surface.pending_texture_uploads(21).is_empty());
    }

    #[test]
    fn touching_dirty_regions_merge_before_texture_upload() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 4,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![0; RemoteDesktopFrame::expected_len(size).unwrap()],
            ),
        });
        drain_pending_texture_updates(&state);

        let stats = state.apply_frame_events([
            RemoteDesktopHelperEvent::FrameUpdate {
                update: RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(0, 0, 1, 1),
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![0x30, 0x20, 0x10, 0xff],
                ),
            },
            RemoteDesktopHelperEvent::FrameUpdate {
                update: RemoteDesktopFrameUpdate::new(
                    size,
                    RemoteDesktopRect::new(1, 0, 1, 1),
                    RemoteDesktopFrameFormat::Rgba8,
                    vec![0x60, 0x50, 0x40, 0xff],
                ),
            },
        ]);

        let updates = drain_pending_texture_updates(&state);
        assert_eq!(stats.full_update_recoveries, 0);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].rect, RemoteDesktopRect::new(0, 0, 2, 1));
        assert_eq!(
            updates[0].bytes.as_slice(),
            [0x10, 0x20, 0x30, 0xff, 0x40, 0x50, 0x60, 0xff]
        );
    }

    #[test]
    fn dirty_update_backlog_bounds_texture_upload_calls_without_full_promotion() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 128,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![0; RemoteDesktopFrame::expected_len(size).unwrap()],
            ),
        });
        drain_pending_texture_updates(&state);

        let update_count = 32_usize;
        let events = (0..update_count).map(|index| RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new((index * 2) as u32, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![index as u8, index as u8, index as u8, 0xff],
            ),
        });
        let stats = state.apply_frame_events(events);

        let updates = drain_pending_texture_updates(&state);
        assert_eq!(stats.dirty_updates_applied, update_count);
        assert_eq!(stats.full_update_recoveries, 0);
        assert_eq!(stats.pending_texture_updates, update_count);
        assert_eq!(stats.pending_texture_upload_bytes, update_count * 4);
        assert_eq!(updates.len(), REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS);
        assert_eq!(updates[0].rect, RemoteDesktopRect::new(0, 0, 3, 1));
        assert_eq!(
            updates.last().unwrap().rect,
            RemoteDesktopRect::new(60, 0, 3, 1)
        );
        assert_eq!(
            updates.last().unwrap().bytes.as_slice(),
            [30, 30, 30, 0xff, 0, 0, 0, 0x00, 31, 31, 31, 0xff]
        );
    }

    #[test]
    fn high_fragmentation_dirty_regions_are_bounded_without_full_texture_promotion() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 256,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![0; RemoteDesktopFrame::expected_len(size).unwrap()],
            ),
        });
        drain_pending_texture_updates(&state);

        let update_count = REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS + 20;
        let events = (0..update_count).map(|index| RemoteDesktopHelperEvent::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new((index * 2) as u32, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![index as u8, index as u8, index as u8, 0xff],
            ),
        });
        let stats = state.apply_frame_events(events);

        let updates = drain_pending_texture_updates(&state);
        assert_eq!(stats.dirty_updates_applied, update_count);
        assert_eq!(stats.full_update_recoveries, 0);
        assert!(stats.pending_texture_updates <= REMOTE_DESKTOP_TEXTURE_REGION_SIMPLIFY_TRIGGER);
        assert!(updates.len() <= REMOTE_DESKTOP_MAX_TEXTURE_UPLOAD_RECTS);
        assert!(
            !updates
                .iter()
                .any(|update| is_full_frame_rect(size, update.rect))
        );
    }

    #[test]
    fn texture_regions_promote_to_one_full_upload_when_total_work_reaches_a_frame() {
        let size = RemoteDesktopSize {
            width: 8,
            height: 8,
        };
        let mut updates = Vec::new();
        for (sequence_id, x) in [0, 2, 4, 6].into_iter().enumerate() {
            updates.push(RemoteDesktopTextureUpdate {
                draw: None,
                sequence_ids: vec![sequence_id as u64],
                rect: RemoteDesktopRect::new(x, 0, 1, size.height),
            });
        }
        for (offset, y) in [0, 2, 4, 6].into_iter().enumerate() {
            updates.push(RemoteDesktopTextureUpdate {
                draw: None,
                sequence_ids: vec![(offset + 4) as u64],
                rect: RemoteDesktopRect::new(0, y, size.width, 1),
            });
        }

        simplify_pending_texture_regions(&mut updates, size);

        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].rect, RemoteDesktopRect::new(0, 0, 8, 8));
        assert_eq!(updates[0].sequence_ids, (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn cursor_event_does_not_replace_cached_dynamic_texture() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let size = RemoteDesktopSize {
            width: 1,
            height: 1,
        };
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                size,
                RemoteDesktopFrameFormat::Rgba8,
                vec![0x30, 0x20, 0x10, 0xff],
            ),
        });
        let texture = frame_texture(&state);

        state.apply_event(RemoteDesktopHelperEvent::Cursor {
            x: 10,
            y: 20,
            width: 1,
            height: 1,
        });

        let cached_texture = frame_texture(&state);
        assert!(Arc::ptr_eq(&texture, &cached_texture));
    }

    #[test]
    fn input_pixel_formats_produce_opaque_bgra_textures() {
        for (format, pixels) in [
            (
                RemoteDesktopFrameFormat::Bgra8,
                vec![0x10, 0x20, 0x30, 0x00],
            ),
            (
                RemoteDesktopFrameFormat::Rgba8,
                vec![0x30, 0x20, 0x10, 0xff],
            ),
        ] {
            let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
            state.apply_event(RemoteDesktopHelperEvent::Frame {
                frame: RemoteDesktopFrame::new(
                    RemoteDesktopSize {
                        width: 1,
                        height: 1,
                    },
                    format,
                    pixels,
                ),
            });
            assert_eq!(frame_bgra_bytes(&state), [0x10, 0x20, 0x30, 0xff]);
        }
    }

    #[test]
    fn failure_event_retires_existing_dynamic_texture() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        state.apply_event(RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                RemoteDesktopSize {
                    width: 1,
                    height: 1,
                },
                RemoteDesktopFrameFormat::Rgba8,
                vec![0, 0, 0, 255],
            ),
        });
        let frame_texture = frame_texture(&state);

        state.apply_event(RemoteDesktopHelperEvent::ConnectionFailure {
            message: "transport failed".to_string(),
            category: Some(RemoteDesktopErrorCategory::Authentication),
        });

        let retired = state.take_retired_textures();
        assert_eq!(retired.len(), 1);
        assert!(Arc::ptr_eq(&retired[0], &frame_texture));
        let snapshot = state.snapshot();
        assert!(!snapshot.has_frame);
        assert_eq!(snapshot.status, RemoteDesktopSessionStatus::Failed);
        assert_eq!(snapshot.message.as_deref(), Some("transport failed"));
        assert_eq!(
            snapshot.error_category,
            Some(RemoteDesktopErrorCategory::Authentication)
        );
    }

    #[test]
    fn terminated_event_preserves_disconnect_and_failure_reasons() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);

        state.apply_event(RemoteDesktopHelperEvent::Disconnected {
            reason: Some("RDP session closed.".to_string()),
        });
        state.apply_event(RemoteDesktopHelperEvent::Terminated { exit_code: Some(0) });

        let snapshot = state.snapshot();
        assert_eq!(snapshot.status, RemoteDesktopSessionStatus::Disconnected);
        assert_eq!(snapshot.message.as_deref(), Some("RDP session closed."));

        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);

        state.apply_event(RemoteDesktopHelperEvent::ConnectionFailure {
            message: "RDP transport failed".to_string(),
            category: Some(RemoteDesktopErrorCategory::Unknown),
        });
        state.apply_event(RemoteDesktopHelperEvent::Terminated { exit_code: Some(0) });

        let snapshot = state.snapshot();
        assert_eq!(snapshot.status, RemoteDesktopSessionStatus::Failed);
        assert_eq!(snapshot.message.as_deref(), Some("RDP transport failed"));

        let mut vnc_state = RemoteDesktopViewState::new("VNC", RemoteDesktopProtocol::Vnc);
        vnc_state.apply_event(RemoteDesktopHelperEvent::ConnectionFailure {
            message: "VNC policy rejected vnc-auth".to_string(),
            category: Some(RemoteDesktopErrorCategory::LegacySecurity),
        });
        vnc_state.apply_event(RemoteDesktopHelperEvent::Disconnected {
            reason: Some("VNC session closed.".to_string()),
        });

        let snapshot = vnc_state.snapshot();
        assert_eq!(snapshot.status, RemoteDesktopSessionStatus::Failed);
        assert_eq!(
            snapshot.message.as_deref(),
            Some("VNC policy rejected vnc-auth")
        );
        assert_eq!(
            snapshot.error_category,
            Some(RemoteDesktopErrorCategory::LegacySecurity)
        );
    }

    #[test]
    fn cursor_events_update_remote_cursor_state() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let shape = RemoteDesktopCursorShape::new(
            RemoteDesktopSize {
                width: 1,
                height: 1,
            },
            0,
            0,
            RemoteDesktopFrameFormat::Rgba8,
            vec![1, 2, 3, 4],
        );

        state.apply_event(RemoteDesktopHelperEvent::CursorShape {
            shape: shape.clone(),
        });
        state.apply_event(RemoteDesktopHelperEvent::Cursor {
            x: 12,
            y: 34,
            width: 1,
            height: 1,
        });

        assert_eq!(state.cursor().x, 12);
        assert_eq!(state.cursor().y, 34);
        assert!(state.cursor().visible);
        assert_eq!(state.cursor().shape.as_ref(), Some(&shape));

        state.apply_event(RemoteDesktopHelperEvent::CursorHidden);
        assert!(!state.cursor().visible);

        state.apply_event(RemoteDesktopHelperEvent::CursorDefault);
        assert!(state.cursor().visible);
        assert!(state.cursor().shape.is_none());
    }

    #[test]
    fn cursor_shape_caches_image_and_retires_replaced_images() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        let first_shape = RemoteDesktopCursorShape::new(
            RemoteDesktopSize {
                width: 1,
                height: 1,
            },
            0,
            0,
            RemoteDesktopFrameFormat::Rgba8,
            vec![0x30, 0x20, 0x10, 0x40],
        );
        let second_shape = RemoteDesktopCursorShape::new(
            RemoteDesktopSize {
                width: 1,
                height: 1,
            },
            0,
            0,
            RemoteDesktopFrameFormat::Rgba8,
            vec![0x60, 0x50, 0x40, 0x70],
        );

        state.apply_event(RemoteDesktopHelperEvent::CursorShape { shape: first_shape });
        let first_image = state
            .cursor_image()
            .expect("cursor shape should create a cached image");
        assert_eq!(
            first_image.as_bytes(0),
            Some([0x10, 0x20, 0x30, 0x40].as_slice())
        );

        state.apply_event(RemoteDesktopHelperEvent::CursorShape {
            shape: second_shape,
        });
        let retired = state.take_retired_images();
        assert_eq!(retired.len(), 1);
        assert!(Arc::ptr_eq(&retired[0], &first_image));

        let second_image = state
            .cursor_image()
            .expect("replacement cursor should stay cached");
        state.apply_event(RemoteDesktopHelperEvent::CursorDefault);
        let retired = state.take_retired_images();
        assert_eq!(retired.len(), 1);
        assert!(Arc::ptr_eq(&retired[0], &second_image));
        assert!(state.cursor_image().is_none());
    }

    #[test]
    fn same_resolution_full_frames_reuse_dynamic_texture_and_share_upload_buffer() {
        let mut state = RemoteDesktopViewState::new("Server", RemoteDesktopProtocol::Rdp);
        // 5 pixels exercises both the 16-byte (4-pixel) SWAR loop and the 4-byte tail.
        let size = RemoteDesktopSize {
            width: 5,
            height: 1,
        };
        let first_rgba = vec![
            0x01, 0x02, 0x03, 0xff, 0x11, 0x12, 0x13, 0xff, 0x21, 0x22, 0x23, 0xff, 0x31, 0x32,
            0x33, 0xff, 0x41, 0x42, 0x43, 0xff,
        ];
        let first_stats = state.apply_frame_events([RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Rgba8, first_rgba),
        }]);
        assert_eq!(first_stats.frame_tiles_created, 1);
        assert_eq!(first_stats.frame_tiles_reused, 0);
        assert_eq!(
            frame_bgra_bytes(&state),
            vec![
                0x03, 0x02, 0x01, 0xff, 0x13, 0x12, 0x11, 0xff, 0x23, 0x22, 0x21, 0xff, 0x33, 0x32,
                0x31, 0xff, 0x43, 0x42, 0x41, 0xff,
            ]
        );
        let initial_texture = frame_texture(&state);
        assert!(state.take_retired_textures().is_empty());
        // Acknowledge frame 1 so its backing Arc has strong count 1 and can be recycled.
        let first_surface = state.frame_surface().expect("first surface should exist");
        let first_uploads =
            first_surface.pending_texture_uploads(TEST_RENDERER_RESOURCE_GENERATION);
        let first_ptr = first_uploads[0].bytes.as_ptr();
        first_surface.acknowledge_texture_uploads(&first_uploads);
        drop(first_uploads);

        // Second full frame at the same size reuses the GPU texture and shares the buffer.
        let second_bgra = vec![
            0x10, 0x20, 0x30, 0x00, 0x14, 0x24, 0x34, 0xff, 0x18, 0x28, 0x38, 0x00, 0x1c, 0x2c,
            0x3c, 0xff, 0x50, 0x60, 0x70, 0x00,
        ];
        let second_stats = state.apply_frame_events([RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Bgra8, second_bgra),
        }]);
        assert_eq!(second_stats.full_frames, 1);
        assert_eq!(second_stats.frame_tiles_created, 0);
        assert_eq!(second_stats.frame_tiles_reused, 1);
        assert!(Arc::ptr_eq(&initial_texture, &frame_texture(&state)));
        assert!(state.take_retired_textures().is_empty());
        let recycled = state.take_recycled_frame_buffers();
        assert_eq!(recycled.len(), 1);
        assert_eq!(recycled[0].as_ptr(), first_ptr);
        assert_eq!(state.texture_generation(), 2);

        let surface = state.frame_surface().expect("surface should exist");
        let uploads = surface.pending_texture_uploads(TEST_RENDERER_RESOURCE_GENERATION);
        assert_eq!(uploads.len(), 1);
        let backing_arc = Arc::clone(&state.frame_image.as_ref().unwrap().bytes.lock().unwrap());
        assert!(Arc::ptr_eq(&backing_arc, &uploads[0].bytes));
        assert_eq!(
            uploads[0].bytes.as_slice(),
            &[
                0x10, 0x20, 0x30, 0xff, 0x14, 0x24, 0x34, 0xff, 0x18, 0x28, 0x38, 0xff, 0x1c, 0x2c,
                0x3c, 0xff, 0x50, 0x60, 0x70, 0xff,
            ]
        );

        // Changing resolution retires the old texture and creates a matching replacement.
        let resized = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        let resized_stats = state.apply_frame_events([RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                resized,
                RemoteDesktopFrameFormat::Bgra8,
                vec![0xaa, 0xbb, 0xcc, 0xff, 0xdd, 0xee, 0xff, 0xff],
            ),
        }]);
        assert_eq!(resized_stats.frame_tiles_created, 1);
        assert_eq!(resized_stats.frame_tiles_reused, 0);
        assert!(!Arc::ptr_eq(&initial_texture, &frame_texture(&state)));
        let retired = state.take_retired_textures();
        assert_eq!(retired.len(), 1);
        assert!(Arc::ptr_eq(&retired[0], &initial_texture));
    }
}
