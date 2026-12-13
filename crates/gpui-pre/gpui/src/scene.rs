// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::window::PreparedGlyphBatch;
use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, Edges, Pixels, Point,
    Radians, ScaledFilter, ScaledPixels, Size, bounds_tree::BoundsTree, point,
};
use smallvec::SmallVec;
use std::{
    fmt::Debug,
    iter::Peekable,
    ops::{Add, Range, Sub},
    slice,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[cfg(all(test, feature = "bench"))]
mod benchmarks;

#[allow(non_camel_case_types, unused)]
#[expect(missing_docs)]
pub type PathVertex_ScaledPixels = PathVertex<ScaledPixels>;

#[expect(missing_docs)]
pub type DrawOrder = u32;

/// A boolean stored as a `u32` so that GPU-facing structs contain no
/// compiler-inserted padding bytes, which would be undefined behavior to
/// reinterpret as `&[u8]` when writing instance buffers. Guaranteed to be
/// `0` or `1` by construction; shaders read it as a `u32`/`uint`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct PaddedBool32(u32);

impl From<bool> for PaddedBool32 {
    fn from(value: bool) -> Self {
        PaddedBool32(value as u32)
    }
}

impl From<PaddedBool32> for u32 {
    fn from(value: PaddedBool32) -> Self {
        value.0
    }
}

/// Edge coverage compensation mode for monochrome glyph sprites on macOS.
/// Stored as a `u32` on `MonochromeSprite` so GPU-facing structs contain no
/// padding bytes: `0` disabled, `1` dark glyphs on opaque light backgrounds,
/// `2` bright glyphs on opaque dark backgrounds.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum GlyphEdgeEnhancement {
    /// No edge coverage adjustment.
    #[default]
    None = 0,
    /// Boost partial edge coverage for dark glyphs on an opaque light background.
    LightBackground = 1,
    /// Boost partial edge coverage for bright glyphs on an opaque dark background.
    DarkBackground = 2,
}

impl From<bool> for GlyphEdgeEnhancement {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::LightBackground
        } else {
            Self::None
        }
    }
}

impl From<GlyphEdgeEnhancement> for u32 {
    fn from(mode: GlyphEdgeEnhancement) -> Self {
        mode as u32
    }
}

#[derive(Default)]
#[expect(missing_docs)]
pub struct Scene {
    pub(crate) paint_operations: Vec<PaintOperation>,
    pub(crate) animated_paths: Vec<AnimatedPathSlot>,
    retained_path_scene_id: Option<u64>,
    primitive_bounds: BoundsTree<ScaledPixels>,
    layer_stack: Vec<Option<DrawOrder>>,
    next_path_id: usize,
    scale_stack: Vec<(f32, Point<ScaledPixels>)>,
    pub shadows: Vec<Shadow>,
    pub quads: Vec<Quad>,
    pub paths: Vec<Path<ScaledPixels>>,
    pub underlines: Vec<Underline>,
    pub monochrome_sprites: Vec<MonochromeSprite>,
    pub subpixel_sprites: Vec<SubpixelSprite>,
    pub polychrome_sprites: Vec<PolychromeSprite>,
    pub surfaces: Vec<PaintSurface>,
    pub backdrop_filters: Vec<BackdropFilter>,
    pub filter_boundaries: Vec<FilterBoundary>,
}

#[expect(missing_docs)]
impl Scene {
    pub fn clear(&mut self) {
        self.paint_operations.clear();
        self.animated_paths.clear();
        self.retained_path_scene_id = None;
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.next_path_id = 0;
        self.scale_stack.clear();
        self.paths.clear();
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.subpixel_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
        self.backdrop_filters.clear();
        self.filter_boundaries.clear();
    }

    pub fn len(&self) -> usize {
        self.paint_operations.len()
    }

    pub(crate) fn push_scale(&mut self, scale: f32, pivot: Point<ScaledPixels>) {
        self.scale_stack.push((scale, pivot));
    }

    pub(crate) fn pop_scale(&mut self) {
        self.scale_stack.pop();
    }

    pub fn push_layer(&mut self, bounds: Bounds<ScaledPixels>) {
        let order = self.primitive_bounds.insert(bounds);
        self.layer_stack.push(Some(order));
        self.paint_operations
            .push(PaintOperation::StartLayer(bounds));
    }

    pub fn pop_layer(&mut self) {
        self.layer_stack.pop();
        self.paint_operations.push(PaintOperation::EndLayer);
    }

    /// Raise the draw-order floor so every primitive inserted afterwards sorts above everything
    /// inserted before. Called before painting deferred draws so overlays (tooltips, popovers,
    /// drag images) sort above the main scene — and a deferred backdrop's order can't fall inside
    /// a content-filter (`filter`) order range left behind by the main scene.
    pub fn raise_order_floor(&mut self) {
        let floor = self.primitive_bounds.max_order() + 1;
        self.primitive_bounds.set_order_floor(floor);
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        let mut primitive = primitive.into();
        let replay_primitive = (!self.scale_stack.is_empty()).then(|| primitive.clone());
        let order_bounds_raw = if self.scale_stack.is_empty() {
            *primitive.bounds()
        } else {
            apply_scale_to_primitive(&mut primitive, &self.scale_stack)
        };
        let clipped_bounds = order_bounds_raw.intersect(&primitive.content_mask().bounds);

        // Content-filter boundaries must always be inserted as matched pairs — dropping one
        // (e.g. for an empty clipped region) would orphan its partner and corrupt the renderer's
        // target stack. Each marker takes an order strictly above ALL prior content, so the start
        // sorts after everything painted before it and the element's own children (which overlap
        // the marker bounds) sort strictly above the start. This keeps a marker's order range from
        // colliding with unrelated non-overlapping content that reuses low orderings (e.g. a
        // background grid), which would otherwise sweep that content into the group. Content
        // painted *after* the group is held above it by raising the order floor when the end
        // marker is inserted (see below) — otherwise a later non-overlapping sibling could reuse a
        // low order that lands inside the start..end range and be swept into the group.
        let is_filter_boundary = matches!(primitive, Primitive::FilterBoundary(_));

        if clipped_bounds.is_empty() && !is_filter_boundary {
            return;
        }

        let order = if is_filter_boundary {
            let order_bounds = if clipped_bounds.is_empty() {
                order_bounds_raw
            } else {
                clipped_bounds
            };
            self.primitive_bounds.insert_above_all(order_bounds)
        } else {
            self.layer_stack
                .last()
                .copied()
                .flatten()
                .unwrap_or_else(|| self.primitive_bounds.insert(clipped_bounds))
        };
        match &mut primitive {
            Primitive::Shadow(shadow) => {
                shadow.order = order;
                self.shadows.push(*shadow);
            }
            Primitive::Quad(quad) => {
                quad.order = order;
                self.quads.push(*quad);
            }
            Primitive::Path(path) => {
                path.order = order;
                path.id = PathId(self.next_path_id);
                self.next_path_id += 1;
                self.paths.push(path.clone());
            }
            Primitive::Underline(underline) => {
                underline.order = order;
                self.underlines.push(*underline);
            }
            Primitive::MonochromeSprite(sprite) => {
                sprite.order = order;
                self.monochrome_sprites.push(*sprite);
            }
            Primitive::SubpixelSprite(sprite) => {
                sprite.order = order;
                self.subpixel_sprites.push(*sprite);
            }
            Primitive::PolychromeSprite(sprite) => {
                sprite.order = order;
                self.polychrome_sprites.push(*sprite);
            }
            Primitive::Surface(surface) => {
                surface.order = order;
                self.surfaces.push(surface.clone());
            }
            Primitive::BackdropFilter(filter) => {
                filter.order = order;
                self.backdrop_filters.push(filter.clone());
            }
            Primitive::FilterBoundary(boundary) => {
                boundary.order = order;
                if !boundary.is_start {
                    // A closed content-filter group is a draw-order barrier: everything painted
                    // afterwards must sort above the group's end marker so it can't fall back
                    // inside the group's order range (subsequent non-overlapping content otherwise
                    // reuses a low order). Mirrors the floor raised before deferred draws in
                    // `raise_order_floor`.
                    self.primitive_bounds.set_order_floor(order + 1);
                }
                self.filter_boundaries.push(boundary.clone());
            }
        }
        // Keep cached paint operations in unscaled coordinates so parent scale animations
        // never compound across cached child-view replays.
        self.paint_operations.push(PaintOperation::Primitive(
            replay_primitive.unwrap_or(primitive),
        ));
    }

