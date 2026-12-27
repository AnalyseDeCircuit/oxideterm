// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::window::PreparedGlyphBatch;
use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, Edges, HitboxId, Hsla,
    NativeViewId, Path, PathTiles, Pixels, Point, Radians, ScaledPixels, Size, TimedTransformation,
    bounds_tree::BoundsTree,
};
use smallvec::SmallVec;
use std::{
    collections::VecDeque, fmt::Debug, iter::Peekable, ops::Range, rc::Rc, slice, time::Duration,
};

#[cfg(all(test, feature = "bench"))]
mod benchmarks;

use crate::{ScaledFilter, point};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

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

impl PaddedBool32 {
    /// The wrapped boolean.
    pub fn as_bool(self) -> bool {
        self.0 != 0
    }
}

struct Layer {
    /// Index of the layer's `StartLayer` in the scene's paint operations.
    start: usize,
    primitives: SmallVec<[Range<usize>; 1]>,
    bounds: Bounds<ScaledPixels>,
    max_kind: PrimitiveKind,
    max_shared_kind: PrimitiveKind,
    /// Whether a native view was painted in the layer, which then can't be
    /// drawn as one: what was painted after the view has to cover it.
    has_native_view: bool,
}

#[derive(Default)]
#[expect(missing_docs)]
pub struct Scene {
    pub(crate) paint_operations: Vec<PaintOperation>,
    pub(crate) animated_paths: Vec<AnimatedPathSlot>,
    retained_path_scene_id: Option<u64>,
    visibility_groups: Vec<VisibilityGroup>,
    primitive_bounds: BoundsTree,
    layer_stack: Vec<usize>,
    layers: VecDeque<Layer>,
    next_path_id: usize,
    scale_stack: Vec<(f32, Point<ScaledPixels>)>,
    pub shadows: Vec<Shadow>,
    pub quads: Vec<Quad>,
    pub paths: Vec<PaintedPath>,
    pub underlines: Vec<Underline>,
    pub monochrome_sprites: Vec<MonochromeSprite>,
    pub subpixel_sprites: Vec<SubpixelSprite>,
    pub polychrome_sprites: Vec<PolychromeSprite>,
    pub surfaces: Vec<PaintSurface>,
    pub backdrop_filters: Vec<BackdropFilter>,
    pub filter_boundaries: Vec<FilterBoundary>,
    pub native_views: Vec<PaintNativeView>,
    animations: Vec<SpriteAnimation>,
}

#[expect(missing_docs)]
impl Scene {
    pub fn clear(&mut self) {
        self.paint_operations.clear();
        self.animated_paths.clear();
        self.visibility_groups.clear();
        self.retained_path_scene_id = None;
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.next_path_id = 0;
        self.scale_stack.clear();
        self.layers.clear();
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
        self.native_views.clear();
        self.animations.clear();
    }

    /// Inserts a sprite that [`Self::advance_animations`] keeps moving. The
    /// sprite's color is taken as its color before the animation's alpha.
    pub(crate) fn insert_animated_sprite(
        &mut self,
        mut sprite: MonochromeSprite,
        mut animation: SpriteAnimation,
    ) {
        sprite.enhance_glyph_edges = SpriteAnimationId::encode(self.animations.len());
        animation.base_color = sprite.color.into();
        if self.try_insert_primitive(sprite.into()) {
            self.animations.push(animation);
        }
    }

    /// How long the window may wait between presents of this scene while only
    /// its animations need a frame: `None` when nothing in it animates, and
    /// zero when an animation wants every frame.
    pub(crate) fn animation_frame_interval(&self) -> Option<Duration> {
        self.animations
            .iter()
            .map(|animation| {
                animation
                    .transformation
                    .min_frame_interval()
                    .unwrap_or_default()
            })
            .min()
    }

