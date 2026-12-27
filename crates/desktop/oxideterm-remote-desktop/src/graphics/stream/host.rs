// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{Error, Event, Message, PREFIX, invalid, pool_layout};
use crate::{
    RemoteDesktopFrameDeliverySlot as Slot, RemoteDesktopFrameUpdate, RemoteDesktopHelperRequest,
    graphics::{
        FrameChannel, FrameDecision, FrameReceiver, PoolLayout, PoolOffer, SHARED_FRAME_VERSION,
    },
};
use oxideterm_remote_surface::{HostChannel, HostMapping, surface::Surface};
use std::{
    io::{self, BufRead},
    process::{Child, Command},
    sync::atomic::{AtomicUsize, Ordering},
    sync::{Arc, Mutex},
};

const TOTAL_BUDGET: usize = 512 * 1024 * 1024;
static RESERVED: AtomicUsize = AtomicUsize::new(0);

struct Reservation(usize);

impl Reservation {
    fn new(bytes: usize) -> Option<Self> {
        // Marketplace helpers also build this crate on Rust 1.97.
        #[allow(deprecated)]
        RESERVED
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|sum| *sum <= TOTAL_BUDGET)
            })
            .ok()?;
        Some(Self(bytes))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        RESERVED.fetch_sub(self.0, Ordering::Relaxed);
    }
}

struct Pool {
    layout: PoolLayout,
    shared: Arc<Shared>,
    surfaces: Vec<Arc<Resource>>,
    active: bool,
    attempted: bool,
}

struct Shared {
    receiver: Mutex<Option<FrameReceiver>>,
    mapping: HostMapping,
    _reservation: Reservation,
}

struct Resource {
    surface: Surface,
    _reservation: Reservation,
}

struct Lease {
    gpu: bool,
    size: crate::RemoteDesktopSize,
    shared: Arc<Shared>,
    resource: Arc<Resource>,
    read: Option<crate::graphics::ReadLease>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        // Finish against the original pool, even after a resize or disconnect.
        let mut guard = self
            .shared
            .receiver
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(receiver) = guard.as_mut()
            && let Some(read) = self.read.take()
            && let Ok(ticket) = receiver.complete(read)
            && self
                .shared
                .mapping
                .release(ticket.slot, ticket.sequence)
                .is_err()
        {
            self.shared.mapping.disable_surfaces();
        }
    }
}

/// The last consumer includes any retained scene or in-flight GPU submission.
#[derive(Clone)]
pub struct NativeFrame(Arc<Lease>);

impl std::fmt::Debug for NativeFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NativeFrame")
    }
}

impl PartialEq for NativeFrame {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for NativeFrame {}

impl NativeFrame {
    pub fn gpu_produced(&self) -> bool {
        self.0.gpu
    }

    pub fn size(&self) -> crate::RemoteDesktopSize {
        self.0.size
    }

    pub fn surface(&self) -> &Surface {
        &self.0.resource.surface
    }

    pub fn disable_pool(&self) {
        self.0.shared.mapping.disable_surfaces();
    }

    pub fn disabled(&self) -> bool {
        self.0.shared.mapping.surfaces_disabled()
    }

    /// Read only on capture or a transition back to ordered CPU composition.
    pub fn pixels(&self) -> io::Result<Vec<u8>> {
        let range = self.0.read.as_ref().ok_or_else(invalid)?.payload_range();
        let mut pixels = vec![0; range.len()];
        #[cfg(windows)]
        if self.gpu_produced() {
            self.surface().read(&mut pixels)?;
        } else {
            self.0
                .shared
                .mapping
                .read_opaque_bgra(range.start, &mut pixels, false)?;
        }
        #[cfg(unix)]
        self.surface().read(&mut pixels)?;
        Ok(pixels)
    }
}

#[derive(Default)]
pub(crate) struct HostFrames {
    channel: Option<HostChannel>,
    bootstrap: Option<FrameChannel>,
    pool: Option<Pool>,
    last_pool: u64,
    commands: bool,
    native_surfaces: bool,
    command_sequence: u64,
}

impl HostFrames {
    pub(crate) fn spawn(
        command: &mut Command,
        enabled: bool,
        commands: bool,
        native_surfaces: bool,
    ) -> io::Result<(Child, Self)> {
        if !enabled {
            return Ok((command.spawn()?, Self::default()));
        }
        let (child, channel) = HostChannel::spawn(command)?;
        let mut state = Self::default();
        if let Some((channel, endpoint)) = channel {
            state.channel = Some(channel);
            state.commands = commands;
            state.native_surfaces = native_surfaces;
            state.bootstrap = Some(FrameChannel {
                commands,
                native_surfaces,
                gpu_canvas: native_surfaces,
                endpoint,
                version: SHARED_FRAME_VERSION,
            });
        }
        Ok((child, state))
    }