    /// Identifies a window-owned paint whose paths may move while other primitives stay fixed.
    /// Renderers may retain commands for this paint; a normal view draw assigns a new ID.
    /// Externally assembled scenes never opt into this immutable-paint contract.
    pub fn retained_path_scene_id(&self) -> Option<u64> {
        self.retained_path_scene_id
    }

    pub(crate) fn retain_path_scene(&mut self) {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        self.retained_path_scene_id = (self.animated_paths.len() == 1 && self.next_path_id == 1)
            .then(|| NEXT_ID.fetch_add(1, Ordering::Relaxed));
    }

    // OxideTerm: reserve the mask's full extent so moving paths stay below later text/overlays.
    pub(crate) fn insert_animated_path(
        &mut self,
        animation: crate::AnimatedPathId,
        path: Path<ScaledPixels>,
    ) -> bool {
        let transforms = self.scale_stack.clone();
        let order_bounds = scale_bounds_with_stack(path.content_mask.bounds, &transforms);
        if order_bounds.is_empty() {
            return false;
        }
        // Split all enclosing layers here. Reusing their order after this path
        // would sort later quads before it, even after popping a nested layer.
        let order = if self.layer_stack.is_empty() {
            self.primitive_bounds.insert(order_bounds)
        } else {
            self.layer_stack.fill(None);
            self.primitive_bounds.insert_above_all(order_bounds)
        };
        let slot = AnimatedPathSlot {
            animation,
            path_id: PathId(self.next_path_id),
            order,
            operation: self.paint_operations.len(),
            transforms,
        };
        self.next_path_id += 1;
        if let Some(visible) = slot.visible_path(&path) {
            self.paths.push(visible);
        }
        self.paint_operations
            .push(PaintOperation::AnimatedPath { animation, path });
        self.animated_paths.push(slot);
        true
    }

    pub(crate) fn update_animated_path(&mut self, index: usize, path: Option<Path<ScaledPixels>>) {
        let slot = &self.animated_paths[index];
        let Some(path) = path else {
            // Keep replay indices stable but remove the primitive from backend path batches.
            self.paint_operations[slot.operation] = PaintOperation::OmittedAnimatedPath;
            self.paths.retain(|path| path.id != slot.path_id);
            self.retained_path_scene_id = None;
            return;
        };
        let PaintOperation::AnimatedPath { path: previous, .. } =
            &mut self.paint_operations[slot.operation]
        else {
            unreachable!("animated paths keep their replay operation");
        };
        *previous = path;
        // Only the visible batch changes when crossing the clip edge. A returning
        // path must rejoin the already sorted scene at its original order.
        let painted = self.paths.iter().position(|path| path.id == slot.path_id);
        match (painted, slot.visible_path(previous)) {
            (Some(i), Some(path)) => self.paths[i] = path,
            (Some(i), None) => {
                self.paths.remove(i);
            }
            (None, Some(path)) => {
                let i = self
                    .paths
                    .partition_point(|other| other.order <= slot.order);
                self.paths.insert(i, path);
            }
            (None, None) => {}
        }
    }

    // OxideTerm modification: retain one replay operation for a whole braille run.
    /// Submit non-overlapping strips with positions relative to a snapped device origin.
    pub fn insert_braille_batch(
        &mut self,
        strips: Arc<[BrailleStrip]>,
        origin: Point<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        color: crate::Hsla,
    ) {
        let mask = scale_content_mask(content_mask, &self.scale_stack);
        let background = Background::from(color);
        for strip in strips.iter() {
            let bounds = scale_bounds_with_stack(strip.bounds + origin, &self.scale_stack);
            let clipped = bounds.intersect(&mask.bounds);
            if clipped.is_empty() {
                continue;
            }
            let order = self
                .layer_stack
                .last()
                .copied()
                .flatten()
                .unwrap_or_else(|| self.primitive_bounds.insert(clipped));
            self.quads.push(Quad {
                bounds,
                background,
                order,
                content_mask: mask,
                pad: strip.words,
                ..Default::default()
            });
        }
        self.paint_operations.push(PaintOperation::BrailleBatch {
            strips,
            origin,
            content_mask,
            color,
        });
    }

    /// Expands a cached glyph batch into sprites while retaining one replay operation.
    #[cfg(test)]
    pub(crate) fn insert_prepared_glyph_batch(
        &mut self,
        batch: Arc<PreparedGlyphBatch>,
        origin: Point<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        opacity: f32,
        enhance_glyph_edges: GlyphEdgeEnhancement,
    ) {
        self.insert_prepared_glyph_batch_with_color(
            batch,
            origin,
            content_mask,
            opacity,
            enhance_glyph_edges,
            None,
        );
    }

    pub(crate) fn insert_prepared_glyph_batch_with_color(
        &mut self,
        batch: Arc<PreparedGlyphBatch>,
        origin: Point<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        opacity: f32,
        enhance_glyph_edges: GlyphEdgeEnhancement,
        color_override: Option<SceneHsla>,
    ) {
        let layer_order = self.layer_stack.last().copied().flatten();
        let effective_mask = scale_content_mask(content_mask, &self.scale_stack);
        let fully_visible = batch.bounds().is_some_and(|bounds| {
            let bounds = scale_bounds_with_stack(bounds + origin, &self.scale_stack);
            bounds.intersect(&effective_mask.bounds) == bounds
        });
        let glyph_opacity = opacity.clamp(0.0, 1.0);
        for glyph in &batch.monochrome {
            let color = color_override.unwrap_or(glyph.color);
            let mut sprite = MonochromeSprite {
                order: 0,
                enhance_glyph_edges: enhance_glyph_edges.into(),
                bounds: glyph.bounds + origin,
                content_mask: effective_mask,
                color: SceneHsla {
                    a: color.a * glyph_opacity,
                    ..color
                },
                tile: glyph.tile,
                transformation: scale_matrix_with_stack(
                    TransformationMatrix::unit(),
                    &self.scale_stack,
                ),
            };
            let screen_bounds = scale_bounds_with_stack(sprite.bounds, &self.scale_stack);
            let clipped_bounds = if fully_visible {
                screen_bounds
            } else {
                let clipped = screen_bounds.intersect(&sprite.content_mask.bounds);
                if clipped.is_empty() {
                    continue;
                }
                clipped
            };
            sprite.order =
                layer_order.unwrap_or_else(|| self.primitive_bounds.insert(clipped_bounds));
            self.monochrome_sprites.push(sprite);
        }
        for glyph in &batch.subpixel {
            let color = color_override.unwrap_or(glyph.color);
            let mut sprite = SubpixelSprite {
                order: 0,
                pad: 0,
                bounds: glyph.bounds + origin,
                content_mask: effective_mask,
                color: SceneHsla {
                    a: color.a * glyph_opacity,
                    ..color
                },
                tile: glyph.tile,
                transformation: scale_matrix_with_stack(
                    TransformationMatrix::unit(),
                    &self.scale_stack,
                ),
            };
            let screen_bounds = scale_bounds_with_stack(sprite.bounds, &self.scale_stack);
            let clipped_bounds = if fully_visible {
                screen_bounds
            } else {
                let clipped = screen_bounds.intersect(&sprite.content_mask.bounds);
                if clipped.is_empty() {
                    continue;
                }
                clipped
            };
            sprite.order =
                layer_order.unwrap_or_else(|| self.primitive_bounds.insert(clipped_bounds));
            self.subpixel_sprites.push(sprite);
        }
        for glyph in &batch.polychrome {
            let mut sprite = PolychromeSprite {
                order: 0,
                corner_shape: 0,
                grayscale: false.into(),
                opacity,
                bounds: scale_bounds_with_stack(glyph.bounds + origin, &self.scale_stack),
                content_mask: effective_mask,
                corner_radii: Default::default(),
                tile: glyph.tile,
            };
            let clipped_bounds = if fully_visible {
                sprite.bounds
            } else {
                let clipped = sprite.bounds.intersect(&sprite.content_mask.bounds);
                if clipped.is_empty() {
                    continue;
                }
                clipped
            };
            sprite.order =
                layer_order.unwrap_or_else(|| self.primitive_bounds.insert(clipped_bounds));
            self.polychrome_sprites.push(sprite);
        }
        self.paint_operations
            .push(PaintOperation::PreparedGlyphBatch {
                batch,
                origin,
                content_mask,
                opacity,
                enhance_glyph_edges,
                color_override,
            });
    }

