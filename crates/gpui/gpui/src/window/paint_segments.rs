// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: Apache-2.0

use super::{AnyWindowHandle, Window};
use crate::{Bounds, Pixels};

#[derive(PartialEq)]
struct PaintContext {
    window: AnyWindowHandle,
    epoch: u64,
    mask: Bounds<Pixels>,
    scale: f32,
    opacity: f32,
    atlas: usize,
    resources: u64,
    glyphs: u64,
}

/// Offsets into the last window scene, never a copy of the primitives or a texture.
/// One owner per sequence of static, independently paintable segments.
#[derive(Default)]
pub struct PaintSegments {
    context: Option<PaintContext>,
    offsets: Vec<usize>,
}

impl PaintSegments {
    /// Replay unchanged segments in order. The caller owns content, position and
    /// style invalidation. Each segment must balance its layers and contain only
    /// static geometry and text, not images, animations, input or view effects.
    /// Returns the number of segments reused from the preceding draw.
    pub fn paint(
        &mut self,
        window: &mut Window,
        count: usize,
        reusable: impl Fn(usize) -> bool,
        mut paint: impl FnMut(usize, &mut Window),
    ) -> usize {
        window.invalidator.debug_assert_paint();
        let context = PaintContext {
            window: window.window_handle(),
            epoch: window.paint_epoch,
            mask: window.content_mask().bounds,
            scale: window.scale_factor(),
            opacity: window.element_opacity(),
            atlas: window.renderer_resource_identity(),
            resources: window.renderer_resource_generation(),
            glyphs: window.glyph_tile_generation(),
        };
        let valid = self.context.as_ref() == Some(&context) && self.offsets.len() == count + 1;
        self.offsets.resize(count + 1, 0);
        let mut hits = 0;
        for index in 0..count {
            let start = window.next_frame.scene.len();
            if valid && reusable(index) {
                window.next_frame.scene.replay(
                    self.offsets[index]..self.offsets[index + 1],
                    &window.rendered_frame.scene,
                );
                hits += 1;
            } else {
                paint(index, window);
            }
            self.offsets[index] = start;
        }
        self.offsets[count] = window.next_frame.scene.len();
        self.context = Some(PaintContext {
            epoch: context.epoch.wrapping_add(1),
            ..context
        });
        hits
    }
}
