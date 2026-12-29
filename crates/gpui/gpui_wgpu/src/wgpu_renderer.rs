// OxideTerm vendor modification: preserve virtual-adapter metadata for render policy.
// OxideTerm modification: coordinate non-blocking device-loss recovery across windows.
// OxideTerm modification: use product-owned font rendering environment variables.
// OxideTerm modification: retain GPU commands between bounded path animation frames.
mod retained_scene;
use crate::{CompositorGpuHint, DeviceErrorState, WgpuAtlas, WgpuContext, WgpuDeviceRequirements};
use anyhow::{Context as _, Result};
use bytemuck::{Pod, Zeroable};
use gpui::{
    AtlasTextureId, AtlasTextureKind, AtlasTile, BackdropFilter, Background, BorderStyle, Bounds,
    Corners, DevicePixels, Edges, FilterBoundary, GpuSpecs, LinearColorStop, MonochromeSprite,
    PaintedPath, PolychromeSprite, PrimitiveBatch, Quad, ScaledFilter, ScaledPixels,
    ScaledTerminalPostProcessFilter, Scene, SceneHsla, Shadow, Size, SubpixelSprite,
    TransformationMatrix, Underline, get_gamma_correction_ratios, quad_depth, quad_depth_scale,
};
use gpui_util::collections::FxHashMap;
use log::warn;
use retained_scene::{RetainedScene, simple_path};

/// The largest blur radius in a scene-space filter chain, in device pixels — used to size the
/// blur kernel and the dilated region the blur passes are scissored to.
///
/// The `match` is exhaustive on purpose: adding a [`ScaledFilter`] variant breaks it here,
/// forcing this backend to handle (or deliberately ignore) the new filter rather than silently
/// dropping it.
fn max_blur_radius(filters: &[ScaledFilter]) -> f32 {
    filters.iter().fold(0.0, |acc, filter| match filter {
        ScaledFilter::Blur(radius) => acc.max(radius.0),
        ScaledFilter::TerminalPostProcess(_) => acc,
    })
}

fn terminal_post_process_filter(
    filters: &[ScaledFilter],
) -> Option<ScaledTerminalPostProcessFilter> {
    filters.iter().rev().find_map(|filter| match filter {
        ScaledFilter::TerminalPostProcess(post) => Some(*post),
        ScaledFilter::Blur(_) => None,
    })
}
#[cfg(not(target_family = "wasm"))]
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use smallvec::SmallVec;
use std::cell::{Ref, RefCell};
use std::num::NonZeroU64;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
#[cfg(not(target_family = "wasm"))]
use std::time::{Duration, Instant};

const MAX_INSTANCE_BUFFER_SIZE: u64 = 256 * 1024 * 1024;
const DEFAULT_INSTANCE_DATA_SIZE: u64 = 256 * 1024;

const INSTANCE_TEXTURE_TEXEL_SIZE: u64 = 16;

/// Shader variant for backends with storage buffer support.
const STORAGE_BUFFER_SHADERS: &str = concat!(
    include_str!("shaders.wgsl"),
    include_str!("shaders_storage.wgsl"),
);

/// Shader variant for adapters without storage buffers (WebGL2 and some OpenGL ES drivers).
const WEBGL_SHADERS: &str = concat!(
    include_str!("shaders.wgsl"),
    include_str!("shaders_webgl.wgsl"),
);

/// Subpixel text rendering requires dual-source blending, so it gets its own variants.
const SUBPIXEL_STORAGE_BUFFER_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("shaders.wgsl"),
    include_str!("shaders_storage.wgsl"),
    include_str!("shaders_subpixel.wgsl"),
);

const SUBPIXEL_WEBGL_SHADERS: &str = concat!(
    "enable dual_source_blending;\n",
    include_str!("shaders.wgsl"),
    include_str!("shaders_webgl.wgsl"),
    include_str!("shaders_subpixel.wgsl"),
);