    /// Moves every animated sprite to its pose at `elapsed` time on the app's
    /// synced animation clock, without the scene being rebuilt.
    pub(crate) fn advance_animations(&mut self, elapsed: Duration) {
        for animation in &self.animations {
            let Some(sprite) = self.monochrome_sprites.get_mut(animation.sprite_index) else {
                continue;
            };
            let pose = animation.transformation.at(elapsed);
            sprite.transformation = pose.into_matrix(animation.center, animation.scale_factor);
            sprite.color = animation.base_color.opacity(pose.alpha_factor()).into();
        }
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

    // OxideTerm: a deferred layer cannot straddle a filter or cached batch.
    // Keep its matching pop, but submit later contents in paint order.
    fn flush_layers(&mut self) {
        if self.layers.is_empty() {
            return;
        }
        self.layer_stack.fill(usize::MAX);
        self.submit_layers();
    }

    fn submit_layers(&mut self) {
        let operations = std::mem::take(&mut self.paint_operations);
        while let Some(layer) = self.layers.pop_front() {
            self.insert_layer(layer, &operations);
        }
        self.paint_operations = operations;
    }

    pub fn raise_order_floor(&mut self) {
        self.flush_layers();
        self.primitive_bounds.raise_floor();
    }

    // Isolate the group's orders, including cached glyphs and paths, without
    // allocating a texture. Replay must assign new orders in the new scene.
    pub(crate) fn begin_visibility(&mut self, hidden: Arc<AtomicBool>) {
        self.raise_order_floor();
        self.visibility_groups.push(VisibilityGroup {
            orders: self.primitive_bounds.order_floor()..u32::MAX,
            hidden: hidden.clone(),
            masks: SmallVec::new(),
        });
        self.paint_operations
            .push(PaintOperation::BeginVisibility(hidden));
    }

    pub(crate) fn end_visibility(&mut self) {
        self.raise_order_floor();
        if let Some(group) = self
            .visibility_groups
            .iter_mut()
            .rev()
            .find(|group| group.orders.end == u32::MAX)
        {
            group.orders.end = self.primitive_bounds.order_floor();
        }
        self.paint_operations.push(PaintOperation::EndVisibility);
    }

    pub(crate) fn visibility_changed(&mut self, hidden: &Arc<AtomicBool>) -> bool {
        if !self
            .visibility_groups
            .iter()
            .any(|g| Arc::ptr_eq(&g.hidden, hidden))
        {
            return false;
        }
        self.sync_visibility();
        // Retained instance buffers contain the old clip masks.
        self.retained_path_scene_id = None;
        true
    }

    // Opaque quads are also drawn outside the batch iterator, and path tile
    // offsets depend on every preceding path. Preserve both streams verbatim
    // and clip only the overlay, including its prepared glyphs. Replay uses
    // the original, unmasked operations. Restore nested masks inside out.
    fn sync_visibility(&mut self) {
        for index in (0..self.visibility_groups.len()).rev() {
            if !self.visibility_groups[index].masks.is_empty() {
                self.clip_overlay(index, false);
            }
        }
        for index in 0..self.visibility_groups.len() {
            if self.visibility_groups[index].hidden.load(Ordering::Relaxed) {
                self.clip_overlay(index, true);
            }
        }
    }

    fn clip_overlay(&mut self, index: usize, hide: bool) {
        let group = &mut self.visibility_groups[index];
        // Finalized primitive arrays are sorted by draw order. Avoid scanning
        // the viewport on a blink; the common case has one quad and one glyph.
        macro_rules! clip {
            ($items:expr, $($field:ident).+) => {{
                let items = &mut $items;
                let start = items.partition_point(|item| item.order < group.orders.start);
                for item in items[start..].iter_mut().take_while(|item| item.order < group.orders.end) {
                    let bounds = &mut item.$($field).+.bounds;
                    if hide {
                        group.masks.push(std::mem::take(bounds));
                    } else if let Some(original) = group.masks.pop() {
                        *bounds = original;
                    }
                }
            }};
        }
        clip!(self.quads, content_mask);
        clip!(self.paths, paint.content_mask);
        clip!(self.underlines, content_mask);
        clip!(self.shadows, content_mask);
        clip!(self.monochrome_sprites, content_mask);
        clip!(self.subpixel_sprites, content_mask);
        clip!(self.polychrome_sprites, content_mask);
        if hide {
            group.masks.reverse();
        }
    }

    pub fn push_layer(&mut self) {
        self.layer_stack.push(self.layers.len());
        self.layers.push_back(Layer {
            start: self.paint_operations.len(),
            primitives: SmallVec::new(),
            bounds: Bounds::default(),
            max_kind: PrimitiveKind::Shadow,
            max_shared_kind: PrimitiveKind::NativeView,
            has_native_view: false,
        });
        self.paint_operations.push(PaintOperation::StartLayer(None));
    }

    pub fn pop_layer(&mut self) {
        let layer = self
            .layer_stack
            .pop()
            .and_then(|index| self.layers.get(index));
        // A layer whose primitives fill everything after its start has no
        // nested layers, so replaying it can insert them all with these bounds.
        if let Some(layer) = layer
            && !layer.has_native_view
            && layer.primitives.as_slice() == [layer.start + 1..self.paint_operations.len()]
        {
            self.paint_operations[layer.start] = PaintOperation::StartLayer(Some(LayerBounds {
                bounds: layer.bounds,
                max_kind: layer.max_kind,
                max_shared_kind: layer.max_shared_kind,
            }));
        }
        if self.layer_stack.is_empty() {
            self.submit_layers();
        }
        self.paint_operations.push(PaintOperation::EndLayer);
    }

    fn insert_layer(&mut self, layer: Layer, paint_operations: &[PaintOperation]) {
        if layer.primitives.is_empty() {
            return;
        }
        if layer.has_native_view {
            self.insert_layer_around_native_views(layer, paint_operations);
            return;
        }
        let order =
            self.primitive_bounds
                .insert(layer.bounds, layer.max_kind, layer.max_shared_kind);
        for range in layer.primitives {
            for operation in &paint_operations[range] {
                if let PaintOperation::Primitive(primitive) = operation {
                    self.push_primitive(primitive, order);
                }
            }
        }
    }

    /// Inserts a layer that a native view was painted in.
    ///
    /// A layer's primitives share one place in the drawing order, where they
    /// are drawn by kind and not in the order they were painted. A native
    /// view erases what is drawn before it, so the layer is inserted in parts:
    /// what was painted before each view, the view, and what was painted after.
    fn insert_layer_around_native_views(
        &mut self,
        layer: Layer,
        paint_operations: &[PaintOperation],
    ) {
        let mut part = Vec::new();
        for index in layer.primitives.into_iter().flatten() {
            let PaintOperation::Primitive(primitive) = &paint_operations[index] else {
                continue;
            };
            if primitive.kind() == PrimitiveKind::NativeView {
                self.insert_layer_part(&part);
                part.clear();
                self.insert_layer_part(&[primitive]);
            } else {
                part.push(primitive);
            }
        }
        self.insert_layer_part(&part);
    }

    fn insert_layer_part(&mut self, primitives: &[&Primitive]) {
        let Some(first) = primitives.first() else {
            return;
        };
        let mut bounds = first.clipped_bounds();
        let mut max_kind = PrimitiveKind::Shadow;
        let mut max_shared_kind = PrimitiveKind::NativeView;
        for primitive in primitives {
            let kind = primitive.kind();
            bounds = bounds.join(&primitive.clipped_bounds());
            max_kind = max_kind.max(kind);
            max_shared_kind = max_shared_kind.min(kind.max_shared_kind());
        }
        let order = self
            .primitive_bounds
            .insert(bounds, max_kind, max_shared_kind);
        for primitive in primitives {
            self.push_primitive(primitive, order);
        }
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        self.try_insert_primitive(primitive.into());
    }

    /// Returns whether the primitive was kept, rather than clipped away.
    fn try_insert_primitive(&mut self, mut primitive: Primitive) -> bool {
        let original = (!self.scale_stack.is_empty()).then(|| primitive.clone());
        let boundary = matches!(primitive, Primitive::FilterBoundary(_));
        if boundary || original.is_some() || matches!(primitive, Primitive::BackdropFilter(_)) {
            self.flush_layers();
        }
        if original.is_some() {
            apply_scale_to_primitive(&mut primitive, &self.scale_stack);
        }
        if boundary {
            self.primitive_bounds.raise_floor();
            let order = self.primitive_bounds.insert(
                *primitive.bounds(),
                primitive.kind(),
                PrimitiveKind::FilterBoundaryStart,
            );
            self.push_primitive(&primitive, order);
            self.primitive_bounds.raise_floor();
            self.paint_operations
                .push(PaintOperation::Primitive(original.unwrap_or(primitive)));
            return true;
        }
        let clipped_bounds = primitive.clipped_bounds();
        if clipped_bounds.is_empty() {
            return false;
        }

        let kind = primitive.kind();
        // A flushed layer stays on the stack only to balance its eventual pop.
        if let Some(layer) = self
            .layer_stack
            .last()
            .and_then(|&index| self.layers.get_mut(index))
        {
            layer.bounds = layer.bounds.join(&clipped_bounds);
            layer.max_kind = layer.max_kind.max(kind);
            layer.max_shared_kind = layer.max_shared_kind.min(kind.max_shared_kind());
            layer.has_native_view |= kind == PrimitiveKind::NativeView;
            let index = self.paint_operations.len();
            match layer.primitives.last_mut() {
                Some(range) if range.end == index => range.end += 1,
                _ => layer.primitives.push(index..index + 1),
            }
        } else {
            let order = self
                .primitive_bounds
                .insert(clipped_bounds, kind, kind.max_shared_kind());
            self.push_primitive(&primitive, order);
        }
        self.paint_operations
            .push(PaintOperation::Primitive(original.unwrap_or(primitive)));
        true
    }

    fn push_primitive(&mut self, primitive: &Primitive, order: DrawOrder) {
        match primitive {
            Primitive::Shadow(shadow) => self.shadows.push(Shadow { order, ..*shadow }),
            Primitive::Quad(quad) => self.quads.push(Quad { order, ..*quad }),
            Primitive::Path(path) => {
                let mut path = path.clone();
                path.order = order;
                path.id = PathId(self.next_path_id);
                self.next_path_id += 1;
                self.paths.push(path);
            }
            Primitive::Underline(underline) => self.underlines.push(Underline {
                order,
                ..*underline
            }),
            Primitive::MonochromeSprite(sprite) => self
                .monochrome_sprites
                .push(MonochromeSprite { order, ..*sprite }),
            Primitive::SubpixelSprite(sprite) => self
                .subpixel_sprites
                .push(SubpixelSprite { order, ..*sprite }),
            Primitive::PolychromeSprite(sprite) => self
                .polychrome_sprites
                .push(PolychromeSprite { order, ..*sprite }),
            Primitive::Surface(surface) => {
                let mut surface = surface.clone();
                surface.order = order;
                self.surfaces.push(surface);
            }
            Primitive::BackdropFilter(filter) => self.backdrop_filters.push(BackdropFilter {
                order,
                ..filter.clone()
            }),
            Primitive::FilterBoundary(boundary) => self.filter_boundaries.push(FilterBoundary {
                order,
                ..boundary.clone()
            }),
            Primitive::NativeView(native_view) => self.native_views.push(PaintNativeView {
                order,
                ..*native_view
            }),
        }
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
        path: PaintedPath,
    ) -> bool {
        let transforms = self.scale_stack.clone();
        let order_bounds = scale_bounds_with_stack(path.paint.content_mask.bounds, &transforms);
        if order_bounds.is_empty() {
            return false;
        }
        // Split all enclosing layers here. Reusing their order after this path
        // would sort later quads before it, even after popping a nested layer.
        self.flush_layers();
        self.primitive_bounds.raise_floor();
        let order = self.primitive_bounds.insert(
            order_bounds,
            PrimitiveKind::Path,
            PrimitiveKind::FilterBoundaryStart,
        );
        self.primitive_bounds.raise_floor();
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

    pub(crate) fn update_animated_path(&mut self, index: usize, path: Option<PaintedPath>) {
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
            self.flush_layers();
            let order =
                self.primitive_bounds
                    .insert(clipped, PrimitiveKind::Quad, PrimitiveKind::Quad);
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
        self.flush_layers();
        let effective_mask = scale_content_mask(content_mask, &self.scale_stack);
        let fully_visible = batch.bounds().is_some_and(|bounds| {
            let bounds = scale_bounds_with_stack(bounds + origin, &self.scale_stack);
            bounds.intersect(&effective_mask.bounds) == bounds
        });
        let glyph_opacity = opacity.clamp(0.0, 1.0);
        // A homogeneous run draws in insertion order (stable atlas sort).
        // Grouping its bounds is conservative for all subsequent primitives.
        let group = if fully_visible
            && self.scale_stack.is_empty()
            && batch.polychrome.is_empty()
            && !self
                .visibility_groups
                .iter()
                .any(|g| g.orders.end == u32::MAX)
        {
            let (glyphs, kind, start) = if batch.subpixel.is_empty() {
                (
                    &batch.monochrome,
                    PrimitiveKind::MonochromeSprite,
                    self.monochrome_sprites.len(),
                )
            } else {
                (
                    &batch.subpixel,
                    PrimitiveKind::SubpixelSprite,
                    self.subpixel_sprites.len(),
                )
            };
            (glyphs.len() >= 4
                && (batch.monochrome.is_empty() || batch.subpixel.is_empty())
                && glyphs
                    .iter()
                    .all(|g| g.tile.texture_id == glyphs[0].tile.texture_id))
            .then(|| {
                (
                    start,
                    self.primitive_bounds.insert(
                        batch.bounds().unwrap() + origin,
                        kind,
                        kind.max_shared_kind(),
                    ),
                )
            })
        } else {
            None
        };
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
            sprite.order = group.map_or_else(
                || {
                    self.primitive_bounds.insert(
                        clipped_bounds,
                        PrimitiveKind::MonochromeSprite,
                        PrimitiveKind::MonochromeSprite.max_shared_kind(),
                    )
                },
                |(_, order)| order,
            );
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
            sprite.order = group.map_or_else(
                || {
                    self.primitive_bounds.insert(
                        clipped_bounds,
                        PrimitiveKind::SubpixelSprite,
                        PrimitiveKind::SubpixelSprite.max_shared_kind(),
                    )
                },
                |(_, order)| order,
            );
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
            sprite.order = self.primitive_bounds.insert(
                clipped_bounds,
                PrimitiveKind::PolychromeSprite,
                PrimitiveKind::PolychromeSprite.max_shared_kind(),
            );
            self.polychrome_sprites.push(sprite);
        }
        self.paint_operations
            .push(PaintOperation::PreparedGlyphBatch {
                instance_start: group.map(|(start, _)| start),
                batch,
                origin,
                content_mask,
                opacity,
                enhance_glyph_edges,
                color_override,
            });
    }

    pub fn replay(&mut self, range: Range<usize>, prev_scene: &Scene) {
        let mut operations = &prev_scene.paint_operations[range];
        self.paint_operations.reserve(operations.len());
        while let [operation, rest @ ..] = operations {
            if matches!(operation, PaintOperation::StartLayer(Some(_)))
                && let Some(consumed) =
                    self.try_replay_flat_layer(operations, &prev_scene.animations)
            {
                operations = &operations[consumed..];
                continue;
            }
            operations = rest;
            match operation {
                PaintOperation::Primitive(primitive) => {
                    // Animation ids index the scene they were inserted into.
                    if let Primitive::MonochromeSprite(sprite) = primitive
                        && let Some(animation) =
                            prev_scene.animations.get(sprite.animation_id().0 as usize)
                    {
                        self.insert_animated_sprite(*sprite, *animation);
                    } else {
                        self.insert_primitive(primitive.clone());
                    }
                }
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
                    instance_start,
                    batch,
                    origin,
                    content_mask,
                    opacity,
                    enhance_glyph_edges,
                    color_override,
                } => {
                    if let Some(start) = *instance_start
                        && self.scale_stack.is_empty()
                        && !self
                            .visibility_groups
                            .iter()
                            .any(|g| g.orders.end == u32::MAX)
                    {
                        // Reuse expanded instances, not an extra per-pane texture
                        // or a duplicate glyph buffer. Only draw order is local.
                        self.flush_layers();
                        let bounds = batch.bounds().unwrap() + *origin;
                        let next = if batch.subpixel.is_empty() {
                            let kind = PrimitiveKind::MonochromeSprite;
                            let order =
                                self.primitive_bounds
                                    .insert(bounds, kind, kind.max_shared_kind());
                            let next = self.monochrome_sprites.len();
                            let src = &prev_scene.monochrome_sprites
                                [start..start + batch.monochrome.len()];
                            self.monochrome_sprites.extend_from_slice(src);
                            if src[0].order != order {
                                for sprite in &mut self.monochrome_sprites[next..] {
                                    sprite.order = order;
                                }
                            }
                            next
                        } else {
                            let kind = PrimitiveKind::SubpixelSprite;
                            let order =
                                self.primitive_bounds
                                    .insert(bounds, kind, kind.max_shared_kind());
                            let next = self.subpixel_sprites.len();
                            let src =
                                &prev_scene.subpixel_sprites[start..start + batch.subpixel.len()];
                            self.subpixel_sprites.extend_from_slice(src);
                            if src[0].order != order {
                                for sprite in &mut self.subpixel_sprites[next..] {
                                    sprite.order = order;
                                }
                            }
                            next
                        };
                        self.paint_operations
                            .push(PaintOperation::PreparedGlyphBatch {
                                instance_start: Some(next),
                                batch: batch.clone(),
                                origin: *origin,
                                content_mask: *content_mask,
                                opacity: *opacity,
                                enhance_glyph_edges: *enhance_glyph_edges,
                                color_override: *color_override,
                            });
                    } else {
                        self.insert_prepared_glyph_batch_with_color(
                            batch.clone(),
                            *origin,
                            *content_mask,
                            *opacity,
                            *enhance_glyph_edges,
                            *color_override,
                        );
                    }
                }
                PaintOperation::BeginVisibility(hidden) => self.begin_visibility(hidden.clone()),
                PaintOperation::EndVisibility => self.end_visibility(),
                PaintOperation::StartLayer(_) => self.push_layer(),
                PaintOperation::EndLayer => self.pop_layer(),
            }
        }
    }

