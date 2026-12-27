// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{Event, invalid};
use crate::{
    REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS as LIMIT, RemoteDesktopFrameUpdate as Update,
    RemoteDesktopFrameUpdateBatch as Batch, RemoteDesktopRect as Rect, RemoteDesktopSize as Size,
    graphics::Draw,
};
use serde::{Deserialize, Serialize};
use std::io;

/// A single optional ordinary pixel packet follows this header. Its regions
/// occupy the gaps between commands, not the final pixels of the batch.
#[derive(Serialize, Deserialize)]
pub(super) struct Commands {
    pub sequence: u64,
    size: Size,
    epoch: u64,
    pub uploads: usize,
    draws: Vec<(usize, Rect, Draw, Option<u64>)>,
}

impl Commands {
    pub fn split(sequence: u64, updates: &mut Vec<Update>) -> io::Result<Self> {
        let first = updates.first().ok_or_else(invalid)?;
        let mut result = Self {
            sequence,
            size: first.size,
            epoch: first.graphics_epoch,
            uploads: 0,
            draws: Vec::new(),
        };
        for (index, update) in updates.iter().enumerate() {
            if update.size != result.size
                || update.graphics_epoch != result.epoch
                || !update.is_complete()
            {
                return Err(invalid());
            }
            if let Some(draw) = update.draw {
                result
                    .draws
                    .push((index, update.rect, draw, update.trace_id));
            }
        }
        updates.retain(|u| u.draw.is_none());
        result.uploads = updates.len();
        result.validate()?;
        Ok(result)
    }

    pub fn validate(&self) -> io::Result<()> {
        let count = self
            .draws
            .len()
            .checked_add(self.uploads)
            .ok_or_else(invalid)?;
        if self.draws.is_empty()
            || count > LIMIT
            || self.size.width > Size::MAX_DIMENSION
            || self.size.height > Size::MAX_DIMENSION
        {
            return Err(invalid());
        }
        let mut next = 0;
        let mut work = 0;
        for &(index, rect, draw, _) in &self.draws {
            if index < next || index >= count || !draw.valid(self.size, rect) {
                return Err(invalid());
            }
            next = index + 1;
            work += u64::from(rect.width) * u64::from(rect.height);
        }
        if work > 4 * u64::from(self.size.width) * u64::from(self.size.height) {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn finish(self, event: Option<Event>) -> io::Result<Event> {
        let pixels = match event {
            None if self.uploads == 0 => Vec::new(),
            Some(Event::FrameUpdate { update }) => vec![update],
            Some(Event::FrameUpdateBatch { batch }) => batch.updates,
            Some(Event::Frame { frame }) => {
                let mut update = Update::new(
                    frame.size,
                    Rect::new(0, 0, frame.size.width, frame.size.height),
                    frame.format,
                    frame.bytes,
                )
                .with_graphics_epoch(frame.graphics_epoch);
                update.trace_id = frame.trace_id;
                vec![update]
            }
            _ => return Err(invalid()),
        };
        if pixels.len() != self.uploads {
            return Err(invalid());
        }
        let count = pixels.len() + self.draws.len();
        let mut updates = Vec::with_capacity(count);
        let mut pixels = pixels.into_iter();
        let mut draws = self.draws.into_iter().peekable();
        for index in 0..count {
            if let Some((_, rect, draw, trace)) = draws.next_if(|d| d.0 == index) {
                let mut update = draw.update(self.size, rect).with_graphics_epoch(self.epoch);
                update.trace_id = trace;
                updates.push(update);
            } else {
                updates.push(pixels.next().ok_or_else(invalid)?);
            }
        }
        let batch = Batch::new(updates);
        if !batch.is_complete() {
            return Err(invalid());
        }
        Ok(Event::FrameUpdateBatch { batch })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RemoteDesktopFrameFormat as Format, graphics::SharedFrameWriter};

    #[test]
    fn graphics_commands_preserve_interleaved_pixel_order_and_reject_bad_sources() {
        let size = Size {
            width: 4,
            height: 1,
        };
        let rect = Rect::new(0, 0, 1, 1);
        let mut updates = vec![
            Update::new(size, rect, Format::Bgra8, vec![7, 1, 2, 255]),
            Draw::CopyRect { x: 0, y: 0 }.update(size, Rect::new(1, 0, 3, 1)),
            Draw::SolidFill {
                bgra: [9, 3, 4, 255],
            }
            .update(size, rect),
            Draw::CopyRect { x: 1, y: 0 }.update(size, Rect::new(0, 0, 3, 1)),
        ];
        let mut legacy = Vec::new();
        let event = Event::FrameUpdateBatch {
            batch: Batch::new(updates.clone()),
        };
        assert!(
            SharedFrameWriter::default()
                .write_owned(&mut legacy, event)
                .is_err()
        );
        assert!(legacy.is_empty());
        let commands = Commands::split(1, &mut updates).unwrap();
        assert_eq!(updates[0].bytes, [7, 1, 2, 255]);
        let mut packet = Vec::new();
        super::super::Message::Commands(commands)
            .write(&mut packet)
            .unwrap();
        let mut source = packet.as_slice();
        let super::super::Message::Commands(commands) =
            super::super::Message::read(&mut source).unwrap()
        else {
            panic!()
        };
        commands.validate().unwrap();
        let event = commands
            .finish(Some(Event::FrameUpdateBatch {
                batch: Batch::new(updates),
            }))
            .unwrap();
        let slot = crate::RemoteDesktopFrameDeliverySlot::new();
        slot.push(Event::Frame {
            frame: crate::RemoteDesktopFrame::new(
                size,
                Format::Bgra8,
                vec![0, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255],
            ),
        });
        slot.push(event);
        let Some(Event::Frame { mut frame }) = slot.take_region() else {
            panic!()
        };
        let Some(Event::FrameUpdateBatch { batch }) = slot.take_region() else {
            panic!("ordered batch was split")
        };
        assert!(frame.apply_update_batch(&batch));
        assert_eq!(
            frame.bytes,
            [7, 1, 2, 255, 2, 0, 0, 255, 3, 0, 0, 255, 3, 0, 0, 255]
        );
        let mut invalid = vec![Draw::CopyRect { x: u32::MAX, y: 0 }.update(size, rect)];
        assert!(Commands::split(2, &mut invalid).is_err());
    }
}