fn least_common_multiple(left: u64, right: u64) -> u64 {
    let mut first = left;
    let mut second = right;
    while second != 0 {
        let remainder = first % second;
        first = second;
        second = remainder;
    }
    left / first * right
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct GlobalParams {
    viewport_size: [f32; 2],
    path_paint_base: u32,
    path_curve_base: u32,
    depth_scale: f32,
    quad_count: u32,
    premultiplied_alpha: u32,
    pad: u32,
}

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

struct DepthTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct PodBounds {
    origin: [f32; 2],
    size: [f32; 2],
}

impl From<Bounds<ScaledPixels>> for PodBounds {
    fn from(bounds: Bounds<ScaledPixels>) -> Self {
        Self {
            origin: [bounds.origin.x.0, bounds.origin.y.0],
            size: [bounds.size.width.0, bounds.size.height.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SurfaceParams {
    bounds: PodBounds,
    content_mask: PodBounds,
    opacity: f32,
    rotation: u32,
    sample_size: [f32; 2],
}

/// Uniform passed to the blur pipelines. The same struct drives the downsample, separable
/// gaussian, and composite passes; fields not relevant to a given pass are left zero.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct BlurParams {
    /// Composite target rectangle, in device pixels (composite pass only).
    bounds: PodBounds,
    /// Clip rectangle, in device pixels (composite pass only).
    content_mask: PodBounds,
    /// Rounded-corner radii (tl, tr, br, bl), in device pixels (composite pass only).
    corner_radii: [f32; 4],
    /// Per-tap sampling step in UV space (gaussian passes only): (1/width, 0) or (0, 1/height).
    direction: [f32; 2],
    /// Gaussian sigma, in the (half-resolution) blur texture's pixels.
    sigma: f32,
    /// Element opacity, multiplied into the composited result.
    opacity: f32,
    /// Number of taps to each side of center (gaussian passes only).
    tap_count: f32,
    /// Spacing between taps in pixels; >1 lets `tap_count` taps span very large radii without
    /// truncating the gaussian (see #6 in review).
    tap_step: f32,
    /// 1.0 to clip the composite to the rounded rect (backdrop — the panel has a defined shape),
    /// 0.0 to let the blurred result fade out on its own (content `filter` — it bleeds past the
    /// element bounds like CSS, so the fade isn't sharply truncated at the box edge).
    clip_rounded: f32,
    /// 1.0 = snapped 2:1 box downsample (anchor the half-res grid to a fixed 2px grid at the
    /// origin, so a stationary element blurs identically at every window size); 0.0 = 1:1 copy
    /// (the scene blit, which must not downsample). Downsample pass only.
    downsample: f32,
    corner_shape: u32,
    corner_shape_padding_0: u32,
    corner_shape_padding_1: u32,
    corner_shape_padding_2: u32,
    bloom_intensity: f32,
    crt_curvature: f32,
    crt_scanlines: f32,
    crt_collapse: f32,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct GammaParams {
    gamma_ratios: [f32; 4],
    grayscale_enhanced_contrast: f32,
    subpixel_enhanced_contrast: f32,
    is_bgr: u32,
    pad: u32,
}

// Storage-buffer data is represented by dedicated Pod types. Scene structures may contain Rust
// enums, bools, private fields, or implicit padding and must never be uploaded as raw memory.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuCorners {
    top_left: f32,
    top_right: f32,
    bottom_right: f32,
    bottom_left: f32,
}

impl From<&Corners<ScaledPixels>> for GpuCorners {
    fn from(corners: &Corners<ScaledPixels>) -> Self {
        Self {
            top_left: corners.top_left.0,
            top_right: corners.top_right.0,
            bottom_right: corners.bottom_right.0,
            bottom_left: corners.bottom_left.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuEdges {
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
}

impl From<&Edges<ScaledPixels>> for GpuEdges {
    fn from(edges: &Edges<ScaledPixels>) -> Self {
        Self {
            top: edges.top.0,
            right: edges.right.0,
            bottom: edges.bottom.0,
            left: edges.left.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuHsla {
    h: f32,
    s: f32,
    l: f32,
    a: f32,
}

impl From<SceneHsla> for GpuHsla {
    fn from(color: SceneHsla) -> Self {
        let color: gpui::Hsla = color.into();
        Self {
            h: color.h,
            s: color.s,
            l: color.l,
            a: color.a,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuLinearColorStop {
    color: GpuHsla,
    percentage: f32,
}

impl From<LinearColorStop> for GpuLinearColorStop {
    fn from(stop: LinearColorStop) -> Self {
        Self {
            color: stop.color.into(),
            percentage: stop.percentage,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuBackground {
    tag: u32,
    color_space: u32,
    solid: GpuHsla,
    gradient_angle_or_pattern_height: f32,
    colors: [GpuLinearColorStop; 2],
    pad: u32,
}

impl From<&Background> for GpuBackground {
    fn from(background: &Background) -> Self {
        let (tag, color_space, solid, gradient_angle_or_pattern_height, colors) =
            background.shader_components();
        Self {
            tag,
            color_space,
            solid: solid.into(),
            gradient_angle_or_pattern_height,
            colors: colors.map(Into::into),
            pad: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuAtlasTextureId {
    index: u32,
    kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuAtlasBounds {
    origin: [i32; 2],
    size: [i32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuAtlasTile {
    texture_id: GpuAtlasTextureId,
    tile_id: u32,
    padding: u32,
    bounds: GpuAtlasBounds,
}

impl From<&AtlasTile> for GpuAtlasTile {
    fn from(tile: &AtlasTile) -> Self {
        let kind = match tile.texture_id.kind {
            AtlasTextureKind::Monochrome => 0,
            AtlasTextureKind::Polychrome => 1,
            AtlasTextureKind::Subpixel => 2,
        };
        Self {
            texture_id: GpuAtlasTextureId {
                index: tile.texture_id.index,
                kind,
            },
            tile_id: tile.tile_id.0,
            padding: tile.padding,
            bounds: GpuAtlasBounds {
                origin: [tile.bounds.origin.x.0, tile.bounds.origin.y.0],
                size: [tile.bounds.size.width.0, tile.bounds.size.height.0],
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuTransformationMatrix {
    rotation_scale: [[f32; 2]; 2],
    translation: [f32; 2],
}

impl From<TransformationMatrix> for GpuTransformationMatrix {
    fn from(matrix: TransformationMatrix) -> Self {
        Self {
            rotation_scale: matrix.rotation_scale,
            translation: matrix.translation,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuQuad {
    order: u32,
    border_style: u32,
    bounds: PodBounds,
    content_mask: PodBounds,
    background: GpuBackground,
    border_color: GpuHsla,
    corner_radii: GpuCorners,
    border_widths: GpuEdges,
    corner_shape: u32,
    pad: [u32; 3],
}

impl From<&Quad> for GpuQuad {
    fn from(quad: &Quad) -> Self {
        let border_style = match quad.border_style {
            BorderStyle::Solid => 0,
            BorderStyle::Dashed => 1,
        };
        Self {
            order: quad.order,
            border_style,
            bounds: quad.bounds.into(),
            content_mask: quad.content_mask.bounds.into(),
            background: (&quad.background).into(),
            border_color: quad.border_color.into(),
            corner_radii: (&quad.corner_radii).into(),
            border_widths: (&quad.border_widths).into(),
            corner_shape: quad.corner_shape,
            // OxideTerm modification: the last three words carry the braille strip.
            pad: quad.pad,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuShadow {
    order: u32,
    blur_radius: f32,
    bounds: PodBounds,
    corner_radii: GpuCorners,
    content_mask: PodBounds,
    color: GpuHsla,
    element_bounds: PodBounds,
    element_corner_radii: GpuCorners,
    inset: u32,
    corner_shape: u32,
}

impl From<&Shadow> for GpuShadow {
    fn from(shadow: &Shadow) -> Self {
        Self {
            order: shadow.order,
            blur_radius: shadow.blur_radius.0,
            bounds: shadow.bounds.into(),
            corner_radii: (&shadow.corner_radii).into(),
            content_mask: shadow.content_mask.bounds.into(),
            color: shadow.color.into(),
            element_bounds: shadow.element_bounds.into(),
            element_corner_radii: (&shadow.element_corner_radii).into(),
            inset: shadow.inset,
            corner_shape: shadow.corner_shape,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuUnderline {
    order: u32,
    pad: u32,
    bounds: PodBounds,
    content_mask: PodBounds,
    color: GpuHsla,
    thickness: f32,
    wavy: u32,
}

impl From<&Underline> for GpuUnderline {
    fn from(underline: &Underline) -> Self {
        Self {
            order: underline.order,
            pad: 0,
            bounds: underline.bounds.into(),
            content_mask: underline.content_mask.bounds.into(),
            color: underline.color.into(),
            thickness: underline.thickness.0,
            wavy: underline.wavy.into(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuTextSprite {
    order: u32,
    pad: u32,
    tile: GpuAtlasTile,
    bounds: PodBounds,
    content_mask: PodBounds,
    color: GpuHsla,
    transformation: GpuTransformationMatrix,
}

impl From<&MonochromeSprite> for GpuTextSprite {
    fn from(sprite: &MonochromeSprite) -> Self {
        Self {
            order: sprite.order,
            pad: 0,
            bounds: sprite.bounds.into(),
            content_mask: sprite.content_mask.bounds.into(),
            color: sprite.color.into(),
            tile: (&sprite.tile).into(),
            transformation: sprite.transformation.into(),
        }
    }
}

impl From<&SubpixelSprite> for GpuTextSprite {
    fn from(sprite: &SubpixelSprite) -> Self {
        Self {
            order: sprite.order,
            pad: 0,
            bounds: sprite.bounds.into(),
            content_mask: sprite.content_mask.bounds.into(),
            color: sprite.color.into(),
            tile: (&sprite.tile).into(),
            transformation: sprite.transformation.into(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuPolychromeSprite {
    order: u32,
    corner_shape: u32,
    tile: GpuAtlasTile,
    grayscale: u32,
    opacity: f32,
    bounds: PodBounds,
    content_mask: PodBounds,
    corner_radii: GpuCorners,
}

impl From<&PolychromeSprite> for GpuPolychromeSprite {
    fn from(sprite: &PolychromeSprite) -> Self {
        Self {
            order: sprite.order,
            corner_shape: sprite.corner_shape,
            grayscale: u32::from(sprite.grayscale),
            opacity: sprite.opacity,
            bounds: sprite.bounds.into(),
            content_mask: sprite.content_mask.bounds.into(),
            corner_radii: (&sprite.corner_radii).into(),
            tile: (&sprite.tile).into(),
        }
    }
}

// OxideTerm: keep the wire format explicit, including GPUI's path winding data.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPathPaint {
    bounds: PodBounds,
    content_mask: PodBounds,
    color: GpuBackground,
    even_odd: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPathCurve {
    p0: [f32; 2],
    p1: [f32; 2],
    a: [f32; 2],
    b: [f32; 2],
    sign: f32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPathTile {
    paint: u32,
    curve_start: u32,
    curve_count: u32,
    backdrop: i32,
    top_left: [f32; 2],
    bottom_right: [f32; 2],
    reference: [f32; 2],
    curves_top_left: [f32; 2],
    curves_bottom_right: [f32; 2],
}

#[derive(Default)]
struct GpuInstanceScratch {
    paints: Vec<GpuPathPaint>,
    curves: Vec<GpuPathCurve>,
    tiles: Vec<GpuPathTile>,
    quads: Vec<GpuQuad>,
    shadows: Vec<GpuShadow>,
    underlines: Vec<GpuUnderline>,
    monochrome_sprites: Vec<GpuTextSprite>,
    subpixel_sprites: Vec<GpuTextSprite>,
    polychrome_sprites: Vec<GpuPolychromeSprite>,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct GpuSimplePath {
    content_mask: PodBounds,
    color: GpuHsla,
    vertices: [[f32; 2]; 6],
    expanded_vertices: [[f32; 2]; 6],
    boundary_edges: u32,
    pad: [u32; 3],
}
pub struct WgpuSurfaceConfig {
    pub size: Size<DevicePixels>,
    pub transparent: bool,
    /// Preferred presentation mode. When `Some`, the renderer will use this
    /// mode if supported by the surface, falling back to `Fifo`.
    /// When `None`, defaults to `Fifo` (VSync).
    ///
    /// Mobile platforms may prefer `Mailbox` (triple-buffering) to avoid
    /// blocking in `get_current_texture()` during lifecycle transitions.
    pub preferred_present_mode: Option<wgpu::PresentMode>,
}

/// Outcome of a device-loss recovery poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WgpuRecoveryStatus {
    /// The renderer now owns resources created from the recovered device.
    Recovered,
    /// Recovery is already running or is waiting for its retry deadline.
    Deferred,
    /// The bounded recovery policy is exhausted and requires an application restart.
    Failed,
}

struct WgpuPipelines {
    quads: wgpu::RenderPipeline,
    opaque_quads: wgpu::RenderPipeline,
    shadows: wgpu::RenderPipeline,
    simple_paths: wgpu::RenderPipeline,
    cached_prefix: wgpu::RenderPipeline,
    path_tiles: wgpu::RenderPipeline,
    underlines: wgpu::RenderPipeline,
    mono_sprites: wgpu::RenderPipeline,
    subpixel_sprites: Option<wgpu::RenderPipeline>,
    poly_sprites: wgpu::RenderPipeline,
    #[allow(dead_code)]
    surfaces: wgpu::RenderPipeline,
    blur_downsample: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    blur_composite: wgpu::RenderPipeline,
    premultiplied_alpha: bool,
}

/// One frame allocation of instance data, ready to bind.
struct InstanceBinding {
    bind_group: wgpu::BindGroup,
    offset: u64,
    /// Index of the allocation's first instance within the bound data. Always
    /// zero on the storage-buffer path, where the binding offset already
    /// positions the array; on the texture path the shader indexes the
    /// shared instance texture absolutely, so draws must offset their
    /// instance (or vertex) ranges by this value.
    first_instance: u32,
}

struct PathTileBinding {
    tiles: InstanceBinding,
    paint_base: u32,
    curve_base: u32,
}

/// Where one array of instance data was written this frame.
struct InstanceAllocation {
    offset: u64,
    size: u64,
    first_instance: u32,
}

struct InstanceBindings {
    quads: InstanceBinding,
    shadows: InstanceBinding,
    path_tiles: PathTileBinding,
    underlines: InstanceBinding,
    monochrome_sprites: InstanceBinding,
    subpixel_sprites: InstanceBinding,
    polychrome_sprites: InstanceBinding,
}

struct WgpuBindGroupLayouts {
    globals: wgpu::BindGroupLayout,
    instances: wgpu::BindGroupLayout,
    path_tiles: wgpu::BindGroupLayout,
    texture: wgpu::BindGroupLayout,
    surfaces: wgpu::BindGroupLayout,
    blur: wgpu::BindGroupLayout,
}

/// Shared GPU context reference, used to coordinate device recovery across multiple windows.
/// Shared GPU context and recovery state used by all windows on one platform client.
#[derive(Clone, Default)]
pub struct GpuContext {
    shared: Rc<RefCell<SharedGpuContext>>,
}

impl GpuContext {
    /// Creates an empty shared context that will be initialized by the first window.
    pub fn new() -> Self {
        Self::default()
    }

    /// Borrows the active context for platform capability queries.
    pub fn borrow(&self) -> Ref<'_, Option<WgpuContext>> {
        Ref::map(self.shared.borrow(), |shared| &shared.context)
    }
}

#[derive(Default)]
struct SharedGpuContext {
    context: Option<WgpuContext>,
    #[cfg(not(target_family = "wasm"))]
    recovery: SharedRecoveryState,
}

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct SharedRecoveryState {
    rebuilding: bool,
    backoff: RecoveryBackoff,
    exhaustion_reported: bool,
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecoveryDeferral {
    Rebuilding,
    CoolingDown(Duration),
    Exhausted { report: bool },
}

#[cfg(not(target_family = "wasm"))]
impl From<RecoveryDeferral> for WgpuRecoveryStatus {
    fn from(deferral: RecoveryDeferral) -> Self {
        match deferral {
            RecoveryDeferral::Exhausted { report: true } => Self::Failed,
            RecoveryDeferral::Rebuilding
            | RecoveryDeferral::CoolingDown(_)
            | RecoveryDeferral::Exhausted { report: false } => Self::Deferred,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl SharedRecoveryState {
    fn begin_rebuild(&mut self, now: Instant) -> Result<(), RecoveryDeferral> {
        if self.rebuilding {
            return Err(RecoveryDeferral::Rebuilding);
        }
        if self.backoff.is_exhausted() {
            let report = !std::mem::replace(&mut self.exhaustion_reported, true);
            return Err(RecoveryDeferral::Exhausted { report });
        }
        if !self.backoff.can_attempt(now) {
            let delay = self
                .backoff
                .retry_delay(now)
                .expect("unavailable recovery attempt has a cooldown");
            return Err(RecoveryDeferral::CoolingDown(delay));
        }

        self.rebuilding = true;
        Ok(())
    }

    fn record_failure(&mut self, now: Instant) {
        self.rebuilding = false;
        self.backoff.record_failure(now);
    }

    fn record_success(&mut self) {
        self.rebuilding = false;
        self.backoff.reset();
        self.exhaustion_reported = false;
    }
}

#[cfg(not(target_family = "wasm"))]
const INITIAL_RECOVERY_DELAY: Duration = Duration::from_millis(100);
#[cfg(not(target_family = "wasm"))]
const MAX_RECOVERY_DELAY: Duration = Duration::from_secs(5);
#[cfg(not(target_family = "wasm"))]
const MAX_RECOVERY_BACKOFF_SHIFT: u32 = 6;
#[cfg(not(target_family = "wasm"))]
const MAX_RECOVERY_FAILURES: u32 = 12;

/// Bounds recovery attempts without ever sleeping on the render thread.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug, Default)]
struct RecoveryBackoff {
    consecutive_failures: u32,
    retry_not_before: Option<Instant>,
}

#[cfg(not(target_family = "wasm"))]
impl RecoveryBackoff {
    fn retry_delay(self, now: Instant) -> Option<Duration> {
        self.retry_not_before
            .and_then(|deadline| deadline.checked_duration_since(now))
            .filter(|delay| !delay.is_zero())
    }

    fn can_attempt(self, now: Instant) -> bool {
        !self.is_exhausted() && self.retry_delay(now).is_none()
    }

    fn is_exhausted(self) -> bool {
        self.consecutive_failures >= MAX_RECOVERY_FAILURES
    }

    fn record_failure(&mut self, now: Instant) {
        let shift = self.consecutive_failures.min(MAX_RECOVERY_BACKOFF_SHIFT);
        let multiplier = 1_u32 << shift;
        let delay = INITIAL_RECOVERY_DELAY
            .saturating_mul(multiplier)
            .min(MAX_RECOVERY_DELAY);
        self.consecutive_failures = self
            .consecutive_failures
            .saturating_add(1)
            .min(MAX_RECOVERY_FAILURES);
        self.retry_not_before = now.checked_add(delay);
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

enum InstanceData {
    Storage(wgpu::Buffer),
    // Used when storage buffers are unavailable. A uint texture keeps the records available to
    // both shader stages while preserving integer and floating-point bit patterns exactly.
    Texture {
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    },
}

#[derive(Default)]
struct InstanceCursor {
    offset: u64,
    // Earlier bindings keep their allocations alive if this frame outgrows one.
    previous_bytes: u64,
}

/// GPU resources that must be dropped together during device recovery.
struct WgpuResources {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    pipelines: WgpuPipelines,
    bind_group_layouts: WgpuBindGroupLayouts,
    atlas_sampler: wgpu::Sampler,
    surface_sampler: wgpu::Sampler,
    #[allow(dead_code)]
    surface_uniform_buffer: wgpu::Buffer,
    blur_params_buffer: wgpu::Buffer,
    atlas_texture_bind_groups: FxHashMap<AtlasTextureId, CachedTextureBindGroup>,
    globals_buffer: wgpu::Buffer,
    globals_bind_group: wgpu::BindGroup,
    instance_data: InstanceData,
    intermediate_texture_size: Option<Size<DevicePixels>>,
    path_intermediate_texture: Option<wgpu::Texture>,
    path_intermediate_view: Option<wgpu::TextureView>,
    /// Blur offscreen targets. Allocated lazily (only when a frame actually uses a blur filter)
    /// so apps that never blur pay no extra VRAM. `None`/empty until first use.
    ///
    /// Full-resolution offscreen color target the scene is rendered into so that blur passes
    /// can sample already-painted content; blitted to the swapchain at the end of the frame.
    scene_color_texture: Option<wgpu::Texture>,
    scene_color_view: Option<wgpu::TextureView>,
    /// Half-resolution ping/pong targets for the downsample + separable gaussian passes.
    blur_ping_texture: Option<wgpu::Texture>,
    blur_ping_view: Option<wgpu::TextureView>,
    blur_pong_texture: Option<wgpu::Texture>,
    blur_pong_view: Option<wgpu::TextureView>,
    /// Full-resolution offscreen targets a content-filter (`filter`) group renders into before
    /// being blurred and composited back. One per nesting level (indexed by depth) so nested
    /// content blurs isolate correctly, up to [`MAX_FILTER_DEPTH`]; deeper nests render inline.
    group_textures: Vec<wgpu::Texture>,
    group_views: Vec<wgpu::TextureView>,
}

struct CachedTextureBindGroup {
    texture_generation: u64,
    bind_group: wgpu::BindGroup,
}

impl WgpuResources {
    fn invalidate_intermediate_textures(&mut self) {
        self.intermediate_texture_size = None;
        self.release_path_textures();
        self.release_blur_textures();
        self.group_textures.clear();
        self.group_views.clear();
    }

    fn release_path_textures(&mut self) {
        self.path_intermediate_texture = None;
        self.path_intermediate_view = None;
    }

    fn release_blur_textures(&mut self) {
        self.scene_color_texture = None;
        self.scene_color_view = None;
        self.blur_ping_texture = None;
        self.blur_ping_view = None;
        self.blur_pong_texture = None;
        self.blur_pong_view = None;
    }
}

const MAX_FILTER_DEPTH: usize = 2;

fn filter_group_depth(boundaries: &[FilterBoundary]) -> usize {
    let mut depth = 0usize;
    let mut peak = 0;
    for boundary in boundaries {
        if boundary.is_start {
            depth += 1;
            if depth == MAX_FILTER_DEPTH {
                return depth;
            }
            peak = peak.max(depth);
        } else {
            depth = depth.saturating_sub(1);
        }
    }
    peak
}

const BLUR_PARAMS_SLOTS: u64 = 256;

struct WgpuRendererCore {
    resources: WgpuResources,
    retained_scene: Option<RetainedScene>,
    instance_generation: u64,
    uploaded_frame_uniforms: Option<(GlobalParams, GammaParams)>,
    instance_scratch: GpuInstanceScratch,
    blur_params_stride: u64,
    blur_params_slot: std::cell::Cell<u64>,
    frame_size: Size<DevicePixels>,
    atlas: Arc<WgpuAtlas>,
    gamma_offset: u64,
    instance_data_capacity: u64,
    initial_instance_capacity: u64,
    low_usage_frames: u32,
    low_usage_peak: u64,
    max_instance_data_size: u64,
    instance_data_alignment: u64,
    uses_texture_instance_data: bool,
    rendering_params: RenderingParameters,
    is_bgr: bool,
    dual_source_blending: bool,
    transient_attachments: bool,
    adapter_info: wgpu::AdapterInfo,
    depth_texture: Option<DepthTexture>,
    target_format: wgpu::TextureFormat,
    max_texture_size: u32,
}

/// GPU resources of a windowed renderer. A surface is only ever configured against the
/// device that owns `core`, so it cannot outlive it: there is no surface-only state.
enum RendererState {
    /// Frames can be drawn.
    Ready {
        surface: wgpu::Surface<'static>,
        core: WgpuRendererCore,
    },
    /// The native surface is gone (Android `TerminateWindow`, browser context loss) but
    /// the device, pipelines, and atlas remain so `replace_surface` can resume without
    /// re-uploading cached textures.
    Unconfigured { core: WgpuRendererCore },
    /// Released by `destroy`, or dropped for a device recovery that has not succeeded yet.
    Released,
}

pub struct WgpuRenderer {
    /// Shared GPU context for device recovery coordination (unused on WASM).
    #[allow(dead_code)]
    context: Option<GpuContext>,
    /// Compositor GPU hint for adapter selection (unused on WASM).
    #[allow(dead_code)]
    compositor_gpu: Option<CompositorGpuHint>,
    state: RendererState,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    extra_requirements: Option<WgpuDeviceRequirements>,
    #[cfg(not(target_family = "wasm"))]
    recovery_backoff: RecoveryBackoff,
    #[cfg(not(target_family = "wasm"))]
    recovery_exhaustion_reported: bool,
    surface_config: wgpu::SurfaceConfiguration,
    atlas: Arc<WgpuAtlas>,
    transparent_alpha_mode: wgpu::CompositeAlphaMode,
    opaque_alpha_mode: wgpu::CompositeAlphaMode,
    max_texture_size: u32,
    is_bgr: bool,
    failed_frame_count: u32,
    device_errors: Arc<DeviceErrorState>,
    observed_error_generation: u64,
    last_surface_error: Option<String>,
    needs_redraw: bool,
}

impl WgpuRenderer {
    fn core(&self) -> Option<&WgpuRendererCore> {
        match &self.state {
            RendererState::Ready { core, .. } | RendererState::Unconfigured { core } => Some(core),
            RendererState::Released => None,
        }
    }

    fn core_mut(&mut self) -> Option<&mut WgpuRendererCore> {
        match &mut self.state {
            RendererState::Ready { core, .. } | RendererState::Unconfigured { core } => Some(core),
            RendererState::Released => None,
        }
    }

    /// Creates a new WgpuRenderer from raw window handles.
    ///
    /// The `gpu_context` is a shared reference that coordinates GPU context across
    /// multiple windows. The first window to create a renderer will initialize the
    /// context; subsequent windows will share it.
    ///
    /// # Safety
    /// The caller must ensure that the window handle remains valid for the lifetime
    /// of the returned renderer.
    #[cfg(not(target_family = "wasm"))]
    pub fn new<W>(
        gpu_context: GpuContext,
        window: &W,
        config: WgpuSurfaceConfig,
        compositor_gpu: Option<CompositorGpuHint>,
        extra_requirements: Option<WgpuDeviceRequirements>,
    ) -> anyhow::Result<Self>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
    {
        let window_handle = window
            .window_handle()
            .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?;

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            // Fall back to the display handle already provided via InstanceDescriptor::display.
            raw_display_handle: None,
            raw_window_handle: window_handle.as_raw(),
        };

        // Use the existing context's instance if available, otherwise create a new one.
        // The surface must be created with the same instance that will be used for
        // adapter selection, otherwise wgpu will panic.
        let instance = gpu_context
            .borrow()
            .as_ref()
            .map(|ctx| ctx.instance.clone())
            .unwrap_or_else(|| WgpuContext::instance(Some(Box::new(window.clone()))));

        // Safety: The caller guarantees that the window handle is valid for the
        // lifetime of this renderer. In practice, the RawWindow struct is created
        // from the native window handles and the surface is dropped before the window.
        let surface = unsafe {
            instance
                .create_surface_unsafe(target)
                .map_err(|e| anyhow::anyhow!("Failed to create surface: {e}"))?
        };

        let mut shared_context = gpu_context.shared.borrow_mut();
        let surface_configured = shared_context.context.is_none();
        let context = match shared_context.context.as_mut() {
            Some(context) => {
                context.check_compatible_with_surface(&surface)?;
                context
            }
            None => shared_context.context.insert(WgpuContext::new(
                instance,
                &surface,
                &config,
                compositor_gpu,
                extra_requirements.as_ref(),
            )?),
        };

        let atlas = Arc::new(WgpuAtlas::from_context(context));

        Self::new_internal(
            Some(gpu_context.clone()),
            context,
            surface,
            config,
            surface_configured,
            compositor_gpu,
            extra_requirements,
            atlas,
        )
    }

    #[cfg(target_family = "wasm")]
    pub fn new_from_canvas(
        context: &WgpuContext,
        canvas: &web_sys::HtmlCanvasElement,
        config: WgpuSurfaceConfig,
    ) -> anyhow::Result<Self> {
        let surface = context
            .instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|e| anyhow::anyhow!("Failed to create surface: {e}"))?;
        Self::new_from_surface(context, surface, config)
    }

    #[cfg(target_family = "wasm")]
    #[allow(clippy::arc_with_non_send_sync)]
    pub fn new_from_surface(
        context: &WgpuContext,
        surface: wgpu::Surface<'static>,
        config: WgpuSurfaceConfig,
    ) -> anyhow::Result<Self> {
        let atlas = Arc::new(WgpuAtlas::from_context(context));
        Self::new_internal(None, context, surface, config, false, None, None, atlas)
    }

    /// Returns the surface configuration for `config`, along with the transparent and
    /// opaque alpha modes that the surface supports.
    pub(crate) fn surface_configuration(
        surface: &wgpu::Surface<'_>,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        config: &WgpuSurfaceConfig,
    ) -> anyhow::Result<(
        wgpu::SurfaceConfiguration,
        wgpu::CompositeAlphaMode,
        wgpu::CompositeAlphaMode,
    )> {
        let surface_caps = surface.get_capabilities(adapter);
        let preferred_formats = [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8Unorm,
        ];
        let surface_format = preferred_formats
            .iter()
            .find(|f| surface_caps.formats.contains(f))
            .copied()
            .or_else(|| {
                surface_caps
                    .formats
                    .iter()
                    .find(|format| !format.has_srgb_suffix())
                    .copied()
            })
            .or_else(|| surface_caps.formats.first().copied())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Surface reports no supported texture formats for adapter {:?}",
                    adapter.get_info().name
                )
            })?;

        let pick_alpha_mode =
            |preferences: &[wgpu::CompositeAlphaMode]| -> anyhow::Result<wgpu::CompositeAlphaMode> {
                preferences
                    .iter()
                    .find(|p| surface_caps.alpha_modes.contains(p))
                    .copied()
                    .or_else(|| surface_caps.alpha_modes.first().copied())
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Surface reports no supported alpha modes for adapter {:?}",
                            adapter.get_info().name
                        )
                    })
            };

        let transparent_alpha_mode = pick_alpha_mode(&[
            wgpu::CompositeAlphaMode::PreMultiplied,
            wgpu::CompositeAlphaMode::Inherit,
        ])?;

        let opaque_alpha_mode = pick_alpha_mode(&[
            wgpu::CompositeAlphaMode::Opaque,
            wgpu::CompositeAlphaMode::Inherit,
        ])?;

        let alpha_mode = if config.transparent {
            transparent_alpha_mode
        } else {
            opaque_alpha_mode
        };

        let max_texture_size = device.limits().max_texture_dimension_2d;

        let requested_width = config.size.width.0 as u32;
        let requested_height = config.size.height.0 as u32;
        let clamped_width = requested_width.min(max_texture_size);
        let clamped_height = requested_height.min(max_texture_size);

        if clamped_width != requested_width || clamped_height != requested_height {
            warn!(
                "Requested surface size ({}, {}) exceeds maximum texture dimension {}. \
                 Clamping to ({}, {}). Window content may not fill the entire window.",
                requested_width, requested_height, max_texture_size, clamped_width, clamped_height
            );
        }

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: clamped_width.max(1),
            height: clamped_height.max(1),
            present_mode: config
                .preferred_present_mode
                .filter(|mode| surface_caps.present_modes.contains(mode))
                .unwrap_or(wgpu::PresentMode::Fifo),
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };

        Ok((surface_config, transparent_alpha_mode, opaque_alpha_mode))
    }

    fn new_internal(
        gpu_context: Option<GpuContext>,
        context: &WgpuContext,
        surface: wgpu::Surface<'static>,
        config: WgpuSurfaceConfig,
        surface_configured: bool,
        compositor_gpu: Option<CompositorGpuHint>,
        extra_requirements: Option<WgpuDeviceRequirements>,
        atlas: Arc<WgpuAtlas>,
    ) -> anyhow::Result<Self> {
        let (surface_config, transparent_alpha_mode, opaque_alpha_mode) =
            Self::surface_configuration(&surface, &context.adapter, &context.device, &config)?;
        // Adapter selection configures the surface with this same configuration when it
        // creates the context, so only configure it here when that did not happen.
        if !surface_configured {
            surface.configure(&context.device, &surface_config);
        }

        let surface_format = surface_config.format;
        let alpha_mode = surface_config.alpha_mode;
        let max_texture_size = context.device.limits().max_texture_dimension_2d;
        let core = WgpuRendererCore::new(context, atlas.clone(), surface_format, alpha_mode);

        Ok(Self {
            context: gpu_context,
            compositor_gpu,
            state: RendererState::Ready { surface, core },
            extra_requirements,
            #[cfg(not(target_family = "wasm"))]
            recovery_backoff: RecoveryBackoff::default(),
            #[cfg(not(target_family = "wasm"))]
            recovery_exhaustion_reported: false,
            surface_config,
            atlas,
            transparent_alpha_mode,
            opaque_alpha_mode,
            max_texture_size,
            is_bgr: false,
            failed_frame_count: 0,
            device_errors: Arc::clone(context.errors()),
            observed_error_generation: 0,
            last_surface_error: None,
            needs_redraw: false,
        })
    }
}

impl WgpuRendererCore {
    fn create_bind_group_layouts(
        device: &wgpu::Device,
        uses_texture_instance_data: bool,
    ) -> WgpuBindGroupLayouts {
        let globals =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("globals_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(
                                std::mem::size_of::<GlobalParams>() as u64
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(
                                std::mem::size_of::<GammaParams>() as u64
                            ),
                        },
                        count: None,
                    },
                ],
            });

        let instance_data_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: if uses_texture_instance_data {
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                }
            } else {
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                }
            },
            count: None,
        };

        let instances = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("instances_layout"),
            entries: &[instance_data_entry],
        });

        // Path tiles read their curves and paints too. The texture transport
        // reads all three from the one instance texture.
        let path_tiles = if uses_texture_instance_data {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("path_tiles_layout"),
                entries: &[instance_data_entry],
            })
        } else {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("path_tiles_layout"),
                entries: &[
                    instance_data_entry,
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        ..instance_data_entry
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        ..instance_data_entry
                    },
                ],
            })
        };

        let texture = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let surfaces = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("surfaces_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            std::mem::size_of::<SurfaceParams>() as u64
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let blur = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<BlurParams>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        WgpuBindGroupLayouts {
            globals,
            instances,
            path_tiles,
            texture,
            surfaces,
            blur,
        }
    }

    fn create_instance_texture(
        device: &wgpu::Device,
        requested_capacity: u64,
        max_texture_dimension: u32,
    ) -> (InstanceData, u64) {
        let texel_count = requested_capacity.div_ceil(INSTANCE_TEXTURE_TEXEL_SIZE);
        let width = texel_count.min(u64::from(max_texture_dimension)).max(1) as u32;
        let height = texel_count
            .div_ceil(u64::from(width))
            .min(u64::from(max_texture_dimension))
            .max(1) as u32;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("instance_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let capacity = u64::from(width) * u64::from(height) * INSTANCE_TEXTURE_TEXEL_SIZE;
        (
            InstanceData::Texture {
                texture,
                view,
                width,
                height,
            },
            capacity,
        )
    }

    fn create_pipelines(
        device: &wgpu::Device,
        layouts: &WgpuBindGroupLayouts,
        surface_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
        dual_source_blending: bool,
        uses_texture_instance_data: bool,
    ) -> WgpuPipelines {
        // Diagnostic guard: verify the device actually has
        // DUAL_SOURCE_BLENDING. We have a crash report (ZED-5G1) where a
        // feature mismatch caused a wgpu-hal abort, but we haven't
        // identified the code path that produces the mismatch. This
        // guard prevents the crash and logs more evidence.
        // Remove this check once:
        // a) We find and fix the root cause, or
        // b) There are no reports of this warning appearing for some time.
        let device_has_feature = device
            .features()
            .contains(wgpu::Features::DUAL_SOURCE_BLENDING);
        if dual_source_blending && !device_has_feature {
            log::error!(
                "BUG: dual_source_blending flag is true but device does not \
                 have DUAL_SOURCE_BLENDING enabled (device features: {:?}). \
                 Falling back to mono text rendering. Please report this at \
                 https://github.com/zed-industries/zed/issues",
                device.features(),
            );
        }
        let dual_source_blending = dual_source_blending && device_has_feature;

        let (shader_source, subpixel_shader_source) = if uses_texture_instance_data {
            (WEBGL_SHADERS, SUBPIXEL_WEBGL_SHADERS)
        } else {
            (STORAGE_BUFFER_SHADERS, SUBPIXEL_STORAGE_BUFFER_SHADERS)
        };
        let shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gpui_shaders"),
            source: wgpu::ShaderSource::Wgsl(shader_source.into()),
        });

        let subpixel_shader_module = if dual_source_blending {
            Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpui_subpixel_shaders"),
                source: wgpu::ShaderSource::Wgsl(subpixel_shader_source.into()),
            }))
        } else {
            None
        };

        let premultiplied_alpha = alpha_mode == wgpu::CompositeAlphaMode::PreMultiplied;
        let blend_mode = if premultiplied_alpha {
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
        } else {
            wgpu::BlendState::ALPHA_BLENDING
        };

        let color_target = wgpu::ColorTargetState {
            format: surface_format,
            blend: Some(blend_mode),
            write_mask: wgpu::ColorWrites::ALL,
        };

        let create_pipeline = |name: &str,
                               vs_entry: &str,
                               fs_entry: &str,
                               globals_layout: &wgpu::BindGroupLayout,
                               data_layout: &wgpu::BindGroupLayout,
                               topology: wgpu::PrimitiveTopology,
                               color_targets: &[Option<wgpu::ColorTargetState>],
                               depth_write_enabled: bool,
                               module: &wgpu::ShaderModule| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(&format!("{name}_layout")),
                bind_group_layouts: &{
                    let mut groups = vec![Some(globals_layout), Some(data_layout)];
                    if matches!(
                        name,
                        "mono_sprites" | "subpixel_sprites" | "poly_sprites" | "cached_prefix"
                    ) {
                        groups.push(Some(&layouts.texture));
                    }
                    groups
                },
                immediate_size: 0,
            });

            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vs_entry),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs_entry),
                    targets: color_targets,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: (!name.starts_with("blur")).then_some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write_enabled),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let quads = create_pipeline(
            "quads",
            "vs_quad",
            "fs_quad",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target.clone())],
            false,
            &shader_module,
        );

        let opaque_quads = create_pipeline(
            "opaque_quads",
            "vs_opaque_quad",
            "fs_opaque_quad",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            true,
            &shader_module,
        );

        let shadows = create_pipeline(
            "shadows",
            "vs_shadow",
            "fs_shadow",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target.clone())],
            false,
            &shader_module,
        );

        let path_tiles = create_pipeline(
            "path_tiles",
            "vs_path_tile",
            "fs_path_tile",
            &layouts.globals,
            &layouts.path_tiles,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target.clone())],
            false,
            &shader_module,
        );

        let underlines = create_pipeline(
            "underlines",
            "vs_underline",
            "fs_underline",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target.clone())],
            false,
            &shader_module,
        );

        let simple_paths = create_pipeline(
            "simple_paths",
            "vs_simple_path",
            "fs_simple_path",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleList,
            &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            false,
            &shader_module,
        );

        let cached_prefix = create_pipeline(
            "cached_prefix",
            "vs_cached_prefix",
            "fs_cached_prefix",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            false,
            &shader_module,
        );

        let mono_sprites = create_pipeline(
            "mono_sprites",
            "vs_mono_sprite",
            "fs_mono_sprite",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target.clone())],
            false,
            &shader_module,
        );

        let subpixel_sprites = if let Some(subpixel_module) = &subpixel_shader_module {
            let subpixel_blend = wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Src1,
                    dst_factor: wgpu::BlendFactor::OneMinusSrc1,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
            };

            Some(create_pipeline(
                "subpixel_sprites",
                "vs_mono_sprite",
                "fs_subpixel_sprite",
                &layouts.globals,
                &layouts.instances,
                wgpu::PrimitiveTopology::TriangleStrip,
                &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(subpixel_blend),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
                false,
                subpixel_module,
            ))
        } else {
            None
        };

        let poly_sprites = create_pipeline(
            "poly_sprites",
            "vs_poly_sprite",
            "fs_poly_sprite",
            &layouts.globals,
            &layouts.instances,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target.clone())],
            false,
            &shader_module,
        );

        let surfaces = create_pipeline(
            "surfaces",
            "vs_surface",
            "fs_surface",
            &layouts.globals,
            &layouts.surfaces,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target)],
            false,
            &shader_module,
        );

        // Blur pipelines all sample one texture into another; the downsample and gaussian passes
        // overwrite their (intermediate) target, while the composite blends over the scene.
        let no_blend_target = wgpu::ColorTargetState {
            format: surface_format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        };

        let blur_downsample = create_pipeline(
            "blur_downsample",
            "vs_blur_fullscreen",
            "fs_blur_downsample",
            &layouts.globals,
            &layouts.blur,
            wgpu::PrimitiveTopology::TriangleList,
            &[Some(no_blend_target.clone())],
            false,
            &shader_module,
        );

        let blur = create_pipeline(
            "blur",
            "vs_blur_fullscreen",
            "fs_blur",
            &layouts.globals,
            &layouts.blur,
            wgpu::PrimitiveTopology::TriangleList,
            &[Some(no_blend_target)],
            false,
            &shader_module,
        );

        // The blurred sample is premultiplied (blurring against the transparent, rgb=0 region
        // around the source scales rgb with the fading alpha), so the composite outputs
        // premultiplied and blends premultiplied — straight alpha blending would multiply rgb by
        // alpha a second time and darken the faded edges. Independent of the window's alpha mode.
        let premultiplied_target = wgpu::ColorTargetState {
            format: surface_format,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let blur_composite = create_pipeline(
            "blur_composite",
            "vs_blur_composite",
            "fs_blur_composite",
            &layouts.globals,
            &layouts.blur,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(premultiplied_target)],
            false,
            &shader_module,
        );

        WgpuPipelines {
            quads,
            opaque_quads,
            shadows,
            path_tiles,
            simple_paths,
            cached_prefix,
            underlines,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
            surfaces,
            blur_downsample,
            blur,
            blur_composite,
            premultiplied_alpha,
        }
    }
}

impl WgpuRenderer {
    /// Records the new drawable size and reconfigures the surface when one is present.
    /// The size is kept even without GPU resources so that recovery restores it.
    pub fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        let width = size.width.0 as u32;
        let height = size.height.0 as u32;

        if width == self.surface_config.width && height == self.surface_config.height {
            return;
        }

        let clamped_width = width.min(self.max_texture_size);
        let clamped_height = height.min(self.max_texture_size);
        if clamped_width != width || clamped_height != height {
            warn!(
                "Requested surface size ({}, {}) exceeds maximum texture dimension {}. \
                 Clamping to ({}, {}). Window content may not fill the entire window.",
                width, height, self.max_texture_size, clamped_width, clamped_height
            );
        }
        self.surface_config.width = clamped_width.max(1);
        self.surface_config.height = clamped_height.max(1);

        let Some(core) = self.core_mut() else {
            return;
        };
        core.retained_scene = None;
        let resources = &mut core.resources;

        // Wait for any in-flight GPU work to complete before destroying textures
        if let Err(e) = resources.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        }) {
            warn!("Failed to poll device during resize: {e:?}");
        }

        // Destroy old textures before allocating new ones to avoid GPU memory spikes
        if let Some(ref texture) = resources.path_intermediate_texture {
            texture.destroy();
        }

        // Invalidate intermediate textures - they will be lazily recreated
        // in draw() after we confirm the surface is healthy. This avoids
        // panics when the device/surface is in an invalid state during resize.
        resources.invalidate_intermediate_textures();

        if let RendererState::Ready { surface, core } = &self.state {
            surface.configure(&core.resources.device, &self.surface_config);
        }
    }

    pub fn set_subpixel_layout(&mut self, is_bgr: bool) {
        self.is_bgr = is_bgr;
        if let Some(core) = self.core_mut() {
            core.is_bgr = is_bgr;
        }
    }

    pub fn update_transparency(&mut self, transparent: bool) {
        let new_alpha_mode = if transparent {
            self.transparent_alpha_mode
        } else {
            self.opaque_alpha_mode
        };
        if new_alpha_mode == self.surface_config.alpha_mode {
            return;
        }
        self.surface_config.alpha_mode = new_alpha_mode;
        let format = self.surface_config.format;

        let Some(core) = self.core_mut() else {
            return;
        };
        core.retained_scene = None;
        core.rebuild_pipelines(format, new_alpha_mode);

        if let RendererState::Ready { surface, core } = &self.state {
            surface.configure(&core.resources.device, &self.surface_config);
        }
    }

    #[allow(dead_code)]
    pub fn viewport_size(&self) -> Size<DevicePixels> {
        Size {
            width: DevicePixels(self.surface_config.width as i32),
            height: DevicePixels(self.surface_config.height as i32),
        }
    }

    pub fn sprite_atlas(&self) -> &Arc<WgpuAtlas> {
        &self.atlas
    }

    pub fn supports_dual_source_blending(&self) -> bool {
        self.core().is_some_and(|core| core.dual_source_blending)
    }

    /// Returns `None` once GPU resources have been released by `destroy` or a pending
    /// device recovery.
    pub fn gpu_context(&self) -> Option<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
        let resources = &self.core()?.resources;
        Some((resources.device.clone(), resources.queue.clone()))
    }

    pub fn gpu_specs(&self) -> Option<GpuSpecs> {
        let adapter_info = &self.core()?.adapter_info;
        Some(GpuSpecs {
            is_software_emulated: adapter_info.device_type == wgpu::DeviceType::Cpu,
            is_virtual_gpu: adapter_info.device_type == wgpu::DeviceType::VirtualGpu,
            device_name: adapter_info.name.clone(),
            driver_name: adapter_info.driver.clone(),
            driver_info: adapter_info.driver_info.clone(),
        })
    }

    pub fn max_texture_size(&self) -> u32 {
        self.max_texture_size
    }

    pub fn draw(&mut self, scene: &Scene) -> bool {
        #[cfg(target_family = "wasm")]
        if self.device_lost() {
            if matches!(self.state, RendererState::Ready { .. }) {
                log::error!(
                    "Browser graphics context was lost; rendering has stopped. Reload the page to recover."
                );
                self.unconfigure_surface();
            }
            return false;
        }

        // Bail out early if the surface has been unconfigured (e.g. during
        // Android background/rotation transitions).  Attempting to acquire
        // a texture from an unconfigured surface can block indefinitely on
        // some drivers (Adreno).
        let RendererState::Ready { surface, core } = &mut self.state else {
            return false;
        };

        if let Some(error) = self.last_surface_error.take().or_else(|| {
            self.device_errors
                .observe_error(&mut self.observed_error_generation)
        }) {
            self.failed_frame_count += 1;
            log::error!(
                "GPU error during frame (failure {} before resource reset): {error}",
                self.failed_frame_count
            );

            if self.failed_frame_count > 5 {
                core.retained_scene = None;
                core.resources.invalidate_intermediate_textures();
                self.atlas.clear();
                self.needs_redraw = true;
                self.failed_frame_count = 0;
                return false;
            }
        } else {
            self.failed_frame_count = 0;
        }

        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                // Textures must be destroyed before the surface can be reconfigured.
                drop(frame);
                surface.configure(&core.resources.device, &self.surface_config);
                return false;
            }
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                surface.configure(&core.resources.device, &self.surface_config);
                return false;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return false;
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                self.last_surface_error = Some("Surface texture validation error".to_string());
                return false;
            }
        };

        // The acquired texture is the authority on frame dimensions; the surface
        // configuration is only a request.
        let size = Size {
            width: DevicePixels(frame.texture.width() as i32),
            height: DevicePixels(frame.texture.height() as i32),
        };
        let frame_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        if let Err(error) =
            core.render_frame(scene, &frame_view, size, wgpu::Color::TRANSPARENT, None)
        {
            log::error!("{error:#}");
            return false;
        }

        core.resources.queue.present(frame);
        #[cfg(not(target_family = "wasm"))]
        if core.atlas.take_dropped_textures() {
            core.atlas.schedule_reclaim_poll();
        }
        true
    }
}

