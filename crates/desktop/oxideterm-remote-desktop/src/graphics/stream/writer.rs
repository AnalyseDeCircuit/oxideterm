// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Error, Event, FrameStager, Message, POOL_BUDGET, StagedFrame, pool_layout, staging::Storage,
};
use crate::{
    RemoteDesktopFrame as Frame, RemoteDesktopFrameFormat as Format, RemoteDesktopHelperRequest,
    RemoteDesktopRect as Rect, RemoteDesktopSize as Size,
    graphics::{FramePublisher, PoolOffer, SHARED_FRAME_VERSION},
    write_event_line,
};
use oxideterm_remote_surface::ChildChannel;
use std::{io::Write, num::NonZeroU64};

struct Pool {
    offer: PoolOffer,
    publisher: FramePublisher,
    storage: Storage,
}

/// Single owner on the helper's ordered output thread. The normal v1 codec is
/// always available, including when the frame does not fit or all slots are busy.
#[derive(Default)]
pub struct SharedFrameWriter {
    channel: Option<ChildChannel>,
    pool: Option<Pool>,
    last_pool: u64,
    stager: FrameStager,
    command_sequence: u64,
}

impl SharedFrameWriter {
    /// # Safety
    /// Call once on the first request from the launching host, before starting
    /// subprocesses. The optional endpoint must have been handed to this child
    /// by HostChannel::spawn, not obtained from a server or saved profile.
    pub unsafe fn from_start(start: &mut RemoteDesktopHelperRequest) -> Self {
        let mut writer = Self::default();
        if let RemoteDesktopHelperRequest::StartConnect { frame_channel, .. } = start
            && let Some(offer) = frame_channel.take()
            && offer.version == SHARED_FRAME_VERSION
        {
            // SAFETY: taking the startup field consumes the transferred endpoint.
            writer.channel = unsafe { ChildChannel::take(offer.endpoint) }.ok();
            writer.stager.commands = offer.commands && writer.channel.is_some();
        }
        writer
    }

    fn retire(&mut self, output: &mut impl Write) -> Result<(), Error> {
        if self.pool.take().is_some() {
            self.stager.clear();
            Message::Retire.write(output)?;
        }
        Ok(())
    }

    fn open(
        &mut self,
        output: &mut impl Write,
        size: Size,
        format: Format,
        graphics_epoch: u64,
    ) -> Result<(), Error> {
        let Some(channel) = self.channel.as_mut() else {
            return Ok(());
        };
        let Some(pool_id) = self.last_pool.checked_add(1).and_then(NonZeroU64::new) else {
            return Ok(());
        };
        let offer = PoolOffer {
            pool_id,
            graphics_epoch,
            version: SHARED_FRAME_VERSION,
            size,
            format,
            slots: if Frame::expected_len(size).is_some_and(|len| len <= POOL_BUDGET / 2) {
                2
            } else {
                1
            },
        };
        let Some(layout) = pool_layout(offer) else {
            return Ok(());
        };
        self.last_pool = pool_id.get();
        Message::Open(offer).write(output)?;
        let Ok(mapping) = channel.receive(layout.mapping_bytes()) else {
            // A late grant must never be mistaken for a later resize.
            self.channel = None;
            return Message::Retire.write(output);
        };
        let Ok((ack, publisher)) = layout.accept(mapping.payload_len()) else {
            self.channel = None;
            return Message::Retire.write(output);
        };
        Message::Accepted(ack).write(output)?;
        let storage = self.stager.install(layout, mapping);
        self.pool = Some(Pool {
            offer,
            storage,
            publisher,
        });
        Ok(())
    }

    pub fn stager(&self) -> FrameStager {
        self.stager.clone()
    }

    pub fn write_staged(
        &mut self,
        output: &mut impl Write,
        frame: StagedFrame,
    ) -> Result<(), Error> {
        if let Some(pool) = &mut self.pool
            && std::sync::Arc::ptr_eq(&pool.storage, &frame.storage)
        {
            let traces = vec![frame.trace_id; frame.regions.len()];
            let ready = pool
                .publisher
                .commit_slot(frame.slot, frame.regions)
                .map_err(|_| super::invalid())?;
            frame
                .storage
                .lock()
                .map_err(|_| super::invalid())?
                .mapping
                .publish(frame.slot, ready.ticket.sequence)?;
            return Message::Ready {
                frame: ready,
                traces,
            }
            .write(output);
        }
        self.write(output, &frame.recover()?)
    }