    pub fn replay(&mut self, range: Range<usize>, prev_scene: &Scene) {
        for operation in &prev_scene.paint_operations[range] {
            match operation {
                PaintOperation::Primitive(primitive) => self.insert_primitive(primitive.clone()),
                PaintOperation::AnimatedPath { animation, path } => {
                    self.insert_animated_path(*animation, path.clone());
                }
                PaintOperation::OmittedAnimatedPath => {}
                PaintOperation::BrailleBatch {
                    strips,
                    origin,
                    content_mask,
                    color,
                } => {
                    self.insert_braille_batch(strips.clone(), *origin, *content_mask, *color);
                }
                PaintOperation::PreparedGlyphBatch {
                    batch,
                    origin,
                    content_mask,
                    opacity,
                    enhance_glyph_edges,
                    color_override,
                } => self.insert_prepared_glyph_batch_with_color(
                    batch.clone(),
                    *origin,
                    *content_mask,
                    *opacity,
                    *enhance_glyph_edges,
                    *color_override,
                ),
                PaintOperation::StartLayer(bounds) => self.push_layer(*bounds),
                PaintOperation::EndLayer => self.pop_layer(),
            }
        }
    }

    pub fn finish(&mut self) {
        self.shadows.sort_by_key(|shadow| shadow.order);
        self.quads.sort_by_key(|quad| quad.order);
        self.paths.sort_by_key(|path| path.order);
        self.underlines.sort_by_key(|underline| underline.order);
        self.monochrome_sprites
            .sort_by_key(|sprite| (sprite.order, sprite.tile.texture_id.index));
        self.subpixel_sprites
            .sort_by_key(|sprite| (sprite.order, sprite.tile.texture_id.index));
        self.polychrome_sprites
            .sort_by_key(|sprite| (sprite.order, sprite.tile.texture_id.index));
        self.surfaces.sort_by_key(|surface| surface.order);
        self.backdrop_filters.sort_by_key(|filter| filter.order);
        // Markers normally get distinct, monotonically-increasing orders (children overlap
        // their group bounds and so sort strictly between the start and end). The `!is_start`
        // tiebreak only matters for a degenerate empty group whose start and end tie: it keeps
        // the start (false = 0) ahead of the end (true = 1) so the pair stays well-formed.
        self.filter_boundaries
            .sort_by_key(|boundary| (boundary.order, !boundary.is_start));
    }

    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub fn batches(&self) -> impl Iterator<Item = PrimitiveBatch> + '_ {
        BatchIterator {
            shadows_start: 0,
            shadows_iter: self.shadows.iter().peekable(),
            quads_start: 0,
            quads_iter: self.quads.iter().peekable(),
            paths_start: 0,
            paths_iter: self.paths.iter().peekable(),
            underlines_start: 0,
            underlines_iter: self.underlines.iter().peekable(),
            monochrome_sprites_start: 0,
            monochrome_sprites_iter: self.monochrome_sprites.iter().peekable(),
            subpixel_sprites_start: 0,
            subpixel_sprites_iter: self.subpixel_sprites.iter().peekable(),
            polychrome_sprites_start: 0,
            polychrome_sprites_iter: self.polychrome_sprites.iter().peekable(),
            surfaces_start: 0,
            surfaces_iter: self.surfaces.iter().peekable(),
            backdrop_filters_start: 0,
            backdrop_filters_iter: self.backdrop_filters.iter().peekable(),
            filter_boundaries_start: 0,
            filter_boundaries_iter: self.filter_boundaries.iter().peekable(),
        }
    }
}