impl WgpuRendererCore {
    fn new(
        context: &WgpuContext,
        atlas: Arc<WgpuAtlas>,
        target_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
    ) -> Self {
        let device = Arc::clone(&context.device);
        let queue = Arc::clone(&context.queue);
        let rendering_params = RenderingParameters::new();
        let uses_texture_instance_data = context.uses_texture_instance_data();
        let dual_source_blending = context.supports_dual_source_blending();
        let bind_group_layouts =
            Self::create_bind_group_layouts(&device, uses_texture_instance_data);
        let pipelines = Self::create_pipelines(
            &device,
            &bind_group_layouts,
            target_format,
            alpha_mode,
            dual_source_blending,
            uses_texture_instance_data,
        );
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform_alignment = device.limits().min_uniform_buffer_offset_alignment as u64;
        let globals_size = std::mem::size_of::<GlobalParams>() as u64;
        let gamma_size = std::mem::size_of::<GammaParams>() as u64;
        let gamma_offset = globals_size.next_multiple_of(uniform_alignment);
        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals_buffer"),
            size: gamma_offset + gamma_size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (max_instance_data_size, instance_data_alignment) = if uses_texture_instance_data {
            let max_texture_dimension = device.limits().max_texture_dimension_2d;
            let max_instance_data_size = (u64::from(max_texture_dimension).pow(2)
                * INSTANCE_TEXTURE_TEXEL_SIZE)
                .min(MAX_INSTANCE_BUFFER_SIZE);
            (max_instance_data_size, INSTANCE_TEXTURE_TEXEL_SIZE)
        } else {
            let max_buffer_size = device
                .limits()
                .max_buffer_size
                .min(device.limits().max_storage_buffer_binding_size)
                .min(MAX_INSTANCE_BUFFER_SIZE);
            (
                max_buffer_size,
                device.limits().min_storage_buffer_offset_alignment as u64,
            )
        };
        let (instance_data, instance_data_capacity) = Self::create_instance_data(
            &device,
            uses_texture_instance_data,
            DEFAULT_INSTANCE_DATA_SIZE.min(max_instance_data_size),
        );
        let globals_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals_bind_group"),
            layout: &bind_group_layouts.globals,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &globals_buffer,
                        offset: 0,
                        size: NonZeroU64::new(globals_size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &globals_buffer,
                        offset: gamma_offset,
                        size: NonZeroU64::new(gamma_size),
                    }),
                },
            ],
        });
        let max_texture_size = device.limits().max_texture_dimension_2d;

        let surface_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let surface_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("surface_uniform_buffer"),
            size: std::mem::size_of::<SurfaceParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blur_params_stride =
            (std::mem::size_of::<BlurParams>() as u64).next_multiple_of(uniform_alignment);
        let blur_params_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur_params_buffer"),
            size: blur_params_stride * BLUR_PARAMS_SLOTS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            resources: WgpuResources {
                device,
                queue,
                pipelines,
                bind_group_layouts,
                atlas_sampler,
                surface_sampler,
                surface_uniform_buffer,
                blur_params_buffer,
                atlas_texture_bind_groups: FxHashMap::default(),
                globals_buffer,
                globals_bind_group,
                instance_data,
                intermediate_texture_size: None,
                path_intermediate_texture: None,
                path_intermediate_view: None,
                scene_color_texture: None,
                scene_color_view: None,
                blur_ping_texture: None,
                blur_ping_view: None,
                blur_pong_texture: None,
                blur_pong_view: None,
                group_textures: Vec::new(),
                group_views: Vec::new(),
            },
            atlas,
            instance_scratch: GpuInstanceScratch::default(),
            retained_scene: None,
            instance_generation: 0,
            uploaded_frame_uniforms: None,
            blur_params_stride,
            blur_params_slot: std::cell::Cell::new(0),
            frame_size: Size {
                width: DevicePixels(1),
                height: DevicePixels(1),
            },
            gamma_offset,
            instance_data_capacity,
            initial_instance_capacity: instance_data_capacity,
            low_usage_frames: 0,
            low_usage_peak: 0,
            max_instance_data_size,
            instance_data_alignment,
            uses_texture_instance_data,
            rendering_params,
            is_bgr: false,
            dual_source_blending,
            transient_attachments: context.supports_transient_attachments(),
            adapter_info: context.adapter.get_info(),
            depth_texture: None,
            target_format,
            max_texture_size,
        }
    }

    fn resources(&self) -> &WgpuResources {
        &self.resources
    }

    fn rebuild_pipelines(
        &mut self,
        surface_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
    ) {
        self.target_format = surface_format;
        self.retained_scene = None;
        self.resources.pipelines = Self::create_pipelines(
            &self.resources.device,
            &self.resources.bind_group_layouts,
            surface_format,
            alpha_mode,
            self.dual_source_blending,
            self.uses_texture_instance_data,
        );
    }

    fn create_path_intermediate(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("path_intermediate"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    }

    fn ensure_path_intermediate(&mut self) {
        let resources = &mut self.resources;
        if resources.path_intermediate_texture.is_none() {
            let (texture, view) = Self::create_path_intermediate(
                &resources.device,
                self.target_format,
                self.frame_size.width.0 as u32,
                self.frame_size.height.0 as u32,
            );
            resources.path_intermediate_texture = Some(texture);
            resources.path_intermediate_view = Some(view);
        }
    }

    fn resources_mut(&mut self) -> &mut WgpuResources {
        &mut self.resources
    }

    fn render_frame(
        &mut self,
        scene: &Scene,
        target_view: &wgpu::TextureView,
        size: Size<DevicePixels>,
        clear_color: wgpu::Color,
        queries: Option<&mut (dyn FrameQueries + 'static)>,
    ) -> Result<()> {
        anyhow::ensure!(
            size.width.0 > 0 && size.height.0 > 0,
            "invalid render target size: {size:?}"
        );
        anyhow::ensure!(
            size.width.0 as u32 <= self.max_texture_size
                && size.height.0 as u32 <= self.max_texture_size,
            "render target size {size:?} exceeds maximum texture dimension {}",
            self.max_texture_size
        );

        self.frame_size = size;
        self.atlas.before_frame();
        if self.resources.intermediate_texture_size != Some(size) {
            self.retained_scene = None;
            self.resources.invalidate_intermediate_textures();
            self.resources.intermediate_texture_size = Some(size);
        }
        if !scene.backdrop_filters.is_empty() || !scene.filter_boundaries.is_empty() {
            self.ensure_blur_textures();
        } else {
            self.resources.release_blur_textures();
        }
        if scene.filter_boundaries.is_empty() {
            self.resources.group_textures.clear();
            self.resources.group_views.clear();
        } else {
            self.ensure_filter_group_textures(filter_group_depth(&scene.filter_boundaries));
        }

        let gamma_params = GammaParams {
            gamma_ratios: self.rendering_params.gamma_ratios,
            grayscale_enhanced_contrast: self.rendering_params.grayscale_enhanced_contrast,
            subpixel_enhanced_contrast: self.rendering_params.subpixel_enhanced_contrast,
            is_bgr: self.is_bgr as u32,
            pad: 0,
        };
        if self
            .uploaded_frame_uniforms
            .as_ref()
            .is_none_or(|(_, previous)| *previous != gamma_params)
        {
            self.retained_scene = None;
            self.resources.queue.write_buffer(
                &self.resources.globals_buffer,
                self.gamma_offset,
                bytemuck::bytes_of(&gamma_params),
            );
        }

        self.record_frame(scene, target_view, size, clear_color, gamma_params, queries)
            .inspect_err(|_| {
                // Queue writes are staged before encoding; flush them even if the frame fails.
                self.resources.queue.submit(std::iter::empty());
            })
    }

    fn write_frame_uniforms(&mut self, globals: GlobalParams, gamma: GammaParams) {
        if self.uploaded_frame_uniforms != Some((globals, gamma)) {
            self.resources.queue.write_buffer(
                &self.resources.globals_buffer,
                0,
                bytemuck::bytes_of(&globals),
            );
            self.uploaded_frame_uniforms = Some((globals, gamma));
        }
    }

    fn record_frame(
        &mut self,
        scene: &Scene,
        frame_view: &wgpu::TextureView,
        size: Size<DevicePixels>,
        clear_color: wgpu::Color,
        gamma_params: GammaParams,
        mut queries: Option<&mut (dyn FrameQueries + 'static)>,
    ) -> Result<()> {
        self.ensure_depth_texture(size);
        if let [path] = scene.paths.as_slice()
            && let Some(id) = scene.retained_path_scene_id()
            && scene.backdrop_filters.is_empty()
            && scene.filter_boundaries.is_empty()
            && scene.surfaces.is_empty()
            && scene.native_views.is_empty()
            && queries.is_none()
            && let Some(instance) = simple_path(path)
        {
            let globals = GlobalParams {
                viewport_size: [size.width.0 as f32, size.height.0 as f32],
                path_paint_base: 0,
                path_curve_base: 0,
                depth_scale: 0.,
                quad_count: 0,
                premultiplied_alpha: self.resources.pipelines.premultiplied_alpha as u32,
                pad: 0,
            };
            self.write_frame_uniforms(globals, gamma_params);
            return self.render_retained_scene(scene, id, instance, frame_view, clear_color);
        }
        self.retained_scene = None;
        self.resources.release_path_textures();
        let mut cursor = InstanceCursor::default();
        let instance_bindings = self
            .write_instances(scene, &mut cursor)
            .with_context(|| {
                format!(
                    "scene too large: {} paths, {} shadows, {} quads, {} underlines, {} monochrome sprites, {} subpixel sprites, {} polychrome sprites",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.subpixel_sprites.len(),
                    scene.polychrome_sprites.len(),
                )
            })?;
        let filtered = self.resources.scene_color_view.is_some();
        let depth_scale = if filtered {
            0.
        } else {
            quad_depth_scale(scene.quads.len())
        };
        let globals = GlobalParams {
            viewport_size: [size.width.0 as f32, size.height.0 as f32],
            path_paint_base: instance_bindings.path_tiles.paint_base,
            path_curve_base: instance_bindings.path_tiles.curve_base,
            depth_scale,
            quad_count: scene.quads.len() as u32,
            premultiplied_alpha: self.resources().pipelines.premultiplied_alpha as u32,
            pad: 0,
        };
        self.write_frame_uniforms(globals, gamma_params);
        self.prepare_texture_bind_groups(scene);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        let surface_bindings = self.surface_bindings(scene)?;
        let depth_view = &self
            .depth_texture
            .as_ref()
            .context("depth texture missing")?
            .view;
        // Quads are written first, so their instance indices are their
        // indices in `scene.quads` on both transports, which the quad depths
        // rely on.
        debug_assert_eq!(instance_bindings.quads.first_instance, 0);

        let mut encoder =
            self.resources()
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("main_encoder"),
                });

        let scene_color_view = self.resources().scene_color_view.clone();
        // The active render target. While inside a content-filter (`filter`) group it points
        // at a group texture so the group renders in isolation.
        let mut current_target = match &scene_color_view {
            Some(view) => view.clone(),
            None => frame_view.clone(),
        };
        // One group texture per nesting depth; empty when not blurring.
        let group_views = self.resources().group_views.clone();
        // (boundary, parent target to composite back into, whether this level is isolated).
        let mut filter_stack: Vec<(FilterBoundary, wgpu::TextureView, bool)> = Vec::new();

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main_pass"),
                timestamp_writes: queries
                    .as_deref_mut()
                    .and_then(|queries| queries.timestamp_writes()),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &current_target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if let Some(queries) = queries.as_deref_mut() {
                queries.pass_began(&mut pass);
            }
            pass.set_bind_group(0, &self.resources().globals_bind_group, &[]);

            if !filtered {
                self.draw_instances(
                    &instance_bindings.quads,
                    &self.resources().pipelines.opaque_quads,
                    instance_range(0..scene.quads.len()),
                    &mut pass,
                );
            }
            let viewport_width = size.width.0 as f32;
            let viewport_height = size.height.0 as f32;
            let mut quad_cursor: u32 = 0;
            let mut path_tile_cursor = 0;
            for batch in scene.batches() {
                // Quad shaders assign each quad its own depth. Other batches use
                // the depth of the last quad processed before them: under
                // GreaterEqual, using the next quad's depth lets earlier sprites,
                // paths, and shadows pass over later opaque quads, while the
                // previous quad's equal depth still passes over same-order quads.
                let (minimum_depth, maximum_depth) = if matches!(&batch, PrimitiveBatch::Quads(_)) {
                    (0.0, 1.0)
                } else {
                    let depth = if quad_cursor == 0 {
                        0.0
                    } else {
                        quad_depth(quad_cursor - 1, depth_scale)
                    };
                    (depth, depth)
                };
                pass.set_viewport(
                    0.0,
                    0.0,
                    viewport_width,
                    viewport_height,
                    minimum_depth,
                    maximum_depth,
                );

                match batch {
                    PrimitiveBatch::Quads(range) => {
                        quad_cursor += range.len() as u32;
                        self.draw_instances(
                            &instance_bindings.quads,
                            &self.resources().pipelines.quads,
                            instance_range(range),
                            &mut pass,
                        )
                    }
                    PrimitiveBatch::Shadows(range) => self.draw_instances(
                        &instance_bindings.shadows,
                        &self.resources().pipelines.shadows,
                        instance_range(range),
                        &mut pass,
                    ),
                    PrimitiveBatch::Paths(range) => {
                        let tiles_start = path_tile_cursor;
                        path_tile_cursor += scene.paths[range]
                            .iter()
                            .map(PaintedPath::tile_count)
                            .sum::<usize>();
                        self.draw_instances(
                            &instance_bindings.path_tiles.tiles,
                            &self.resources().pipelines.path_tiles,
                            instance_range(tiles_start..path_tile_cursor),
                            &mut pass,
                        )
                    }
                    PrimitiveBatch::Underlines(range) => {
                        self.draw_instances(
                            &instance_bindings.underlines,
                            &self.resources().pipelines.underlines,
                            instance_range(range),
                            &mut pass,
                        );
                    }
                    PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                        self.draw_sprites(
                            &instance_bindings.monochrome_sprites,
                            texture_id,
                            &self.resources().pipelines.mono_sprites,
                            instance_range(range),
                            &mut pass,
                        )?;
                    }
                    PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                        let resources = self.resources();
                        self.draw_sprites(
                            &instance_bindings.subpixel_sprites,
                            texture_id,
                            resources
                                .pipelines
                                .subpixel_sprites
                                .as_ref()
                                .unwrap_or(&resources.pipelines.mono_sprites),
                            instance_range(range),
                            &mut pass,
                        )?;
                    }
                    PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                        self.draw_sprites(
                            &instance_bindings.polychrome_sprites,
                            texture_id,
                            &self.resources().pipelines.poly_sprites,
                            instance_range(range),
                            &mut pass,
                        )?;
                    }
                    PrimitiveBatch::Surfaces(range) => {
                        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                        for binding in &surface_bindings[range] {
                            pass.set_pipeline(&self.resources().pipelines.surfaces);
                            pass.set_bind_group(0, &self.resources().globals_bind_group, &[]);
                            pass.set_bind_group(1, binding, &[]);
                            pass.draw(0..4, 0..1);
                        }
                        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
                        let _ = range;
                    }
                    PrimitiveBatch::BackdropFilters(range) => {
                        // Interrupt the current pass, blur the content painted so far behind
                        // each backdrop's rounded rect, then resume drawing on top.
                        if let Some(queries) = queries.as_deref_mut() {
                            queries.pass_ending(&mut pass);
                        }
                        drop(pass);
                        for filter in &scene.backdrop_filters[range] {
                            self.draw_backdrop_filter(&mut encoder, filter, &current_target);
                        }
                        pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("main_pass_continued"),
                            timestamp_writes: queries
                                .as_deref_mut()
                                .and_then(|queries| queries.timestamp_writes()),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &current_target,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                                depth_slice: None,
                            })],
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: depth_view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(0.0),
                                        store: wgpu::StoreOp::Discard,
                                    }),
                                    stencil_ops: None,
                                },
                            ),

                            ..Default::default()
                        });
                        if let Some(queries) = queries.as_deref_mut() {
                            queries.pass_began(&mut pass);
                        }
                        pass.set_bind_group(0, &self.resources().globals_bind_group, &[]);
                    }
                    PrimitiveBatch::FilterBoundary(ix) => {
                        let boundary = scene.filter_boundaries[ix].clone();
                        if boundary.is_start {
                            // Each isolated nesting level uses its own group texture from the
                            // pool (indexed by current isolation depth). Beyond the pool size
                            // (MAX_FILTER_DEPTH) deeper filters render inline without isolation
                            // rather than corrupting an outer group.
                            let depth = filter_stack.iter().filter(|entry| entry.2).count();
                            if depth < group_views.len() {
                                if let Some(queries) = queries.as_deref_mut() {
                                    queries.pass_ending(&mut pass);
                                }
                                drop(pass);
                                let parent = current_target.clone();
                                current_target = group_views[depth].clone();
                                filter_stack.push((boundary, parent, true));
                                pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("filter_group"),
                                    timestamp_writes: queries
                                        .as_deref_mut()
                                        .and_then(|queries| queries.timestamp_writes()),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: &current_target,
                                        resolve_target: None,
                                        ops: wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                            store: wgpu::StoreOp::Store,
                                        },
                                        depth_slice: None,
                                    })],
                                    depth_stencil_attachment: Some(
                                        wgpu::RenderPassDepthStencilAttachment {
                                            view: depth_view,
                                            depth_ops: Some(wgpu::Operations {
                                                load: wgpu::LoadOp::Clear(0.0),
                                                store: wgpu::StoreOp::Discard,
                                            }),
                                            stencil_ops: None,
                                        },
                                    ),

                                    ..Default::default()
                                });
                                if let Some(queries) = queries.as_deref_mut() {
                                    queries.pass_began(&mut pass);
                                }
                                pass.set_bind_group(0, &self.resources().globals_bind_group, &[]);
                            } else {
                                filter_stack.push((boundary, current_target.clone(), false));
                            }
                        } else if let Some((boundary, parent, isolated)) = filter_stack.pop() {
                            if isolated {
                                if let Some(queries) = queries.as_deref_mut() {
                                    queries.pass_ending(&mut pass);
                                }
                                drop(pass);
                                self.blur_and_composite(
                                    &mut encoder,
                                    &current_target,
                                    &parent,
                                    boundary.bounds,
                                    boundary.content_mask.bounds,
                                    [
                                        boundary.corner_radii.top_left.0,
                                        boundary.corner_radii.top_right.0,
                                        boundary.corner_radii.bottom_right.0,
                                        boundary.corner_radii.bottom_left.0,
                                    ],
                                    max_blur_radius(&boundary.filters),
                                    terminal_post_process_filter(&boundary.filters),
                                    boundary.opacity,
                                    boundary.clip_rounded,
                                    boundary.corner_shape,
                                );
                                current_target = parent;
                                pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("main_pass_continued"),
                                    timestamp_writes: queries
                                        .as_deref_mut()
                                        .and_then(|queries| queries.timestamp_writes()),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: &current_target,
                                        resolve_target: None,
                                        ops: wgpu::Operations {
                                            load: wgpu::LoadOp::Load,
                                            store: wgpu::StoreOp::Store,
                                        },
                                        depth_slice: None,
                                    })],
                                    depth_stencil_attachment: Some(
                                        wgpu::RenderPassDepthStencilAttachment {
                                            view: depth_view,
                                            depth_ops: Some(wgpu::Operations {
                                                load: wgpu::LoadOp::Clear(0.0),
                                                store: wgpu::StoreOp::Discard,
                                            }),
                                            stencil_ops: None,
                                        },
                                    ),

                                    ..Default::default()
                                });
                                if let Some(queries) = queries.as_deref_mut() {
                                    queries.pass_began(&mut pass);
                                }
                                pass.set_bind_group(0, &self.resources().globals_bind_group, &[]);
                            }
                        }
                    }
                    PrimitiveBatch::NativeViews(_) => {}
                }
            }
            if let Some(queries) = queries {
                queries.pass_ending(&mut pass);
            }
        }

        // Present the offscreen scene by copying it into the swapchain texture. Skipped when
        // rendering went straight to the swapchain (no filters this frame).
        if let Some(scene_color_view) = &scene_color_view {
            self.blit_to_frame(&mut encoder, scene_color_view, &frame_view);
        }

        self.submit_frame(encoder.finish())?;
        self.record_frame_usage(cursor.previous_bytes + cursor.offset);
        Ok(())
    }

    fn submit_frame(&self, commands: wgpu::CommandBuffer) -> Result<()> {
        let submissions = self.atlas.take_gpu_submissions();
        let index = self.resources().queue.submit(std::iter::once(commands));
        // Browser WebGPU has no pollable index. Its promise still owns the receipts
        // until completion; WebGL, like native wgpu-core, returns an index on success.
        if index.is_none() && self.adapter_info.backend != wgpu::Backend::BrowserWebGpu {
            // No completion callback will fire if the queue rejected this frame.
            for submission in submissions {
                submission.fail();
            }
            anyhow::bail!("GPU frame submission did not start");
        }
        if !submissions.is_empty() {
            #[cfg(not(target_family = "wasm"))]
            let progress = submissions.clone();
            #[cfg(not(target_family = "wasm"))]
            let device = self.resources().device.clone();
            self.resources().queue.on_submitted_work_done(move || {
                for submission in submissions {
                    submission.complete();
                }
            });
            // On native backends, completion must keep progressing even when the window closes
            // or stops drawing. On wasm, WebGPU completion callbacks are driven by browser
            // promises and `wgpu::Device` is single-threaded.
            #[cfg(not(target_family = "wasm"))]
            std::thread::spawn(move || {
                while progress.iter().any(|submission| !submission.is_complete()) {
                    if device.poll(wgpu::PollType::Poll).is_err() {
                        for submission in &progress {
                            submission.fail();
                        }
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            });
            #[cfg(target_family = "wasm")]
            let _ = self.resources().device.poll(wgpu::PollType::Poll);
        }
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn surface_bindings(&self, scene: &Scene) -> Result<Vec<wgpu::BindGroup>> {
        use wgpu::util::DeviceExt;
        let resources = self.resources();
        scene
            .surfaces
            .iter()
            .map(|surface| {
                let view = if let Some(view) = surface.texture.downcast_ref::<wgpu::TextureView>() {
                    view.clone()
                } else {
                    surface
                        .texture
                        .downcast_ref::<wgpu::Texture>()
                        .context("invalid native wgpu surface")?
                        .create_view(&Default::default())
                };
                let params = SurfaceParams {
                    bounds: surface.bounds.into(),
                    content_mask: surface.content_mask.bounds.into(),
                    opacity: surface.opacity,
                    rotation: surface.rotation,
                    sample_size: [
                        surface.sample_size.width.0 as f32,
                        surface.sample_size.height.0 as f32,
                    ],
                };
                // Each surface needs immutable parameters: multiple previews can share a texture in one pass.
                let buffer =
                    resources
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("native surface parameters"),
                            contents: bytemuck::bytes_of(&params),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                Ok(resources
                    .device
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("native surface"),
                        layout: &resources.bind_group_layouts.surfaces,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(
                                    &resources.surface_sampler,
                                ),
                            },
                        ],
                    }))
            })
            .collect()
    }

    fn ensure_blur_textures(&mut self) {
        if self.resources().scene_color_texture.is_some() {
            return;
        }
        let format = self.target_format;
        let width = self.frame_size.width.0 as u32;
        let height = self.frame_size.height.0 as u32;
        let blur_width = (width / 2).max(1);
        let blur_height = (height / 2).max(1);
        let resources = self.resources_mut();

        let (t, v) = Self::create_path_intermediate(&resources.device, format, width, height);
        resources.scene_color_texture = Some(t);
        resources.scene_color_view = Some(v);
        let (t, v) =
            Self::create_path_intermediate(&resources.device, format, blur_width, blur_height);
        resources.blur_ping_texture = Some(t);
        resources.blur_ping_view = Some(v);
        let (t, v) =
            Self::create_path_intermediate(&resources.device, format, blur_width, blur_height);
        resources.blur_pong_texture = Some(t);
        resources.blur_pong_view = Some(v);
    }

    fn ensure_filter_group_textures(&mut self, needed_depth: usize) {
        let format = self.target_format;
        let width = self.frame_size.width.0 as u32;
        let height = self.frame_size.height.0 as u32;
        let resources = self.resources_mut();
        resources.group_textures.truncate(needed_depth);
        resources.group_views.truncate(needed_depth);
        while resources.group_textures.len() < needed_depth {
            let (t, v) = Self::create_path_intermediate(&resources.device, format, width, height);
            resources.group_textures.push(t);
            resources.group_views.push(v);
        }
    }

    fn make_blur_bind_group(
        &self,
        params: BlurParams,
        source: &wgpu::TextureView,
        secondary_source: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        let resources = self.resources();
        let slot = self.blur_params_slot.get() % BLUR_PARAMS_SLOTS;
        self.blur_params_slot.set(slot + 1);
        let offset = slot * self.blur_params_stride;
        resources.queue.write_buffer(
            &resources.blur_params_buffer,
            offset,
            bytemuck::bytes_of(&params),
        );
        resources
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blur_bind_group"),
                layout: &resources.bind_group_layouts.blur,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &resources.blur_params_buffer,
                            offset,
                            size: NonZeroU64::new(std::mem::size_of::<BlurParams>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&resources.surface_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(
                            secondary_source.unwrap_or(source),
                        ),
                    },
                ],
            })
    }

    fn run_blur_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        label: &str,
        pipeline: &wgpu::RenderPipeline,
        target: &wgpu::TextureView,
        source: &wgpu::TextureView,
        params: BlurParams,
        scissor: [u32; 4],
    ) {
        let bind_group = self.make_blur_bind_group(params, source, None);
        let resources = self.resources();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &resources.globals_bind_group, &[]);
        pass.set_bind_group(1, &bind_group, &[]);
        pass.set_scissor_rect(scissor[0], scissor[1], scissor[2], scissor[3]);
        pass.draw(0..3, 0..1);
    }

    fn blur_and_composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        bounds: Bounds<ScaledPixels>,
        content_mask: Bounds<ScaledPixels>,
        corner_radii: [f32; 4],
        blur_radius: f32,
        post_process: Option<ScaledTerminalPostProcessFilter>,
        opacity: f32,
        // Backdrop clips to the rounded rect; content (`filter`) bleeds past its bounds.
        clip_rounded: bool,
        corner_shape: u32,
    ) {
        let full_w = self.frame_size.width.0 as u32;
        let full_h = self.frame_size.height.0 as u32;
        let blur_width = (full_w / 2).max(1) as f32;
        let blur_height = (full_h / 2).max(1) as f32;
        let hw = (full_w / 2).max(1);
        let hh = (full_h / 2).max(1);

        // Owned handles so the passes below don't borrow `self`.
        let (ping, pong) = {
            let resources = self.resources();
            match (
                resources.blur_ping_view.as_ref(),
                resources.blur_pong_view.as_ref(),
            ) {
                (Some(ping), Some(pong)) => (ping.clone(), pong.clone()),
                _ => return,
            }
        };

        if let Some(post) = post_process {
            let has_bloom = post.bloom > 0.001;
            if has_bloom {
                let bloom_radius = post.bloom_radius.0.max(2.0);
                let bloom_sigma = (bloom_radius * 0.5).max(1.0);
                let ideal_taps = (3.0 * bloom_sigma).ceil();
                let tap_count = ideal_taps.clamp(1.0, 32.0);
                let tap_step = (ideal_taps / tap_count).max(1.0);
                let dilation = 3.0 * bloom_radius;
                let x0 = (((bounds.origin.x.0 - dilation) * 0.5).floor().max(0.0) as u32).min(hw);
                let y0 = (((bounds.origin.y.0 - dilation) * 0.5).floor().max(0.0) as u32).min(hh);
                let x1 = ((((bounds.origin.x.0 + bounds.size.width.0 + dilation) * 0.5)
                    .ceil()
                    .max(0.0) as u32)
                    .min(hw))
                .max(x0);
                let y1 = ((((bounds.origin.y.0 + bounds.size.height.0 + dilation) * 0.5)
                    .ceil()
                    .max(0.0) as u32)
                    .min(hh))
                .max(y0);
                let scissor = [x0, y0, x1 - x0, y1 - y0];
                if scissor[2] > 0 && scissor[3] > 0 {
                    self.run_blur_pass(
                        encoder,
                        "terminal_bloom_downsample",
                        &self.resources().pipelines.blur_downsample,
                        &ping,
                        source,
                        BlurParams {
                            downsample: 1.0,
                            bloom_intensity: post.bloom,
                            ..Default::default()
                        },
                        scissor,
                    );
                    self.run_blur_pass(
                        encoder,
                        "terminal_bloom_horizontal",
                        &self.resources().pipelines.blur,
                        &pong,
                        &ping,
                        BlurParams {
                            direction: [1.0 / blur_width, 0.0],
                            sigma: bloom_sigma,
                            tap_count,
                            tap_step,
                            ..Default::default()
                        },
                        scissor,
                    );
                    self.run_blur_pass(
                        encoder,
                        "terminal_bloom_vertical",
                        &self.resources().pipelines.blur,
                        &ping,
                        &pong,
                        BlurParams {
                            direction: [0.0, 1.0 / blur_height],
                            sigma: bloom_sigma,
                            tap_count,
                            tap_step,
                            ..Default::default()
                        },
                        scissor,
                    );
                }
            }
            let params = BlurParams {
                bounds: bounds.into(),
                content_mask: content_mask.into(),
                corner_radii,
                opacity,
                clip_rounded: 1.0,
                corner_shape,
                downsample: 0.0,
                bloom_intensity: post.bloom,
                crt_curvature: post.crt_curvature,
                crt_scanlines: post.crt_scanlines,
                crt_collapse: post.crt_collapse,
                ..Default::default()
            };
            let bind_group = self.make_blur_bind_group(
                params,
                source,
                Some(if has_bloom { &ping } else { source }),
            );
            let resources = self.resources();
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terminal_post_composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&resources.pipelines.blur_composite);
            pass.set_bind_group(0, &resources.globals_bind_group, &[]);
            pass.set_bind_group(1, &bind_group, &[]);
            pass.draw(0..4, 0..1);
            return;
        }

        // Sigma is halved because the blur runs at half resolution.
        let sigma = (blur_radius * 0.5).max(0.0);
        // Span ±3σ. If that needs more than 32 taps, spread the taps apart (tap_step > 1) rather
        // than truncating the kernel — keeps very large radii from clipping (review #6).
        let ideal_taps = (3.0 * sigma).ceil();
        let tap_count = ideal_taps.clamp(1.0, 32.0);
        let tap_step = (ideal_taps / tap_count).max(1.0);

        // Limit the half-res passes to the element bounds dilated by the kernel radius (3·sigma,
        // full-res) — outside that the composite never samples, so there's no reason to blur it.
        let dilation = 3.0 * blur_radius;
        let x0 = (((bounds.origin.x.0 - dilation) * 0.5).floor().max(0.0) as u32).min(hw);
        let y0 = (((bounds.origin.y.0 - dilation) * 0.5).floor().max(0.0) as u32).min(hh);
        let x1 = ((((bounds.origin.x.0 + bounds.size.width.0 + dilation) * 0.5)
            .ceil()
            .max(0.0) as u32)
            .min(hw))
        .max(x0);
        let y1 = ((((bounds.origin.y.0 + bounds.size.height.0 + dilation) * 0.5)
            .ceil()
            .max(0.0) as u32)
            .min(hh))
        .max(y0);
        let scissor = [x0, y0, x1 - x0, y1 - y0];
        if sigma > 0.0 && (scissor[2] == 0 || scissor[3] == 0) {
            return;
        }

        // Clip-only layers preserve full-resolution pixels.
        if sigma > 0.0 {
            // Downsample source -> ping, then separable gaussian ping -> pong -> ping.
            self.run_blur_pass(
                encoder,
                "blur_downsample",
                &self.resources().pipelines.blur_downsample,
                &ping,
                source,
                BlurParams {
                    downsample: 1.0,
                    ..Default::default()
                },
                scissor,
            );
            self.run_blur_pass(
                encoder,
                "blur_horizontal",
                &self.resources().pipelines.blur,
                &pong,
                &ping,
                BlurParams {
                    direction: [1.0 / blur_width, 0.0],
                    sigma,
                    tap_count,
                    tap_step,
                    ..Default::default()
                },
                scissor,
            );
            self.run_blur_pass(
                encoder,
                "blur_vertical",
                &self.resources().pipelines.blur,
                &ping,
                &pong,
                BlurParams {
                    direction: [0.0, 1.0 / blur_height],
                    sigma,
                    tap_count,
                    tap_step,
                    ..Default::default()
                },
                scissor,
            );
        }
        // Composite the result into the target (loads existing content). For content blur
        // the quad covers the dilated region so the blur can fade out past the element box (no
        // sharp clip); for backdrop the quad is the element bounds and the shader clips to the
        // rounded rect.
        let composite_bounds = if clip_rounded {
            bounds
        } else {
            bounds.dilate(ScaledPixels(dilation))
        };
        let params = BlurParams {
            bounds: composite_bounds.into(),
            content_mask: content_mask.into(),
            corner_radii,
            opacity,
            clip_rounded: if clip_rounded { 1.0 } else { 0.0 },
            corner_shape,
            downsample: if sigma > 0.0 { 1.0 } else { 0.0 },
            ..Default::default()
        };
        let bind_group =
            self.make_blur_bind_group(params, if sigma > 0.0 { &ping } else { source }, None);
        let resources = self.resources();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blur_composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_pipeline(&resources.pipelines.blur_composite);
        pass.set_bind_group(0, &resources.globals_bind_group, &[]);
        pass.set_bind_group(1, &bind_group, &[]);
        pass.draw(0..4, 0..1);
    }

    fn draw_backdrop_filter(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        filter: &BackdropFilter,
        scene_color_view: &wgpu::TextureView,
    ) {
        self.blur_and_composite(
            encoder,
            scene_color_view,
            scene_color_view,
            filter.bounds,
            filter.content_mask.bounds,
            [
                filter.corner_radii.top_left.0,
                filter.corner_radii.top_right.0,
                filter.corner_radii.bottom_right.0,
                filter.corner_radii.bottom_left.0,
            ],
            max_blur_radius(&filter.filters),
            None,
            filter.opacity,
            true,
            filter.corner_shape,
        );
    }

    fn blit_to_frame(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        frame_view: &wgpu::TextureView,
    ) {
        let bind_group = self.make_blur_bind_group(BlurParams::default(), source, None);
        let resources = self.resources();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene_blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: frame_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_pipeline(&resources.pipelines.blur_downsample);
        pass.set_bind_group(0, &resources.globals_bind_group, &[]);
        pass.set_bind_group(1, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn ensure_depth_texture(&mut self, size: Size<DevicePixels>) {
        let width = size.width.0 as u32;
        let height = size.height.0 as u32;
        if let Some(depth_texture) = &self.depth_texture
            && depth_texture.texture.width() == width
            && depth_texture.texture.height() == height
        {
            return;
        }
        let usage = if self.transient_attachments {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TRANSIENT_ATTACHMENT
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };
        let texture = self
            .resources()
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("depth_texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.depth_texture = Some(DepthTexture { texture, view });
    }

    fn write_instances(
        &mut self,
        scene: &Scene,
        cursor: &mut InstanceCursor,
    ) -> Result<InstanceBindings> {
        let mut scratch = std::mem::take(&mut self.instance_scratch);
        scratch.quads.clear();
        scratch.quads.extend(scene.quads.iter().map(GpuQuad::from));
        scratch.shadows.clear();
        scratch
            .shadows
            .extend(scene.shadows.iter().map(GpuShadow::from));
        scratch.underlines.clear();
        scratch
            .underlines
            .extend(scene.underlines.iter().map(GpuUnderline::from));
        scratch.monochrome_sprites.clear();
        scratch
            .monochrome_sprites
            .extend(scene.monochrome_sprites.iter().map(GpuTextSprite::from));
        scratch.subpixel_sprites.clear();
        scratch
            .subpixel_sprites
            .extend(scene.subpixel_sprites.iter().map(GpuTextSprite::from));
        scratch.polychrome_sprites.clear();
        scratch.polychrome_sprites.extend(
            scene
                .polychrome_sprites
                .iter()
                .map(GpuPolychromeSprite::from),
        );
        let result = (|| {
            Ok(InstanceBindings {
                quads: self.write_instance_binding("quads_bind_group", cursor, &scratch.quads)?,
                path_tiles: self.write_path_tiles(scene, cursor, &mut scratch)?,
                shadows: self.write_instance_binding(
                    "shadows_bind_group",
                    cursor,
                    &scratch.shadows,
                )?,
                underlines: self.write_instance_binding(
                    "underlines_bind_group",
                    cursor,
                    &scratch.underlines,
                )?,
                monochrome_sprites: self.write_instance_binding(
                    "monochrome_sprites_bind_group",
                    cursor,
                    &scratch.monochrome_sprites,
                )?,
                subpixel_sprites: self.write_instance_binding(
                    "subpixel_sprites_bind_group",
                    cursor,
                    &scratch.subpixel_sprites,
                )?,
                polychrome_sprites: self.write_instance_binding(
                    "polychrome_sprites_bind_group",
                    cursor,
                    &scratch.polychrome_sprites,
                )?,
            })
        })();
        self.instance_scratch = scratch;
        result
    }

    fn create_texture_bind_group(
        &self,
        label: &str,
        texture_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let resources = self.resources();
        resources
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &resources.bind_group_layouts.texture,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(texture_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&resources.atlas_sampler),
                    },
                ],
            })
    }

    fn prepare_texture_bind_groups(&mut self, scene: &Scene) {
        let mut texture_ids = SmallVec::<[AtlasTextureId; 8]>::new();
        for batch in scene.batches() {
            let texture_id = match batch {
                PrimitiveBatch::MonochromeSprites { texture_id, .. }
                | PrimitiveBatch::SubpixelSprites { texture_id, .. }
                | PrimitiveBatch::PolychromeSprites { texture_id, .. } => texture_id,
                _ => continue,
            };
            if !texture_ids.contains(&texture_id) {
                texture_ids.push(texture_id);
            }
        }

        self.resources_mut()
            .atlas_texture_bind_groups
            .retain(|texture_id, _| texture_ids.contains(texture_id));

        for texture_id in texture_ids {
            let Some(texture_info) = self.atlas.get_texture_info(texture_id) else {
                self.resources_mut()
                    .atlas_texture_bind_groups
                    .remove(&texture_id);
                continue;
            };
            let is_current = self
                .resources()
                .atlas_texture_bind_groups
                .get(&texture_id)
                .is_some_and(|cached| cached.texture_generation == texture_info.generation);
            if is_current {
                continue;
            }

            let bind_group =
                self.create_texture_bind_group("atlas_texture_bind_group", &texture_info.view);
            self.resources_mut().atlas_texture_bind_groups.insert(
                texture_id,
                CachedTextureBindGroup {
                    texture_generation: texture_info.generation,
                    bind_group,
                },
            );
        }
    }

    fn draw_instances(
        &self,
        instances: &InstanceBinding,
        pipeline: &wgpu::RenderPipeline,
        range: Range<u32>,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(1, &instances.bind_group, &[]);
        pass.draw(
            0..4,
            instances.first_instance + range.start..instances.first_instance + range.end,
        );
    }

    fn draw_sprites(
        &self,
        sprite_instances: &InstanceBinding,
        texture_id: AtlasTextureId,
        pipeline: &wgpu::RenderPipeline,
        range: Range<u32>,
        pass: &mut wgpu::RenderPass<'_>,
    ) -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        let resources = self.resources();
        // The atlas has released this texture; the batch belongs to a stale
        // paint that will be replaced once its view re-renders.
        let Some(texture) = resources.atlas_texture_bind_groups.get(&texture_id) else {
            return Ok(());
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(1, &sprite_instances.bind_group, &[]);
        pass.set_bind_group(2, &texture.bind_group, &[]);
        pass.draw(
            0..4,
            sprite_instances.first_instance + range.start
                ..sprite_instances.first_instance + range.end,
        );
        Ok(())
    }

    /// The alignment of an allocation of `byte_len` bytes of `stride`-sized
    /// records, and the bytes it takes up from that aligned offset.
    fn instance_allocation_layout(&self, stride: u64, byte_len: u64) -> (u64, u64) {
        // wgpu rejects zero-sized bindings, so empty primitive arrays still
        // reserve the 16-byte minimum.
        let size = byte_len.max(16);
        if self.uses_texture_instance_data {
            // The texture transport has no binding offset: the shader indexes
            // the instance texture absolutely, so each allocation must start on
            // a whole instance (a stride multiple) and a whole texel, and must
            // end on a texel boundary so the zero padding of its final partial
            // texel cannot overlap the next allocation.
            (
                least_common_multiple(self.instance_data_alignment, stride),
                size.next_multiple_of(INSTANCE_TEXTURE_TEXEL_SIZE),
            )
        } else {
            (self.instance_data_alignment.max(1), size)
        }
    }

    /// The most space `instances` can take up, including alignment padding.
    fn instance_allocation_bound<T>(&self, instances: &[T]) -> u64 {
        let stride = (std::mem::size_of::<T>() as u64).max(1);
        let (alignment, allocation_size) =
            self.instance_allocation_layout(stride, std::mem::size_of_val(instances) as u64);
        alignment + allocation_size
    }

    /// Grows the instance data up front if `size` more bytes won't fit, so the
    /// allocations that follow land in the same buffer or texture.
    fn reserve_instance_data(&mut self, cursor: &mut InstanceCursor, size: u64) -> Result<()> {
        if cursor.offset + size > self.instance_data_capacity {
            self.grow_instance_data(size)?;
            cursor.previous_bytes += cursor.offset;
            cursor.offset = 0;
        }
        Ok(())
    }

    fn write_instance_data<T: Pod>(
        &mut self,
        cursor: &mut InstanceCursor,
        instances: &[T],
    ) -> Result<InstanceAllocation> {
        let data: &[u8] = bytemuck::cast_slice(instances);
        let stride = (std::mem::size_of::<T>() as u64).max(1);
        let (alignment, allocation_size) =
            self.instance_allocation_layout(stride, data.len() as u64);
        let mut offset = (cursor.offset).next_multiple_of(alignment);
        if offset + allocation_size > self.instance_data_capacity {
            self.grow_instance_data(allocation_size)?;
            cursor.previous_bytes += cursor.offset;
            offset = 0;
        }
        cursor.offset = offset + allocation_size;

        let first_instance = if self.uses_texture_instance_data {
            u32::try_from(offset / stride).context("instance index exceeds u32 range")?
        } else {
            0
        };

        let resources = self.resources();
        if !data.is_empty() {
            match &resources.instance_data {
                InstanceData::Storage(buffer) => resources.queue.write_buffer(buffer, offset, data),
                InstanceData::Texture { .. } => {
                    Self::write_instance_texture(resources, offset, data)
                }
            }
        }
        Ok(InstanceAllocation {
            offset,
            size: (data.len() as u64).max(16),
            first_instance,
        })
    }

    fn instance_binding_resource(
        &self,
        allocation: &InstanceAllocation,
    ) -> wgpu::BindingResource<'_> {
        match &self.resources().instance_data {
            InstanceData::Storage(buffer) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: allocation.offset,
                size: NonZeroU64::new(allocation.size),
            }),
            InstanceData::Texture { view, .. } => wgpu::BindingResource::TextureView(view),
        }
    }

    fn write_instance_binding<T: Pod>(
        &mut self,
        label: &str,
        cursor: &mut InstanceCursor,
        instances: &[T],
    ) -> Result<InstanceBinding> {
        let allocation = self.write_instance_data(cursor, instances)?;
        let resources = self.resources();
        let bind_group = resources
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &resources.bind_group_layouts.instances,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.instance_binding_resource(&allocation),
                }],
            });
        Ok(InstanceBinding {
            bind_group,
            offset: allocation.offset,
            first_instance: allocation.first_instance,
        })
    }

    fn write_path_tiles(
        &mut self,
        scene: &Scene,
        cursor: &mut InstanceCursor,
        scratch: &mut GpuInstanceScratch,
    ) -> Result<PathTileBinding> {
        let (paint_data, curve_data, tile_data) =
            (&mut scratch.paints, &mut scratch.curves, &mut scratch.tiles);
        paint_data.clear();
        curve_data.clear();
        tile_data.clear();
        let xy = |p: gpui::Point<f32>| [p.x, p.y];
        for path in &scene.paths {
            let (paint, curves, tiles) = path.tile_data();
            let paint_index = u32::try_from(paint_data.len())?;
            let curve_start = u32::try_from(curve_data.len())?;
            paint_data.push(GpuPathPaint {
                bounds: paint.bounds.into(),
                content_mask: paint.content_mask.bounds.into(),
                color: (&paint.color).into(),
                even_odd: paint.even_odd.into(),
                pad: 0,
            });
            curve_data.extend(curves.iter().map(|c| GpuPathCurve {
                p0: xy(c.p0),
                p1: xy(c.p1),
                a: xy(c.a),
                b: xy(c.b),
                sign: c.sign,
                pad: 0,
            }));
            tile_data.extend(tiles.iter().map(|t| GpuPathTile {
                paint: paint_index,
                curve_start: curve_start + t.curve_start,
                curve_count: t.curve_count,
                backdrop: t.backdrop,
                top_left: xy(t.top_left),
                bottom_right: xy(t.bottom_right),
                reference: xy(t.reference),
                curves_top_left: xy(t.curves_top_left),
                curves_bottom_right: xy(t.curves_bottom_right),
            }));
        }

        // All three arrays are bound together, so they must not be split by a
        // grow partway through.
        let reserved = self.instance_allocation_bound(paint_data)
            + self.instance_allocation_bound(curve_data)
            + self.instance_allocation_bound(tile_data);
        self.reserve_instance_data(cursor, reserved)?;

        let paints = self.write_instance_data(cursor, paint_data)?;
        let curves = self.write_instance_data(cursor, curve_data)?;
        let tiles = self.write_instance_data(cursor, tile_data)?;

        let resources = self.resources();
        let bind_group = if self.uses_texture_instance_data {
            resources
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("path_tiles_bind_group"),
                    layout: &resources.bind_group_layouts.path_tiles,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.instance_binding_resource(&tiles),
                    }],
                })
        } else {
            resources
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("path_tiles_bind_group"),
                    layout: &resources.bind_group_layouts.path_tiles,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.instance_binding_resource(&tiles),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.instance_binding_resource(&curves),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.instance_binding_resource(&paints),
                        },
                    ],
                })
        };
        Ok(PathTileBinding {
            tiles: InstanceBinding {
                bind_group,
                offset: tiles.offset,
                first_instance: tiles.first_instance,
            },
            paint_base: paints.first_instance,
            curve_base: curves.first_instance,
        })
    }

    fn write_instance_texture(resources: &WgpuResources, offset: u64, data: &[u8]) {
        let InstanceData::Texture {
            texture,
            width,
            height,
            ..
        } = &resources.instance_data
        else {
            return;
        };
        let mut byte_offset = 0usize;
        let mut texel_offset = offset / INSTANCE_TEXTURE_TEXEL_SIZE;
        while byte_offset < data.len() {
            let x = (texel_offset % u64::from(*width)) as u32;
            let y = (texel_offset / u64::from(*width)) as u32;
            if y >= *height {
                // The capacity check in write_instance_binding should make this
                // unreachable. Truncating silently would leave stale bytes in the
                // texture and draw garbage for the remaining instances.
                debug_assert!(
                    false,
                    "instance texture write out of bounds: row {y} >= height {}",
                    *height
                );
                log::error!(
                    "instance texture write out of bounds; dropping {} bytes of instance data",
                    data.len() - byte_offset
                );
                return;
            }
            let available_texels = u64::from(*width - x);
            let remaining_bytes = data.len() - byte_offset;
            let complete_texels = remaining_bytes as u64 / INSTANCE_TEXTURE_TEXEL_SIZE;
            let texels = complete_texels.min(available_texels);
            if texels > 0 {
                let byte_count = (texels * INSTANCE_TEXTURE_TEXEL_SIZE) as usize;
                resources.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x, y, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &data[byte_offset..byte_offset + byte_count],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(byte_count as u32),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: texels as u32,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
                byte_offset += byte_count;
                texel_offset += texels;
                continue;
            }

            let mut final_texel = [0; INSTANCE_TEXTURE_TEXEL_SIZE as usize];
            final_texel[..remaining_bytes].copy_from_slice(&data[byte_offset..]);
            resources.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &final_texel,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(INSTANCE_TEXTURE_TEXEL_SIZE as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            break;
        }
    }

    fn grow_instance_data(&mut self, required: u64) -> Result<()> {
        let capacity = (self.instance_data_capacity * 2)
            .max(required.next_power_of_two())
            .min(self.max_instance_data_size);
        anyhow::ensure!(
            capacity >= required,
            "instance data needs {required} bytes, above the maximum of {}",
            self.max_instance_data_size
        );
        anyhow::ensure!(
            capacity > self.instance_data_capacity,
            "frame instance data exceeds the {}-byte maximum",
            self.max_instance_data_size
        );
        log::debug!(
            "instance data grown from {} to {capacity}",
            self.instance_data_capacity
        );
        // Bind groups created earlier in the frame keep the previous buffer or
        // texture alive, so allocations written before the grow remain valid;
        // only subsequent writes land in the new allocation.
        self.resize_instance_data(capacity);
        Ok(())
    }

    fn record_frame_usage(&mut self, used_bytes: u64) {
        if self.instance_data_capacity > self.initial_instance_capacity
            && used_bytes <= self.instance_data_capacity / 4
        {
            self.low_usage_frames += 1;
            self.low_usage_peak = self.low_usage_peak.max(used_bytes);
            if self.low_usage_frames >= 4 {
                // The current frame's command buffer is already submitted and retains its
                // own bind groups, so shrinking here frees oversized memory before idling.
                let target = self.low_usage_peak.saturating_mul(2).next_power_of_two();
                self.resize_instance_data(
                    target
                        .min(self.instance_data_capacity / 2)
                        .max(self.initial_instance_capacity),
                );
            }
        } else {
            self.low_usage_frames = 0;
            self.low_usage_peak = 0;
        }
    }

    fn resize_instance_data(&mut self, capacity: u64) {
        self.instance_generation = self.instance_generation.wrapping_add(1);
        self.retained_scene = None;
        (self.resources.instance_data, self.instance_data_capacity) = Self::create_instance_data(
            &self.resources.device,
            self.uses_texture_instance_data,
            capacity,
        );
        self.low_usage_frames = 0;
        self.low_usage_peak = 0;
    }

    fn create_instance_data(
        device: &wgpu::Device,
        uses_texture_instance_data: bool,
        capacity: u64,
    ) -> (InstanceData, u64) {
        if uses_texture_instance_data {
            return Self::create_instance_texture(
                device,
                capacity,
                device.limits().max_texture_dimension_2d,
            );
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instance_buffer"),
            size: capacity,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        (InstanceData::Storage(buffer), capacity)
    }
}

impl WgpuRenderer {
    /// Mark the surface as unconfigured so rendering is skipped until a new
    /// surface is provided via [`replace_surface`](Self::replace_surface).
    ///
    /// This does **not** drop the renderer — the device, queue, atlas, and
    /// pipelines stay alive.  Use this when the native window is destroyed
    /// (e.g. Android `TerminateWindow`) but you intend to re-create the
    /// surface later without losing cached atlas textures.
    pub fn unconfigure_surface(&mut self) {
        self.state = match std::mem::replace(&mut self.state, RendererState::Released) {
            RendererState::Ready { core, surface } => {
                drop(surface);
                RendererState::Unconfigured { core }
            }
            state @ (RendererState::Unconfigured { .. } | RendererState::Released) => state,
        };
        // Drop intermediate textures since they reference the old surface size.
        if let Some(core) = self.core_mut() {
            core.retained_scene = None;
            core.resources.invalidate_intermediate_textures();
        }
    }

    /// Replace the wgpu surface with a new one (e.g. after Android destroys
    /// and recreates the native window).  Keeps the device, queue, atlas, and
    /// all pipelines intact so cached `AtlasTextureId`s remain valid.
    ///
    /// The `instance` **must** be the same [`wgpu::Instance`] that was used to
    /// create the adapter and device (i.e. from the [`WgpuContext`]).  Using a
    /// different instance will cause a "Device does not exist" panic because
    /// the wgpu device is bound to its originating instance.
    #[cfg(not(target_family = "wasm"))]
    pub fn replace_surface<W: HasWindowHandle>(
        &mut self,
        window: &W,
        config: WgpuSurfaceConfig,
        instance: &wgpu::Instance,
    ) -> anyhow::Result<()> {
        let window_handle = window
            .window_handle()
            .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?;

        let surface = create_surface(instance, window_handle.as_raw())?;

        let width = (config.size.width.0 as u32).max(1);
        let height = (config.size.height.0 as u32).max(1);

        let alpha_mode = if config.transparent {
            self.transparent_alpha_mode
        } else {
            self.opaque_alpha_mode
        };
        let alpha_mode_changed = alpha_mode != self.surface_config.alpha_mode;

        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface_config.alpha_mode = alpha_mode;
        if let Some(mode) = config.preferred_present_mode {
            self.surface_config.present_mode = mode;
        }

        let mut core = match std::mem::replace(&mut self.state, RendererState::Released) {
            RendererState::Ready {
                core,
                surface: old_surface,
            } => {
                drop(old_surface);
                core
            }
            RendererState::Unconfigured { core } => core,
            RendererState::Released => {
                anyhow::bail!("Cannot replace the surface: GPU resources have been released")
            }
        };
        if alpha_mode_changed {
            core.rebuild_pipelines(self.surface_config.format, alpha_mode);
        }
        surface.configure(&core.resources.device, &self.surface_config);
        core.retained_scene = None;
        core.resources.invalidate_intermediate_textures();
        self.state = RendererState::Ready { surface, core };

        Ok(())
    }

    pub fn destroy(&mut self) {
        // Release surface-bound GPU resources eagerly so the underlying native
        // window can be destroyed before the renderer itself is dropped.
        self.state = RendererState::Released;
    }

    /// Returns true if the GPU device was lost and recovery is needed.
    pub fn device_lost(&self) -> bool {
        self.device_errors.device_lost()
    }

    /// Returns true if a redraw is needed because GPU state was cleared.
    /// Calling this method clears the flag.
    pub fn needs_redraw(&mut self) -> bool {
        std::mem::take(&mut self.needs_redraw)
    }

    /// Recovers from a lost GPU device by recreating the renderer with a new context.
    ///
    /// Call this after detecting `device_lost()` returns true.
    ///
    /// This method coordinates recovery across multiple windows:
    /// - The first window to call this will recreate the shared context
    /// - Subsequent windows will adopt the already-recovered context
    #[cfg(not(target_family = "wasm"))]
    pub fn recover<W>(&mut self, window: &W) -> anyhow::Result<WgpuRecoveryStatus>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
    {
        let gpu_context = self
            .context
            .as_ref()
            .expect("recover requires gpu_context")
            .clone();
        let now = Instant::now();

        let window_handle = window
            .window_handle()
            .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?;

        let config = WgpuSurfaceConfig {
            size: gpui::Size {
                width: gpui::DevicePixels(self.surface_config.width as i32),
                height: gpui::DevicePixels(self.surface_config.height as i32),
            },
            transparent: self.surface_config.alpha_mode != wgpu::CompositeAlphaMode::Opaque,
            preferred_present_mode: Some(self.surface_config.present_mode),
        };
        enum RecoveryAction {
            AdoptRecoveredContext,
            RebuildSharedContext,
        }

        let recovery_action = {
            let mut shared = gpu_context.shared.borrow_mut();
            if shared
                .context
                .as_ref()
                .is_some_and(|context| !context.device_lost())
            {
                RecoveryAction::AdoptRecoveredContext
            } else {
                if let Err(deferral) = shared.recovery.begin_rebuild(now) {
                    return Ok(deferral.into());
                }
                RecoveryAction::RebuildSharedContext
            }
        };

        let recovered_surface = match recovery_action {
            RecoveryAction::AdoptRecoveredContext => {
                if self.recovery_backoff.is_exhausted() {
                    let report = !std::mem::replace(&mut self.recovery_exhaustion_reported, true);
                    return Ok(WgpuRecoveryStatus::from(RecoveryDeferral::Exhausted {
                        report,
                    }));
                }
                if self.recovery_backoff.retry_delay(now).is_some() {
                    return Ok(WgpuRecoveryStatus::Deferred);
                }
                None
            }
            RecoveryAction::RebuildSharedContext => {
                log::warn!("GPU device lost, recreating context...");
                self.state = RendererState::Released;

                // Create the replacement outside the shared RefCell borrow. This keeps other
                // windows responsive and lets them observe that one rebuild is already active.
                let replacement = (|| {
                    let instance = WgpuContext::instance(Some(Box::new(window.clone())));
                    let surface = create_surface(&instance, window_handle.as_raw())?;
                    // Recovery must allow CPU adapters so a VM or a machine with a failed
                    // hardware driver can keep rendering through the WGPU software path.
                    let context = WgpuContext::new(
                        instance,
                        &surface,
                        &config,
                        self.compositor_gpu,
                        self.extra_requirements.as_ref(),
                    )?;
                    anyhow::Ok((context, surface))
                })();

                match replacement {
                    Ok((context, surface)) => {
                        let mut shared = gpu_context.shared.borrow_mut();
                        shared.context = Some(context);
                        shared.recovery.record_success();
                        Some(surface)
                    }
                    Err(error) => {
                        let mut shared = gpu_context.shared.borrow_mut();
                        shared.recovery.record_failure(Instant::now());
                        return Err(error.context("Recreating shared GPU context"));
                    }
                }
            }
        };

        let extra_reqs = self.extra_requirements.clone();
        let compositor_gpu = self.compositor_gpu;
        let atlas = self.atlas.clone();
        let replacement = (|| {
            let shared = gpu_context.shared.borrow();
            let context = shared.context.as_ref().expect("context should exist");
            let surface_configured = recovered_surface.is_some();
            let surface = match recovered_surface {
                Some(surface) => surface,
                None => create_surface(&context.instance, window_handle.as_raw())?,
            };

            Self::new_internal(
                Some(gpu_context.clone()),
                context,
                surface,
                config,
                surface_configured,
                compositor_gpu,
                extra_reqs,
                atlas.clone(),
            )
        })();

        let replacement = match replacement {
            Ok(replacement) => replacement,
            Err(error) => {
                self.recovery_backoff.record_failure(Instant::now());
                return Err(error.context("Rebuilding window GPU resources"));
            }
        };

        // Advance the atlas generation only after every replacement resource was created.
        // Failed recovery attempts therefore cannot invalidate otherwise recoverable handles.
        {
            let shared = gpu_context.shared.borrow();
            atlas.handle_device_lost(shared.context.as_ref().expect("context should exist"));
        }
        let is_bgr = self.is_bgr;
        *self = replacement;
        self.set_subpixel_layout(is_bgr);

        log::info!("GPU recovery complete");
        Ok(WgpuRecoveryStatus::Recovered)
    }
}

#[cfg(all(
    not(target_family = "wasm"),
    any(test, feature = "bench-support", feature = "test-support")
))]
struct HeadlessRenderTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[cfg(all(
    not(target_family = "wasm"),
    any(test, feature = "bench-support", feature = "test-support")
))]
impl HeadlessRenderTarget {
    fn size(&self) -> Size<DevicePixels> {
        Size {
            width: DevicePixels(self.texture.width() as i32),
            height: DevicePixels(self.texture.height() as i32),
        }
    }
}

