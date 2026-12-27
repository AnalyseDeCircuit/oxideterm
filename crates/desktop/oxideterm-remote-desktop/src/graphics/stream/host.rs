// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{Error, Event, Message, PREFIX, invalid, pool_layout};
use crate::{
    RemoteDesktopFrameDeliverySlot as Slot, RemoteDesktopFrameUpdate, RemoteDesktopHelperRequest,
    graphics::{
        FrameChannel, FrameDecision, FrameReceiver, PoolLayout, PoolOffer, SHARED_FRAME_VERSION,
    },
};
use oxideterm_remote_surface::{HostChannel, HostMapping};
use std::{
    io::{self, BufRead},
    process::{Child, Command},
    sync::atomic::{AtomicUsize, Ordering},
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
    receiver: Option<FrameReceiver>,
    mapping: HostMapping,
    _reservation: Reservation,
}

#[derive(Default)]
pub(crate) struct HostFrames {
    channel: Option<HostChannel>,
    bootstrap: Option<FrameChannel>,
    pool: Option<Pool>,
    last_pool: u64,
    commands: bool,
    command_sequence: u64,
}

impl HostFrames {
    pub(crate) fn spawn(
        command: &mut Command,
        enabled: bool,
        commands: bool,
    ) -> io::Result<(Child, Self)> {
        if !enabled {
            return Ok((command.spawn()?, Self::default()));
        }
        let (child, channel) = HostChannel::spawn(command)?;
        let mut state = Self::default();
        if let Some((channel, endpoint)) = channel {
            state.channel = Some(channel);
            state.commands = commands;
            state.bootstrap = Some(FrameChannel {
                commands,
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
                    mapping,
                    receiver: None,
                    _reservation: reservation,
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
                    if pool.receiver.is_some() {
                        return Err(invalid().into());
                    }
                    pool.receiver =
                        Some(FrameReceiver::activate(pool.layout, Some(ack)).ok_or_else(invalid)?);
                }
                Message::Retire => self.pool = None,
                Message::Ready { frame, traces } => {
                    let pool = self.pool.as_mut().ok_or_else(invalid)?;
                    let receiver = pool.receiver.as_mut().ok_or_else(invalid)?;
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
                            pool.mapping.release(release.slot, release.sequence)?;
                            if request_base {
                                request_recovery();
                            }
                            continue;
                        }
                    };
                    let ticket = lease.ticket();
                    if !pool.mapping.ready(ticket.slot, ticket.sequence)? {
                        return Err(invalid().into());
                    }
                    let offer = pool.layout.offer();
                    let range = lease.payload_range();
                    let mut offset = range.start;
                    let mut updates = Vec::with_capacity(lease.regions().len());
                    for (&rect, trace) in lease.regions().iter().zip(traces) {
                        let len = rect.expected_len(offer.format).ok_or_else(invalid)?;
                        let mut bytes = slot.take_reusable_frame_buffer(len);
                        pool.mapping.read_opaque_bgra(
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
                    let done = receiver.complete(lease).map_err(|_| invalid())?;
                    pool.mapping.release(done.slot, done.sequence)?;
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