    /// Replays a layer without nested layers in one insertion when it is at
    /// the top level, returning how many operations it consumed.
    ///
    /// `operations` starts at the layer's `StartLayer`.
    fn try_replay_flat_layer(
        &mut self,
        operations: &[PaintOperation],
        prev_animations: &[SpriteAnimation],
    ) -> Option<usize> {
        if !self.layer_stack.is_empty() || !self.scale_stack.is_empty() {
            return None;
        }
        let [PaintOperation::StartLayer(Some(layer_bounds)), body @ ..] = operations else {
            return None;
        };
        // Animated sprites have to be registered with this scene.
        let is_animated = |primitive: &Primitive| {
            matches!(primitive, Primitive::MonochromeSprite(sprite)
                if prev_animations.get(sprite.animation_id().0 as usize).is_some())
        };
        let end = body.iter().position(|operation| {
            !matches!(operation, PaintOperation::Primitive(primitive) if !is_animated(primitive))
        })?;
        let (primitives, [PaintOperation::EndLayer, ..]) = body.split_at(end) else {
            return None;
        };
        if !primitives.is_empty() {
            let order = self.primitive_bounds.insert(
                layer_bounds.bounds,
                layer_bounds.max_kind,
                layer_bounds.max_shared_kind,
            );
            for operation in primitives {
                if let PaintOperation::Primitive(primitive) = operation {
                    self.push_primitive(primitive, order);
                }
            }
        }
        let consumed = end + 2;
        self.paint_operations
            .extend(operations[..consumed].iter().cloned());
        Some(consumed)
    }