#[cfg(all(
    not(target_family = "wasm"),
    any(test, feature = "bench-support", feature = "test-support")
))]
pub struct WgpuHeadlessRenderer {
    context: WgpuContext,
    core: WgpuRendererCore,
    render_target: Option<HeadlessRenderTarget>,
    observed_error_generation: u64,
    /// `None` when the device supports neither timestamp nor pipeline statistics queries.
    #[cfg(feature = "bench-support")]
    gpu_frame_profiler: Option<GpuFrameProfiler>,
}

/// Measures frames submitted by `render_scene` with GPU queries: a start and end
/// timestamp and the vertex and fragment shader invocations of each render pass,
/// summed per frame.
///
/// Query sets are added as frames are submitted, so rendering never waits on the
/// GPU; all pending queries are resolved and read back when stats are taken.
#[cfg(all(not(target_family = "wasm"), feature = "bench-support"))]
struct GpuFrameProfiler {
    device: wgpu::Device,
    nanoseconds_per_tick: f64,
    /// `None` when the device doesn't support timestamp queries.
    timestamps: Option<QueryPool>,
    /// `None` when the device doesn't support pipeline statistics queries.
    pass_statistics: Option<QueryPool>,
    /// How many render passes each pending frame recorded.
    passes_per_frame: Vec<u32>,
}