    pub(crate) fn attach(&mut self, start: &mut RemoteDesktopHelperRequest) {
        if let RemoteDesktopHelperRequest::StartConnect { frame_channel, .. } = start {
            *frame_channel = self.bootstrap.take();
        }
    }

    fn open(&mut self, offer: PoolOffer) -> io::Result<()> {
        let channel = self.channel.as_mut().ok_or_else(invalid)?;
        if self.pool.is_some() || offer.pool_id.get() <= self.last_pool {
            return Err(invalid());
        }
        self.last_pool = offer.pool_id.get();
        let Some((layout, reservation)) = pool_layout(offer)
            .and_then(|layout| Some((layout, Reservation::new(layout.mapping_bytes())?)))
        else {
            return channel.decline();
        };
        match channel.grant(layout.mapping_bytes()) {
            Ok(mapping) => {
                self.pool = Some(Pool {
                    layout,
                    shared: Arc::new(Shared {
                        mapping,
                        receiver: Mutex::new(None),
                        _reservation: reservation,
                    }),
                    surfaces: Vec::new(),
                    active: false,
                    attempted: false,
                })
            }
            Err(error) => {
                tracing::debug!(kind = ?error.kind(), "Shared desktop allocation unavailable");
                // Closing the endpoint also wakes a helper awaiting a grant.
                let _ = channel.decline();
            }
        }
        Ok(())
    }