    pub fn finish(&mut self) {
        debug_assert!(self.layer_stack.is_empty(), "unbalanced scene layers");
        let keys = &mut Vec::new();
        sort_in_place(&mut self.shadows, keys, |shadow| (shadow.order, 0));
        sort_in_place(&mut self.quads, keys, |quad| (quad.order, 0));
        self.paths.sort_by_key(|path| path.order);
        sort_in_place(&mut self.underlines, keys, |underline| (underline.order, 0));
        if sort_in_place(&mut self.monochrome_sprites, keys, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        }) {
            self.remap_instances(keys, false);
        }
        if sort_in_place(&mut self.subpixel_sprites, keys, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        }) {
            self.remap_instances(keys, true);
        }
        sort_in_place(&mut self.polychrome_sprites, keys, |sprite| {
            (sprite.order, sprite.tile.texture_id.index)
        });
        self.surfaces.sort_by_key(|surface| surface.order);
        self.backdrop_filters.sort_by_key(|filter| filter.order);
        self.filter_boundaries
            .sort_by_key(|boundary| (boundary.order, !boundary.is_start));
        self.native_views
            .sort_by_key(|native_view| native_view.order);
        self.keep_first_painted_native_views();
        self.sync_visibility();

        // Sorting moved the sprites, so animations learn where theirs ended up.
        if !self.animations.is_empty() {
            for (index, sprite) in self.monochrome_sprites.iter().enumerate() {
                if let Some(animation) = self.animations.get_mut(sprite.animation_id().0 as usize) {
                    animation.sprite_index = index;
                }
            }
        }
    }

    /// Drops every occurrence of a native view but the one painted first,
    /// because a platform view can only be in one place.
    ///
    /// That is the occurrence whose hitbox takes the view's mouse input. It
    /// isn't always the first in the drawing order, which depends on what each
    /// occurrence overlaps.
    fn keep_first_painted_native_views(&mut self) {
        let native_views = &self.native_views;
        let is_repeated = native_views.iter().enumerate().any(|(index, native_view)| {
            native_views[..index]
                .iter()
                .any(|earlier| earlier.id == native_view.id)
        });
        if !is_repeated {
            return;
        }
        let mut first_painted: Vec<(NativeViewId, HitboxId)> = Vec::new();
        for operation in &self.paint_operations {
            if let PaintOperation::Primitive(Primitive::NativeView(native_view)) = operation
                && !first_painted.iter().any(|(id, _)| *id == native_view.id)
            {
                first_painted.push((native_view.id, native_view.hitbox_id));
            }
        }
        self.native_views
            .retain(|native_view| first_painted.contains(&(native_view.id, native_view.hitbox_id)));
    }

    fn remap_instances(&mut self, keys: &[(u64, u32)], subpixel: bool) {
        for op in &mut self.paint_operations {
            if let PaintOperation::PreparedGlyphBatch {
                batch,
                instance_start: Some(start),
                ..
            } = op
                && subpixel != batch.subpixel.is_empty()
            {
                *start = keys[*start].0 as usize;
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
            native_views_start: 0,
            native_views_iter: self.native_views.iter().peekable(),
        }
    }
}

