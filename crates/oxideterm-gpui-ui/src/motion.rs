use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Point, SpringAnimation,
    SpringConfig, SpringPlayback, Styled, Svg, Transformation, Window, point, px, radians, size,
};
use oxideterm_theme::ThemeTokens;

mod auto_height;
pub use auto_height::auto_height;

mod segmented_state;
mod sidebar;
pub use segmented_state::UserSegmentedControlMotionState;
pub use sidebar::{DrawerEdge, SidebarMotion};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotionDuration {
    Micro,
    Control,
    Overlay,
    /// Long ambient drifts (for example a notice floating away) need to stay
    /// readable instead of snapping off screen.
    Drift,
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
// Six time constants distribute acceleration and deceleration cleanly over the tier window.
const SETTLE_RESPONSE: f32 = 6.0;
/// Time constant for absorbing a column reflow into a notice row. Removing a
/// row above shifts every row below it in a single frame; without this glide a
/// notice still mid-flight would snap by a whole row height.
const ROW_REFLOW_TAU_SECONDS: f32 = 0.22;

/// Share of one frame's reflow a row should cover, derived from the frame's
/// active time so a paused drive also freezes the glide.
pub(crate) fn reflow_blend(dt_seconds: f32) -> f32 {
    1.0 - (-dt_seconds.max(0.0) / ROW_REFLOW_TAU_SECONDS).exp()
}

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
        // A fixed multiple keeps ambient drift slow without introducing another
        // theme token that every preset would have to maintain.
        MotionDuration::Drift => tokens.motion.long_duration_ms.saturating_mul(24),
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

/// Exits should finish noticeably brisker than entrances (~65%) so dismissing
/// overlays or drawers feels crisp instead of lingering.
pub fn exit_duration(tokens: &ThemeTokens, tier: MotionDuration) -> Duration {
    let millis = duration(tokens, tier).as_millis() as u64;
    Duration::from_millis((millis.saturating_mul(13)).div_ceil(20))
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

/// Wall-clock state for a fixed-duration motion. The transient exit and the
/// dock rise both advance through this, so their pacing cannot drift apart.
#[derive(Clone, Copy)]
pub(crate) struct MotionClock {
    started_at: std::time::Instant,
    paused_for: f32,
    paused_since: Option<std::time::Instant>,
}

impl MotionClock {
    pub(crate) fn started(now: std::time::Instant) -> Self {
        Self {
            started_at: now,
            paused_for: 0.0,
            paused_since: None,
        }
    }

    /// Progress in 0..=1 for a fixed duration. Pausing freezes it and resuming
    /// subtracts the pause, so the motion tracks real elapsed time instead of
    /// accumulating per-frame deltas: a low frame rate or a stall cannot stretch
    /// it past the nominal duration. Disabled or reduced motion reports the
    /// settled end state without scheduling another frame.
    pub(crate) fn advance(
        &mut self,
        window: &mut Window,
        now: std::time::Instant,
        duration_seconds: f32,
        animate: bool,
        paused: bool,
    ) -> f32 {
        if !animate {
            return 1.0;
        }
        let progress = (self.active_elapsed(now, paused) / duration_seconds).clamp(0.0, 1.0);
        if !paused && progress < 1.0 {
            window.request_animation_frame();
        }
        progress
    }

    fn active_elapsed(&mut self, now: std::time::Instant, paused: bool) -> f32 {
        if paused {
            self.paused_since.get_or_insert(now);
        } else if let Some(since) = self.paused_since.take() {
            self.paused_for += now.saturating_duration_since(since).as_secs_f32();
        }
        let current_pause = self.paused_since.map_or(0.0, |since| {
            now.saturating_duration_since(since).as_secs_f32()
        });
        (now.saturating_duration_since(self.started_at).as_secs_f32()
            - self.paused_for
            - current_pause)
            .max(0.0)
    }
}

/// The response follows the existing duration tiers. Critical damping keeps
/// opacity and clipped geometry bounded while preserving velocity on reversal.
pub fn spring_config(tokens: &ThemeTokens, tier: MotionDuration) -> SpringConfig {
    phase_spring_config(tokens, tier, MotionPhase::Enter)
}

pub fn phase_spring_config(
    tokens: &ThemeTokens,
    tier: MotionDuration,
    phase: MotionPhase,
) -> SpringConfig {
    // Critically damped profile tuned to settle within the tier duration.
    let seconds = phase_duration(tokens, tier, phase).as_secs_f32().max(0.001);
    let frequency = SETTLE_RESPONSE / seconds;
    SpringConfig::new(frequency * frequency, 2.0 * frequency, 1.0)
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
    phase_spring(tokens, tier, phase, target).playback(
        if tokens.motion.enabled && tokens.motion.spatial_enabled {
            SpringPlayback::Running
        } else {
            SpringPlayback::Completed
        },
    )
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
/// fade in only after enough space is open and fade out before heavy clipping.
pub fn staggered_reveal_factors(progress: f32, expanding: bool) -> (f32, f32) {
    let extent = progress.clamp(0.0, 1.0);
    let opacity = if expanding {
        hermite_window(extent, 0.48, 1.0)
    } else {
        hermite_window(extent, 0.56, 1.0)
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

impl IntoElement for VisualOffsetElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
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

/// Time-driven exit surface: an ease-out ascent with a fade starting partway
/// up. Split from the spring-driven [`VisualSlideSurface`] so the two motion
/// models own separate element types and state shapes instead of branching on
/// an `Option` inside one element.
struct TimeExit {
    /// Element-state key for the motion clock; suffixed so it never collides
    /// with the enter spring's state at the same tree position.
    state_id: ElementId,
    element: Option<Div>,
    duration: Duration,
    exit_offset_y: f32,
    paused: bool,
    /// The theme allows the motion; `App::reduce_motion` wins at run time.
    animate: bool,
    /// Receives the current offset each frame so a later enter phase can
    /// resume from the visible position instead of teleporting.
    offset_report: Option<Rc<Cell<f32>>>,
    opacity: f32,
    offset_y: f32,
    rendered: Option<AnyElement>,
}

impl IntoElement for TimeExit {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for TimeExit {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.state_id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if let Some(global_id) = global_id {
            // The OS preference outranks the theme: reduced motion renders the
            // settled end state and schedules no frames.
            let animate = self.animate && !cx.reduce_motion();
            let progress =
                window.with_element_state(global_id, |clock: Option<MotionClock>, window| {
                    let now = std::time::Instant::now();
                    let mut clock = clock.unwrap_or_else(|| MotionClock::started(now));
                    let progress = clock.advance(
                        window,
                        now,
                        self.duration.as_secs_f32(),
                        animate,
                        self.paused,
                    );
                    (progress, clock)
                });
            // Ease-out front-loads the travel, matching the dock rise.
            let eased = ease_out_cubic(progress);
            // Fade tracks the eased distance fraction so the hold-then-fade
            // window keeps the same meaning it had under the spring exit.
            let fade = ((eased - 0.45) / 0.55).clamp(0.0, 1.0);
            self.opacity = 1.0 - ease_in_out_cubic(fade);
            self.offset_y = if animate {
                self.exit_offset_y * eased
            } else {
                0.0
            };
            if let Some(offset_report) = &self.offset_report {
                offset_report.set(self.offset_y);
            }
        }
        let div = surface_opacity(
            self.element.take().expect("time exit element"),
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
        let rendered = self.rendered.as_mut().expect("rendered time exit");
        window.with_element_offset(point(px(0.0), px(self.offset_y)), |window| {
            rendered.prepaint(window, cx);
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
        self.rendered
            .as_mut()
            .expect("rendered time exit")
            .paint(window, cx);
    }
}

impl IntoElement for VisualSlideSurface {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for VisualSlideSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        // Spring-driven callers attach their own ids via `with_spring`.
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
    let zoom_span = 1.0 - from_scale;
    VisualSlideSurface {
        element: Some(element),
        opacity: if visible { 0.0 } else { 1.0 },
        offset: point(px(0.0), px(0.0)),
        scale: if spatial && visible { from_scale } else { 1.0 },
        transform_origin,
        rendered: None,
    }
    // Give travel and zoom one spatial track while opacity settles on `id`,
    // matching shadcn/ui `fade-in + zoom-in-95 + slide-in` and avoiding jumps
    // on mid-flight reversals.
    .with_spring(
        "slide-travel",
        phase_spatial_spring(
            tokens,
            tier,
            phase,
            if spatial && !visible { 0.5 } else { 0.0 },
        )
        .from(if spatial && visible { 1.0 } else { 0.0 }),
        move |mut surface, travel| {
            surface.offset = point(px(offset.x * travel), px(offset.y * travel));
            surface.scale = if spatial {
                (1.0 - zoom_span * travel).clamp(0.5, 1.5)
            } else {
                1.0
            };
            surface
        },
    )
    .with_spring(
        id,
        phase_spring(tokens, tier, phase, if visible { 1.0 } else { 0.0 }).from(if visible {
            0.0
        } else {
            1.0
        }),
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

/// Motion parameters for [`rise_fade_y`], keeping call sites readable instead
/// of threading a row of adjacent booleans positionally.
pub struct RiseFadeY {
    /// Enter phase: signed distance the surface starts below its resting row.
    pub enter_offset: f32,
    /// Exit phase: signed distance the surface travels from its resting row.
    pub exit_offset: f32,
    /// Duration tier shared by both phases; exits typically use the slower
    /// ambient drift tier.
    pub tier: MotionDuration,
    /// Whether the surface is in its enter (visible) or exit phase.
    pub visible: bool,
    /// Freezes the motion in place; the caller resumes it by re-rendering with
    /// `false`, so hovering a notice keeps it readable instead of drifting on.
    pub paused: bool,
    /// Per-frame feedback of the surface's vertical offset: the exit phase
    /// writes it, and a re-entering surface reads it to start its spring from
    /// the position the exit left off at instead of teleporting to the enter
    /// line. Pre-seed with `f32::NAN` for a first arrival.
    pub offset_feedback: Rc<Cell<f32>>,
}

/// Distinct element-state key for an exit-phase element, so the enter spring's
/// state never lingers under the same key once the phase flips.
fn exit_state_id(id: &ElementId) -> ElementId {
    ElementId::Name(format!("{id:?}-exit").into())
}

/// Rises a surface into its resting row and lets it keep travelling upward
/// while fading out. The enter phase is a spring, while the exit is a
/// time-driven ease-out over the exit tier so it can share one curve and one
/// clock with the dock rise. `slide_fade_y` shares one signed offset between
/// both phases, so an entering surface would start above its resting position.
pub fn rise_fade_y(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    element: Div,
    params: RiseFadeY,
) -> AnyElement {
    let RiseFadeY {
        enter_offset,
        exit_offset,
        tier,
        visible,
        paused,
        offset_feedback,
    } = params;
    let spatial = tokens.motion.spatial_enabled;
    let id = id.into();
    if !visible {
        // The transient exit shares the dock rise's time-driven ease-out over
        // the exit-tier duration so both ascents read as the same motion; the
        // fade is the only difference.
        return TimeExit {
            // Suffixed so the enter spring's state never lingers under the
            // same element-state key once the phase flips.
            state_id: exit_state_id(&id),
            element: Some(element),
            duration: phase_duration(tokens, tier, MotionPhase::Exit),
            exit_offset_y: exit_offset,
            paused,
            animate: tokens.motion.enabled && spatial,
            offset_report: Some(offset_feedback),
            opacity: 1.0,
            offset_y: 0.0,
            rendered: None,
        }
        .into_any_element();
    }
    // A re-entering surface resumes from the offset the exit left behind: the
    // enter maps progress -> `enter_offset * (1 - progress)`, so resuming at
    // `last` px means starting the spring at `1 - last/enter_offset` (a value
    // above 1 for an offset carried above the resting row).
    let last = offset_feedback.get();
    let from = if spatial && last.is_finite() && last != 0.0 {
        (1.0 - last / enter_offset).max(0.0)
    } else {
        0.0
    };
    let travel = phase_spatial_spring(tokens, tier, MotionPhase::Enter, 1.0).from(from);
    let travel = if paused {
        travel.playback(SpringPlayback::Paused)
    } else {
        travel
    };
    VisualSlideSurface {
        element: Some(element),
        opacity: 0.0,
        offset: point(px(0.0), px(0.0)),
        scale: 1.0,
        transform_origin: point(0.5, 0.5),
        rendered: None,
    }
    .with_spring(id, travel, move |mut surface, travel| {
        let progress = travel.clamp(0.0, 1.0);
        surface.offset = if spatial {
            // Unclamped: a resumed spring starts above 1 (the exit offset the
            // surface carried), and clamping would snap it to the resting row.
            point(px(0.0), px(enter_offset * (1.0 - travel)))
        } else {
            // Reduced motion keeps the surface in place and only fades it.
            point(px(0.0), px(0.0))
        };
        surface.opacity = progress;
        surface
    })
    .into_any_element()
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
        0.95,
        transform_origin,
        MotionDuration::Micro,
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
        8.0,
        0.955,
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
    icon.with_spring(
        id,
        spring(
            tokens,
            MotionDuration::Micro,
            if checked { 1.0 } else { 0.0 },
        ),
        move |icon, visibility| {
            let icon = icon.opacity(visibility.clamp(0.0, 1.0));
            if spatial {
                let scale = lerp(0.92, 1.0, visibility);
                icon.with_transformation(Transformation::scale(size(scale, scale)))
            } else {
                icon
            }
        },
    )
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
    use gpui::{Context, InteractiveElement, Render, TestAppContext, div, px, size};
    use std::{cell::Cell, rc::Rc};

    struct ProfileView {
        tokens: ThemeTokens,
        target: f32,
        opacity: Rc<Cell<f32>>,
    }

    impl Render for ProfileView {
        fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
            let opacity = self.opacity.clone();
            div().size_full().child(
                div()
                    .size(px(20.0))
                    .relative()
                    .debug_selector(|| "moving-control".into())
                    .with_spring(
                        "opacity",
                        spring(&self.tokens, MotionDuration::Control, self.target),
                        move |element, value| {
                            opacity.set(value);
                            element.opacity(value)
                        },
                    )
                    .with_spring(
                        "position",
                        spatial_spring(&self.tokens, MotionDuration::Control, self.target),
                        |element, value| {
                            element.map_element(|element| element.left(px(value * 100.0)))
                        },
                    ),
            )
        }
    }

    #[gpui::test]
    fn profiles_control_motion_and_stop_requesting_frames(cx: &mut TestAppContext) {
        use oxideterm_theme::UiMotionProfile;
        for (profile, expected_opacity, expected_x) in [
            (UiMotionProfile::Off, 1.0, 100.0),
            (UiMotionProfile::Reduced, 0.8009, 100.0),
            (UiMotionProfile::Normal, 0.6916, 69.16),
            (UiMotionProfile::Fast, 0.8009, 80.09),
        ] {
            let opacity = Rc::new(Cell::new(0.0));
            let (view, cx) = cx.add_window_view(|_, _| {
                let mut tokens = oxideterm_theme::default_tokens();
                tokens.apply_motion(profile);
                ProfileView {
                    tokens,
                    target: 0.0,
                    opacity: opacity.clone(),
                }
            });
            cx.simulate_resize(size(px(400.0), px(200.0)));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            view.update(cx, |view, cx| {
                view.target = 1.0;
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.executor().advance_clock(Duration::from_millis(60));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert!(
                (opacity.get() - expected_opacity).abs() < 0.001,
                "{profile:?}"
            );
            assert!(
                (f32::from(cx.debug_bounds("moving-control").unwrap().left()) - expected_x).abs()
                    <= 0.6,
                "{profile:?}"
            );
            // Changing the profile mid-flight must synchronize both channels.
            view.update(cx, |view, cx| {
                view.tokens.apply_motion(UiMotionProfile::Off);
                view.target = 0.5;
                cx.notify();
            });
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            assert_eq!(opacity.get(), 0.5);
            assert_eq!(cx.debug_bounds("moving-control").unwrap().left(), px(50.0));
            cx.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));
        }
    }

    #[test]
    fn surface_fade_keeps_shadow_behind_translucent_fill() {
        let shadow = gpui::BoxShadow {
            color: gpui::rgba(0x00000080).into(),
            offset: gpui::point(px(0.0), px(2.0)),
            blur_radius: px(8.0),
            spread_radius: px(0.0),
            inset: false,
        };
        let mut surface = surface_opacity(div().shadow(vec![shadow]), 0.5);
        assert_eq!(surface.style().opacity, Some(0.5));
        assert!((surface.style().box_shadow.as_ref().unwrap()[0].color.a - 0.12549).abs() < 0.0001);
    }

    #[test]
    fn finite_curves_preserve_endpoints_and_settle_without_overshoot() {
        for curve in [ease_out_cubic, ease_in_out_cubic, ease_settle] {
            assert_eq!(curve(0.0), 0.0);
            assert_eq!(curve(1.0), 1.0);
            let mut previous = 0.0;
            for step in 0..=100 {
                let value = curve(step as f32 / 100.0);
                assert!(value >= previous && value <= 1.0);
                previous = value;
            }
        }
        assert_eq!(lerp(4.0, 8.0, 0.0), 4.0);
        assert_eq!(lerp(4.0, 8.0, 1.0), 8.0);
    }

    struct CollapsedHorizontalReveal {
        tokens: ThemeTokens,
    }

    impl Render for CollapsedHorizontalReveal {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut Context<Self>,
        ) -> impl IntoElement {
            div().child(horizontal_reveal(
                &self.tokens,
                "collapsed-horizontal-reveal-test",
                div()
                    .h(px(24.0))
                    .debug_selector(|| "reveal-content".to_string()),
                280.0,
                false,
            ))
        }
    }

    struct SidebarLayoutBench {
        expanded: bool,
        motion: SidebarMotion,
    }

    impl Render for SidebarLayoutBench {
        fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
            let content = div()
                .flex()
                .flex_col()
                .children((0..40).map(|_| div().h(px(24.0)).child("Session · connected")));
            let viewport = div()
                .h_full()
                .flex_none()
                .overflow_hidden()
                .child(content.w(px(280.0)).flex_none());
            div()
                .size_full()
                .flex()
                .child(self.motion.animate(
                    &oxideterm_theme::default_tokens(),
                    "sidebar-layout-bench",
                    viewport,
                    |element, width| element.w(px(width)),
                ))
                .child(div().flex_1().h_full())
        }
    }

    #[gpui::test]
    #[ignore = "manual headless sidebar layout benchmark"]
    fn sidebar_layout_benchmark(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| SidebarLayoutBench {
            expanded: false,
            motion: SidebarMotion::new(0.0),
        });
        cx.simulate_resize(size(px(1200.0), px(800.0)));
        let mut samples = Vec::new();
        for cycle in 0..40 {
            view.update(cx, |view, cx| {
                view.expanded = cycle % 2 == 0;
                view.motion
                    .retarget(if view.expanded { 280.0 } else { 0.0 });
                cx.notify();
            });
            for _ in 0..14 {
                cx.executor().advance_clock(Duration::from_millis(16));
                let started = std::time::Instant::now();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                });
                if cycle >= 10 {
                    samples.push(started.elapsed().as_nanos());
                }
            }
        }
        samples.sort_unstable();
        println!(
            "sidebar-layout frames={} median_ns={} p95_ns={}",
            samples.len(),
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
    }

    #[gpui::test]
    fn collapsed_horizontal_reveal_keeps_content_at_expanded_width(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| {
            let mut tokens = oxideterm_theme::default_tokens();
            tokens.apply_motion(oxideterm_theme::UiMotionProfile::Off);
            CollapsedHorizontalReveal { tokens }
        });
        cx.simulate_resize(size(px(640.0), px(480.0)));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        let content_bounds = cx
            .debug_bounds("reveal-content")
            .expect("reveal content bounds");
        assert_eq!(content_bounds.size.width, px(280.0));
    }

    #[test]
    fn exit_presence_rejects_stale_completion_after_reopen() {
        let mut presence = ExitPresence::visible();
        let generation = presence.begin_exit().expect("visible state can exit");
        assert_eq!(presence.phase(), ExitPhase::Exiting);
        presence.reopen();
        assert_eq!(presence.phase(), ExitPhase::Visible);
        assert!(!presence.finish_exit(generation));
    }

    #[gpui::test]
    fn exit_timing_is_faster_than_enter_and_visual_offset_avoids_sibling_reflow(
        cx: &mut TestAppContext,
    ) {
        let tokens = oxideterm_theme::default_tokens();
        assert!(
            exit_duration(&tokens, MotionDuration::Control)
                < duration(&tokens, MotionDuration::Control)
        );
        assert!(
            exit_settle_duration(&tokens, MotionDuration::Control)
                < settle_duration(&tokens, MotionDuration::Control)
        );
        let mut off_tokens = tokens;
        off_tokens.apply_motion(oxideterm_theme::UiMotionProfile::Off);
        assert_eq!(
            exit_duration(&off_tokens, MotionDuration::Control),
            Duration::ZERO
        );

        struct VisualSlideView {
            tokens: ThemeTokens,
            visible: bool,
        }

        impl Render for VisualSlideView {
            fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(300.0))
                    .flex()
                    .flex_col()
                    .child(slide_fade_y(
                        &self.tokens,
                        "slide-panel",
                        div().h(px(40.0)).debug_selector(|| "sliding-panel".into()),
                        12.0,
                        MotionDuration::Control,
                        self.visible,
                    ))
                    .child(
                        div()
                            .h(px(20.0))
                            .debug_selector(|| "following-sibling".into()),
                    )
            }
        }

        let (view, cx) = cx.add_window_view(|_, _| VisualSlideView {
            tokens,
            visible: true,
        });
        cx.simulate_resize(size(px(300.0), px(200.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // On frame 0, visual offset shifts the sliding panel by +12px without pushing its sibling.
        assert_eq!(cx.debug_bounds("sliding-panel").unwrap().top(), px(12.0));
        assert_eq!(
            cx.debug_bounds("following-sibling").unwrap().top(),
            px(40.0)
        );

        for (visible, elapsed) in [(false, 60), (true, 65)] {
            cx.executor().advance_clock(Duration::from_millis(elapsed));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let before = cx.debug_bounds("sliding-panel").unwrap().top();
            assert!(before > px(0.0) && before < px(12.0));
            view.update(cx, |view, cx| {
                view.visible = visible;
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(cx.debug_bounds("sliding-panel").unwrap().top(), before);
            assert_eq!(
                cx.debug_bounds("following-sibling").unwrap().top(),
                px(40.0)
            );
        }

        cx.executor().advance_clock(Duration::from_millis(400));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(cx.debug_bounds("sliding-panel").unwrap().top(), px(0.0));
        view.update(cx, |view, cx| {
            view.visible = false;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.executor().advance_clock(Duration::from_millis(195));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(cx.debug_bounds("sliding-panel").unwrap().top(), px(6.0));
    }

    #[gpui::test]
    fn zoom_fade_scales_painted_quads_without_mutating_layout(cx: &mut TestAppContext) {
        struct ZoomView {
            tokens: ThemeTokens,
        }

        impl Render for ZoomView {
            fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(300.0)).h(px(200.0)).child(zoom_fade_in_y(
                    &self.tokens,
                    "zoom-card",
                    div()
                        .w(px(100.0))
                        .h(px(80.0))
                        .bg(gpui::rgb(0x336699))
                        .debug_selector(|| "zoomed-card".into()),
                    8.0,
                    0.95,
                    point(0.5, 0.5),
                    MotionDuration::Control,
                ))
            }
        }

        let tokens = oxideterm_theme::default_tokens();
        let (_, cx) = cx.add_window_view(|_, _| ZoomView { tokens });
        cx.simulate_resize(size(px(300.0), px(200.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let layout_bounds = cx.debug_bounds("zoomed-card").unwrap();
        assert_eq!(layout_bounds.size.width, px(100.0));
        let color: gpui::Hsla = gpui::rgb(0x336699).into();
        let (scale, painted_width) = cx.update(|window, _| {
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.background.as_solid().is_some_and(|c| c.h == color.h))
                .expect("scaled card quad");
            (window.scale_factor(), quad.bounds.size.width.0)
        });
        assert!((painted_width / scale - 95.0).abs() < 0.5);
    }

    #[test]
    fn staggered_reveal_delays_content_entry_and_clears_before_collapse() {
        assert_eq!(staggered_reveal_factors(0.0, true), (0.0, 0.0));
        assert_eq!(staggered_reveal_factors(1.0, true), (1.0, 1.0));
        assert_eq!(staggered_reveal_factors(0.0, false), (0.0, 0.0));
        assert_eq!(staggered_reveal_factors(1.0, false), (1.0, 1.0));

        // Expanding hides text while the clipped box is narrow, then fades in smoothly.
        let (enter_extent, enter_opacity) = staggered_reveal_factors(0.35, true);
        assert_eq!(enter_extent, 0.35);
        assert_eq!(enter_opacity, 0.0);
        let (_, mid_enter_opacity) = staggered_reveal_factors(0.75, true);
        assert!(mid_enter_opacity > 0.0 && mid_enter_opacity < 1.0);

        // Collapsing clears content opacity while the container still holds half its size.
        let (exit_extent, exit_opacity) = staggered_reveal_factors(0.5, false);
        assert_eq!(exit_extent, 0.5);
        assert_eq!(exit_opacity, 0.0);
        let (_, early_exit_opacity) = staggered_reveal_factors(0.78, false);
        assert!(early_exit_opacity > 0.0 && early_exit_opacity < 1.0);
    }
}
