// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Optional host/helper graphics channel. Only an explicitly extended stream
//! can carry descriptors; ordinary v1 peers retain the binary pixel protocol.

use std::num::NonZeroU64;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{
    REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS, RemoteDesktopFrame, RemoteDesktopFrameFormat,
    RemoteDesktopRect, RemoteDesktopSize,
};

mod commands;
pub use commands::Draw;
mod publisher;
mod receiver;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod stream;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use oxideterm_remote_surface::surface::Surface as DesktopSurface;
pub use publisher::{FramePublisher, WriteLease};
pub use receiver::{FrameDecision, FrameReceiver, ReadLease};
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub(crate) use stream::HostFrames;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use stream::{FrameStager, NativeFrame, SharedFrameWriter, StagedFrame};

#[cfg(test)]
mod tests;

pub const SHARED_FRAME_VERSION: u16 = 1;
const MAX_SLOTS: u8 = 4;

/// Private, one-shot bootstrap carried only by StartConnect, never persisted.
#[derive(Deserialize, PartialEq, Serialize)]
pub struct FrameChannel {
    pub(crate) version: u16,
    pub(crate) endpoint: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) commands: bool,
    #[serde(
        default,
        rename = "nativeSurfaces",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub(crate) native_surfaces: bool,
    /// The receiver can capture a texture even without an L1 pixel mirror.
    #[serde(
        default,
        rename = "gpuCanvas",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub(crate) gpu_canvas: bool,
}

/// One immutable offer per mapping. A new pool ID is required even when
/// replacing a mapping within the same graphics epoch (e.g. device loss).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolOffer {
    pub version: u16,
    pub pool_id: NonZeroU64,
    pub graphics_epoch: u64,
    pub size: RemoteDesktopSize,
    pub format: RemoteDesktopFrameFormat,
    pub slots: u8,
}

/// A peer acknowledges only after it has opened the actual resource.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolAccepted {
    pub pool_id: NonZeroU64,
    pub version: u16,
}

/// Unique within one worker connection. Sequence numbers start at one,
/// increase across all slots, and never wrap within a pool.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameTicket {
    pub pool_id: NonZeroU64,
    pub slot: u8,
    pub sequence: NonZeroU64,
}

/// Pixels are packed in rectangle order, without padding or helper-supplied
/// pointers. A single surface-sized rectangle is an independent base frame.
#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameReady {
    pub ticket: FrameTicket,
    pub regions: Vec<RemoteDesktopRect>,
}

#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum GraphicsError {
    #[error("invalid graphics pool dimensions or slot count")]
    InvalidPool,
    #[error("graphics mapping length does not match the pool")]
    MappingLength,
    #[error("unknown graphics slot")]
    InvalidSlot,
    #[error("graphics slot still in use")]
    SlotBusy,
    #[error("invalid graphics frame regions")]
    InvalidRegions,
    #[error("lease does not belong to the current slot generation")]
    InvalidLease,
    #[error("replace the graphics pool before reusing a sequence number")]
    SequenceExhausted,
}

/// Layout for packed BGRA8/RGBA8 only. Planar video and external textures
/// must negotiate their own layouts instead of using a four-byte stride.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PoolLayout {
    offer: PoolOffer,
    slot_bytes: usize,
}

impl PoolOffer {
    /// No offer, an unsupported format/version, or insufficient local budget
    /// selects binary stdio. Malformed descriptors are protocol errors.
    pub fn negotiate(
        offer: Option<Self>,
        supported_formats: &[RemoteDesktopFrameFormat],
        byte_budget: usize,
    ) -> Result<Option<PoolLayout>, GraphicsError> {
        let Some(offer) = offer else {
            return Ok(None);
        };
        if offer.version != SHARED_FRAME_VERSION || !supported_formats.contains(&offer.format) {
            return Ok(None);
        }
        if !(1..=MAX_SLOTS).contains(&offer.slots)
            || !(1..=RemoteDesktopSize::MAX_DIMENSION).contains(&offer.size.width)
            || !(1..=RemoteDesktopSize::MAX_DIMENSION).contains(&offer.size.height)
        {
            return Err(GraphicsError::InvalidPool);
        }
        let slot_bytes =
            RemoteDesktopFrame::expected_len(offer.size).ok_or(GraphicsError::InvalidPool)?;
        let total = slot_bytes
            .checked_mul(usize::from(offer.slots))
            .ok_or(GraphicsError::InvalidPool)?;
        Ok((total <= byte_budget).then_some(PoolLayout { offer, slot_bytes }))
    }
}

impl PoolLayout {
    pub fn offer(self) -> PoolOffer {
        self.offer
    }

    pub fn mapping_bytes(self) -> usize {
        self.slot_bytes * usize::from(self.offer.slots)
    }

    /// The length must come from the mapped object, not the peer's header.
    pub fn accept(
        self,
        mapped_bytes: usize,
    ) -> Result<(PoolAccepted, FramePublisher), GraphicsError> {
        if mapped_bytes != self.mapping_bytes() {
            return Err(GraphicsError::MappingLength);
        }
        let ack = PoolAccepted {
            pool_id: self.offer.pool_id,
            version: self.offer.version,
        };
        Ok((ack, FramePublisher::new(self)))
    }

    pub fn slot_range(self, slot: u8) -> Result<Range<usize>, GraphicsError> {
        if slot >= self.offer.slots {
            return Err(GraphicsError::InvalidSlot);
        }
        let start = usize::from(slot) * self.slot_bytes;
        Ok(start..start + self.slot_bytes)
    }

    /// Validate the complete batch before exposing any part to a renderer.
    pub fn payload_range(
        self,
        slot: u8,
        regions: &[RemoteDesktopRect],
    ) -> Result<Range<usize>, GraphicsError> {
        let range = self.slot_range(slot)?;
        if !(1..=REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS).contains(&regions.len()) {
            return Err(GraphicsError::InvalidRegions);
        }
        let mut end = range.start;
        for rect in regions {
            if !rect.fits_in(self.offer.size) {
                return Err(GraphicsError::InvalidRegions);
            }
            end = rect
                .expected_len(self.offer.format)
                .and_then(|len| end.checked_add(len))
                .filter(|end| *end <= range.end)
                .ok_or(GraphicsError::InvalidRegions)?;
        }
        Ok(range.start..end)
    }
}
