use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Point, SpringAnimation,
    SpringConfig, SpringPlayback, Styled, Svg, Transformation, Window, point, px, radians, size,
};
use oxideterm_theme::ThemeTokens;

mod auto_height;
pub use auto_height::auto_height;

mod inline_transition;
pub use inline_transition::{
    InlinePresence, StatusCrossfade, crossfade_opacities, inline_presence, status_crossfade,
};

mod segmented_state;
mod sidebar;
pub use segmented_state::UserSegmentedControlMotionState;
pub use sidebar::{DrawerEdge, SidebarMotion};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotionDuration {
    Micro,
    Control,
    Overlay,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotionPhase {
    Enter,
    Exit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExitPhase {
    Visible,
    Exiting,
}

const FORM_ENTER_OFFSET_Y: f32 = 12.0;
// Opacity and clipped fades settle briskly without overshoot.
const SETTLE_RESPONSE: f32 = 5.4;
// Spatial springs use a lower response factor so deceleration remains visibly
// silky across the second half of the curve instead of snapping in 2-3 frames.
const SPATIAL_SETTLE_RESPONSE: f32 = 4.6;
// Physical spring tuned for sliding thumbs and active selection pills (switches,
// segmented controls, and rail indicators). Retains velocity across rapid
// clicks with subtle underdamping (zeta = 0.86) for a magnetic glide feel.
const GLIDE_BASELINE_MS: u64 = 225;
const GLIDE_SETTLE_RESPONSE: f32 = 4.6;
const GLIDE_DAMPING_RATIO: f32 = 0.86;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExitPresence {
    phase: ExitPhase,
    generation: u64,
}

impl ExitPresence {
    pub fn visible() -> Self {
        Self {
            phase: ExitPhase::Visible,
            generation: 0,
        }
    }

    pub fn phase(self) -> ExitPhase {
        self.phase
    }

    pub fn begin_exit(&mut self) -> Option<u64> {
        if self.phase == ExitPhase::Exiting {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.phase = ExitPhase::Exiting;
        Some(self.generation)
    }

    pub fn finish_exit(self, generation: u64) -> bool {
        self.phase == ExitPhase::Exiting && self.generation == generation
    }

    pub fn reopen(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.phase = ExitPhase::Visible;
    }
}

pub fn duration(tokens: &ThemeTokens, tier: MotionDuration) -> Duration {
    let millis = match tier {
        MotionDuration::Micro => tokens.motion.short_duration_ms,
        MotionDuration::Control => tokens.motion.normal_duration_ms,
        MotionDuration::Overlay => tokens.motion.long_duration_ms,
    };
    Duration::from_millis(millis)
}

pub fn scaled_duration(tokens: &ThemeTokens, normal_baseline_ms: u64) -> Duration {
    Duration::from_millis(tokens.motion.scaled_duration_ms(normal_baseline_ms))
}

/// Wait slightly past the nominal spring tier before unmounting closing panels so
/// the softer spring tail settles within a subpixel instead of snapping shut.
pub fn settle_duration(tokens: &ThemeTokens, tier: MotionDuration) -> Duration {
    let millis = duration(tokens, tier).as_millis() as u64;
    Duration::from_millis((millis.saturating_mul(3)).div_ceil(2))
}

/// Exits should finish noticeably brisker than entrances (~62%) so dismissing
/// overlays or drawers feels crisp instead of lingering.
pub fn exit_duration(tokens: &ThemeTokens, tier: MotionDuration) -> Duration {
    let millis = duration(tokens, tier).as_millis() as u64;
    Duration::from_millis((millis.saturating_mul(62)).div_ceil(100))
}

/// Opacity transitions outpace spatial motion (~62%) so entering surfaces become
/// legible before their glide finishes, avoiding muddy early frames or subpixel blur.
/// In reduced-motion mode (`!spatial_enabled`) opacity is the sole transition, so
/// keep the full tier duration for a gentle crossfade instead of a flash.
fn opacity_phase_duration(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    phase: MotionPhase,
) -> Duration {
    let base = phase_duration(tokens, tier, phase);
    if !tokens.motion.spatial_enabled {
        return base;
    }
    let millis = base.as_millis() as u64;
    Duration::from_millis((millis.saturating_mul(62)).div_ceil(100))
}

pub fn phase_duration(tokens: &ThemeTokens, tier: MotionDuration, phase: MotionPhase) -> Duration {
    match phase {
        MotionPhase::Enter => duration(tokens, tier),
        MotionPhase::Exit => exit_duration(tokens, tier),
    }
}

pub fn exit_settle_duration(tokens: &ThemeTokens, tier: MotionDuration) -> Duration {
    let millis = exit_duration(tokens, tier).as_millis() as u64;
    Duration::from_millis((millis.saturating_mul(3)).div_ceil(2))
}

pub fn ease_out_cubic(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    1.0 - (1.0 - progress).powi(3)
}

pub fn ease_in_out_cubic(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    if progress < 0.5 {
        4.0 * progress.powi(3)
    } else {
        1.0 - (-2.0 * progress + 2.0).powi(3) / 2.0
    }
}

/// Critically damped spring for opacity and clipped reveals.
pub fn spring_config(tokens: &ThemeTokens, tier: MotionDuration) -> SpringConfig {
    phase_spring_config(tokens, tier, MotionPhase::Enter)
}

pub fn phase_spring_config(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    phase: MotionPhase,
) -> SpringConfig {
    let seconds = phase_duration(tokens, tier, phase).as_secs_f32().max(0.001);
    let frequency = SETTLE_RESPONSE / seconds;
    SpringConfig::new(frequency * frequency, 2.0 * frequency, 1.0)
}

/// Mass-aware spatial spring: slightly underdamped on enter so travel and scale
/// feel fluid rather than stiff, and critically damped on exit for crisp dismissal.
pub fn phase_spatial_spring_config(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    phase: MotionPhase,
) -> SpringConfig {
    let seconds = phase_duration(tokens, tier, phase).as_secs_f32().max(0.001);
    let frequency = SPATIAL_SETTLE_RESPONSE / seconds;
    let damping_ratio = match phase {
        MotionPhase::Enter => match tier {
            MotionDuration::Micro => 0.88,
            MotionDuration::Control => 0.90,
            MotionDuration::Overlay => 0.93,
        },
        MotionPhase::Exit => 1.0,
    };
    SpringConfig::new(frequency * frequency, 2.0 * damping_ratio * frequency, 1.0)
}

fn phase_opacity_spring(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    phase: MotionPhase,
    target: f32,
) -> SpringAnimation<f32> {
    let seconds = opacity_phase_duration(tokens, tier, phase)
        .as_secs_f32()
        .max(0.001);
    let frequency = SETTLE_RESPONSE / seconds;
    SpringAnimation::new(SpringConfig::new(
        frequency * frequency,
        2.0 * frequency,
        1.0,
    ))
    .to(target)
    .playback(if tokens.motion.enabled {
        SpringPlayback::Running
    } else {
        SpringPlayback::Completed
    })
}

pub fn spring(tokens: &ThemeTokens, tier: MotionDuration, target: f32) -> SpringAnimation<f32> {
    phase_spring(tokens, tier, MotionPhase::Enter, target)
}

pub fn phase_spring(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    phase: MotionPhase,
    target: f32,
) -> SpringAnimation<f32> {
    SpringAnimation::new(phase_spring_config(tokens, tier, phase))
        .to(target)
        .playback(if tokens.motion.enabled {
            SpringPlayback::Running
        } else {
            SpringPlayback::Completed
        })
}

pub fn spatial_spring(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    target: f32,
) -> SpringAnimation<f32> {
    phase_spatial_spring(tokens, tier, MotionPhase::Enter, target)
}

pub fn phase_spatial_spring(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    phase: MotionPhase,
    target: f32,
) -> SpringAnimation<f32> {
    SpringAnimation::new(phase_spatial_spring_config(tokens, tier, phase))
        .to(target)
        .playback(if tokens.motion.enabled && tokens.motion.spatial_enabled {
            SpringPlayback::Running
        } else {
            SpringPlayback::Completed
        })
}

pub fn glide_duration(tokens: &ThemeTokens) -> Duration {
    scaled_duration(tokens, GLIDE_BASELINE_MS)
}

pub fn glide_spring_config(tokens: &ThemeTokens) -> SpringConfig {
    let seconds = glide_duration(tokens).as_secs_f32().max(0.001);
    let frequency = GLIDE_SETTLE_RESPONSE / seconds;
    SpringConfig::new(
        frequency * frequency,
        2.0 * GLIDE_DAMPING_RATIO * frequency,
        1.0,
    )
}

/// Physical spring tuned for sliding thumbs and active selection pills (switches,
/// segmented controls, and rail indicators). Retains velocity across rapid
/// clicks and collapses to an instant settle when spatial motion is disabled.
pub fn glide_spring(tokens: &ThemeTokens, target: f32) -> SpringAnimation<f32> {
    SpringAnimation::new(glide_spring_config(tokens))
        .to(target)
        .playback(if tokens.motion.enabled && tokens.motion.spatial_enabled {
            SpringPlayback::Running
        } else {
            SpringPlayback::Completed
        })
}

/// GPUI fades individual primitives; fading the surface alone exposes its own
/// shadow through the fill. Delay shadow ink until the fill can cover it.
pub fn surface_opacity<E: Styled>(mut element: E, visibility: f32) -> E {
    let visibility = visibility.clamp(0.0, 1.0);
    if let Some(shadows) = element.style().box_shadow.as_mut() {
        for shadow in shadows {
            shadow.color.a *= visibility * visibility;
        }
    }
    element.opacity(visibility)
}

/// A bounded settle for finite handoffs that must finish before their owner
/// releases the old surface. Continuous controls use retained springs instead.
pub fn ease_settle(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    if progress == 0.0 {
        return 0.0;
    }
    if progress == 1.0 {
        return 1.0;
    }
    let settled = 1.0 - (1.0 + SETTLE_RESPONSE) * (-SETTLE_RESPONSE).exp();
    ((1.0 - (1.0 + SETTLE_RESPONSE * progress) * (-SETTLE_RESPONSE * progress).exp()) / settled)
        .clamp(0.0, 1.0)
}

pub fn lerp(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress.clamp(0.0, 1.0)
}

/// Maps `value` onto `[0.0, 1.0]` across `[start, end]` with zero-slope endpoints.
fn hermite_window(value: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return if value >= end { 1.0 } else { 0.0 };
    }
    let unit = ((value - start) / (end - start)).clamp(0.0, 1.0);
    unit * unit * (3.0 - 2.0 * unit)
}

/// Splits a clipped reveal scalar into `(extent_factor, content_opacity)` so the
/// clipping container never teleports on mid-flight reversal while child glyphs
/// stay hidden until most of the container is open (`0.68..1.0`) and fade out
/// completely during the first 28% of collapse (`1.0..0.72`).
pub fn staggered_reveal_factors(progress: f32, expanding: bool) -> (f32, f32) {
    const ENTER_REVEAL_START: f32 = 0.68;
    const EXIT_FADE_END: f32 = 0.72;

    let extent = progress.clamp(0.0, 1.0);
    let opacity = if expanding {
        hermite_window(extent, ENTER_REVEAL_START, 1.0)
    } else {
        hermite_window(extent, EXIT_FADE_END, 1.0)
    };
    (extent, opacity)
}

pub fn fade_in<E>(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: E,
    tier: MotionDuration,
) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    fade(tokens, id, element, tier, true)
}

struct VisualOffsetElement {
    child: AnyElement,
    offset: Point<Pixels>,
}

impl Element for VisualOffsetElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_element_offset(self.offset, |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Translates an element visually in prepaint without shifting Taffy layout bounds.
pub fn visual_offset(element: impl IntoElement, offset: Point<Pixels>) -> AnyElement {
    VisualOffsetElement {
        child: element.into_any_element(),
        offset,
    }
    .into_any_element()
}

struct VisualSlideSurface {
    element: Option<Div>,
    opacity: f32,
    offset: Point<Pixels>,
    scale: f32,
    transform_origin: Point<f32>,
    rendered: Option<AnyElement>,
}

impl Element for VisualSlideSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let div = surface_opacity(
            self.element.take().expect("visual slide surface element"),
            self.opacity,
        );
        let mut rendered = div.into_any_element();
        let layout = rendered.request_layout(window, cx);
        self.rendered = Some(rendered);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rendered = self
            .rendered
            .as_mut()
            .expect("rendered visual slide surface");
        window.with_element_offset(self.offset, |window| {
            rendered.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rendered = self
            .rendered
            .as_mut()
            .expect("rendered visual slide surface");
        let pivot = point(
            bounds.origin.x + self.offset.x + bounds.size.width * self.transform_origin.x,
            bounds.origin.y + self.offset.y + bounds.size.height * self.transform_origin.y,
        );
        window.with_element_scale(self.scale, pivot, |window| {
            rendered.paint(window, cx);
        });
    }
}

pub fn fade<E>(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: E,
    tier: MotionDuration,
    visible: bool,
) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    let phase = if visible {
        MotionPhase::Enter
    } else {
        MotionPhase::Exit
    };
    element
        .with_spring(
            id,
            phase_spring(tokens, tier, phase, if visible { 1.0 } else { 0.0 }).from(if visible {
                0.0
            } else {
                1.0
            }),
            surface_opacity,
        )
        .into_any_element()
}

fn zoom_slide_fade_axis(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset: Point<f32>,
    from_scale: f32,
    transform_origin: Point<f32>,
    tier: MotionDuration,
    visible: bool,
) -> AnyElement {
    let spatial = tokens.motion.spatial_enabled;
    let phase = if visible {
        MotionPhase::Enter
    } else {
        MotionPhase::Exit
    };
    let zoom_span = (1.0 - from_scale).max(0.0);
    let zoomed_overlay = zoom_span > f32::EPSILON;
    let exit_zoom_span = zoom_span.min(0.02);
    // Zoomed overlays (dialogs, palettes, popovers) settle in place on exit with a
    // subtle 2% scale tuck instead of sliding away; pure slide surfaces (toasts)
    // keep their directional exit travel.
    let target_travel = if !spatial || visible {
        0.0
    } else if zoomed_overlay {
        -1.0
    } else {
        0.5
    };
    VisualSlideSurface {
        element: Some(element),
        opacity: if visible { 0.0 } else { 1.0 },
        offset: point(px(0.0), px(0.0)),
        scale: if spatial && visible { from_scale } else { 1.0 },
        transform_origin,
        rendered: None,
    }
    // Positive travel maps entrance offset and scale (1.0 -> 0.0); negative travel
    // maps zoomed-overlay exit tuck (0.0 -> -1.0) on the same spring so mid-flight
    // reversals remain continuous without visual jumps.
    .with_spring(
        "slide-travel",
        phase_spatial_spring(tokens, tier, phase, target_travel).from(if spatial && visible {
            1.0
        } else {
            0.0
        }),
        move |mut surface, travel| {
            let offset_factor = if zoomed_overlay {
                travel.max(0.0)
            } else {
                travel
            };
            surface.offset = point(px(offset.x * offset_factor), px(offset.y * offset_factor));
            surface.scale = if !spatial {
                1.0
            } else if travel >= 0.0 {
                (1.0 - zoom_span * travel).clamp(0.5, 1.5)
            } else {
                (1.0 - exit_zoom_span * (-travel)).clamp(0.5, 1.5)
            };
            surface
        },
    )
    .with_spring(
        id,
        phase_opacity_spring(tokens, tier, phase, if visible { 1.0 } else { 0.0 })
            .from(if visible { 0.0 } else { 1.0 }),
        |slide, opacity| {
            slide.map_element(|mut surface| {
                surface.opacity = opacity;
                surface
            })
        },
    )
    .into_any_element()
}

pub fn slide_fade_in_y(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset: f32,
    tier: MotionDuration,
) -> AnyElement {
    slide_fade_y(tokens, id, element, offset, tier, true)
}

pub fn slide_fade_y(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset: f32,
    tier: MotionDuration,
    visible: bool,
) -> AnyElement {
    zoom_slide_fade_axis(
        tokens,
        id,
        element,
        point(0.0, offset),
        1.0,
        point(0.5, 0.5),
        tier,
        visible,
    )
}

pub fn zoom_fade_in_y(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset_y: f32,
    from_scale: f32,
    transform_origin: Point<f32>,
    tier: MotionDuration,
) -> AnyElement {
    zoom_fade_y(
        tokens,
        id,
        element,
        offset_y,
        from_scale,
        transform_origin,
        tier,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn zoom_fade_y(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset_y: f32,
    from_scale: f32,
    transform_origin: Point<f32>,
    tier: MotionDuration,
    visible: bool,
) -> AnyElement {
    zoom_slide_fade_axis(
        tokens,
        id,
        element,
        point(0.0, offset_y),
        from_scale,
        transform_origin,
        tier,
        visible,
    )
}

pub fn popover_zoom_enter(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset_y: f32,
    transform_origin: Point<f32>,
) -> AnyElement {
    zoom_fade_in_y(
        tokens,
        id,
        element,
        offset_y,
        0.96,
        transform_origin,
        MotionDuration::Control,
    )
}

pub fn form_enter(tokens: &ThemeTokens, id: impl Into<ElementId>, form: Div) -> AnyElement {
    form_transition(tokens, id, form, true)
}

pub fn form_transition(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    form: Div,
    visible: bool,
) -> AnyElement {
    zoom_fade_y(
        tokens,
        id,
        form,
        10.0,
        0.965,
        point(0.5, 0.5),
        MotionDuration::Control,
        visible,
    )
}

pub fn slide_fade_in_x(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset: f32,
    tier: MotionDuration,
) -> AnyElement {
    slide_fade_x(tokens, id, element, offset, tier, true)
}

pub fn slide_fade_x(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    offset: f32,
    tier: MotionDuration,
    visible: bool,
) -> AnyElement {
    zoom_slide_fade_axis(
        tokens,
        id,
        element,
        point(offset, 0.0),
        1.0,
        point(0.5, 0.5),
        tier,
        visible,
    )
}

pub fn toast_transition(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    visible: bool,
) -> AnyElement {
    zoom_slide_fade_axis(
        tokens,
        id,
        element,
        point(18.0, 0.0),
        0.96,
        point(1.0, 0.5),
        MotionDuration::Overlay,
        visible,
    )
}

pub fn horizontal_reveal(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    expanded_width: f32,
    expanded: bool,
) -> AnyElement {
    let spatial = tokens.motion.spatial_enabled;
    let target = if expanded { 1.0 } else { 0.0 };
    let phase = if expanded {
        MotionPhase::Enter
    } else {
        MotionPhase::Exit
    };
    // Keep the child at natural width while the viewport clips its reveal.
    gpui::div()
        .h_full()
        .flex_none()
        .overflow_hidden()
        .child(element.w(gpui::px(expanded_width)).flex_none())
        .with_spring(
            id,
            phase_spring(tokens, MotionDuration::Control, phase, target),
            move |element, progress| {
                let (extent, opacity) = staggered_reveal_factors(progress, expanded);
                element.opacity(opacity).w(gpui::px(
                    expanded_width * if spatial { extent } else { target },
                ))
            },
        )
        .into_any_element()
}

pub fn vertical_reveal(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    expanded_height: f32,
    expanded: bool,
) -> AnyElement {
    let spatial = tokens.motion.spatial_enabled;
    let target = if expanded { 1.0 } else { 0.0 };
    let phase = if expanded {
        MotionPhase::Enter
    } else {
        MotionPhase::Exit
    };
    element
        .overflow_hidden()
        .with_spring(
            id,
            phase_spring(tokens, MotionDuration::Micro, phase, target),
            move |element, progress| {
                let (extent, opacity) = staggered_reveal_factors(progress, expanded);
                element.opacity(opacity).h(gpui::px(
                    expanded_height * if spatial { extent } else { target },
                ))
            },
        )
        .into_any_element()
}

pub fn animated_checkmark(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    icon: Svg,
    checked: bool,
) -> AnyElement {
    let spatial = tokens.motion.spatial_enabled;
    let target = if checked { 1.0 } else { 0.0 };
    let motion = if spatial {
        spatial_spring(tokens, MotionDuration::Micro, target)
    } else {
        spring(tokens, MotionDuration::Micro, target)
    };
    icon.with_spring(id, motion, move |icon, visibility| {
        let icon = icon.opacity(visibility.clamp(0.0, 1.0));
        if spatial {
            let scale = lerp(0.84, 1.0, visibility);
            icon.with_transformation(Transformation::scale(size(scale, scale)))
        } else {
            icon
        }
    })
    .into_any_element()
}

pub fn animated_chevron(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    icon: Svg,
    expanded: bool,
) -> AnyElement {
    icon.with_spring(
        id,
        spatial_spring(
            tokens,
            MotionDuration::Control,
            if expanded { 1.0 } else { 0.0 },
        ),
        move |icon, progress| {
            icon.with_transformation(Transformation::rotate(radians(
                progress * std::f32::consts::FRAC_PI_2,
            )))
        },
    )
    .into_any_element()
}

pub fn animated_spinner(tokens: &ThemeTokens, id: impl Into<ElementId>, icon: Svg) -> AnyElement {
    if !tokens.motion.enabled || !tokens.motion.spatial_enabled {
        return icon.into_any_element();
    }
    icon.with_animation(
        id,
        Animation::new(scaled_duration(tokens, 900))
            .repeat()
            .with_easing(|progress| progress),
        |icon, progress| {
            icon.with_transformation(Transformation::rotate(radians(
                progress * std::f32::consts::TAU,
            )))
        },
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_presence_rejects_stale_completion_after_reopen() {
        let mut presence = ExitPresence::visible();
        let generation = presence.begin_exit().expect("visible state can exit");
        assert_eq!(presence.phase(), ExitPhase::Exiting);
        presence.reopen();
        assert_eq!(presence.phase(), ExitPhase::Visible);
        assert!(!presence.finish_exit(generation));
    }
}