    /// Move mixed batches out of the queue without cloning their pixel payloads.
    pub fn write_owned(&mut self, output: &mut impl Write, event: Event) -> Result<(), Error> {
        let mut updates = match event {
            Event::FrameUpdate { update } if update.draw.is_some() => vec![update],
            Event::FrameUpdateBatch { batch } if batch.updates.iter().any(|u| u.draw.is_some()) => {
                batch.updates
            }
            other => return self.write(output, &other),
        };
        if !self.stager.supports_commands() {
            return Err(super::invalid().into());
        }
        self.command_sequence = self
            .command_sequence
            .checked_add(1)
            .ok_or_else(super::invalid)?;
        let commands = super::Commands::split(self.command_sequence, &mut updates)?;
        Message::Commands(commands).write(output)?;
        if updates.is_empty() {
            return Ok(());
        }
        let pixels = Event::FrameUpdateBatch {
            batch: crate::RemoteDesktopFrameUpdateBatch::new(updates),
        };
        self.write(output, &pixels)
    }

    pub fn write(&mut self, output: &mut impl Write, event: &Event) -> Result<(), Error> {
        if event.has_draw_commands() {
            return Err(super::invalid().into());
        }
        if self.channel.is_none() {
            return write_event_line(output, event);
        }
        let (size, format, epoch, base) = match event {
            Event::Frame { frame } if frame.is_complete() => {
                (frame.size, frame.format, frame.graphics_epoch, true)
            }
            Event::FrameUpdate { update } if update.is_complete() => (
                update.size,
                update.format,
                update.graphics_epoch,
                update.rect == Rect::new(0, 0, update.size.width, update.size.height),
            ),
            Event::FrameUpdateBatch { batch } if batch.is_complete() => {
                let first = &batch.updates[0];
                (first.size, first.format, first.graphics_epoch, false)
            }
            Event::FrameStreamReset { .. } | Event::Disconnected { .. } => {
                self.retire(output)?;
                return write_event_line(output, event);
            }
            _ => return write_event_line(output, event),
        };
        if self.pool.as_ref().is_some_and(|p| {
            (p.offer.size, p.offer.format, p.offer.graphics_epoch) != (size, format, epoch)
        }) {
            self.retire(output)?;
        }
        if self.pool.is_none() && base {
            self.open(output, size, format, epoch)?;
        }
        if let Some(pool) = &mut self.pool {
            let mut regions = Vec::new();
            let mut traces = Vec::new();
            match event {
                Event::Frame { frame } => {
                    regions.push(Rect::new(0, 0, size.width, size.height));
                    traces.push(frame.trace_id);
                }
                Event::FrameUpdate { update } => {
                    regions.push(update.rect);
                    traces.push(update.trace_id);
                }
                Event::FrameUpdateBatch { batch } => {
                    for update in &batch.updates {
                        regions.push(update.rect);
                        traces.push(update.trace_id);
                    }
                }
                _ => unreachable!(),
            }
            // Inline spill keeps deltas ordered without blocking the producer
            // or waiting for the host to return a slot.
            let Ok(mut slots) = pool.storage.try_lock() else {
                return write_event_line(output, event);
            };
            if let Some(slot) = slots.available()
                && let Ok(range) = slots.layout.payload_range(slot, &regions)
            {
                let mut offset = range.start;
                match event {
                    Event::Frame { frame } => slots.mapping.write(offset, &frame.bytes)?,
                    Event::FrameUpdate { update } => slots.mapping.write(offset, &update.bytes)?,
                    Event::FrameUpdateBatch { batch } => {
                        for update in &batch.updates {
                            slots.mapping.write(offset, &update.bytes)?;
                            offset += update.bytes.len();
                        }
                    }
                    _ => unreachable!(),
                }
                let frame = pool
                    .publisher
                    .commit_slot(slot, regions)
                    .map_err(|_| super::invalid())?;
                slots
                    .mapping
                    .publish(frame.ticket.slot, frame.ticket.sequence)?;
                drop(slots);
                return Message::Ready { frame, traces }.write(output);
            }
        }
        write_event_line(output, event)
    }
}