/// Packed HSLA transfer representation consumed by renderer uploads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[repr(C)]
pub struct SceneHsla {
    /// Hue, in a range from 0 to 1
    pub(crate) h: f32,
    /// Saturation, in a range from 0 to 1
    pub(crate) s: f32,
    /// Lightness, in a range from 0 to 1
    pub(crate) l: f32,
    /// Alpha, in a range from 0 to 1
    pub(crate) a: f32,
}
impl From<SceneHsla> for crate::Hsla {
    fn from(color: SceneHsla) -> Self {
        Self {
            h: color.h,
            s: color.s,
            l: color.l,
            a: color.a,
        }
    }
}
impl From<crate::Hsla> for SceneHsla {
    fn from(hsla: crate::Hsla) -> Self {
        Self {
            h: hsla.h.rem_euclid(1.0),
            s: hsla.s,
            l: hsla.l,
            a: hsla.a,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Default)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveKind {
    // Lowest discriminant: at an equal order, a content-filter group-start is emitted before
    // the group's own content so the renderer redirects rendering before any child draws.
    FilterBoundaryStart,
    Shadow,
    #[default]
    Quad,
    Path,
    Underline,
    MonochromeSprite,
    SubpixelSprite,
    PolychromeSprite,
    Surface,
    BackdropFilter,
    // Highest discriminant: at an equal order, a group-end is emitted after the group's content
    // so the renderer composites the filtered group only once every child has been drawn.
    FilterBoundaryEnd,
}

pub(crate) enum PaintOperation {
    Primitive(Primitive),
    AnimatedPath {
        animation: crate::AnimatedPathId,
        path: Path<ScaledPixels>,
    },
    OmittedAnimatedPath,
    BrailleBatch {
        strips: Arc<[BrailleStrip]>,
        origin: Point<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        color: crate::Hsla,
    },
    PreparedGlyphBatch {
        batch: Arc<PreparedGlyphBatch>,
        origin: Point<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        opacity: f32,
        enhance_glyph_edges: GlyphEdgeEnhancement,
        color_override: Option<SceneHsla>,
    },
    StartLayer(Bounds<ScaledPixels>),
    EndLayer,
}

pub(crate) struct AnimatedPathSlot {
    pub animation: crate::AnimatedPathId,
    path_id: PathId,
    order: DrawOrder,
    operation: usize,
    transforms: Vec<(f32, Point<ScaledPixels>)>,
}

impl AnimatedPathSlot {
    fn visible_path(&self, path: &Path<ScaledPixels>) -> Option<Path<ScaledPixels>> {
        let mut primitive = Primitive::Path(path.clone());
        apply_scale_to_primitive(&mut primitive, &self.transforms);
        let Primitive::Path(mut path) = primitive else {
            unreachable!()
        };
        if path.clipped_bounds().is_empty() || path.vertices.is_empty() {
            return None;
        }
        path.id = self.path_id;
        path.order = self.order;
        Some(path)
    }
}

#[inline]
fn scale_point_around(
    point: Point<ScaledPixels>,
    pivot: Point<ScaledPixels>,
    scale: f32,
) -> Point<ScaledPixels> {
    Point {
        x: ScaledPixels(pivot.x.0 + (point.x.0 - pivot.x.0) * scale),
        y: ScaledPixels(pivot.y.0 + (point.y.0 - pivot.y.0) * scale),
    }
}

#[inline]
fn scale_bounds_around(
    bounds: Bounds<ScaledPixels>,
    pivot: Point<ScaledPixels>,
    scale: f32,
) -> Bounds<ScaledPixels> {
    Bounds {
        origin: scale_point_around(bounds.origin, pivot, scale),
        size: Size {
            width: ScaledPixels(bounds.size.width.0 * scale),
            height: ScaledPixels(bounds.size.height.0 * scale),
        },
    }
}

#[inline]
fn scale_bounds_with_stack(
    mut bounds: Bounds<ScaledPixels>,
    scale_stack: &[(f32, Point<ScaledPixels>)],
) -> Bounds<ScaledPixels> {
    for &(scale, pivot) in scale_stack.iter().rev() {
        bounds = scale_bounds_around(bounds, pivot, scale);
    }
    bounds
}

#[inline]
fn scale_content_mask(
    mut mask: ContentMask<ScaledPixels>,
    scale_stack: &[(f32, Point<ScaledPixels>)],
) -> ContentMask<ScaledPixels> {
    mask.bounds = scale_bounds_with_stack(mask.bounds, scale_stack);
    mask
}

#[inline]
fn scale_corners(corners: Corners<ScaledPixels>, scale: f32) -> Corners<ScaledPixels> {
    Corners {
        top_left: ScaledPixels(corners.top_left.0 * scale),
        top_right: ScaledPixels(corners.top_right.0 * scale),
        bottom_right: ScaledPixels(corners.bottom_right.0 * scale),
        bottom_left: ScaledPixels(corners.bottom_left.0 * scale),
    }
}

#[inline]
fn scale_edges(edges: Edges<ScaledPixels>, scale: f32) -> Edges<ScaledPixels> {
    Edges {
        top: ScaledPixels(edges.top.0 * scale),
        right: ScaledPixels(edges.right.0 * scale),
        bottom: ScaledPixels(edges.bottom.0 * scale),
        left: ScaledPixels(edges.left.0 * scale),
    }
}

#[inline]
fn scale_matrix_with_stack(
    mut matrix: TransformationMatrix,
    scale_stack: &[(f32, Point<ScaledPixels>)],
) -> TransformationMatrix {
    for &(scale, pivot) in scale_stack.iter().rev() {
        let scale_about_pivot = TransformationMatrix {
            rotation_scale: [[scale, 0.0], [0.0, scale]],
            translation: [pivot.x.0 * (1.0 - scale), pivot.y.0 * (1.0 - scale)],
        };
        matrix = scale_about_pivot.compose(matrix);
    }
    matrix
}

fn apply_scale_to_primitive(
    primitive: &mut Primitive,
    scale_stack: &[(f32, Point<ScaledPixels>)],
) -> Bounds<ScaledPixels> {
    for &(scale, pivot) in scale_stack.iter().rev() {
        match primitive {
            Primitive::Shadow(shadow) => {
                shadow.bounds = scale_bounds_around(shadow.bounds, pivot, scale);
                shadow.element_bounds = scale_bounds_around(shadow.element_bounds, pivot, scale);
                shadow.content_mask.bounds =
                    scale_bounds_around(shadow.content_mask.bounds, pivot, scale);
                shadow.corner_radii = scale_corners(shadow.corner_radii, scale);
                shadow.element_corner_radii = scale_corners(shadow.element_corner_radii, scale);
                shadow.blur_radius = ScaledPixels(shadow.blur_radius.0 * scale);
            }
            Primitive::Quad(quad) => {
                quad.bounds = scale_bounds_around(quad.bounds, pivot, scale);
                quad.content_mask.bounds =
                    scale_bounds_around(quad.content_mask.bounds, pivot, scale);
                quad.corner_radii = scale_corners(quad.corner_radii, scale);
                quad.border_widths = scale_edges(quad.border_widths, scale);
            }
            Primitive::Path(path) => {
                path.bounds = scale_bounds_around(path.bounds, pivot, scale);
                path.content_mask.bounds =
                    scale_bounds_around(path.content_mask.bounds, pivot, scale);
                for vertex in &mut path.vertices {
                    vertex.xy_position = scale_point_around(vertex.xy_position, pivot, scale);
                }
            }
            Primitive::Underline(underline) => {
                underline.bounds = scale_bounds_around(underline.bounds, pivot, scale);
                underline.content_mask.bounds =
                    scale_bounds_around(underline.content_mask.bounds, pivot, scale);
                underline.thickness = ScaledPixels(underline.thickness.0 * scale);
            }
            Primitive::MonochromeSprite(sprite) => {
                sprite.content_mask.bounds =
                    scale_bounds_around(sprite.content_mask.bounds, pivot, scale);
                let scale_about_pivot = TransformationMatrix {
                    rotation_scale: [[scale, 0.0], [0.0, scale]],
                    translation: [pivot.x.0 * (1.0 - scale), pivot.y.0 * (1.0 - scale)],
                };
                sprite.transformation = scale_about_pivot.compose(sprite.transformation);
            }
            Primitive::SubpixelSprite(sprite) => {
                sprite.content_mask.bounds =
                    scale_bounds_around(sprite.content_mask.bounds, pivot, scale);
                let scale_about_pivot = TransformationMatrix {
                    rotation_scale: [[scale, 0.0], [0.0, scale]],
                    translation: [pivot.x.0 * (1.0 - scale), pivot.y.0 * (1.0 - scale)],
                };
                sprite.transformation = scale_about_pivot.compose(sprite.transformation);
            }
            Primitive::PolychromeSprite(sprite) => {
                sprite.bounds = scale_bounds_around(sprite.bounds, pivot, scale);
                sprite.content_mask.bounds =
                    scale_bounds_around(sprite.content_mask.bounds, pivot, scale);
                sprite.corner_radii = scale_corners(sprite.corner_radii, scale);
            }
            Primitive::Surface(surface) => {
                surface.bounds = scale_bounds_around(surface.bounds, pivot, scale);
                surface.content_mask.bounds =
                    scale_bounds_around(surface.content_mask.bounds, pivot, scale);
            }
            Primitive::BackdropFilter(filter) => {
                filter.bounds = scale_bounds_around(filter.bounds, pivot, scale);
                filter.content_mask.bounds =
                    scale_bounds_around(filter.content_mask.bounds, pivot, scale);
                filter.corner_radii = scale_corners(filter.corner_radii, scale);
            }
            Primitive::FilterBoundary(boundary) => {
                boundary.bounds = scale_bounds_around(boundary.bounds, pivot, scale);
                boundary.content_mask.bounds =
                    scale_bounds_around(boundary.content_mask.bounds, pivot, scale);
                boundary.corner_radii = scale_corners(boundary.corner_radii, scale);
            }
        }
    }
    match primitive {
        Primitive::MonochromeSprite(_) | Primitive::SubpixelSprite(_) => {
            scale_bounds_with_stack(*primitive.bounds(), scale_stack)
        }
        _ => *primitive.bounds(),
    }
}

#[derive(Clone)]
#[expect(missing_docs)]
pub enum Primitive {
    Shadow(Shadow),
    Quad(Quad),
    Path(Path<ScaledPixels>),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    SubpixelSprite(SubpixelSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
    BackdropFilter(BackdropFilter),
    FilterBoundary(FilterBoundary),
}

#[expect(missing_docs)]
impl Primitive {
    pub fn bounds(&self) -> &Bounds<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.bounds,
            Primitive::Quad(quad) => &quad.bounds,
            Primitive::Path(path) => &path.bounds,
            Primitive::Underline(underline) => &underline.bounds,
            Primitive::MonochromeSprite(sprite) => &sprite.bounds,
            Primitive::SubpixelSprite(sprite) => &sprite.bounds,
            Primitive::PolychromeSprite(sprite) => &sprite.bounds,
            Primitive::Surface(surface) => &surface.bounds,
            Primitive::BackdropFilter(filter) => &filter.bounds,
            Primitive::FilterBoundary(boundary) => &boundary.bounds,
        }
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::SubpixelSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
            Primitive::BackdropFilter(filter) => &filter.content_mask,
            Primitive::FilterBoundary(boundary) => &boundary.content_mask,
        }
    }
}

#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
struct BatchIterator<'a> {
    shadows_start: usize,
    shadows_iter: Peekable<slice::Iter<'a, Shadow>>,
    quads_start: usize,
    quads_iter: Peekable<slice::Iter<'a, Quad>>,
    paths_start: usize,
    paths_iter: Peekable<slice::Iter<'a, Path<ScaledPixels>>>,
    underlines_start: usize,
    underlines_iter: Peekable<slice::Iter<'a, Underline>>,
    monochrome_sprites_start: usize,
    monochrome_sprites_iter: Peekable<slice::Iter<'a, MonochromeSprite>>,
    subpixel_sprites_start: usize,
    subpixel_sprites_iter: Peekable<slice::Iter<'a, SubpixelSprite>>,
    polychrome_sprites_start: usize,
    polychrome_sprites_iter: Peekable<slice::Iter<'a, PolychromeSprite>>,
    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
    backdrop_filters_start: usize,
    backdrop_filters_iter: Peekable<slice::Iter<'a, BackdropFilter>>,
    filter_boundaries_start: usize,
    filter_boundaries_iter: Peekable<slice::Iter<'a, FilterBoundary>>,
}

