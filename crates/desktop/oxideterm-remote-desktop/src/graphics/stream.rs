// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! The stdout writer orders L0 data, resets, L1 descriptors and control events.
//! Only resource grants travel in reverse on the private per-child channel.
//! Slot acknowledgments live in the mapped header, independent of either pipe.

use super::{FrameReady, PoolAccepted, PoolOffer};
use crate::{RemoteDesktopHelperEvent as Event, RemoteDesktopJsonLineError as Error};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};

mod batch;
use batch::Commands;
mod host;
mod staging;
mod writer;
pub(crate) use host::HostFrames;
pub use host::NativeFrame;
pub use staging::{FrameStager, StagedFrame};
pub use writer::SharedFrameWriter;

// Not valid at the start of a JSON object. This prefix is never sent to a v1-only peer.
const PREFIX: u8 = 0x1e;
const MAX_LINE: usize = 64 * 1024;
const POOL_BUDGET: usize = 256 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Message {
    Commands(Commands),
    Open(PoolOffer),
    Accepted(PoolAccepted),
    // A separate opt-in keeps every legacy v1 message byte-compatible.
    OpenSurface {
        pool: std::num::NonZeroU64,
        slot: u8,
        endpoint: [u8; 16],
    },
    SurfacesAccepted {
        pool: std::num::NonZeroU64,
        active: bool,
    },
    SurfaceReady {
        ticket: super::FrameTicket,
        trace: Option<u64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        gpu: bool,
    },
    Ready {
        frame: FrameReady,
        traces: Vec<Option<u64>>,
    },
    Retire,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid shared frame control message",
    )
}

impl Message {
    fn write(&self, output: &mut impl Write) -> Result<(), Error> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() + 1 > MAX_LINE {
            return Err(invalid().into());
        }
        output.write_all(&[PREFIX])?;
        output.write_all(&bytes)?;
        output.write_all(b"\n")?;
        if !matches!(self, Self::Commands(c) if c.uploads != 0) {
            output.flush()?;
        }
        Ok(())
    }

    fn read(reader: &mut impl BufRead) -> Result<Self, Error> {
        reader.consume(1);
        let mut data = Vec::new();
        std::io::Read::take(reader, MAX_LINE as u64).read_until(b'\n', &mut data)?;
        if data.last() != Some(&b'\n') {
            return Err(invalid().into());
        }
        serde_json::from_slice(&data).map_err(|_| invalid().into())
    }
}

fn pool_layout(offer: PoolOffer) -> Option<super::PoolLayout> {
    use crate::RemoteDesktopFrameFormat::{Bgra8, Rgba8};
    PoolOffer::negotiate(Some(offer), &[Bgra8, Rgba8], POOL_BUDGET)
        .ok()
        .flatten()
}

fn frame_event(mut updates: Vec<crate::RemoteDesktopFrameUpdate>) -> Event {
    if updates.len() == 1 {
        let update = updates.pop().unwrap();
        if update.rect.width == update.size.width && update.rect.height == update.size.height {
            return Event::Frame {
                frame: update.into_full_frame().expect("validated full region"),
            };
        }
        Event::FrameUpdate { update }
    } else {
        Event::FrameUpdateBatch {
            batch: crate::RemoteDesktopFrameUpdateBatch::new(updates),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_headers_are_bounded_and_rejected_on_legacy_streams() {
        let mut packet = vec![PREFIX];
        packet.extend_from_slice(b"\"retire\"\n");
        let mut input = packet.as_slice();
        let slot = crate::RemoteDesktopFrameDeliverySlot::new();
        assert!(matches!(
            HostFrames::default().read(&mut input, &slot, || panic!("unexpected reset")),
            Err(Error::ReadFailed(ref error)) if error.kind() == io::ErrorKind::InvalidData
        ));
        let mut oversized = vec![PREFIX];
        oversized.resize(MAX_LINE + 32, b' ');
        oversized.extend_from_slice(b"\"retire\"\n");
        let mut input = oversized.as_slice();
        assert!(Message::read(&mut input).is_err());
        assert_eq!(input, &oversized[1 + MAX_LINE..]);
    }
}