    pub(crate) fn read(
        &mut self,
        reader: &mut impl BufRead,
        slot: &Slot,
        mut request_recovery: impl FnMut(),
    ) -> Result<Option<Event>, Error> {
        let mut pending: Option<super::Commands> = None;
        loop {
            if reader.fill_buf()?.first() != Some(&PREFIX) {
                let event = crate::worker::read_inline_event(reader, slot)?;
                return match pending {
                    Some(commands) => Ok(Some(commands.finish(event)?)),
                    None => Ok(event),
                };
            }
            if self.channel.is_none() {
                return Err(invalid().into());
            }
            match Message::read(reader)? {
                Message::Commands(commands) => {
                    if !self.commands
                        || pending.is_some()
                        || self.command_sequence.checked_add(1) != Some(commands.sequence)
                    {
                        return Err(invalid().into());
                    }
                    commands.validate()?;
                    self.command_sequence = commands.sequence;
                    if commands.uploads == 0 {
                        return Ok(Some(commands.finish(None)?));
                    }
                    pending = Some(commands);
                }
                Message::Open(offer) => self.open(offer)?,
                Message::Accepted(ack) => {
                    let pool = self.pool.as_mut().ok_or_else(invalid)?;
                    let mut receiver = pool.shared.receiver.lock().map_err(|_| invalid())?;
                    if receiver.is_some() {
                        return Err(invalid().into());
                    }
                    *receiver =
                        Some(FrameReceiver::activate(pool.layout, Some(ack)).ok_or_else(invalid)?);
                }
                Message::OpenSurface {
                    pool: id,
                    slot,
                    endpoint,
                } => {
                    let pool = self.pool.as_mut().ok_or_else(invalid)?;
                    let offer = pool.layout.offer();
                    if !self.native_surfaces
                        || pending.is_some()
                        || pool.attempted
                        || pool.shared.mapping.surfaces_disabled()
                        || id != offer.pool_id
                        || offer.slots != 2
                        || slot >= offer.slots
                        || pool.surfaces.len() != usize::from(slot)
                        || offer.format != crate::RemoteDesktopFrameFormat::Bgra8
                        || pool
                            .shared
                            .receiver
                            .lock()
                            .map_err(|_| invalid())?
                            .is_none()
                    {
                        return Err(invalid().into());
                    }
                    let channel = self.channel.as_mut().ok_or_else(invalid)?;
                    let size = offer.size;
                    let bytes = pool.layout.slot_range(slot).map_err(|_| invalid())?.len();
                    let resource = Reservation::new(bytes).and_then(|reservation| {
                        let surface = channel
                            .grant_surface(size.width, size.height, endpoint)
                            .ok()?;
                        Some(Arc::new(Resource {
                            surface,
                            _reservation: reservation,
                        }))
                    });
                    if let Some(resource) = resource {
                        pool.surfaces.push(resource);
                    } else {
                        pool.shared.mapping.disable_surfaces();
                        let _ = channel.decline_surface(endpoint);
                    }
                }
                Message::SurfacesAccepted { pool: id, active } => {
                    let pool = self.pool.as_mut().ok_or_else(invalid)?;
                    if !self.native_surfaces
                        || pending.is_some()
                        || pool.attempted
                        || id != pool.layout.offer().pool_id
                        || pool
                            .shared
                            .receiver
                            .lock()
                            .map_err(|_| invalid())?
                            .is_none()
                        || (active && pool.surfaces.len() != 2)
                    {
                        return Err(invalid().into());
                    }
                    pool.attempted = true;
                    pool.active = active;
                    if !active {
                        pool.surfaces.clear();
                    }
                }
                Message::SurfaceReady { ticket, trace, gpu } => {
                    let pool = self.pool.as_ref().ok_or_else(invalid)?;
                    let offer = pool.layout.offer();
                    if !pool.active || pending.is_some() || ticket.pool_id != offer.pool_id {
                        return Err(invalid().into());
                    }
                    let resource = pool
                        .surfaces
                        .get(usize::from(ticket.slot))
                        .ok_or_else(invalid)?;
                    let size = offer.size;
                    let region = crate::RemoteDesktopRect::new(0, 0, size.width, size.height);
                    let mut guard = pool.shared.receiver.lock().map_err(|_| invalid())?;
                    let receiver = guard.as_mut().ok_or_else(invalid)?;
                    let ready = crate::graphics::FrameReady {
                        ticket,
                        regions: vec![region],
                    };
                    let read = match receiver.receive(ready).map_err(|_| invalid())? {
                        FrameDecision::Stale => continue,
                        FrameDecision::Read(read) => read,
                        FrameDecision::Discard { .. } => return Err(invalid().into()),
                    };
                    if !pool.shared.mapping.ready(ticket.slot, ticket.sequence)? {
                        return Err(invalid().into());
                    }
                    drop(guard);
                    let mut frame = crate::RemoteDesktopFrame::new(size, offer.format, Vec::new())
                        .with_graphics_epoch(offer.graphics_epoch);
                    frame.trace_id = trace;
                    frame.native = Some(NativeFrame(Arc::new(Lease {
                        gpu,
                        size,
                        shared: pool.shared.clone(),
                        resource: resource.clone(),
                        read: Some(read),
                    })));
                    return Ok(Some(Event::Frame { frame }));
                }
                Message::Retire => self.pool = None,
                Message::Ready { frame, traces } => {
                    let pool = self.pool.as_mut().ok_or_else(invalid)?;
                    let mut guard = pool.shared.receiver.lock().map_err(|_| invalid())?;
                    let receiver = guard.as_mut().ok_or_else(invalid)?;
                    if traces.len() != frame.regions.len() {
                        return Err(invalid().into());
                    }
                    let lease = match receiver.receive(frame).map_err(|_| invalid())? {
                        FrameDecision::Read(lease) => lease,
                        FrameDecision::Stale => {
                            pending = None;
                            continue;
                        }
                        FrameDecision::Discard {
                            release,
                            request_base,
                        } => {
                            pending = None;
                            pool.shared
                                .mapping
                                .release(release.slot, release.sequence)?;
                            if request_base {
                                request_recovery();
                            }
                            continue;
                        }
                    };
                    let ticket = lease.ticket();
                    drop(guard);
                    if !pool.shared.mapping.ready(ticket.slot, ticket.sequence)? {
                        return Err(invalid().into());
                    }
                    let offer = pool.layout.offer();
                    let range = lease.payload_range();
                    let mut offset = range.start;
                    let mut updates = Vec::with_capacity(lease.regions().len());
                    for (&rect, trace) in lease.regions().iter().zip(traces) {
                        let len = rect.expected_len(offer.format).ok_or_else(invalid)?;
                        let mut bytes = slot.take_reusable_frame_buffer(len);
                        pool.shared.mapping.read_opaque_bgra(
                            offset,
                            &mut bytes,
                            offer.format == crate::RemoteDesktopFrameFormat::Rgba8,
                        )?;
                        offset += len;
                        let mut update = RemoteDesktopFrameUpdate::new(
                            offer.size,
                            rect,
                            crate::RemoteDesktopFrameFormat::Bgra8,
                            bytes,
                        )
                        .with_graphics_epoch(offer.graphics_epoch);
                        update.trace_id = trace;
                        updates.push(update);
                    }
                    // From here on the existing queue, MCP snapshots and GPU
                    // uploads own private bytes. No deferred user holds a mapping.
                    let mut guard = pool.shared.receiver.lock().map_err(|_| invalid())?;
                    let done = guard
                        .as_mut()
                        .ok_or_else(invalid)?
                        .complete(lease)
                        .map_err(|_| invalid())?;
                    pool.shared.mapping.release(done.slot, done.sequence)?;
                    slot.record_shared_frame(range.len());
                    let event = super::frame_event(updates);
                    return Ok(Some(match pending {
                        Some(commands) => commands.finish(Some(event))?,
                        None => event,
                    }));
                }
            }
        }
    }
}