impl<'a> Iterator for BatchIterator<'a> {
    type Item = PrimitiveBatch;

    fn next(&mut self) -> Option<Self::Item> {
        let mut orders_and_kinds = [
            (
                self.shadows_iter.peek().map(|s| s.order),
                PrimitiveKind::Shadow,
            ),
            (self.quads_iter.peek().map(|q| q.order), PrimitiveKind::Quad),
            (self.paths_iter.peek().map(|q| q.order), PrimitiveKind::Path),
            (
                self.underlines_iter.peek().map(|u| u.order),
                PrimitiveKind::Underline,
            ),
            (
                self.monochrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::MonochromeSprite,
            ),
            (
                self.subpixel_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::SubpixelSprite,
            ),
            (
                self.polychrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::PolychromeSprite,
            ),
            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
            (
                self.backdrop_filters_iter.peek().map(|f| f.order),
                PrimitiveKind::BackdropFilter,
            ),
            (
                self.filter_boundaries_iter.peek().map(|b| b.order),
                // The same vec yields both start and end markers; the discriminant decides
                // where the next marker sorts relative to draw batches at an equal order
                // (start before content, end after).
                match self.filter_boundaries_iter.peek() {
                    Some(boundary) if boundary.is_start => PrimitiveKind::FilterBoundaryStart,
                    _ => PrimitiveKind::FilterBoundaryEnd,
                },
            ),
        ];
        orders_and_kinds.sort_by_key(|(order, kind)| (order.unwrap_or(u32::MAX), *kind));

        let first = orders_and_kinds[0];
        let second = orders_and_kinds[1];
        let (batch_kind, max_order_and_kind) = if first.0.is_some() {
            (first.1, (second.0.unwrap_or(u32::MAX), second.1))
        } else {
            return None;
        };

        match batch_kind {
            PrimitiveKind::Shadow => {
                let shadows_start = self.shadows_start;
                let mut shadows_end = shadows_start + 1;
                self.shadows_iter.next();
                while self
                    .shadows_iter
                    .next_if(|shadow| (shadow.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    shadows_end += 1;
                }
                self.shadows_start = shadows_end;
                Some(PrimitiveBatch::Shadows(shadows_start..shadows_end))
            }
            PrimitiveKind::Quad => {
                let quads_start = self.quads_start;
                let mut quads_end = quads_start + 1;
                self.quads_iter.next();
                while self
                    .quads_iter
                    .next_if(|quad| (quad.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    quads_end += 1;
                }
                self.quads_start = quads_end;
                Some(PrimitiveBatch::Quads(quads_start..quads_end))
            }
            PrimitiveKind::Path => {
                let paths_start = self.paths_start;
                let mut paths_end = paths_start + 1;
                self.paths_iter.next();
                while self
                    .paths_iter
                    .next_if(|path| (path.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    paths_end += 1;
                }
                self.paths_start = paths_end;
                Some(PrimitiveBatch::Paths(paths_start..paths_end))
            }
            PrimitiveKind::Underline => {
                let underlines_start = self.underlines_start;
                let mut underlines_end = underlines_start + 1;
                self.underlines_iter.next();
                while self
                    .underlines_iter
                    .next_if(|underline| (underline.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    underlines_end += 1;
                }
                self.underlines_start = underlines_end;
                Some(PrimitiveBatch::Underlines(underlines_start..underlines_end))
            }
            PrimitiveKind::MonochromeSprite => {
                let texture_id = self.monochrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.monochrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.monochrome_sprites_iter.next();
                while self
                    .monochrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.monochrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::SubpixelSprite => {
                let texture_id = self.subpixel_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.subpixel_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.subpixel_sprites_iter.next();
                while self
                    .subpixel_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.subpixel_sprites_start = sprites_end;
                Some(PrimitiveBatch::SubpixelSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::PolychromeSprite => {
                let texture_id = self.polychrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.polychrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.polychrome_sprites_iter.next();
                while self
                    .polychrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.polychrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    range: sprites_start..sprites_end,
                })
            }
            PrimitiveKind::Surface => {
                let surfaces_start = self.surfaces_start;
                let mut surfaces_end = surfaces_start + 1;
                self.surfaces_iter.next();
                while self
                    .surfaces_iter
                    .next_if(|surface| (surface.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    surfaces_end += 1;
                }
                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(surfaces_start..surfaces_end))
            }
            PrimitiveKind::BackdropFilter => {
                let backdrop_filters_start = self.backdrop_filters_start;
                let mut backdrop_filters_end = backdrop_filters_start + 1;
                self.backdrop_filters_iter.next();
                while self
                    .backdrop_filters_iter
                    .next_if(|filter| (filter.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    backdrop_filters_end += 1;
                }
                self.backdrop_filters_start = backdrop_filters_end;
                Some(PrimitiveBatch::BackdropFilters(
                    backdrop_filters_start..backdrop_filters_end,
                ))
            }
            // Boundaries are emitted one at a time (never merged) so the renderer can switch
            // render targets at exactly the right point in the batch stream.
            PrimitiveKind::FilterBoundaryStart | PrimitiveKind::FilterBoundaryEnd => {
                let index = self.filter_boundaries_start;
                self.filter_boundaries_iter.next();
                self.filter_boundaries_start = index + 1;
                Some(PrimitiveBatch::FilterBoundary(index))
            }
        }
    }
}

#[derive(Debug)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
#[allow(missing_docs)]
pub enum PrimitiveBatch {
    Shadows(Range<usize>),
    Quads(Range<usize>),
    Paths(Range<usize>),
    Underlines(Range<usize>),
    MonochromeSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    SubpixelSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    PolychromeSprites {
        texture_id: AtlasTextureId,
        range: Range<usize>,
    },
    Surfaces(Range<usize>),
    BackdropFilters(Range<usize>),
    /// A single content-filter group boundary; index into [`Scene::filter_boundaries`]. Read
    /// `is_start` to tell whether this opens the group (switch render target) or closes it
    /// (filter the offscreen target and composite it back).
    FilterBoundary(usize),
}

impl PrimitiveBatch {
    #[expect(missing_docs)]
    pub fn label(&self) -> String {
        match self {
            Self::Shadows(range) => format!("shadows ({})", range.len()),
            Self::Quads(range) => format!("quads ({})", range.len()),
            Self::Paths(range) => format!("paths ({})", range.len()),
            Self::Underlines(range) => format!("underlines ({})", range.len()),
            Self::MonochromeSprites { texture_id, range } => {
                format!(
                    "monochrome sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::SubpixelSprites { texture_id, range } => {
                format!(
                    "subpixel sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::PolychromeSprites { texture_id, range } => {
                format!(
                    "polychrome sprites ({}) on atlas {}",
                    range.len(),
                    texture_id.index
                )
            }
            Self::Surfaces(range) => format!("surfaces ({})", range.len()),
            Self::BackdropFilters(range) => format!("backdrop filters ({})", range.len()),
            Self::FilterBoundary(ix) => format!("filter boundary ({ix})"),
        }
    }
}

/// The contour used for rounded UI rectangles. Circular remains the default.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum CornerShape {
    /// A circular arc at each corner.
    #[default]
    Circular,
    /// Cubic Bézier corners with zero curvature at the straight edges.
    Continuous,
}

impl CornerShape {
    pub(crate) fn for_bounds(
        self,
        bounds: Bounds<crate::Pixels>,
        radii: Corners<crate::Pixels>,
    ) -> u32 {
        // Full-radius shapes denote circles or capsules, not rounded panels.
        let capsule = radii.top_left == radii.top_right
            && radii.top_left == radii.bottom_left
            && radii.top_left == radii.bottom_right
            && radii.top_left >= bounds.size.width.min(bounds.size.height) / 2.0;
        u32::from(self == Self::Continuous && !capsule)
    }
}

/// Up to eight Unicode braille cells sharing one tint and dot size.
pub struct BrailleStrip {
    bounds: Bounds<ScaledPixels>,
    words: [u32; 3],
}

impl BrailleStrip {
    /// Two 32-bit words each hold four Unicode dot patterns.
    pub const CAPACITY: usize = 8;

    /// Pack (dot pattern, snapped width) pairs. Return None for grids that
    /// cannot be encoded exactly; the caller can still draw individual dots.
    pub fn new(offset: u32, height: u32, side: u32, cells: &[(u8, u32)]) -> Option<Self> {
        let base = cells.iter().map(|&(_, width)| width).min()?;
        if cells.len() > Self::CAPACITY
            || !(2..=255).contains(&base)
            || !(4..=255).contains(&height)
            || !(1..=base / 2).contains(&side)
            || side > height / 4
        {
            return None;
        }
        let mut words = [0, 0, base | (height << 16) | (side << 24)];
        let mut width = 0;
        for (i, &(pattern, cell_width)) in cells.iter().enumerate() {
            // Adjacent snapped widths differ by at most one device pixel.
            if cell_width > base + 1 {
                return None;
            }
            words[i / 4] |= u32::from(pattern) << (8 * (i % 4));
            words[2] |= (cell_width - base) << (8 + i);
            width += cell_width;
        }
        Some(Self {
            bounds: Bounds::new(
                point(ScaledPixels(offset as f32), ScaledPixels(0.0)),
                Size::new(ScaledPixels(width as f32), ScaledPixels(height as f32)),
            ),
            words,
        })
    }
}

#[derive(Default, Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Quad {
    pub order: DrawOrder,
    pub border_style: BorderStyle,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub background: Background,
    pub border_color: SceneHsla,
    pub corner_radii: Corners<ScaledPixels>,
    pub border_widths: Edges<ScaledPixels>,
    pub corner_shape: u32,
    // Original ABI padding: two groups of four dot masks and one metric word
    // (base width, wide-column bits, height, dot side). Zero for ordinary quads.
    pub pad: [u32; 3],
}

impl From<Quad> for Primitive {
    fn from(quad: Quad) -> Self {
        Primitive::Quad(quad)
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Underline {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: SceneHsla,
    pub thickness: ScaledPixels,
    pub wavy: PaddedBool32,
}

impl From<Underline> for Primitive {
    fn from(underline: Underline) -> Self {
        Primitive::Underline(underline)
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(C)]
#[expect(missing_docs)]
pub struct Shadow {
    pub order: DrawOrder,
    pub blur_radius: ScaledPixels,
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: SceneHsla,
    pub element_bounds: Bounds<ScaledPixels>,
    pub element_corner_radii: Corners<ScaledPixels>,
    /// 0 = drop shadow (rendered outside the element), 1 = inset shadow (rendered inside).
    pub inset: u32,
    pub corner_shape: u32,
}

impl From<Shadow> for Primitive {
    fn from(shadow: Shadow) -> Self {
        Primitive::Shadow(shadow)
    }
}

/// A backdrop filter blurs (and may otherwise filter) the content already rendered behind
/// `bounds`, compositing the result into a rounded rectangle — the frosted-glass effect.
/// Emitted by [`crate::Window::paint_backdrop_filter`]; produces the CSS `backdrop-filter` effect.
#[derive(Default, Debug, Clone)]
#[expect(missing_docs)]
pub struct BackdropFilter {
    pub order: DrawOrder,
    pub corner_shape: u32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    /// The filter chain applied to the backdrop, in scene (device-pixel) space. Identity filters
    /// are dropped at paint time, so a `BackdropFilter` is only emitted when this is non-empty.
    ///
    /// Inline capacity is 4: a `SmallVec<[ScaledFilter; 4]>` is the same size as capacity 1 here
    /// (the heap repr already occupies that space), so chains up to 4 filters avoid allocating
    /// at no extra struct size.
    pub filters: SmallVec<[ScaledFilter; 4]>,
    /// Element opacity captured at paint time, multiplied into the composited result.
    pub opacity: f32,
}

impl From<BackdropFilter> for Primitive {
    fn from(filter: BackdropFilter) -> Self {
        Primitive::BackdropFilter(filter)
    }
}

/// The start or end marker of a content-filter (`filter`) isolation group. The element's
/// subtree is painted between a matched start/end pair; the renderer redirects that span into
/// an offscreen target, filters it, and composites it back at `bounds`. Produces the CSS
/// `filter` effect (e.g. blurring the element and its children as a single group).
#[derive(Debug, Clone)]
#[expect(missing_docs)]
pub struct FilterBoundary {
    pub order: DrawOrder,
    pub corner_shape: u32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    /// The filter chain applied to the isolated group, in scene (device-pixel) space. Identity
    /// filters are dropped at paint time; rounded clipping may still require isolation.
    /// Inline capacity 4 (same struct size as 1 here — see [`BackdropFilter::filters`]).
    pub filters: SmallVec<[ScaledFilter; 4]>,
    pub opacity: f32,
    /// Clip the isolated group to its rounded bounds when compositing.
    pub clip_rounded: bool,
    /// `true` for the start marker (opens the group), `false` for the end marker (closes it).
    pub is_start: bool,
}

impl From<FilterBoundary> for Primitive {
    fn from(boundary: FilterBoundary) -> Self {
        Primitive::FilterBoundary(boundary)
    }
}

/// The style of a border.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[repr(C)]
pub enum BorderStyle {
    /// A solid border.
    #[default]
    Solid = 0,
    /// A dashed border.
    Dashed = 1,
}

/// A data type representing a 2 dimensional transformation that can be applied to an element.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TransformationMatrix {
    /// 2x2 matrix containing rotation and scale,
    /// stored row-major
    pub rotation_scale: [[f32; 2]; 2],
    /// translation vector
    pub translation: [f32; 2],
}

impl Eq for TransformationMatrix {}

impl TransformationMatrix {
    /// The unit matrix, has no effect.
    pub fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    /// Move the origin by a given point
    pub fn translate(self, point: Point<ScaledPixels>) -> Self {
        self.compose(Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [point.x.0, point.y.0],
        })
    }

    /// Clockwise rotation in radians around the origin
    pub fn rotate(self, angle: Radians) -> Self {
        self.compose(Self {
            rotation_scale: [
                [angle.0.cos(), -angle.0.sin()],
                [angle.0.sin(), angle.0.cos()],
            ],
            translation: [0.0, 0.0],
        })
    }

    /// Scale around the origin
    pub fn scale(self, size: Size<f32>) -> Self {
        self.compose(Self {
            rotation_scale: [[size.width, 0.0], [0.0, size.height]],
            translation: [0.0, 0.0],
        })
    }

    /// Perform matrix multiplication with another transformation
    /// to produce a new transformation that is the result of
    /// applying both transformations: first, `other`, then `self`.
    #[inline]
    pub fn compose(self, other: TransformationMatrix) -> TransformationMatrix {
        if other == Self::unit() {
            return self;
        }
        // Perform matrix multiplication
        TransformationMatrix {
            rotation_scale: [
                [
                    self.rotation_scale[0][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][0],
                    self.rotation_scale[0][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][1],
                ],
                [
                    self.rotation_scale[1][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][0],
                    self.rotation_scale[1][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][1],
                ],
            ],
            translation: [
                self.translation[0]
                    + self.rotation_scale[0][0] * other.translation[0]
                    + self.rotation_scale[0][1] * other.translation[1],
                self.translation[1]
                    + self.rotation_scale[1][0] * other.translation[0]
                    + self.rotation_scale[1][1] * other.translation[1],
            ],
        }
    }

    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {
            for (k, input_cell) in input.iter().enumerate() {
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }
        }
        Point::new(output[0].into(), output[1].into())
    }
}

impl Default for TransformationMatrix {
    fn default() -> Self {
        Self::unit()
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct MonochromeSprite {
    pub order: DrawOrder,
    pub enhance_glyph_edges: u32,
    pub tile: AtlasTile,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: SceneHsla,
    pub transformation: TransformationMatrix,
}

impl From<MonochromeSprite> for Primitive {
    fn from(sprite: MonochromeSprite) -> Self {
        Primitive::MonochromeSprite(sprite)
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct SubpixelSprite {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub tile: AtlasTile,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: SceneHsla,
    pub transformation: TransformationMatrix,
}

impl From<SubpixelSprite> for Primitive {
    fn from(sprite: SubpixelSprite) -> Self {
        Primitive::SubpixelSprite(sprite)
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PolychromeSprite {
    pub order: DrawOrder,
    pub corner_shape: u32,
    pub tile: AtlasTile,
    pub grayscale: PaddedBool32,
    pub opacity: f32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
}

impl From<PolychromeSprite> for Primitive {
    fn from(sprite: PolychromeSprite) -> Self {
        Primitive::PolychromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub struct PaintSurface {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub image_buffer: objc2_core_foundation::CFRetained<objc2_core_video::CVPixelBuffer>,
    pub opacity: f32,
    pub rotation: u32,
    pub sample_size: Size<crate::DevicePixels>,
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "windows"))]
    pub texture: std::sync::Arc<dyn std::any::Any + Send + Sync>,
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "windows"))]
    pub texture_size: Size<crate::DevicePixels>,
}

impl From<PaintSurface> for Primitive {
    fn from(surface: PaintSurface) -> Self {
        Primitive::Surface(surface)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs)]
pub struct PathId(pub usize);

/// A line made up of a series of vertices and control points.
#[derive(Clone, Debug)]
#[expect(missing_docs)]
pub struct Path<P: Clone + Debug + Default + PartialEq> {
    pub id: PathId,
    pub order: DrawOrder,
    pub bounds: Bounds<P>,
    pub content_mask: ContentMask<P>,
    pub vertices: Vec<PathVertex<P>>,
    pub color: Background,
    start: Point<P>,
    current: Point<P>,
    contour_count: usize,
}

impl Path<Pixels> {
    /// Create a new path with the given starting point.
    pub fn new(start: Point<Pixels>) -> Self {
        Self {
            id: PathId(0),
            order: DrawOrder::default(),
            vertices: Vec::new(),
            start,
            current: start,
            bounds: Bounds {
                origin: start,
                size: Default::default(),
            },
            content_mask: Default::default(),
            color: Default::default(),
            contour_count: 0,
        }
    }

    /// Scale this path by the given factor.
    pub fn scale(&self, factor: f32) -> Path<ScaledPixels> {
        Path {
            id: self.id,
            order: self.order,
            bounds: self.bounds.scale(factor),
            content_mask: self.content_mask.scale(factor),
            vertices: self
                .vertices
                .iter()
                .map(|vertex| vertex.scale(factor))
                .collect(),
            start: self.start.map(|start| start.scale(factor)),
            current: self.current.scale(factor),
            contour_count: self.contour_count,
            color: self.color,
        }
    }

    /// Move the start, current point to the given point.
    pub fn move_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        self.start = to;
        self.current = to;
    }

    /// Draw a straight line from the current point to the given point.
    pub fn line_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }
        self.current = to;
    }

    /// Draw a curve from the current point to the given point, using the given control point.
    pub fn curve_to(&mut self, to: Point<Pixels>, ctrl: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }

        self.push_triangle(
            (self.current, ctrl, to),
            (point(0., 0.), point(0.5, 0.), point(1., 1.)),
        );
        self.current = to;
    }

    /// Push a triangle to the Path.
    pub fn push_triangle(
        &mut self,
        xy: (Point<Pixels>, Point<Pixels>, Point<Pixels>),
        st: (Point<f32>, Point<f32>, Point<f32>),
    ) {
        self.bounds = self
            .bounds
            .union(&Bounds {
                origin: xy.0,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.1,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.2,
                size: Default::default(),
            });

        self.vertices.push(PathVertex {
            xy_position: xy.0,
            st_position: st.0,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.1,
            st_position: st.1,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.2,
            st_position: st.2,
            content_mask: Default::default(),
        });
    }
}

impl<T> Path<T>
where
    T: Clone + Debug + Default + PartialEq + PartialOrd + Add<T, Output = T> + Sub<Output = T>,
{
    #[allow(unused)]
    #[expect(missing_docs)]
    pub fn clipped_bounds(&self) -> Bounds<T> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
}

impl From<Path<ScaledPixels>> for Primitive {
    fn from(path: Path<ScaledPixels>) -> Self {
        Primitive::Path(path)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathVertex<P: Clone + Debug + Default + PartialEq> {
    pub xy_position: Point<P>,
    pub st_position: Point<f32>,
    pub content_mask: ContentMask<P>,
}

#[expect(missing_docs)]
impl PathVertex<Pixels> {
    pub fn scale(&self, factor: f32) -> PathVertex<ScaledPixels> {
        PathVertex {
            xy_position: self.xy_position.scale(factor),
            st_position: self.st_position,
            content_mask: self.content_mask.scale(factor),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::PreparedMonochromeGlyph;
    use crate::{AtlasTextureKind, DevicePixels, Point, Size, TileId};

    fn sp(value: f32) -> ScaledPixels {
        ScaledPixels(value)
    }

    /// All test primitives cover the same region so the bounds tree assigns strictly
    /// increasing orders in insertion order — making the expected batch order deterministic.
    fn full_bounds() -> Bounds<ScaledPixels> {
        Bounds {
            origin: Point {
                x: sp(0.0),
                y: sp(0.0),
            },
            size: Size {
                width: sp(100.0),
                height: sp(100.0),
            },
        }
    }

    fn mask() -> ContentMask<ScaledPixels> {
        ContentMask {
            bounds: full_bounds(),
        }
    }

    #[test]
    fn continuous_corners_preserve_circles_and_capsules() {
        use crate::{point, px, size};
        for (width, height, radius, expected) in [
            (100.0, 60.0, 12.0, 1),
            (24.0, 24.0, 12.0, 0),
            (100.0, 24.0, 12.0, 0),
            (24.0, 100.0, 1000.0, 0),
        ] {
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(width), px(height)));
            let radii = Corners::all(px(radius));
            assert_eq!(CornerShape::Continuous.for_bounds(bounds, radii), expected);
            assert_eq!(CornerShape::default().for_bounds(bounds, radii), 0);
        }
    }

    fn quad() -> Quad {
        Quad {
            bounds: full_bounds(),
            content_mask: mask(),
            ..Default::default()
        }
    }

    /// A 100x100 quad whose bounds don't overlap `full_bounds()` (used to exercise the
    /// order-reuse path: non-overlapping content reuses low draw-orders).
    fn detached_quad() -> Quad {
        let bounds = Bounds {
            origin: Point {
                x: sp(200.0),
                y: sp(200.0),
            },
            size: Size {
                width: sp(100.0),
                height: sp(100.0),
            },
        };
        Quad {
            bounds,
            content_mask: ContentMask { bounds },
            ..Default::default()
        }
    }

    fn boundary(is_start: bool) -> FilterBoundary {
        FilterBoundary {
            order: 0,
            corner_shape: 0,
            bounds: full_bounds(),
            content_mask: mask(),
            corner_radii: Corners::default(),
            filters: smallvec::smallvec![ScaledFilter::Blur(sp(8.0))],
            opacity: 1.0,
            clip_rounded: false,
            is_start,
        }
    }

    fn backdrop() -> BackdropFilter {
        BackdropFilter {
            bounds: full_bounds(),
            content_mask: mask(),
            corner_radii: Corners::default(),
            filters: smallvec::smallvec![ScaledFilter::Blur(sp(20.0))],
            opacity: 1.0,
            ..Default::default()
        }
    }

    fn prepared_monochrome_glyph(bounds: Bounds<ScaledPixels>) -> PreparedMonochromeGlyph {
        PreparedMonochromeGlyph {
            bounds,
            color: crate::Hsla::default().into(),
            tile: AtlasTile {
                texture_id: AtlasTextureId {
                    index: 0,
                    kind: AtlasTextureKind::Monochrome,
                },
                tile_id: TileId(1),
                padding: 0,
                bounds: Bounds {
                    origin: Point::default(),
                    size: Size {
                        width: DevicePixels(8),
                        height: DevicePixels(16),
                    },
                },
            },
        }
    }

    fn batch_kinds(scene: &mut Scene) -> Vec<&'static str> {
        scene.finish();
        scene
            .batches()
            .map(|batch| match batch {
                PrimitiveBatch::Quads(_) => "quad",
                PrimitiveBatch::BackdropFilters(_) => "backdrop",
                PrimitiveBatch::FilterBoundary(ix) => {
                    if scene.filter_boundaries[ix].is_start {
                        "start"
                    } else {
                        "end"
                    }
                }
                _ => "other",
            })
            .collect()
    }

    #[test]
    fn content_filter_group_brackets_its_children() {
        let mut scene = Scene::default();
        // Background painted before the filtered element.
        scene.insert_primitive(quad());
        // A content-filtered element: start marker, its child, end marker.
        scene.insert_primitive(boundary(true));
        scene.insert_primitive(quad());
        scene.insert_primitive(boundary(false));

        // The start must precede the group's child and the end must follow it, so the
        // renderer can redirect rendering for exactly the group's span.
        assert_eq!(
            batch_kinds(&mut scene),
            vec!["quad", "start", "quad", "end"]
        );
    }

    // Note: this validates only the *scene ordering* of nested filter boundaries (start/child/
    // end interleaving), not that a renderer actually isolates both levels — that depends on the
    // backend's group-texture pool (see MAX_FILTER_DEPTH) and is exercised by the `blur` example.
    #[test]
    fn nested_content_filters_emit_well_nested_ordering() {
        let mut scene = Scene::default();
        scene.insert_primitive(boundary(true)); // outer start
        scene.insert_primitive(quad()); // outer child
        scene.insert_primitive(boundary(true)); // inner start
        scene.insert_primitive(quad()); // inner child
        scene.insert_primitive(boundary(false)); // inner end
        scene.insert_primitive(boundary(false)); // outer end

        assert_eq!(
            batch_kinds(&mut scene),
            vec!["start", "quad", "start", "quad", "end", "end"]
        );
    }

    #[test]
    fn content_after_a_filter_group_sorts_above_it() {
        let mut scene = Scene::default();
        // A content-filtered element: start marker, its child, end marker.
        scene.insert_primitive(boundary(true));
        scene.insert_primitive(quad());
        scene.insert_primitive(boundary(false));
        // A sibling painted after the group that does NOT overlap it. Without the close-time
        // order-floor it would reuse the lowest order, tie with the start marker, and be swept
        // into the group (start, quad, quad, end); it must instead sort after the end marker.
        scene.insert_primitive(detached_quad());

        assert_eq!(
            batch_kinds(&mut scene),
            vec!["start", "quad", "end", "quad"]
        );
    }

    #[test]
    fn backdrop_filter_sorts_before_a_later_overlapping_quad() {
        let mut scene = Scene::default();
        // Content behind the frosted panel.
        scene.insert_primitive(quad());
        // The panel: its backdrop snapshot, then its (translucent) background quad on top.
        scene.insert_primitive(backdrop());
        scene.insert_primitive(quad());

        assert_eq!(batch_kinds(&mut scene), vec!["quad", "backdrop", "quad"]);
    }

    #[test]
    fn prepared_glyph_batch_preserves_layer_order_and_replay() {
        let mut scene = Scene::default();
        scene.push_layer(full_bounds());
        let batch = Arc::new(PreparedGlyphBatch {
            monochrome: vec![
                prepared_monochrome_glyph(full_bounds()),
                prepared_monochrome_glyph(full_bounds()),
                prepared_monochrome_glyph(detached_quad().bounds),
            ],
            ..Default::default()
        });
        scene.insert_prepared_glyph_batch(
            batch,
            Point::default(),
            mask(),
            1.0,
            GlyphEdgeEnhancement::DarkBackground,
        );
        scene.pop_layer();

        assert_eq!(scene.monochrome_sprites.len(), 2);
        assert_eq!(scene.len(), 3);
        let paint_range = 0..scene.len();
        let mut replayed = Scene::default();
        replayed.replay(paint_range, &scene);
        assert_eq!(replayed.monochrome_sprites.len(), 2);
        assert_eq!(
            replayed.monochrome_sprites[0].order,
            scene.monochrome_sprites[0].order
        );
        assert_eq!(
            replayed.monochrome_sprites[0].enhance_glyph_edges,
            u32::from(GlyphEdgeEnhancement::DarkBackground)
        );
    }

    #[test]
    fn prepared_glyph_batch_recolors_monochrome_and_subpixel_sprites() {
        let mut scene = Scene::default();
        let glyph = prepared_monochrome_glyph(full_bounds());
        let batch = Arc::new(PreparedGlyphBatch {
            monochrome: vec![glyph],
            subpixel: vec![glyph],
            ..Default::default()
        });
        let recolored = crate::hsla(0.25, 0.6, 0.4, 0.8).into();
        scene.insert_prepared_glyph_batch_with_color(
            batch,
            Point::default(),
            mask(),
            0.5,
            GlyphEdgeEnhancement::LightBackground,
            Some(recolored),
        );

        let expected = SceneHsla {
            a: recolored.a * 0.5,
            ..recolored
        };
        assert_eq!(scene.monochrome_sprites[0].color, expected);
        assert_eq!(scene.subpixel_sprites[0].color, expected);

        let mut replayed = Scene::default();
        replayed.replay(0..scene.len(), &scene);
        assert_eq!(replayed.monochrome_sprites[0].color, expected);
        assert_eq!(replayed.subpixel_sprites[0].color, expected);
    }

    #[test]
    fn cached_batch_bounds_recheck_translation_and_clipping() {
        let glyph = prepared_monochrome_glyph(full_bounds());
        let batch = Arc::new(PreparedGlyphBatch {
            monochrome: vec![glyph],
            subpixel: vec![glyph],
            polychrome: vec![crate::window::PreparedPolychromeGlyph {
                bounds: glyph.bounds,
                tile: glyph.tile,
            }],
            ..Default::default()
        });
        for layer in [false, true] {
            for x in [0.0, 50.0, 100.0, -50.0] {
                let mut scene = Scene::default();
                if layer {
                    scene.push_layer(full_bounds());
                }
                let origin = point(sp(x), sp(0.0));
                scene.insert_prepared_glyph_batch(
                    batch.clone(),
                    origin,
                    mask(),
                    0.5,
                    GlyphEdgeEnhancement::None,
                );
                let expected = if x == 100.0 {
                    vec![]
                } else {
                    vec![full_bounds() + origin]
                };
                assert_eq!(
                    scene
                        .monochrome_sprites
                        .iter()
                        .map(|s| s.bounds)
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(
                    scene
                        .subpixel_sprites
                        .iter()
                        .map(|s| s.bounds)
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(
                    scene
                        .polychrome_sprites
                        .iter()
                        .map(|s| s.bounds)
                        .collect::<Vec<_>>(),
                    expected
                );
            }
        }
    }

    #[test]
    fn prepared_glyph_colors_preserve_wrapped_hue_and_live_opacity() {
        for (hue, expected_hue) in [(-0.25, 0.75), (2.25, 0.25)] {
            let mut glyph = prepared_monochrome_glyph(full_bounds());
            glyph.color = crate::Hsla {
                h: hue,
                s: 0.5,
                l: 0.25,
                a: 0.8,
            }
            .into();
            let batch = Arc::new(PreparedGlyphBatch {
                monochrome: vec![glyph],
                subpixel: vec![glyph],
                ..Default::default()
            });
            for (opacity, alpha) in [(-0.5, 0.0), (0.25, 0.2), (1.5, 0.8)] {
                let mut scene = Scene::default();
                scene.push_layer(full_bounds());
                scene.insert_prepared_glyph_batch(
                    batch.clone(),
                    Point::default(),
                    mask(),
                    opacity,
                    GlyphEdgeEnhancement::None,
                );
                let expected = vec![SceneHsla {
                    h: expected_hue,
                    s: 0.5,
                    l: 0.25,
                    a: alpha,
                }];
                assert_eq!(
                    scene
                        .monochrome_sprites
                        .iter()
                        .map(|s| s.color)
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(
                    scene
                        .subpixel_sprites
                        .iter()
                        .map(|s| s.color)
                        .collect::<Vec<_>>(),
                    expected
                );
            }
        }
    }
}