#[cfg(all(not(target_family = "wasm"), feature = "bench-support"))]
impl GpuFrameProfiler {
    /// Results are written in flag declaration order: vertex, then fragment.
    const PASS_STATISTICS: wgpu::PipelineStatisticsTypes =
        wgpu::PipelineStatisticsTypes::VERTEX_SHADER_INVOCATIONS
            .union(wgpu::PipelineStatisticsTypes::FRAGMENT_SHADER_INVOCATIONS);

    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let features = device.features();
        let nanoseconds_per_tick = f64::from(queue.get_timestamp_period());
        let timestamps = (features.contains(wgpu::Features::TIMESTAMP_QUERY)
            && nanoseconds_per_tick > 0.0
            && nanoseconds_per_tick.is_finite())
        .then(|| QueryPool::new(wgpu::QueryType::Timestamp));
        let pass_statistics = features
            .contains(wgpu::Features::PIPELINE_STATISTICS_QUERY)
            .then(|| QueryPool::new(wgpu::QueryType::PipelineStatistics(Self::PASS_STATISTICS)));
        if timestamps.is_none() && pass_statistics.is_none() {
            return None;
        }
        Some(Self {
            device: device.clone(),
            nanoseconds_per_tick,
            timestamps,
            pass_statistics,
            passes_per_frame: Vec::new(),
        })
    }

    fn take_stats(&mut self, queue: &wgpu::Queue) -> anyhow::Result<gpui::GpuStats> {
        let mut stats = gpui::GpuStats::default();
        let passes_per_frame = std::mem::take(&mut self.passes_per_frame);
        if let Some(timestamps) = &mut self.timestamps {
            let values = timestamps.read(&self.device, queue)?;
            let mut passes = values.chunks_exact(2);
            for pass_count in &passes_per_frame {
                let ticks: u64 = passes
                    .by_ref()
                    .take(*pass_count as usize)
                    .map(|pass| pass[1].saturating_sub(pass[0]))
                    .sum();
                stats.frame_times.push(std::time::Duration::from_nanos(
                    (ticks as f64 * self.nanoseconds_per_tick) as u64,
                ));
            }
        }
        if let Some(pass_statistics) = &mut self.pass_statistics {
            let values = pass_statistics.read(&self.device, queue)?;
            let mut passes = values.chunks_exact(2);
            for pass_count in &passes_per_frame {
                let (vertex, fragment) = passes
                    .by_ref()
                    .take(*pass_count as usize)
                    .fold((0, 0), |(vertex, fragment), pass| {
                        (vertex + pass[0], fragment + pass[1])
                    });
                stats.vertex_shader_invocations.push(vertex);
                stats.fragment_shader_invocations.push(fragment);
            }
        }
        Ok(stats)
    }
}