/// Sorts small `(key, index)` pairs instead of the primitives themselves, then moves each
/// primitive into place once. Primitives are large, so a comparison sort that shuffles them
/// directly spends most of its time copying. Ties keep insertion order, as `sort_by_key`
/// does, because the index is part of what is sorted.
fn sort_in_place<T: Copy>(
    primitives: &mut [T],
    keys: &mut Vec<(u64, u32)>,
    key: impl Fn(&T) -> (u32, u32),
) -> bool {
    if primitives.is_sorted_by_key(&key) {
        return false;
    }
    keys.clear();
    keys.extend(primitives.iter().enumerate().map(|(index, primitive)| {
        let (major, minor) = key(primitive);
        ((major as u64) << 32 | minor as u64, index as u32)
    }));
    keys.sort_unstable();

    // The sort key is dead; retain the inverse permutation in its storage.
    for target in 0..keys.len() {
        let source = keys[target].1 as usize;
        keys[source].0 = target as u64;
    }

    // `keys[target].1` is the source index for `target`. Follow each cycle of that
    // permutation, marking visited slots by pointing them at themselves.
    for start in 0..primitives.len() {
        if keys[start].1 as usize == start {
            continue;
        }
        let displaced = primitives[start];
        let mut target = start;
        loop {
            let source = keys[target].1 as usize;
            keys[target].1 = target as u32;
            if source == start {
                primitives[target] = displaced;
                break;
            }
            primitives[target] = primitives[source];
            target = source;
        }
    }
    true
}

/// The depth step between consecutive quads in a frame with `quad_count` quads.
pub fn quad_depth_scale(quad_count: usize) -> f32 {
    let denominator = (quad_count.min((1 << 24) - 1) + 1).next_power_of_two();
    1.0 / denominator as f32
}

/// Maps a quad's index in [`Scene::quads`] to depth, with greater values closer.
pub fn quad_depth(quad_id: u32, scale: f32) -> f32 {
    ((quad_id + 1) as f32 * scale).min(1.0)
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
    NativeView,
    BackdropFilter,
    // Highest discriminant: at an equal order, a group-end is emitted after the group's content
    // so the renderer composites the filtered group only once every child has been drawn.
    FilterBoundaryEnd,
}

impl PrimitiveKind {
    /// We guarantee that overlapping primitives are drawn in paint order.
    /// But, to improve GPU draw batching, the renderer sorts primitives that
    /// share a draw order by kind, then by atlas texture, and only then in
    /// paint order. So, a primitive can only share the draw order of the
    /// topmost primitive it overlaps if that primitive's kind is at most the
    /// one returned here. Otherwise, it needs a new draw order.
    fn max_shared_kind(self) -> Self {
        match self {
            Self::MonochromeSprite => Self::Underline,
            Self::SubpixelSprite => Self::MonochromeSprite,
            Self::PolychromeSprite => Self::SubpixelSprite,
            kind => kind,
        }
    }
}

#[derive(Clone)]
pub(crate) struct LayerBounds {
    bounds: Bounds<ScaledPixels>,
    max_kind: PrimitiveKind,
    max_shared_kind: PrimitiveKind,
}

