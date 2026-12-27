// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{Event, invalid};
use crate::{
    RemoteDesktopFrame as Frame, RemoteDesktopFrameFormat as Format,
    RemoteDesktopFrameUpdate as Update, RemoteDesktopRect as Rect, RemoteDesktopSize as Size,
    graphics::{MAX_SLOTS, PoolLayout},
};
use oxideterm_remote_surface::ChildMapping;
use std::{
    io,
    sync::{Arc, Mutex, Weak},
};

pub(super) type Storage = Arc<Mutex<Slots>>;

pub(super) struct Slots {
    pub layout: PoolLayout,
    pub mapping: ChildMapping,
    pub surfaces: Vec<Option<oxideterm_remote_surface::surface::Surface>>,
    pending: [Weak<()>; MAX_SLOTS as usize],
}

impl Slots {
    pub fn available(&self) -> Option<u8> {
        (0..self.layout.offer().slots).find(|&slot| {
            self.pending[usize::from(slot)].strong_count() == 0
                && self.mapping.released(slot).unwrap_or(false)
        })
    }
}

/// Producers may pack directly from their live framebuffer before enqueueing.
/// Only the ordered writer assigns sequence numbers: a superseded or dropped
/// queue entry releases its reservation without punching a hole in the stream.
#[derive(Clone, Default)]
pub struct FrameStager {
    storage: Arc<Mutex<Weak<Mutex<Slots>>>>,
    pub(super) commands: bool,
    pub(super) gpu_canvas: bool,
}

pub struct StagedFrame {
    pub(super) storage: Storage,
    pub(super) slot: u8,
    pub(super) regions: Vec<Rect>,
    pub(super) trace_id: Option<u64>,
    bytes: usize,
    base: bool,
    pub(super) native: bool,
    pub(super) gpu: bool,
    pub(super) request_surfaces: bool,
    _reservation: Arc<()>,
}

impl std::fmt::Debug for StagedFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StagedFrame")
            .field("bytes", &self.bytes)
            .field("base", &self.base)
            .finish()
    }
}

impl FrameStager {
    pub fn supports_gpu_canvas(&self) -> bool {
        self.gpu_canvas
    }

    /// Reserve before queuing GPU work. The callback must finish writing the
    /// entire opaque desktop before returning true. Never hold the transport
    /// mutex during driver calls, or publish a sequence on a failed write.
    pub fn try_stage_gpu(
        &self,
        size: Size,
        epoch: u64,
        trace_id: Option<u64>,
        render: impl FnOnce(&mut super::super::DesktopSurface) -> bool,
    ) -> Option<StagedFrame> {
        if !self.gpu_canvas {
            return None;
        }
        let mut target = None;
        let regions = [Rect::new(0, 0, size.width, size.height)];
        let mut frame = self.pack(
            size,
            Format::Bgra8,
            epoch,
            trace_id,
            &regions,
            |slots, slot, _, _| {
                if slots.mapping.surfaces_disabled() {
                    return None;
                }
                target = Some(slots.surfaces.get_mut(usize::from(slot))?.take()?);
                Some(true)
            },
        )?;
        let mut target = target?;
        let complete = render(&mut target);
        let mut slots = frame.storage.lock().ok()?;
        slots.surfaces[usize::from(frame.slot)] = Some(target);
        if !complete || slots.mapping.surfaces_disabled() {
            return None;
        }
        drop(slots);
        frame.gpu = true;
        Some(frame)
    }

    pub fn supports_commands(&self) -> bool {
        self.commands
    }

    pub(super) fn install(&self, layout: PoolLayout, mapping: ChildMapping) -> Storage {
        let storage = Arc::new(Mutex::new(Slots {
            layout,
            mapping,
            surfaces: Vec::new(),
            pending: Default::default(),
        }));
        *self.storage.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(&storage);
        storage
    }

    pub(super) fn clear(&self) {
        *self.storage.lock().unwrap_or_else(|e| e.into_inner()) = Weak::new();
    }

    /// Only independent, complete BGRA desktops may replace the CPU backing.
    /// A decoder's subrectangle and a multi-monitor composite stay on L1.
    pub fn try_stage_desktop(
        &self,
        size: Size,
        format: Format,
        epoch: u64,
        trace_id: Option<u64>,
        pixels: &[u8],
    ) -> Option<StagedFrame> {
        let regions = [Rect::new(0, 0, size.width, size.height)];
        if format != Format::Bgra8 || pixels.len() < 1024 * 1024 {
            return self.try_stage(size, format, epoch, trace_id, &regions, pixels);
        }
        if pixels.len() != Frame::expected_len(size)? {
            return None;
        }
        self.pack(
            size,
            format,
            epoch,
            trace_id,
            &regions,
            |slots, slot, range, _| {
                if !slots.mapping.surfaces_disabled()
                    && let Some(surface) = slots.surfaces.get_mut(usize::from(slot))
                    && let Some(surface) = surface.as_mut()
                    && slots
                        .mapping
                        .write_surface(surface, range.start, pixels)
                        .is_ok()
                {
                    return Some(true);
                }
                slots.mapping.write(range.start, pixels).ok()?;
                Some(false)
            },
        )
        .map(|mut frame| {
            frame.request_surfaces = !frame.native;
            frame
        })
    }