#[cfg(all(not(target_family = "wasm"), feature = "bench-support"))]
impl FrameQueries for GpuFrameProfiler {
    fn timestamp_writes(&mut self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        if let Some(passes) = self.passes_per_frame.last_mut() {
            *passes += 1;
        }
        let timestamps = self.timestamps.as_mut()?;
        let (query_set, start_index) = timestamps.reserve(&self.device, 2);
        Some(wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(start_index),
            end_of_pass_write_index: Some(start_index + 1),
        })
    }

    fn pass_began(&mut self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(pass_statistics) = &mut self.pass_statistics {
            let (query_set, query_index) = pass_statistics.reserve(&self.device, 1);
            pass.begin_pipeline_statistics_query(query_set, query_index);
        }
    }

    fn pass_ending(&mut self, pass: &mut wgpu::RenderPass<'_>) {
        if self.pass_statistics.is_some() {
            pass.end_pipeline_statistics_query();
        }
    }
}

/// Query sets of one type, filled in order and read back all at once.
#[cfg(all(not(target_family = "wasm"), feature = "bench-support"))]
struct QueryPool {
    ty: wgpu::QueryType,
    sets: Vec<wgpu::QuerySet>,
    reserved: u32,
}

#[cfg(all(not(target_family = "wasm"), feature = "bench-support"))]
impl QueryPool {
    const QUERIES_PER_SET: u32 = wgpu::QUERY_SET_MAX_QUERIES;

    fn new(ty: wgpu::QueryType) -> Self {
        Self {
            ty,
            sets: Vec::new(),
            reserved: 0,
        }
    }

    /// Reserves `count` consecutive queries in one query set, returning the set and
    /// the first query's index. `count` must divide `QUERIES_PER_SET`.
    fn reserve(&mut self, device: &wgpu::Device, count: u32) -> (&wgpu::QuerySet, u32) {
        debug_assert_eq!(Self::QUERIES_PER_SET % count, 0);
        let set_index = (self.reserved / Self::QUERIES_PER_SET) as usize;
        if set_index == self.sets.len() {
            self.sets
                .push(device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("gpu_frame_profiler_queries"),
                    ty: self.ty,
                    count: Self::QUERIES_PER_SET,
                }));
        }
        let query_index = self.reserved % Self::QUERIES_PER_SET;
        self.reserved += count;
        (&self.sets[set_index], query_index)
    }

    /// Waits for every query reserved since the last call and returns their
    /// values in reservation order.
    fn read(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> anyhow::Result<Vec<u64>> {
        let reserved = std::mem::take(&mut self.reserved);
        if reserved == 0 {
            return Ok(Vec::new());
        }
        let values_per_query = match self.ty {
            wgpu::QueryType::PipelineStatistics(types) => types.bits().count_ones(),
            _ => 1,
        };
        let bytes_per_query = u64::from(values_per_query) * std::mem::size_of::<u64>() as u64;
        let size = u64::from(reserved) * bytes_per_query;
        let resolve_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_frame_profiler_resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_frame_profiler_readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gpu_frame_profiler_encoder"),
        });
        let mut remaining = reserved;
        for (index, query_set) in self.sets.iter().enumerate() {
            if remaining == 0 {
                break;
            }
            let queries = remaining.min(Self::QUERIES_PER_SET);
            let offset = index as u64 * u64::from(Self::QUERIES_PER_SET) * bytes_per_query;
            encoder.resolve_query_set(query_set, 0..queries, &resolve_buffer, offset);
            remaining -= queries;
        }
        encoder.copy_buffer_to_buffer(&resolve_buffer, 0, &readback_buffer, 0, size);
        let submission = queue
            .submit(std::iter::once(encoder.finish()))
            .context("GPU frame query submission did not start")?;
        let (sender, receiver) = std::sync::mpsc::channel();
        readback_buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                sender.send(result).ok();
            });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .context("waiting for GPU frame queries")?;
        receiver
            .recv_timeout(std::time::Duration::from_secs(30))
            .context("receiving GPU frame queries")?
            .context("mapping GPU frame queries")?;
        let mapped = readback_buffer.slice(..).get_mapped_range()?;
        Ok(bytemuck::cast_slice(&mapped).to_vec())
    }
}

#[cfg(all(
    not(target_family = "wasm"),
    any(test, feature = "bench-support", feature = "test-support")
))]
impl WgpuHeadlessRenderer {
    pub fn new() -> anyhow::Result<Self> {
        let (context, target_format) = WgpuContext::new_headless()?;
        // The device may be shared with earlier renderers; observe only errors raised from
        // here on, including any while this renderer builds its pipelines.
        let observed_error_generation = context.errors().current_generation();
        #[cfg(feature = "bench-support")]
        let gpu_frame_profiler = GpuFrameProfiler::new(&context.device, &context.queue);
        let atlas = Arc::new(WgpuAtlas::from_context(&context));
        let core = WgpuRendererCore::new(
            &context,
            atlas,
            target_format,
            wgpu::CompositeAlphaMode::Opaque,
        );

        Ok(Self {
            context,
            core,
            render_target: None,
            observed_error_generation,
            #[cfg(feature = "bench-support")]
            gpu_frame_profiler,
        })
    }

    fn ensure_render_target(&mut self, size: Size<DevicePixels>) -> anyhow::Result<()> {
        anyhow::ensure!(
            size.width.0 > 0 && size.height.0 > 0,
            "invalid headless render target size: {size:?}"
        );
        anyhow::ensure!(
            size.width.0 as u32 <= self.core.max_texture_size
                && size.height.0 as u32 <= self.core.max_texture_size,
            "headless render target size {size:?} exceeds maximum texture dimension {}",
            self.core.max_texture_size
        );
        if self
            .render_target
            .as_ref()
            .is_some_and(|target| target.size() == size)
        {
            return Ok(());
        }

        let texture = self
            .core
            .resources
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("headless_render_target"),
                size: wgpu::Extent3d {
                    width: size.width.0 as u32,
                    height: size.height.0 as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.core.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.render_target = Some(HeadlessRenderTarget { texture, view });
        Ok(())
    }

    fn check_gpu_errors(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.context.device_lost(),
            "GPU device was lost during headless rendering"
        );
        if let Some(error) = self
            .context
            .errors()
            .observe_error(&mut self.observed_error_generation)
        {
            anyhow::bail!("GPU error during headless rendering: {error}");
        }
        Ok(())
    }

    fn render(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
        time_on_gpu: bool,
    ) -> anyhow::Result<()> {
        self.check_gpu_errors()?;
        self.ensure_render_target(size)?;
        let view = self
            .render_target
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Headless render target was not created"))?
            .view
            .clone();
        #[cfg(feature = "bench-support")]
        let recorded_frame = self.gpu_frame_profiler.is_some() && time_on_gpu;
        #[cfg(feature = "bench-support")]
        let queries = self
            .gpu_frame_profiler
            .as_mut()
            .filter(|_| time_on_gpu)
            .map(|profiler| {
                profiler.passes_per_frame.push(0);
                profiler as &mut (dyn FrameQueries + 'static)
            });
        #[cfg(not(feature = "bench-support"))]
        let queries = {
            _ = time_on_gpu;
            None
        };
        let result = self
            .core
            .render_frame(scene, &view, size, wgpu::Color::BLACK, queries);
        #[cfg(feature = "bench-support")]
        if result.is_err() && recorded_frame {
            if let Some(profiler) = &mut self.gpu_frame_profiler {
                profiler.passes_per_frame.pop();
            }
        }
        result?;
        Ok(())
    }

    /// Copies the current render target back to the CPU. Dimensions come from the
    /// target texture itself, so the copy can never disagree with what was rendered.
    fn read_image(&mut self) -> anyhow::Result<image::RgbaImage> {
        let target = self
            .render_target
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Headless render target was not created"))?;
        let width = target.texture.width();
        let height = target.texture.height();
        let bytes_per_row = width
            .checked_mul(4)
            .ok_or_else(|| anyhow::anyhow!("Headless render target row size overflowed"))?;
        let padded_bytes_per_row = bytes_per_row
            .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .ok_or_else(|| anyhow::anyhow!("Headless padded row size overflowed"))?;
        let buffer_size = u64::from(padded_bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or_else(|| anyhow::anyhow!("Headless readback buffer size overflowed"))?;
        anyhow::ensure!(
            buffer_size <= self.core.resources.device.limits().max_buffer_size,
            "Headless readback buffer size {buffer_size} exceeds maximum buffer size {}",
            self.core.resources.device.limits().max_buffer_size
        );
        let readback_buffer = self
            .core
            .resources
            .device
            .create_buffer(&wgpu::BufferDescriptor {
                label: Some("headless_readback_buffer"),
                size: buffer_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
        let mut encoder =
            self.core
                .resources
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("headless_readback_encoder"),
                });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let submission = self
            .core
            .resources
            .queue
            .submit(std::iter::once(encoder.finish()))
            .context("headless readback submission did not start")?;
        let (sender, receiver) = std::sync::mpsc::channel();
        readback_buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                if sender.send(result).is_err() {
                    log::error!("Headless readback receiver was dropped before mapping completed");
                }
            });
        self.core
            .resources
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .map_err(|error| anyhow::anyhow!("Failed to wait for headless rendering: {error}"))?;
        receiver
            .recv_timeout(std::time::Duration::from_secs(30))
            .map_err(|error| anyhow::anyhow!("Failed to receive headless mapping result: {error}"))?
            .map_err(|error| anyhow::anyhow!("Failed to map headless readback buffer: {error}"))?;
        self.check_gpu_errors()?;

        let mapped_data = readback_buffer.slice(..).get_mapped_range()?;
        let pixel_capacity = usize::try_from(u64::from(bytes_per_row) * u64::from(height))
            .map_err(|_| anyhow::anyhow!("Headless image size exceeds addressable memory"))?;
        let mut pixels = Vec::with_capacity(pixel_capacity);
        for row in mapped_data
            .chunks_exact(padded_bytes_per_row as usize)
            .take(height as usize)
        {
            pixels.extend_from_slice(&row[..bytes_per_row as usize]);
        }
        drop(mapped_data);
        readback_buffer.unmap();

        if self.core.target_format == wgpu::TextureFormat::Bgra8Unorm {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }

        image::RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| anyhow::anyhow!("Failed to create image from headless pixel data"))
    }
}

#[cfg(all(
    not(target_family = "wasm"),
    any(test, feature = "bench-support", feature = "test-support")
))]
impl gpui::PlatformHeadlessRenderer for WgpuHeadlessRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<image::RgbaImage> {
        self.render(scene, size, false)?;
        self.read_image()
    }

    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> anyhow::Result<()> {
        self.render(scene, size, true)
    }

    fn sprite_atlas(&self) -> Arc<dyn gpui::PlatformAtlas> {
        self.core.atlas.clone()
    }

    #[cfg(feature = "bench-support")]
    fn take_gpu_stats(&mut self) -> anyhow::Result<gpui::GpuStats> {
        let Some(profiler) = &mut self.gpu_frame_profiler else {
            return Err(gpui::GpuStatsUnsupported.into());
        };
        let stats = profiler.take_stats(&self.context.queue)?;
        self.check_gpu_errors()?;
        Ok(stats)
    }
}

/// GPU queries a benchmark records around each render pass of a frame.
trait FrameQueries {
    /// Called before each render pass begins, for the pass's timestamp writes.
    fn timestamp_writes(&mut self) -> Option<wgpu::RenderPassTimestampWrites<'_>>;

    /// Called right after each of the frame's render passes begins.
    fn pass_began(&mut self, pass: &mut wgpu::RenderPass<'_>);

    /// Called right before each of the frame's render passes ends.
    fn pass_ending(&mut self, pass: &mut wgpu::RenderPass<'_>);
}

fn instance_range(range: Range<usize>) -> Range<u32> {
    range.start as u32..range.end as u32
}

#[cfg(not(target_family = "wasm"))]
fn create_surface(
    instance: &wgpu::Instance,
    raw_window_handle: raw_window_handle::RawWindowHandle,
) -> anyhow::Result<wgpu::Surface<'static>> {
    unsafe {
        instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                // Fall back to the display handle already provided via InstanceDescriptor::display.
                raw_display_handle: None,
                raw_window_handle,
            })
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
}

struct RenderingParameters {
    gamma_ratios: [f32; 4],
    grayscale_enhanced_contrast: f32,
    subpixel_enhanced_contrast: f32,
}

const FONT_GAMMA_ENV: &str = "OXIDETERM_FONTS_GAMMA";
const FONT_GRAYSCALE_CONTRAST_ENV: &str = "OXIDETERM_FONTS_GRAYSCALE_ENHANCED_CONTRAST";
const FONT_SUBPIXEL_CONTRAST_ENV: &str = "OXIDETERM_FONTS_SUBPIXEL_ENHANCED_CONTRAST";

impl RenderingParameters {
    fn new() -> Self {
        use std::env;

        let gamma = env::var(FONT_GAMMA_ENV)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.8_f32)
            .clamp(1.0, 2.2);
        let gamma_ratios = get_gamma_correction_ratios(gamma);

        let grayscale_enhanced_contrast = env::var(FONT_GRAYSCALE_CONTRAST_ENV)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0_f32)
            .max(0.0);

        let subpixel_enhanced_contrast = env::var(FONT_SUBPIXEL_CONTRAST_ENV)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.5_f32)
            .max(0.0);

        Self {
            gamma_ratios,
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast,
        }
    }
}

#[cfg(test)]
mod upstream_tests {
    use super::*;
    use gpui::{
        BorderStyle, ColorSpace, ContentMask, Corners, Edges, Hsla, Point, Quad, Size,
        linear_color_stop, linear_gradient,
    };
    #[cfg(target_os = "linux")]
    use gpui::{DevicePixels, PlatformHeadlessRenderer, Scene};
    use wgpu::naga;

    #[cfg(target_os = "linux")]
    fn device_size(width: i32, height: i32) -> Size<DevicePixels> {
        Size {
            width: DevicePixels(width),
            height: DevicePixels(height),
        }
    }

    #[cfg(target_os = "linux")]
    fn solid_quad(x: f32, y: f32, width: f32, height: f32, color: Hsla) -> Quad {
        let bounds = Bounds {
            origin: Point {
                x: x.into(),
                y: y.into(),
            },
            size: Size {
                width: width.into(),
                height: height.into(),
            },
        };
        Quad {
            order: 0,
            border_style: BorderStyle::Solid,
            bounds,
            content_mask: ContentMask { bounds },
            background: color.into(),
            border_color: color.into(),
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            corner_shape: 0,
            pad: [0; 3],
        }
    }