#[derive(Clone)]
pub(crate) enum PaintOperation {
    BeginVisibility(Arc<AtomicBool>),
    EndVisibility,
    Primitive(Primitive),
    AnimatedPath {
        animation: crate::AnimatedPathId,
        path: PaintedPath,
    },
    OmittedAnimatedPath,
    BrailleBatch {
        strips: Arc<[BrailleStrip]>,
        origin: Point<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        color: crate::Hsla,
    },
    PreparedGlyphBatch {
        instance_start: Option<usize>,
        batch: Arc<PreparedGlyphBatch>,
        origin: Point<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        opacity: f32,
        enhance_glyph_edges: GlyphEdgeEnhancement,
        color_override: Option<SceneHsla>,
    },
    StartLayer(Option<LayerBounds>),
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
    fn visible_path(&self, path: &PaintedPath) -> Option<PaintedPath> {
        let mut primitive = Primitive::Path(path.clone());
        apply_scale_to_primitive(&mut primitive, &self.transforms);
        let Primitive::Path(mut path) = primitive else {
            unreachable!()
        };
        if path.tile_count() == 0 {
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
                path.scale_around(pivot, scale);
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
            Primitive::NativeView(view) => {
                view.bounds = scale_bounds_around(view.bounds, pivot, scale);
                view.content_mask.bounds =
                    scale_bounds_around(view.content_mask.bounds, pivot, scale);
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
    Path(PaintedPath),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    SubpixelSprite(SubpixelSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
    BackdropFilter(BackdropFilter),
    FilterBoundary(FilterBoundary),
    NativeView(PaintNativeView),
}

#[expect(missing_docs)]
impl Primitive {
    pub(crate) fn kind(&self) -> PrimitiveKind {
        match self {
            Primitive::Shadow(_) => PrimitiveKind::Shadow,
            Primitive::Quad(_) => PrimitiveKind::Quad,
            Primitive::Path(_) => PrimitiveKind::Path,
            Primitive::Underline(_) => PrimitiveKind::Underline,
            Primitive::MonochromeSprite(_) => PrimitiveKind::MonochromeSprite,
            Primitive::SubpixelSprite(_) => PrimitiveKind::SubpixelSprite,
            Primitive::PolychromeSprite(_) => PrimitiveKind::PolychromeSprite,
            Primitive::Surface(_) => PrimitiveKind::Surface,
            Primitive::BackdropFilter(_) => PrimitiveKind::BackdropFilter,
            Primitive::FilterBoundary(b) if b.is_start => PrimitiveKind::FilterBoundaryStart,
            Primitive::FilterBoundary(_) => PrimitiveKind::FilterBoundaryEnd,
            Primitive::NativeView(_) => PrimitiveKind::NativeView,
        }
    }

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
            Primitive::NativeView(native_view) => &native_view.bounds,
        }
    }

    fn transformation(&self) -> TransformationMatrix {
        match self {
            Primitive::MonochromeSprite(sprite) => sprite.transformation,
            Primitive::SubpixelSprite(sprite) => sprite.transformation,
            _ => TransformationMatrix::unit(),
        }
    }

    fn clipped_bounds(&self) -> Bounds<ScaledPixels> {
        self.transformation()
            .transform_bounds(*self.bounds())
            .intersect(&self.content_mask().bounds)
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.paint.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::SubpixelSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
            Primitive::BackdropFilter(filter) => &filter.content_mask,
            Primitive::FilterBoundary(boundary) => &boundary.content_mask,
            Primitive::NativeView(native_view) => &native_view.content_mask,
        }
    }
}

struct VisibilityGroup {
    orders: Range<DrawOrder>,
    hidden: Arc<AtomicBool>,
    masks: SmallVec<[Bounds<ScaledPixels>; 2]>,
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
    paths_iter: Peekable<slice::Iter<'a, PaintedPath>>,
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
    native_views_start: usize,
    native_views_iter: Peekable<slice::Iter<'a, PaintNativeView>>,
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
            (
                self.paths_iter.peek().map(|path| path.order),
                PrimitiveKind::Path,
            ),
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
            (
                self.native_views_iter
                    .peek()
                    .map(|native_view| native_view.order),
                PrimitiveKind::NativeView,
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
            PrimitiveKind::NativeView => {
                let native_views_start = self.native_views_start;
                let mut native_views_end = native_views_start + 1;
                self.native_views_iter.next();
                while self
                    .native_views_iter
                    .next_if(|native_view| (native_view.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    native_views_end += 1;
                }
                self.native_views_start = native_views_end;
                Some(PrimitiveBatch::NativeViews(
                    native_views_start..native_views_end,
                ))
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
    NativeViews(Range<usize>),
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
            Self::NativeViews(range) => format!("native views ({})", range.len()),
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

    /// The smallest bounds that contain `bounds` once it is transformed.
    pub(crate) fn transform_bounds(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        if *self == Self::unit() {
            return bounds;
        }
        let [[xx, xy], [yx, yy]] = self.rotation_scale;
        let [translate_x, translate_y] = self.translation;
        let corners = [
            bounds.origin,
            bounds.top_right(),
            bounds.bottom_left(),
            bounds.bottom_right(),
        ]
        .map(|corner| {
            Point::new(
                ScaledPixels(xx * corner.x.0 + xy * corner.y.0 + translate_x),
                ScaledPixels(yx * corner.x.0 + yy * corner.y.0 + translate_y),
            )
        });
        let [first, rest @ ..] = corners;
        let top_left = rest.iter().fold(first, |min, corner| min.min(corner));
        let bottom_right = rest.iter().fold(first, |max, corner| max.max(corner));
        Bounds::from_corners(top_left, bottom_right)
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

/// Refers to an animation of the scene a sprite is inserted into.
///
/// A single `u32` so it fits the sprite's existing padding and leaves the
/// instance layout unchanged on every backend; renderers ignore it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct SpriteAnimationId(u32);

impl MonochromeSprite {
    /// Identifies the animation without including the coverage adjustment bits.
    pub fn animation_id(&self) -> SpriteAnimationId {
        SpriteAnimationId((self.enhance_glyph_edges >> 2).wrapping_sub(1))
    }
}

impl SpriteAnimationId {
    // OxideTerm: the low two bits remain glyph flags in all three shader ABIs.
    fn encode(index: usize) -> u32 {
        assert!(index < (u32::MAX >> 2) as usize);
        ((index as u32) + 1) << 2
    }

    /// No animation.
    pub const NONE: Self = Self(u32::MAX);
}

impl Default for SpriteAnimationId {
    fn default() -> Self {
        Self::NONE
    }
}

/// A [`TimedTransformation`] the window applies to a sprite right before
/// every present, so the scene can be presented again without being redrawn.
#[derive(Copy, Clone, Debug)]
pub(crate) struct SpriteAnimation {
    transformation: TimedTransformation,
    center: Point<Pixels>,
    scale_factor: f32,
    base_color: Hsla,
    sprite_index: usize,
}

impl SpriteAnimation {
    pub(crate) fn new(
        transformation: TimedTransformation,
        center: Point<Pixels>,
        scale_factor: f32,
    ) -> Self {
        Self {
            transformation,
            center,
            scale_factor,
            base_color: Hsla::default(),
            sprite_index: usize::MAX,
        }
    }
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

/// A native view whose shared-resource lock must survive retained scene replay.
#[cfg(target_os = "windows")]
pub struct LeasedTexture<T> {
    /// The exact renderer-specific shader resource.
    pub view: T,
    /// Dropped only after the scene stops sampling the resource.
    pub lease: Box<dyn std::any::Any + Send + Sync>,
}

/// Owns a reusable producer slot while a scene or command buffer reads it.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub trait SurfaceLease: std::fmt::Debug + Send + Sync {
    /// Request an alternate presentation after an import or submission failure.
    fn failed(&self);
}

#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub struct PaintSurface {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub image_buffer: objc2_core_foundation::CFRetained<objc2_core_video::CVPixelBuffer>,
    /// May own a producer slot independently of the CoreVideo allocation.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub surface_lease: Option<std::sync::Arc<dyn SurfaceLease>>,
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

/// Where a platform view shows through the scene.
///
/// The view sits beneath the window's rendered content, so the renderer
/// erases everything painted earlier within these bounds, and everything
/// painted later covers the view. The view is therefore treated as opaque.
#[derive(Clone, Copy, Debug)]
pub struct PaintNativeView {
    /// The view's position among the scene's other primitives.
    pub order: DrawOrder,
    /// The view these bounds belong to.
    pub id: NativeViewId,
    /// The hitbox that decides whether a mouse position reaches the view.
    pub hitbox_id: HitboxId,
    /// Where the view is laid out, before clipping.
    pub bounds: Bounds<ScaledPixels>,
    /// The clip applied to the view.
    pub content_mask: ContentMask<ScaledPixels>,
    /// The color to show where the view has not caught up with these bounds,
    /// or a transparent color for none.
    pub background: Hsla,
}

impl From<PaintNativeView> for Primitive {
    fn from(native_view: PaintNativeView) -> Self {
        Primitive::NativeView(native_view)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathCurve {
    pub p0: Point<f32>,
    pub p1: Point<f32>,
    pub a: Point<f32>,
    pub b: Point<f32>,
    pub sign: f32,
    pub pad: u32, // align to 8 bytes
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathPaint {
    /// The path's bounds, in device pixels.
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Background,
    pub even_odd: PaddedBool32,
    pub pad: u32, // align to 8 bytes
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
#[expect(missing_docs)]
pub struct PathTile {
    pub paint: u32,
    pub curve_start: u32,
    pub curve_count: u32,
    pub backdrop: i32,
    pub top_left: Point<f32>,
    pub bottom_right: Point<f32>,
    pub reference: Point<f32>,
    pub curves_top_left: Point<f32>,
    pub curves_bottom_right: Point<f32>,
}

#[derive(Clone, Debug)]
#[expect(missing_docs)]
pub struct PaintedPath {
    pub id: PathId,
    source: Path,
    scale: f32,
    pub(crate) order: DrawOrder,
    bounds: Bounds<ScaledPixels>,
    tiles: Rc<PathTiles>,
    pub(crate) paint: PathPaint,
}

#[expect(missing_docs)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PathId(pub usize);

#[expect(missing_docs)]
impl PaintedPath {
    /// Bins `path` into tiles, to be filled with `color` within `content_mask`.
    pub fn new(
        path: Path,
        scale_factor: f32,
        content_mask: ContentMask<Pixels>,
        color: Background,
    ) -> Self {
        let content_mask = content_mask.scale(scale_factor);
        let mut tiles = path.bin(scale_factor);
        tiles.retain_visible(content_mask.bounds);
        let paint = PathPaint {
            bounds: tiles.bounds(),
            content_mask,
            color,
            even_odd: path.even_odd().into(),
            pad: 0,
        };
        Self {
            order: 0,
            id: PathId(0),
            source: path,
            scale: scale_factor,
            bounds: tiles.painted_bounds(),
            tiles: Rc::new(tiles),
            paint,
        }
    }

    fn scale_around(&mut self, pivot: Point<ScaledPixels>, scale: f32) {
        self.paint.content_mask.bounds =
            scale_bounds_around(self.paint.content_mask.bounds, pivot, scale);
        let pivot = point(pivot.x.0 / self.scale, pivot.y.0 / self.scale);
        self.source.transform_around(pivot, scale, point(0., 0.));
        let mut tiles = self.source.bin(self.scale);
        tiles.retain_visible(self.paint.content_mask.bounds);
        self.bounds = tiles.painted_bounds();
        self.paint.bounds = tiles.bounds();
        self.tiles = Rc::new(tiles);
    }

    /// Unclipped geometry and paint for the retained cursor renderer.
    pub fn outline(&self) -> (&Path, f32, &PathPaint) {
        (&self.source, self.scale, &self.paint)
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.tiles().len()
    }

    /// Unpacked path data for backends that encode their own GPU transfer records.
    pub fn tile_data(&self) -> (&PathPaint, &[PathCurve], &[PathTile]) {
        (&self.paint, self.tiles.curves(), self.tiles.tiles())
    }

    pub fn append_to(
        &self,
        paints: &mut Vec<PathPaint>,
        curves: &mut Vec<PathCurve>,
        tiles: &mut Vec<PathTile>,
    ) {
        let paint_index = paints.len() as u32;
        let curve_start = curves.len() as u32;
        paints.push(self.paint);
        curves.extend_from_slice(self.tiles.curves());
        tiles.extend(self.tiles.tiles().iter().map(|tile| PathTile {
            paint: paint_index,
            curve_start: curve_start + tile.curve_start,
            ..*tile
        }));
    }
}

impl From<PaintedPath> for Primitive {
    fn from(path: PaintedPath) -> Self {
        Primitive::Path(path)
    }
}

#[cfg(test)]
mod upstream_tests {
    use super::*;
    use crate::{point, size};

    fn square(x: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(0.)),
            size: size(ScaledPixels(10.), ScaledPixels(10.)),
        }
    }

    fn quad(x: f32) -> Quad {
        Quad {
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            ..Default::default()
        }
    }

    fn underline(x: f32) -> Underline {
        Underline {
            order: 0,
            pad: 0,
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            color: Hsla::default().into(),
            thickness: ScaledPixels(1.),
            wavy: false.into(),
        }
    }

    fn batch_labels(scene: &mut Scene) -> Vec<String> {
        scene.finish();
        scene.batches().map(|batch| batch.label()).collect()
    }

    #[test]
    fn a_native_view_in_a_layer_is_covered_by_what_the_layer_paints_after_it() {
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(quad(0.));
        scene.insert_primitive(PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id: HitboxId::placeholder(),
            bounds: square(0.),
            content_mask: ContentMask { bounds: square(0.) },
            background: Hsla::default(),
        });
        scene.insert_primitive(quad(0.));
        // A quad beside the view shares nothing with it, so it isn't held back.
        scene.insert_primitive(quad(20.));
        scene.pop_layer();
        assert_eq!(
            batch_labels(&mut scene),
            ["quads (1)", "native views (1)", "quads (2)"]
        );
    }

    #[test]
    fn a_native_view_painted_twice_is_kept_where_it_was_painted_first() {
        let native_view = |hitbox_id: HitboxId, x: f32| PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(1),
            hitbox_id,
            bounds: square(x),
            content_mask: ContentMask { bounds: square(x) },
            background: Hsla::default(),
        };
        let first_hitbox = HitboxId::placeholder();
        let second_hitbox = first_hitbox.next();
        let mut scene = Scene::default();
        // The quad can't be drawn with the underline it covers, so the first
        // occurrence, painted over both, is drawn after the second, which
        // overlaps nothing.
        scene.insert_primitive(underline(0.));
        scene.insert_primitive(quad(0.));
        scene.insert_primitive(native_view(first_hitbox, 0.));
        scene.insert_primitive(native_view(second_hitbox, 20.));
        scene.finish();

        let shown = scene
            .native_views
            .iter()
            .map(|native_view| native_view.bounds)
            .collect::<Vec<_>>();
        assert_eq!(shown, [square(0.)]);
    }

    #[test]
    fn layers_are_drawn_in_paint_order() {
        // A quad painted after a layer goes above it.
        let mut scene = Scene::default();
        scene.insert_primitive(quad(0.));
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.insert_primitive(underline(5.));
        scene.pop_layer();
        scene.insert_primitive(quad(5.));
        assert_eq!(
            batch_labels(&mut scene),
            ["quads (1)", "underlines (2)", "quads (1)"]
        );

        // A partial replay cannot consume the end of a layer outside its range.
        for split in [3, scene.paint_operations.len()] {
            let mut replay = Scene::default();
            replay.replay(0..split, &scene);
            replay.replay(split..scene.paint_operations.len(), &scene);
            assert_eq!(
                batch_labels(&mut replay),
                ["quads (1)", "underlines (2)", "quads (1)"]
            );
        }

        // A layer goes above the layer painted before it.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.pop_layer();
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (1)", "quads (1)"]);
    }

    #[test]
    fn nested_layers_are_drawn_above_their_parents() {
        // A layer has one draw order, so what it paints after a nested layer
        // still goes below that layer.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        scene.insert_primitive(underline(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (2)", "quads (1)"]);

        // The same holds when the nested layer shares its parent's order.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.insert_primitive(quad(0.));
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        scene.insert_primitive(quad(8.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["quads (3)"]);
        assert_eq!(
            scene
                .quads
                .iter()
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>(),
            [square(0.), square(8.), square(5.)]
        );

        // A layer goes above the layers nested in the layer before it.
        let mut scene = Scene::default();
        scene.push_layer();
        scene.push_layer();
        scene.insert_primitive(underline(0.));
        scene.pop_layer();
        scene.pop_layer();
        scene.push_layer();
        scene.insert_primitive(quad(5.));
        scene.pop_layer();
        assert_eq!(batch_labels(&mut scene), ["underlines (1)", "quads (1)"]);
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
        // The boundary submits the layer before its matching pop.
        scene.push_layer();
        // Background painted before the filtered element.
        scene.insert_primitive(quad());
        // A content-filtered element: start marker, its child, end marker.
        scene.insert_primitive(boundary(true));
        scene.insert_primitive(quad());
        scene.insert_primitive(boundary(false));
        scene.pop_layer();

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
    fn retained_visibility_clips_only_the_overlay_after_replay() {
        let hidden = Arc::new(AtomicBool::new(false));
        let mut scene = Scene::default();
        scene.insert_primitive(quad());
        scene.begin_visibility(hidden.clone());
        scene.insert_primitive(quad());
        scene.end_visibility();
        scene.insert_primitive(detached_quad());
        scene.finish();

        let mut replayed = Scene::default();
        replayed.replay(0..scene.len(), &scene);
        replayed.finish();
        for frame in [&mut scene, &mut replayed] {
            hidden.store(true, Ordering::Relaxed);
            assert!(frame.visibility_changed(&hidden));
            assert_eq!(frame.quads[0].content_mask.bounds, full_bounds());
            assert_eq!(frame.quads[1].content_mask.bounds, Bounds::default());
            assert_eq!(frame.quads[2].content_mask.bounds, detached_quad().bounds);
            hidden.store(false, Ordering::Relaxed);
            assert!(frame.visibility_changed(&hidden));
            assert_eq!(frame.quads[1].content_mask.bounds, full_bounds());
        }
    }

    #[test]
    fn prepared_glyph_batch_preserves_layer_order_and_replay() {
        let mut scene = Scene::default();
        scene.push_layer();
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
    fn prepared_glyph_batch_replay_uses_sorted_source_and_new_layer_order() {
        let mut scene = Scene::default();
        for (x, atlas) in [(0., 2), (50., 1)] {
            let mut bounds = full_bounds();
            bounds.size.width = sp(8.);
            let mut glyph = prepared_monochrome_glyph(bounds);
            glyph.tile.texture_id.index = atlas;
            scene.insert_prepared_glyph_batch(
                Arc::new(PreparedGlyphBatch {
                    monochrome: vec![glyph; 4],
                    ..Default::default()
                }),
                point(sp(x), sp(0.)),
                mask(),
                0.5,
                GlyphEdgeEnhancement::None,
            );
        }
        scene.finish();
        assert_eq!(scene.monochrome_sprites[0].tile.texture_id.index, 1);
        let mut replayed = Scene::default();
        replayed.raise_order_floor();
        replayed.raise_order_floor();
        replayed.replay(0..1, &scene);
        assert_eq!(
            replayed
                .monochrome_sprites
                .iter()
                .map(|s| s.tile.texture_id.index)
                .collect::<Vec<_>>(),
            [2; 4]
        );
        assert_eq!(replayed.monochrome_sprites[0].bounds.origin.x, sp(0.));
        assert!(replayed.monochrome_sprites[0].order > scene.monochrome_sprites[4].order);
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
                    scene.push_layer();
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
                scene.push_layer();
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