    /// On contention or backpressure the caller keeps its normal owned event.
    /// All rectangles address the same tightly packed source framebuffer.
    pub fn try_stage(
        &self,
        size: Size,
        format: Format,
        epoch: u64,
        trace_id: Option<u64>,
        regions: &[Rect],
        pixels: &[u8],
    ) -> Option<StagedFrame> {
        if pixels.len() != Frame::expected_len(size)? {
            return None;
        }
        self.pack(
            size,
            format,
            epoch,
            trace_id,
            regions,
            |slots, _, range, base| {
                let mapping = &mut slots.mapping;
                if base {
                    mapping.write(range.start, pixels).ok()?;
                } else {
                    let stride = size.width as usize * format.bytes_per_pixel();
                    let mut offset = range.start;
                    for rect in regions {
                        let row_bytes = rect.width as usize * format.bytes_per_pixel();
                        for y in rect.y..rect.y + rect.height {
                            let start =
                                y as usize * stride + rect.x as usize * format.bytes_per_pixel();
                            mapping
                                .write(offset, &pixels[start..start + row_bytes])
                                .ok()?;
                            offset += row_bytes;
                        }
                    }
                }
                Some(false)
            },
        )
    }

    /// Build a BGRA desktop directly in a free slot, including gaps between
    /// displays. No old pixels may survive in uncovered areas.
    pub fn try_composite<'a>(
        &self,
        size: Size,
        epoch: u64,
        displays: impl Iterator<Item = (Rect, &'a [u8])>,
    ) -> Option<StagedFrame> {
        let full = Rect::new(0, 0, size.width, size.height);
        self.pack(
            size,
            Format::Bgra8,
            epoch,
            None,
            &[full],
            |slots, _, range, _| {
                let mapping = &mut slots.mapping;
                mapping.clear(range.start, range.len()).ok()?;
                for (rect, pixels) in displays {
                    if !rect.fits_in(size) || pixels.len() != rect.expected_len(Format::Bgra8)? {
                        return None;
                    }
                    for (y, row) in pixels.chunks_exact(rect.width as usize * 4).enumerate() {
                        let start =
                            ((rect.y as usize + y) * size.width as usize + rect.x as usize) * 4;
                        mapping.write(range.start + start, row).ok()?;
                    }
                }
                Some(false)
            },
        )
    }

    fn pack(
        &self,
        size: Size,
        format: Format,
        epoch: u64,
        trace_id: Option<u64>,
        regions: &[Rect],
        write: impl FnOnce(&mut Slots, u8, std::ops::Range<usize>, bool) -> Option<bool>,
    ) -> Option<StagedFrame> {
        let storage = self.storage.try_lock().ok()?.upgrade()?;
        let mut slots = storage.try_lock().ok()?;
        let offer = slots.layout.offer();
        if (offer.size, offer.format, offer.graphics_epoch) != (size, format, epoch) {
            return None;
        }
        let slot = slots.available()?;
        let range = slots.layout.payload_range(slot, regions).ok()?;
        let base = regions == [Rect::new(0, 0, size.width, size.height)];
        let native = write(&mut slots, slot, range.clone(), base)?;
        let reservation = Arc::new(());
        slots.pending[usize::from(slot)] = Arc::downgrade(&reservation);
        drop(slots);
        Some(StagedFrame {
            storage,
            slot,
            regions: regions.to_vec(),
            trace_id,
            bytes: range.len(),
            base,
            native,
            gpu: false,
            request_surfaces: false,
            _reservation: reservation,
        })
    }
}

impl StagedFrame {
    pub fn byte_len(&self) -> usize {
        self.bytes
    }
    pub fn is_base(&self) -> bool {
        self.base
    }

    /// Resize or reconnect can retire the mapping while an older producer
    /// still holds a reservation. Never send its slot against the new pool.
    pub(super) fn recover(&self) -> io::Result<Event> {
        let slots = self.storage.lock().map_err(|_| invalid())?;
        let offer = slots.layout.offer();
        let mut offset = slots
            .layout
            .slot_range(self.slot)
            .map_err(|_| invalid())?
            .start;
        let mut updates = Vec::with_capacity(self.regions.len());
        for &rect in &self.regions {
            let mut bytes = vec![0; rect.expected_len(offer.format).ok_or_else(invalid)?];
            if self.gpu || (cfg!(unix) && self.native) {
                slots.surfaces[usize::from(self.slot)]
                    .as_ref()
                    .ok_or_else(super::invalid)?
                    .read(&mut bytes)?;
            } else {
                slots.mapping.recover(offset, &mut bytes)?;
            }
            offset += bytes.len();
            let mut update = Update::new(offer.size, rect, offer.format, bytes)
                .with_graphics_epoch(offer.graphics_epoch);
            update.trace_id = self.trace_id;
            updates.push(update);
        }
        Ok(super::frame_event(updates))
    }
}
