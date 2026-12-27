// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    RemoteDesktopFrame as Frame, RemoteDesktopFrameFormat as Format,
    RemoteDesktopFrameUpdate as Update, RemoteDesktopRect as Rect, RemoteDesktopSize as Size,
};
use serde::{Deserialize, Serialize};

/// Coordinates refer to the surface immediately before the operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Draw {
    CopyRect { x: u32, y: u32 },
    SolidFill { bgra: [u8; 4] },
}

impl Draw {
    pub fn update(self, size: Size, rect: Rect) -> Update {
        let mut update = Update::new(size, rect, Format::Bgra8, Vec::new());
        update.draw = Some(self);
        update
    }

    pub fn valid(self, size: Size, rect: Rect) -> bool {
        rect.fits_in(size)
            && Frame::expected_len(size).is_some()
            && match self {
                Self::CopyRect { x, y } => Rect { x, y, ..rect }.fits_in(size),
                Self::SolidFill { bgra } => bgra[3] == 255,
            }
    }

    /// CPU reference for recovery, detached windows and synchronous snapshots.
    pub fn apply(self, pixels: &mut [u8], size: Size, rect: Rect) -> bool {
        if !self.valid(size, rect) || Frame::expected_len(size) != Some(pixels.len()) {
            return false;
        }
        let pitch = size.width as usize * 4;
        let width = rect.width as usize * 4;
        let offset = |x: u32, y: u32| y as usize * pitch + x as usize * 4;
        match self {
            Self::CopyRect { x, y } => {
                // Each row is memmove-safe; walk upward when the destination covers later rows.
                if x == 0 && width == pitch {
                    let src = offset(0, y);
                    pixels.copy_within(src..src + width * rect.height as usize, offset(0, rect.y));
                } else {
                    for i in 0..rect.height {
                        let row = if rect.y > y { rect.height - 1 - i } else { i };
                        let src = offset(x, y + row);
                        pixels.copy_within(src..src + width, offset(rect.x, rect.y + row));
                    }
                }
            }
            Self::SolidFill { bgra } => {
                for y in rect.y..rect.y + rect.height {
                    let start = offset(rect.x, y);
                    for pixel in pixels[start..start + width].chunks_exact_mut(4) {
                        pixel.copy_from_slice(&bgra);
                    }
                }
            }
        }
        true
    }
}