    /// Channels are compared with a small tolerance so the assertions hold across
    /// drivers without pinning exact rasterizer output.
    #[cfg(target_os = "linux")]
    fn assert_pixel(image: &image::RgbaImage, x: u32, y: u32, expected: [u8; 4]) {
        let actual = image.get_pixel(x, y).0;
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(actual, expected)| actual.abs_diff(expected) <= 3),
            "pixel ({x}, {y}) was {actual:?}, expected {expected:?}"
        );
    }

    #[cfg(target_os = "linux")]
    const RED: [u8; 4] = [255, 0, 0, 255];
    #[cfg(target_os = "linux")]
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    #[cfg(target_os = "linux")]
    const BLACK: [u8; 4] = [0, 0, 0, 255];

    #[cfg(target_os = "linux")]
    #[test]
    fn headless_renderer_draws_quads_with_distinct_colors() -> anyhow::Result<()> {
        let mut renderer = WgpuHeadlessRenderer::new()?;
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0.0, 0.0, 32.0, 32.0, gpui::red()));
        scene.insert_primitive(solid_quad(32.0, 0.0, 32.0, 32.0, gpui::blue()));
        scene.finish();

        let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
        assert_eq!(image.dimensions(), (64, 32));
        assert_pixel(&image, 8, 16, RED);
        assert_pixel(&image, 24, 16, RED);
        assert_pixel(&image, 40, 16, BLUE);
        assert_pixel(&image, 56, 16, BLUE);
        Ok(())
    }

    #[cfg(all(target_os = "linux", feature = "bench-support"))]
    #[test]
    fn headless_renderer_measures_each_rendered_frame_on_the_gpu() -> anyhow::Result<()> {
        let mut renderer = WgpuHeadlessRenderer::new()?;
        let Some(profiler) = &renderer.gpu_frame_profiler else {
            assert!(renderer.take_gpu_stats().is_err());
            return Ok(());
        };
        let has_timestamps = profiler.timestamps.is_some();
        let has_pass_statistics = profiler.pass_statistics.is_some();

        let mut quad_scene = Scene::default();
        quad_scene.insert_primitive(solid_quad(0.0, 0.0, 32.0, 32.0, gpui::red()));
        quad_scene.finish();

        let mut builder = gpui::PathBuilder::fill();
        builder.move_to(gpui::point(gpui::px(0.), gpui::px(0.)));
        builder.line_to(gpui::point(gpui::px(16.), gpui::px(0.)));
        builder.line_to(gpui::point(gpui::px(16.), gpui::px(16.)));
        builder.close();
        let path = builder.build()?;
        let content_mask = ContentMask {
            bounds: gpui::Bounds {
                origin: gpui::point(gpui::px(0.), gpui::px(0.)),
                size: gpui::size(gpui::px(32.), gpui::px(32.)),
            },
        };
        let mut path_scene = Scene::default();
        path_scene.insert_primitive(solid_quad(0.0, 0.0, 32.0, 32.0, gpui::red()));
        path_scene.insert_primitive(PaintedPath::new(
            path,
            1.,
            content_mask,
            gpui::blue().into(),
        ));
        path_scene.finish();

        // More frames than one query set holds, to cover adding query sets.
        let frame_count = QueryPool::QUERIES_PER_SET as usize + 3;
        for frame in 0..frame_count {
            let scene = if frame % 2 == 0 {
                &quad_scene
            } else {
                &path_scene
            };
            renderer.render_scene(scene, device_size(32, 32))?;
        }
        renderer.render_scene_to_image(&quad_scene, device_size(32, 32))?;

        let stats = renderer.take_gpu_stats()?;
        let expected_frames = |supported: bool| if supported { frame_count } else { 0 };
        assert_eq!(stats.frame_times.len(), expected_frames(has_timestamps));
        assert_eq!(
            stats.fragment_shader_invocations.len(),
            expected_frames(has_pass_statistics)
        );
        // Invocations are deterministic, and adding a path draws more fragments.
        for (frame, invocations) in stats.fragment_shader_invocations.iter().enumerate() {
            assert_eq!(invocations, &stats.fragment_shader_invocations[frame % 2]);
        }
        if let [quad_frame, path_frame, ..] = stats.fragment_shader_invocations.as_slice() {
            assert!(path_frame > quad_frame && *quad_frame > 0);
        }

        assert!(renderer.take_gpu_stats()?.frame_times.is_empty());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn retained_path_moves_over_in_place_dynamic_texture_updates() -> anyhow::Result<()> {
        use gpui::{AtlasKey, DynamicTexture, DynamicTextureParams, point, px};
        use std::borrow::Cow;

        let mut renderer = match WgpuHeadlessRenderer::new() {
            Ok(renderer) => renderer,
            Err(error) if error.to_string() == "No usable headless GPU adapter found" => {
                eprintln!("Skipping retained pixel check: {error}");
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let size = device_size(32, 32);
        let atlas = renderer.sprite_atlas();
        let key = AtlasKey::DynamicTexture(DynamicTextureParams {
            texture_id: DynamicTexture::new(size).id,
        });
        let tile = atlas
            .get_or_insert_with(key.clone(), &mut || {
                Ok(Some((size, Cow::Owned([255, 0, 0, 255].repeat(32 * 32)))))
            })?
            .unwrap();
        let mut scene = Scene::default();
        let bounds = solid_quad(0., 0., 32., 32., gpui::blue()).bounds;
        scene.insert_primitive(PolychromeSprite {
            order: 0,
            corner_shape: 0,
            tile,
            grayscale: false.into(),
            opacity: 1.,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Corners::default(),
        });
        let triangle = |x: f32| {
            let start = point(px(x), px(0.));
            let mut path = gpui::PathBuilder::fill();
            path.add_polygon(
                &[start, point(px(x + 16.), px(0.)), point(px(x), px(16.))],
                true,
            );
            PaintedPath::new(
                path.build().unwrap(),
                1.,
                ContentMask {
                    bounds: Bounds::new(point(px(0.), px(0.)), gpui::size(px(64.), px(64.))),
                },
                gpui::red().into(),
            )
        };
        scene.insert_primitive(triangle(0.));
        scene.finish();
        // Public scenes cannot opt into retention. Initialize the target and uniforms
        // normally, then exercise the same retained encoder with a stable paint ID.
        renderer.render(&scene, size, false)?;
        let view = renderer.render_target.as_ref().unwrap().view.clone();
        let mut draw = |x| -> anyhow::Result<_> {
            renderer.core.atlas.before_frame();
            renderer.core.render_retained_scene(
                &scene,
                1,
                simple_path(&triangle(x)).unwrap(),
                &view,
                wgpu::Color::BLACK,
            )?;
            renderer.read_image()
        };
        let first = draw(0.)?;
        assert_pixel(&first, 4, 4, RED);
        assert_pixel(&first, 20, 4, BLUE);
        let moved = draw(16.)?;
        assert_pixel(&moved, 4, 4, BLUE);
        assert_pixel(&moved, 20, 4, RED);
        atlas.update(
            &key,
            Bounds::new(Point::default(), size),
            &[0, 255, 0, 255].repeat(32 * 32),
        )?;
        let updated = draw(16.)?;
        assert_pixel(&updated, 4, 4, [0, 255, 0, 255]);
        assert_pixel(&updated, 20, 4, RED);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn headless_renderer_captures_each_requested_size() -> anyhow::Result<()> {
        let mut renderer = WgpuHeadlessRenderer::new()?;
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(2.0, 2.0, 4.0, 3.0, gpui::red()));
        scene.finish();

        // 13 px rows are 52 bytes, forcing readback to strip copy-row padding.
        let image = renderer.render_scene_to_image(&scene, device_size(13, 7))?;
        assert_eq!(image.dimensions(), (13, 7));
        assert_pixel(&image, 0, 0, BLACK);
        assert_pixel(&image, 3, 3, RED);
        assert_pixel(&image, 12, 6, BLACK);

        let image = renderer.render_scene_to_image(&scene, device_size(17, 9))?;
        assert_eq!(image.dimensions(), (17, 9));
        assert_pixel(&image, 3, 3, RED);
        assert_pixel(&image, 16, 8, BLACK);

        let image = renderer.render_scene_to_image(&Scene::default(), device_size(13, 7))?;
        assert_eq!(image.dimensions(), (13, 7));
        assert!(image.pixels().all(|pixel| pixel.0 == BLACK));
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn backdrop_only_frames_reuse_then_release_blur_targets() -> Result<()> {
        let mut renderer = WgpuHeadlessRenderer::new()?;
        let size = device_size(16, 16);
        let bounds = Bounds::new(
            Point::default(),
            gpui::size(ScaledPixels(16.0), ScaledPixels(16.0)),
        );
        let mut scene = Scene::default();
        scene.insert_primitive(BackdropFilter {
            order: 0,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Default::default(),
            corner_shape: 0,
            filters: vec![ScaledFilter::Blur(ScaledPixels(2.0))].into(),
            opacity: 1.0,
        });
        scene.finish();
        renderer.render_scene(&scene, size)?;
        let color = renderer.core.resources.scene_color_texture.clone().unwrap();
        renderer.render_scene(&scene, size)?;
        let resources = &renderer.core.resources;
        assert_eq!(resources.scene_color_texture.as_ref(), Some(&color));
        assert!(resources.blur_ping_view.is_some() && resources.blur_pong_view.is_some());
        assert!(resources.path_intermediate_texture.is_none());
        assert!(resources.group_textures.is_empty() && resources.group_views.is_empty());
        drop(color);

        renderer.render_scene(&Scene::default(), size)?;
        let resources = &renderer.core.resources;
        assert!(resources.scene_color_texture.is_none() && resources.scene_color_view.is_none());
        assert!(resources.blur_ping_texture.is_none() && resources.blur_ping_view.is_none());
        assert!(resources.blur_pong_texture.is_none() && resources.blur_pong_view.is_none());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn headless_renderer_reuses_target_for_same_size() -> anyhow::Result<()> {
        let mut renderer = WgpuHeadlessRenderer::new()?;
        let target_texture = |renderer: &WgpuHeadlessRenderer| {
            renderer
                .render_target
                .as_ref()
                .map(|target| target.texture.clone())
        };

        renderer.render_scene(&Scene::default(), device_size(16, 16))?;
        let first = target_texture(&renderer);
        assert!(first.is_some());

        renderer.render_scene(&Scene::default(), device_size(16, 16))?;
        assert_eq!(target_texture(&renderer), first);

        renderer.render_scene(&Scene::default(), device_size(16, 17))?;
        assert_ne!(target_texture(&renderer), first);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn headless_renderer_rejects_invalid_sizes() -> anyhow::Result<()> {
        let mut renderer = WgpuHeadlessRenderer::new()?;
        let too_large = renderer.core.max_texture_size as i32 + 1;

        for size in [
            device_size(0, 8),
            device_size(8, 0),
            device_size(-1, 8),
            device_size(too_large, 8),
        ] {
            assert!(
                renderer.render_scene(&Scene::default(), size).is_err(),
                "{size:?} should be rejected"
            );
            assert!(
                renderer
                    .render_scene_to_image(&Scene::default(), size)
                    .is_err(),
                "{size:?} should be rejected"
            );
        }

        // Rejection must leave the renderer usable.
        let image = renderer.render_scene_to_image(&Scene::default(), device_size(4, 4))?;
        assert_eq!(image.dimensions(), (4, 4));
        Ok(())
    }

    #[test]
    fn webgl_shader_is_valid_wgsl_without_storage_buffers() {
        assert!(!WEBGL_SHADERS.contains("var<storage"));
        validate_wgsl(WEBGL_SHADERS, naga::valid::Capabilities::empty());
    }

    #[test]
    fn storage_buffer_shader_is_valid_wgsl() {
        validate_wgsl(STORAGE_BUFFER_SHADERS, naga::valid::Capabilities::empty());
    }

    #[test]
    fn subpixel_storage_buffer_shader_is_valid_wgsl() {
        let module = validate_wgsl(
            SUBPIXEL_STORAGE_BUFFER_SHADERS,
            naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
        );
        // A valid single-source shader still loses per-channel text coverage.
        let output = module
            .entry_points
            .iter()
            .find(|entry| {
                entry.name == "fs_subpixel_sprite" && entry.stage == naga::ShaderStage::Fragment
            })
            .and_then(|entry| entry.function.result.as_ref())
            .expect("subpixel fragment output");
        let naga::TypeInner::Struct { members, .. } = &module.types[output.ty].inner else {
            panic!("subpixel foreground and coverage must be separate outputs");
        };
        assert!(members.iter().any(|field| matches!(
            field.binding,
            Some(naga::Binding::Location {
                location: 0,
                blend_src: Some(1),
                ..
            })
        )));
    }

    #[test]
    fn subpixel_webgl_shader_is_valid_wgsl_without_storage_buffers() {
        assert!(!SUBPIXEL_WEBGL_SHADERS.contains("var<storage"));
        validate_wgsl(
            SUBPIXEL_WEBGL_SHADERS,
            naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
        );
    }

    fn validate_wgsl(source: &str, capabilities: naga::valid::Capabilities) -> naga::Module {
        let module = naga::front::wgsl::parse_str(source).expect("shader should parse");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
            .validate(&module)
            .expect("shader should validate");
        module
    }

    #[test]
    fn webgl_quad_layout_matches_fixed_decoder() {
        let quad = Quad {
            order: 41,
            border_style: BorderStyle::Dashed,
            bounds: Bounds {
                origin: Point {
                    x: 1.0.into(),
                    y: 2.0.into(),
                },
                size: Size {
                    width: 3.0.into(),
                    height: 4.0.into(),
                },
            },
            content_mask: ContentMask {
                bounds: Bounds {
                    origin: Point {
                        x: 5.0.into(),
                        y: 6.0.into(),
                    },
                    size: Size {
                        width: 7.0.into(),
                        height: 8.0.into(),
                    },
                },
            },
            background: linear_gradient(
                11.0,
                linear_color_stop(
                    Hsla {
                        h: 0.125,
                        s: 13.0,
                        l: 14.0,
                        a: 15.0,
                    },
                    16.0,
                ),
                linear_color_stop(
                    Hsla {
                        h: 0.25,
                        s: 18.0,
                        l: 19.0,
                        a: 20.0,
                    },
                    21.0,
                ),
            )
            .color_space(ColorSpace::Oklab),
            border_color: Hsla {
                h: 0.5,
                s: 23.0,
                l: 24.0,
                a: 25.0,
            }
            .into(),
            corner_radii: Corners {
                top_left: 26.0.into(),
                top_right: 27.0.into(),
                bottom_right: 28.0.into(),
                bottom_left: 29.0.into(),
            },
            border_widths: Edges {
                top: 30.0.into(),
                right: 31.0.into(),
                bottom: 32.0.into(),
                left: 33.0.into(),
            },
            corner_shape: 1,
            pad: [0xff00_01ff, 0x3fc0_0402, 0x020d_b50b],
        };

        let encoded = GpuQuad::from(&quad);
        let bytes = bytemuck::bytes_of(&encoded);
        let words: &[u32] = bytemuck::cast_slice(bytes);
        assert_eq!(
            words,
            &[
                41,
                1,
                1.0_f32.to_bits(),
                2.0_f32.to_bits(),
                3.0_f32.to_bits(),
                4.0_f32.to_bits(),
                5.0_f32.to_bits(),
                6.0_f32.to_bits(),
                7.0_f32.to_bits(),
                8.0_f32.to_bits(),
                1,
                1,
                0,
                0,
                0,
                0,
                11.0_f32.to_bits(),
                0.125_f32.to_bits(),
                13.0_f32.to_bits(),
                14.0_f32.to_bits(),
                15.0_f32.to_bits(),
                16.0_f32.to_bits(),
                0.25_f32.to_bits(),
                18.0_f32.to_bits(),
                19.0_f32.to_bits(),
                20.0_f32.to_bits(),
                21.0_f32.to_bits(),
                0,
                0.5_f32.to_bits(),
                23.0_f32.to_bits(),
                24.0_f32.to_bits(),
                25.0_f32.to_bits(),
                26.0_f32.to_bits(),
                27.0_f32.to_bits(),
                28.0_f32.to_bits(),
                29.0_f32.to_bits(),
                30.0_f32.to_bits(),
                31.0_f32.to_bits(),
                32.0_f32.to_bits(),
                33.0_f32.to_bits(),
                1,
                0xff00_01ff,
                0x3fc0_0402,
                0x020d_b50b,
            ]
        );
    }

    #[test]
    fn webgl_record_sizes_match_shader_word_strides() {
        assert_eq!(std::mem::size_of::<GpuQuad>(), 44 * 4);
        assert_eq!(std::mem::size_of::<GpuShadow>(), 28 * 4);
        assert_eq!(std::mem::size_of::<GpuPathTile>(), 14 * 4);
        assert_eq!(std::mem::size_of::<GpuPathCurve>(), 10 * 4);
        assert_eq!(std::mem::size_of::<GpuPathPaint>(), 28 * 4);
        assert_eq!(std::mem::size_of::<GpuSimplePath>(), 36 * 4);
        assert_eq!(std::mem::size_of::<GpuUnderline>(), 16 * 4);
        assert_eq!(std::mem::size_of::<GpuTextSprite>(), 28 * 4);
        assert_eq!(std::mem::size_of::<GpuPolychromeSprite>(), 24 * 4);
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::{
        collections::BTreeSet,
        time::{Duration, Instant},
    };
    use wgpu::naga;

    fn shader_struct<'a>(module: &'a naga::Module, name: &str) -> &'a naga::TypeInner {
        module
            .types
            .iter()
            .find_map(|(_, shader_type)| {
                (shader_type.name.as_deref() == Some(name)).then_some(&shader_type.inner)
            })
            .unwrap_or_else(|| panic!("shader struct '{name}' was not found"))
    }

    fn assert_shader_struct_layout<T>(
        module: &naga::Module,
        shader_name: &str,
        host_members: &[(&str, usize)],
    ) {
        let naga::TypeInner::Struct { members, span } = shader_struct(module, shader_name) else {
            panic!("shader type '{shader_name}' is not a struct");
        };

        assert_eq!(
            std::mem::size_of::<T>(),
            *span as usize,
            "host struct for '{shader_name}' has the wrong size"
        );
        assert_eq!(
            host_members.len(),
            members.len(),
            "host struct for '{shader_name}' has the wrong field count"
        );
        for ((host_name, host_offset), shader_member) in host_members.iter().zip(members) {
            assert_eq!(
                Some(*host_name),
                shader_member.name.as_deref(),
                "host and WGSL fields differ in '{shader_name}'"
            );
            assert_eq!(
                *host_offset, shader_member.offset as usize,
                "host field '{shader_name}.{host_name}' has the wrong offset"
            );
        }
    }

    macro_rules! assert_struct_layout {
        ($module:expr, $host:ty => $shader:literal { $($field:ident),+ $(,)? }) => {
            assert_shader_struct_layout::<$host>(
                $module,
                $shader,
                &[$((stringify!($field), std::mem::offset_of!($host, $field))),+],
            );
        };
    }

    fn collect_buffer_structs(
        module: &naga::Module,
        type_handle: naga::Handle<naga::Type>,
        names: &mut BTreeSet<String>,
    ) {
        let shader_type = &module.types[type_handle];
        match &shader_type.inner {
            naga::TypeInner::Struct { members, .. } => {
                if let Some(name) = &shader_type.name {
                    names.insert(name.clone());
                }
                for member in members {
                    collect_buffer_structs(module, member.ty, names);
                }
            }
            naga::TypeInner::Array { base, .. }
            | naga::TypeInner::BindingArray { base, .. }
            | naga::TypeInner::Pointer { base, .. } => {
                collect_buffer_structs(module, *base, names);
            }
            _ => {}
        }
    }

    fn assert_all_buffer_structs_are_audited(module: &naga::Module, expected: &[&str]) {
        let mut actual = BTreeSet::new();
        for (_, variable) in module.global_variables.iter() {
            if matches!(
                variable.space,
                naga::AddressSpace::Uniform | naga::AddressSpace::Storage { .. }
            ) {
                collect_buffer_structs(module, variable.ty, &mut actual);
            }
        }
        let expected = expected.iter().map(|name| (*name).to_string()).collect();
        assert_eq!(
            actual, expected,
            "the WGPU buffer layout audit is incomplete"
        );
    }

    fn assert_all_buffer_globals_are_audited(module: &naga::Module, expected: &[&str]) {
        let actual = module
            .global_variables
            .iter()
            .filter_map(|(_, variable)| {
                matches!(
                    variable.space,
                    naga::AddressSpace::Uniform | naga::AddressSpace::Storage { .. }
                )
                .then(|| {
                    variable
                        .name
                        .clone()
                        .expect("buffer globals must have stable names")
                })
            })
            .collect::<BTreeSet<_>>();
        let expected = expected.iter().map(|name| (*name).to_string()).collect();
        assert_eq!(
            actual, expected,
            "the WGPU buffer binding audit is incomplete"
        );
    }

    fn global_variable<'a>(module: &'a naga::Module, name: &str) -> &'a naga::GlobalVariable {
        module
            .global_variables
            .iter()
            .find_map(|(_, variable)| (variable.name.as_deref() == Some(name)).then_some(variable))
            .unwrap_or_else(|| panic!("shader global '{name}' was not found"))
    }

    fn assert_storage_array_stride<T>(module: &naga::Module, global_name: &str, item_name: &str) {
        let variable = global_variable(module, global_name);
        assert!(matches!(variable.space, naga::AddressSpace::Storage { .. }));
        let naga::TypeInner::Array { base, stride, .. } = &module.types[variable.ty].inner else {
            panic!("shader storage '{global_name}' is not an array");
        };
        assert_eq!(module.types[*base].name.as_deref(), Some(item_name));
        assert_eq!(
            *stride as usize,
            std::mem::size_of::<T>(),
            "storage array '{global_name}' has the wrong item stride"
        );
    }

    fn assert_uniform_size<T>(module: &naga::Module, global_name: &str) {
        let variable = global_variable(module, global_name);
        assert_eq!(variable.space, naga::AddressSpace::Uniform);
        let mut layouter = naga::proc::Layouter::default();
        layouter
            .update(module.to_ctx())
            .expect("WGSL type layout should resolve");
        assert_eq!(
            layouter[variable.ty].size as usize,
            std::mem::size_of::<T>(),
            "uniform '{global_name}' has the wrong host size"
        );
    }

    fn parse_and_validate_shader(
        source: &str,
        capabilities: naga::valid::Capabilities,
    ) -> naga::Module {
        let module = naga::front::wgsl::parse_str(source).expect("GPUI WGSL should parse");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
            .validate(&module)
            .expect("GPUI WGSL should pass startup validation");
        module
    }

    fn assert_instance_struct_layouts(module: &naga::Module) {
        // Audit every structure reachable from a uniform or storage binding, including all
        // nested structures. The Pod derives additionally reject implicit host padding.
        assert_struct_layout!(&module, GlobalParams => "GlobalParams" {
            viewport_size, path_paint_base, path_curve_base, depth_scale, quad_count, premultiplied_alpha, pad
        });
        assert_struct_layout!(&module, GammaParams => "GammaParams" {
            gamma_ratios, grayscale_enhanced_contrast, subpixel_enhanced_contrast, is_bgr, pad
        });
        assert_struct_layout!(&module, PodBounds => "Bounds" { origin, size });
        assert_struct_layout!(&module, GpuCorners => "Corners" {
            top_left, top_right, bottom_right, bottom_left
        });
        assert_struct_layout!(&module, GpuEdges => "Edges" { top, right, bottom, left });
        assert_struct_layout!(&module, GpuHsla => "Hsla" { h, s, l, a });
        assert_struct_layout!(&module, GpuLinearColorStop => "LinearColorStop" {
            color, percentage
        });
        assert_struct_layout!(&module, GpuBackground => "Background" {
            tag, color_space, solid, gradient_angle_or_pattern_height, colors, pad
        });
        assert_struct_layout!(&module, GpuAtlasTextureId => "AtlasTextureId" { index, kind });
        assert_struct_layout!(&module, GpuAtlasBounds => "AtlasBounds" { origin, size });
        assert_struct_layout!(&module, GpuAtlasTile => "AtlasTile" {
            texture_id, tile_id, padding, bounds
        });
        assert_struct_layout!(&module, GpuTransformationMatrix => "TransformationMatrix" {
            rotation_scale, translation
        });
        assert_struct_layout!(&module, GpuQuad => "Quad" {
            order, border_style, bounds, content_mask, background, border_color,
            corner_radii, border_widths, corner_shape, pad
        });
        assert_struct_layout!(&module, GpuShadow => "Shadow" {
            order, blur_radius, bounds, corner_radii, content_mask, color, element_bounds,
            element_corner_radii, inset, corner_shape
        });
        assert_struct_layout!(&module, GpuPathTile => "PathTile" {
            paint, curve_start, curve_count, backdrop, top_left, bottom_right, reference, curves_top_left, curves_bottom_right
        });
        assert_struct_layout!(&module, GpuPathCurve => "PathCurve" { p0, p1, a, b, sign, pad });
        assert_struct_layout!(&module, GpuPathPaint => "PathPaint" { bounds, content_mask, color, even_odd, pad });
        assert_struct_layout!(&module, GpuSimplePath => "SimplePath" {
            content_mask, color, vertices, expanded_vertices, boundary_edges, pad
        });
        assert_struct_layout!(&module, GpuUnderline => "Underline" {
            order, pad, bounds, content_mask, color, thickness, wavy
        });
        assert_struct_layout!(&module, GpuTextSprite => "MonochromeSprite" {
            order, pad, tile, bounds, content_mask, color, transformation
        });
        assert_struct_layout!(&module, GpuPolychromeSprite => "PolychromeSprite" {
            order, corner_shape, tile, grayscale, opacity, bounds, content_mask, corner_radii
        });
        assert_struct_layout!(&module, SurfaceParams => "SurfaceParams" {
            bounds, content_mask, opacity, rotation, sample_size
        });
        assert_struct_layout!(&module, BlurParams => "BlurParams" {
            bounds, content_mask, corner_radii, direction, sigma, opacity, tap_count, tap_step,
            clip_rounded, downsample, corner_shape, corner_shape_padding_0, corner_shape_padding_1, corner_shape_padding_2,
            bloom_intensity, crt_curvature, crt_scanlines, crt_collapse
        });
    }

    #[test]
    fn webgl_shader_transfer_contract_matches_rust() {
        let module = parse_and_validate_shader(WEBGL_SHADERS, naga::valid::Capabilities::empty());
        assert_instance_struct_layouts(&module);
        assert_all_buffer_globals_are_audited(
            &module,
            &["blur_locals", "gamma_params", "globals", "surface_locals"],
        );
        assert_uniform_size::<GlobalParams>(&module, "globals");
        assert_uniform_size::<GammaParams>(&module, "gamma_params");
        assert_uniform_size::<SurfaceParams>(&module, "surface_locals");
        assert_uniform_size::<BlurParams>(&module, "blur_locals");
    }

    #[test]
    fn wgpu_shader_buffer_contract_matches_rust() {
        let module =
            parse_and_validate_shader(STORAGE_BUFFER_SHADERS, naga::valid::Capabilities::empty());
        assert_all_buffer_structs_are_audited(
            &module,
            &[
                "AtlasBounds",
                "AtlasTextureId",
                "AtlasTile",
                "Background",
                "BlurParams",
                "Bounds",
                "Corners",
                "Edges",
                "GammaParams",
                "GlobalParams",
                "Hsla",
                "LinearColorStop",
                "MonochromeSprite",
                "PathTile",
                "PathCurve",
                "PathPaint",
                "SimplePath",
                "PolychromeSprite",
                "Quad",
                "Shadow",
                "SurfaceParams",
                "TransformationMatrix",
                "Underline",
            ],
        );
        assert_all_buffer_globals_are_audited(
            &module,
            &[
                "b_mono_sprites",
                "b_path_tiles",
                "b_path_curves",
                "b_simple_paths",
                "b_path_paints",
                "b_poly_sprites",
                "b_quads",
                "b_shadows",
                "b_underlines",
                "blur_locals",
                "gamma_params",
                "globals",
                "surface_locals",
            ],
        );

        assert_instance_struct_layouts(&module);

        assert_storage_array_stride::<GpuQuad>(&module, "b_quads", "Quad");
        assert_storage_array_stride::<GpuShadow>(&module, "b_shadows", "Shadow");
        assert_storage_array_stride::<GpuPathTile>(&module, "b_path_tiles", "PathTile");
        assert_storage_array_stride::<GpuPathCurve>(&module, "b_path_curves", "PathCurve");
        assert_storage_array_stride::<GpuPathPaint>(&module, "b_path_paints", "PathPaint");
        assert_storage_array_stride::<GpuSimplePath>(&module, "b_simple_paths", "SimplePath");
        assert_storage_array_stride::<GpuUnderline>(&module, "b_underlines", "Underline");
        assert_storage_array_stride::<GpuTextSprite>(&module, "b_mono_sprites", "MonochromeSprite");
        assert_storage_array_stride::<GpuPolychromeSprite>(
            &module,
            "b_poly_sprites",
            "PolychromeSprite",
        );
        assert_uniform_size::<GlobalParams>(&module, "globals");
        assert_uniform_size::<GammaParams>(&module, "gamma_params");
        assert_uniform_size::<SurfaceParams>(&module, "surface_locals");
        assert_uniform_size::<BlurParams>(&module, "blur_locals");
    }

    #[test]
    fn subpixel_shader_buffer_contract_matches_rust() {
        let module = parse_and_validate_shader(
            SUBPIXEL_STORAGE_BUFFER_SHADERS,
            naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
        );
        assert_instance_struct_layouts(&module);
        assert_all_buffer_structs_are_audited(
            &module,
            &[
                "AtlasBounds",
                "AtlasTextureId",
                "AtlasTile",
                "Background",
                "BlurParams",
                "Bounds",
                "Corners",
                "Edges",
                "GammaParams",
                "GlobalParams",
                "Hsla",
                "LinearColorStop",
                "MonochromeSprite",
                "PathTile",
                "PathCurve",
                "PathPaint",
                "SimplePath",
                "PolychromeSprite",
                "Quad",
                "Shadow",
                "SurfaceParams",
                "TransformationMatrix",
                "Underline",
            ],
        );
        assert_all_buffer_globals_are_audited(
            &module,
            &[
                "b_mono_sprites",
                "b_path_tiles",
                "b_path_curves",
                "b_simple_paths",
                "b_path_paints",
                "b_poly_sprites",
                "b_quads",
                "b_shadows",
                "b_underlines",
                "blur_locals",
                "gamma_params",
                "globals",
                "surface_locals",
            ],
        );
        // The dual-source fragment stage now shares the monochrome instance binding.
        assert_storage_array_stride::<GpuTextSprite>(&module, "b_mono_sprites", "MonochromeSprite");
    }

    #[test]
    fn polychrome_grayscale_is_encoded_as_initialized_u32() {
        let mut sprite = PolychromeSprite {
            order: 7,
            corner_shape: 1,
            grayscale: true.into(),
            opacity: 0.5,
            bounds: Bounds::default(),
            content_mask: gpui::ContentMask::default(),
            corner_radii: Corners::default(),
            tile: AtlasTile {
                texture_id: AtlasTextureId {
                    index: 3,
                    kind: AtlasTextureKind::Polychrome,
                },
                tile_id: gpui::TileId(9),
                padding: 2,
                bounds: Bounds::default(),
            },
        };

        let encoded = GpuPolychromeSprite::from(&sprite);
        assert_eq!(encoded.grayscale, 1);
        assert_eq!(encoded.corner_shape, 1);
        assert_eq!(encoded.tile.texture_id.kind, 1);

        sprite.grayscale = false.into();
        assert_eq!(GpuPolychromeSprite::from(&sprite).grayscale, 0);
    }

    #[test]
    fn scene_enum_encodings_match_wgsl_discriminants() {
        let default_color = gpui::hsla(0.0, 0.0, 0.0, 0.0);
        let solid = gpui::solid_background(default_color);
        let linear = gpui::linear_gradient(
            90.0,
            gpui::linear_color_stop(default_color, 0.0),
            gpui::linear_color_stop(default_color, 1.0),
        )
        .color_space(gpui::ColorSpace::Oklab);
        let pattern = gpui::pattern_slash(default_color, 1.0, 1.0);
        let checkerboard = gpui::checkerboard(default_color, 2.0);
        assert_eq!(GpuBackground::from(&solid).tag, 0);
        assert_eq!(GpuBackground::from(&linear).tag, 1);
        assert_eq!(GpuBackground::from(&linear).color_space, 1);
        assert_eq!(GpuBackground::from(&pattern).tag, 2);
        assert_eq!(GpuBackground::from(&checkerboard).tag, 3);

        let mut quad = Quad::default();
        assert_eq!(GpuQuad::from(&quad).border_style, 0);
        quad.border_style = BorderStyle::Dashed;
        assert_eq!(GpuQuad::from(&quad).border_style, 1);

        let mut tile = AtlasTile {
            texture_id: AtlasTextureId {
                index: 0,
                kind: AtlasTextureKind::Monochrome,
            },
            tile_id: gpui::TileId(0),
            padding: 0,
            bounds: Bounds::default(),
        };
        assert_eq!(GpuAtlasTile::from(&tile).texture_id.kind, 0);
        tile.texture_id.kind = AtlasTextureKind::Polychrome;
        assert_eq!(GpuAtlasTile::from(&tile).texture_id.kind, 1);
        tile.texture_id.kind = AtlasTextureKind::Subpixel;
        assert_eq!(GpuAtlasTile::from(&tile).texture_id.kind, 2);
    }

    #[test]
    fn recovery_backoff_defers_without_blocking_until_deadline() {
        let now = Instant::now();
        let mut backoff = RecoveryBackoff::default();

        assert!(backoff.can_attempt(now));
        backoff.record_failure(now);

        assert!(!backoff.can_attempt(now));
        assert_eq!(backoff.retry_delay(now), Some(INITIAL_RECOVERY_DELAY));
        assert!(backoff.can_attempt(now + INITIAL_RECOVERY_DELAY));
    }

    #[test]
    fn recovery_backoff_caps_delay_and_failure_state() {
        let now = Instant::now();
        let mut backoff = RecoveryBackoff::default();

        for _ in 0..MAX_RECOVERY_FAILURES {
            backoff.record_failure(now);
        }

        assert_eq!(backoff.retry_delay(now), Some(MAX_RECOVERY_DELAY));
        assert_eq!(backoff.consecutive_failures, MAX_RECOVERY_FAILURES);
        assert!(backoff.is_exhausted());
        assert!(!backoff.can_attempt(now + MAX_RECOVERY_DELAY - Duration::from_millis(1)));
        assert!(!backoff.can_attempt(now + MAX_RECOVERY_DELAY));
    }

    #[test]
    fn successful_recovery_resets_backoff() {
        let now = Instant::now();
        let mut backoff = RecoveryBackoff::default();
        backoff.record_failure(now);

        backoff.reset();

        assert!(backoff.can_attempt(now));
        assert_eq!(backoff.consecutive_failures, 0);
        assert_eq!(backoff.retry_not_before, None);
    }

    #[test]
    fn shared_recovery_allows_only_one_rebuild_during_cooldown_cycle() {
        let now = Instant::now();
        let mut recovery = SharedRecoveryState::default();

        assert_eq!(recovery.begin_rebuild(now), Ok(()));
        assert_eq!(
            recovery.begin_rebuild(now),
            Err(RecoveryDeferral::Rebuilding)
        );

        recovery.record_failure(now);
        assert_eq!(
            recovery.begin_rebuild(now),
            Err(RecoveryDeferral::CoolingDown(INITIAL_RECOVERY_DELAY))
        );
        assert_eq!(recovery.begin_rebuild(now + INITIAL_RECOVERY_DELAY), Ok(()));
    }

    #[test]
    fn normal_recovery_deferrals_map_to_non_error_status() {
        assert_eq!(
            WgpuRecoveryStatus::from(RecoveryDeferral::Rebuilding),
            WgpuRecoveryStatus::Deferred
        );
        assert_eq!(
            WgpuRecoveryStatus::from(RecoveryDeferral::CoolingDown(Duration::from_secs(1))),
            WgpuRecoveryStatus::Deferred
        );
        assert_eq!(
            WgpuRecoveryStatus::from(RecoveryDeferral::Exhausted { report: true }),
            WgpuRecoveryStatus::Failed
        );
        assert_eq!(
            WgpuRecoveryStatus::from(RecoveryDeferral::Exhausted { report: false }),
            WgpuRecoveryStatus::Deferred
        );
    }

    #[test]
    fn shared_recovery_reports_terminal_exhaustion_only_once() {
        let now = Instant::now();
        let mut recovery = SharedRecoveryState::default();
        for _ in 0..MAX_RECOVERY_FAILURES {
            recovery.record_failure(now);
        }

        assert_eq!(
            recovery.begin_rebuild(now + MAX_RECOVERY_DELAY),
            Err(RecoveryDeferral::Exhausted { report: true })
        );
        assert_eq!(
            recovery.begin_rebuild(now + MAX_RECOVERY_DELAY),
            Err(RecoveryDeferral::Exhausted { report: false })
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn shadows_stay_behind_opaque_quads_at_the_same_draw_order() -> anyhow::Result<()> {
        use gpui::{
            BorderStyle, Bounds, ContentMask, Corners, DevicePixels, Edges, Hsla,
            PlatformHeadlessRenderer, Quad, ScaledPixels, Scene, Shadow, Size, hsla, point, rgb,
            size,
        };

        let mut renderer = WgpuHeadlessRenderer::new()?;
        let mut scene = Scene::default();
        let sp = |value: f32| ScaledPixels(value);
        let window = Bounds {
            origin: point(sp(0.), sp(0.)),
            size: size(sp(240.), sp(160.)),
        };
        scene.insert_primitive(Quad {
            order: 0,
            border_style: BorderStyle::Solid,
            bounds: window,
            content_mask: ContentMask { bounds: window },
            background: Hsla::from(rgb(0x15161a)).into(),
            border_color: hsla(0., 0., 0., 0.).into(),
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            corner_shape: 0,
            pad: [0; 3],
        });

        let radii = || Corners {
            top_left: sp(8.),
            top_right: sp(8.),
            bottom_right: sp(8.),
            bottom_left: sp(8.),
        };
        let card = Bounds {
            origin: point(sp(20.), sp(40.)),
            size: size(sp(200.), sp(50.)),
        };
        for (offset_y, blur, spread) in [(10.0f32, 15.0f32, -3.0f32), (4.0, 6.0, -4.0)] {
            let shape = (card + point(sp(0.), sp(offset_y))).dilate(sp(spread));
            scene.insert_primitive(Shadow {
                order: 1,
                blur_radius: sp(blur),
                bounds: shape.dilate(sp(blur * 3.0)),
                corner_radii: radii(),
                content_mask: ContentMask { bounds: window },
                color: hsla(0., 0., 0., 0.1).into(),
                element_bounds: shape,
                element_corner_radii: radii(),
                inset: 0,
                corner_shape: 0,
            });
        }
        let inner = Bounds::from_corners(
            point(card.origin.x + sp(8.), card.origin.y + sp(1.)),
            point(
                card.origin.x + card.size.width - sp(8.),
                card.origin.y + card.size.height - sp(1.),
            ),
        );
        scene.insert_primitive(Quad {
            order: 1,
            border_style: BorderStyle::Solid,
            bounds: card,
            content_mask: ContentMask { bounds: inner },
            background: Hsla::from(rgb(0x243030)).into(),
            border_color: hsla(0., 0., 0., 0.).into(),
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            corner_shape: 0,
            pad: [0; 3],
        });
        scene.finish();

        let image = renderer.render_scene_to_image(
            &scene,
            Size {
                width: DevicePixels(240),
                height: DevicePixels(160),
            },
        )?;
        let center = image.get_pixel(120, 65).0;
        assert!(
            (0..3).all(|channel| center[channel].abs_diff([36, 48, 48][channel]) <= 1),
            "shadow overlaid the card background: {center:?}"
        );
        let below_card = image.get_pixel(120, 96).0;
        assert!(
            below_card[0] < 21,
            "shadow outside the card was missing: {below_card:?}"
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn non_quad_batches_respect_later_and_same_order_opaque_quads() -> anyhow::Result<()> {
        use gpui::{
            BorderStyle, Bounds, ContentMask, Corners, DevicePixels, Edges, Hsla,
            PlatformHeadlessRenderer, Quad, ScaledPixels, Scene, Size, Underline, hsla, point, rgb,
            size,
        };

        let mut renderer = WgpuHeadlessRenderer::new()?;
        let mut scene = Scene::default();
        let sp = |value: f32| ScaledPixels(value);
        let window = Bounds {
            origin: point(sp(0.), sp(0.)),
            size: size(sp(240.), sp(160.)),
        };
        let mask = ContentMask { bounds: window };
        let solid_rect = |order: u32, bounds, color: u32| Quad {
            order,
            border_style: BorderStyle::Solid,
            bounds,
            content_mask: mask,
            background: Hsla::from(rgb(color)).into(),
            border_color: hsla(0., 0., 0., 0.).into(),
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            corner_shape: 0,
            pad: [0; 3],
        };
        scene.insert_primitive(solid_rect(0, window, 0x15161a));

        let underline = |order: u32, y: f32| Underline {
            order,
            pad: 0,
            bounds: Bounds {
                origin: point(sp(40.), sp(y)),
                size: size(sp(160.), sp(4.)),
            },
            content_mask: mask,
            color: hsla(0., 0., 1., 1.).into(),
            thickness: sp(4.),
            wavy: false.into(),
        };
        // Earlier order than the opaque card, with no quads at order 1.
        scene.insert_primitive(underline(1, 70.));
        let card = Bounds {
            origin: point(sp(40.), sp(50.)),
            size: size(sp(160.), sp(60.)),
        };
        scene.insert_primitive(solid_rect(2, card, 0x243030));
        // Same order as the card but later in the batch sequence.
        scene.insert_primitive(underline(2, 90.));
        scene.finish();

        let image = renderer.render_scene_to_image(
            &scene,
            Size {
                width: DevicePixels(240),
                height: DevicePixels(160),
            },
        )?;
        let hidden = image.get_pixel(120, 72).0;
        assert!(
            (0..3).all(|channel| hidden[channel].abs_diff([36, 48, 48][channel]) <= 1),
            "earlier underline showed through the opaque card: {hidden:?}"
        );
        let same_order = image.get_pixel(120, 92).0;
        assert!(
            (0..3).all(|channel| same_order[channel] >= 250),
            "same-order underline was hidden by the card: {same_order:?}"
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn inset_shadows_stay_visible_over_their_opaque_background() -> anyhow::Result<()> {
        use gpui::{
            BorderStyle, Bounds, ContentMask, Corners, DevicePixels, Edges, Hsla,
            PlatformHeadlessRenderer, Quad, ScaledPixels, Scene, Shadow, Size, hsla, point, rgb,
            size,
        };

        let mut renderer = WgpuHeadlessRenderer::new()?;
        let mut scene = Scene::default();
        let sp = |value: f32| ScaledPixels(value);
        let window = Bounds {
            origin: point(sp(0.), sp(0.)),
            size: size(sp(240.), sp(160.)),
        };
        let mask = ContentMask { bounds: window };
        let solid_rect = |order: u32, bounds, color: u32| Quad {
            order,
            border_style: BorderStyle::Solid,
            bounds,
            content_mask: mask,
            background: Hsla::from(rgb(color)).into(),
            border_color: hsla(0., 0., 0., 0.).into(),
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            corner_shape: 0,
            pad: [0; 3],
        };
        scene.insert_primitive(solid_rect(0, window, 0x15161a));

        let card = Bounds {
            origin: point(sp(40.), sp(40.)),
            size: size(sp(160.), sp(80.)),
        };
        // Style::paint inserts the background before inset shadows.
        scene.insert_primitive(solid_rect(1, card, 0x243030));
        scene.insert_primitive(Shadow {
            order: 2,
            blur_radius: sp(0.),
            bounds: card,
            corner_radii: Corners::default(),
            content_mask: mask,
            color: hsla(0., 0., 1., 1.).into(),
            element_bounds: card.dilate(sp(-4.)),
            element_corner_radii: Corners::default(),
            inset: 1,
            corner_shape: 0,
        });
        scene.finish();

        let image = renderer.render_scene_to_image(
            &scene,
            Size {
                width: DevicePixels(240),
                height: DevicePixels(160),
            },
        )?;
        let ring = image.get_pixel(42, 80).0;
        assert!(
            (0..3).all(|channel| ring[channel] >= 250),
            "inset shadow was hidden by its background: {ring:?}"
        );
        let center = image.get_pixel(120, 80).0;
        assert!(
            (0..3).all(|channel| center[channel].abs_diff([36, 48, 48][channel]) <= 1),
            "inset shadow covered the card center: {center:?}"
        );
        Ok(())
    }
}
