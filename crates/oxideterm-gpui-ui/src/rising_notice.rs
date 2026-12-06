use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, Bounds, Div, Element, ElementId, FontWeight,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Styled,
    Window, div, point, prelude::*, px, relative, rgb, rgba, svg,
};
use oxideterm_theme::ThemeTokens;

use crate::motion::{
    ExitPhase, MotionClock, MotionDuration, MotionPhase, RiseFadeY, ease_out_cubic, phase_duration,
    reflow_blend, rise_fade_y,
};

const ENTER_OFFSET_Y: f32 = 14.0;
/// Resting top edge as a fraction of the window height (0.75 of the way up
/// from the bottom).
const RISING_NOTICE_TOP_RATIO: f32 = 0.25;
/// Translucent severity tint behind the count pill.
const BADGE_BACKGROUND_ALPHA: u32 = 0x1a;
/// Arrival flash duration; the decay shape mirrors the terminal bell's soft
/// flash, brightened because a pill is far smaller than a full-screen flash
/// and must read clearly at the same alpha budget. Sized so the second blink
/// ends exactly when the animation does, leaving no idle tail.
const NOTICE_FLASH_DURATION_MS: u64 = 500;
/// Peak alpha of the arrival flash. The bell's 46 is tuned for a full-screen
/// wash; a small pill needs a stronger peak for the pulse to register.
const NOTICE_FLASH_MAX_ALPHA: f32 = 110.0;
/// The arrival flash blinks twice over its duration: each pulse spans this
/// fraction of the timeline (225ms), with a dark gap between them.
const NOTICE_FLASH_PULSE_SPAN: f32 = 0.45;
/// Normalized start of the second blink, pinned to the end of the timeline so
/// changing the span cannot silently clip it; the dark gap between the two
/// blinks is whatever remains between them (50ms at the current values).
const NOTICE_FLASH_SECOND_PULSE_START: f32 = 1.0 - NOTICE_FLASH_PULSE_SPAN;
/// Rise fraction of each blink: a fast attack into the peak makes the pulse
/// read as a blink instead of a single fade.
const NOTICE_FLASH_ATTACK: f32 = 0.25;
/// Almost opaque so the terminal behind the notice cannot wash out the text.
const SURFACE_ALPHA: u32 = 0xf7;
const CLOSE_BUTTON_SIZE: f32 = 16.0;
const CLOSE_ICON_SIZE: f32 = 12.0;
/// The close chip sits on the corner arc, so it must be able to stick out of
/// the rectangle; the hover body grows around it to keep the whole chip live.
const CLOSE_CHIP_SIZE: f32 = 18.0;
/// Severity tile and glyph scale together; the glyph keeps the 26/18 inset
/// ratio at the smaller 24px tile.
const VARIANT_ICON_CHIP: f32 = 24.0;
const VARIANT_ICON_SIZE: f32 = 16.5;
/// A docked persistent notice must keep this much clearance below the window
/// top edge so the protruding close chip and its hover bounds stay inside the
/// viewport. The chip reaches at most half its diameter above the surface.
const DOCK_TOP_MARGIN: f32 = CLOSE_CHIP_SIZE / 2.0;
/// Extra travel beyond the resting line so an exiting transient notice clears
/// the top edge before it finishes fading. The dock rise uses the same
/// reference distance so both motions share one exit speed.
pub const EXIT_HEADROOM: f32 = 56.0;

/// Severities exposed by the rising notice. The set stays small so the leading
/// tile and the text color read unambiguously at a glance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RisingNoticeKind {
    Info,
    Error,
}

/// Foreground used for the notice text and its severity accents.
pub fn rising_notice_foreground(tokens: &ThemeTokens, kind: RisingNoticeKind) -> u32 {
    match kind {
        RisingNoticeKind::Info => tokens.ui.text,
        RisingNoticeKind::Error => tokens.ui.error,
    }
}

pub struct RisingNoticeView {
    pub id: u64,
    pub phase: ExitPhase,
    pub count: u32,
    /// Aggregation generation; embedding it in the flash element id replays
    /// the arrival flash whenever the counter grows.
    pub generation: u64,
    pub kind: RisingNoticeKind,
    /// Whether the arrival flash plays for this notice; the aggregation
    /// generation still replays it while enabled.
    pub flash: bool,
    /// Whether the flash overlay may currently render; false suppresses the
    /// dock-time remount replay for persistent notices.
    pub flash_replay: bool,
    /// Per-message font color; `None` falls back to the theme color for the
    /// kind so notices follow the active theme by default.
    pub foreground: Option<u32>,
    /// Pointer rests on this notice: freeze the drift and reveal the close
    /// affordance. The host tracks it because hover must outlive a frame.
    pub hovered: bool,
    /// Host-rendered text so callers can plug in their own selection/copy
    /// pipeline instead of accepting a plain label string here.
    pub title: AnyElement,
    pub description: Option<AnyElement>,
    pub close: Option<AnyElement>,
    /// Docks at the top edge after the dwell instead of fading out, and is
    /// dismissed only through the close affordance.
    pub persistent: bool,
    /// The dock depth cap chose this docked notice for eviction: it glides up
    /// out of the dock stack instead of rising, and the queue drops its row
    /// once the glide clears the window top.
    pub dock_evicted: bool,
    /// Called once the dock rise lands in its slot so the queue can squeeze
    /// out the overflow row after the arrival, not during the flight.
    pub on_dock_complete: Option<Rc<dyn Fn(&mut App)>>,
    /// Host hover hook so the owner can persist the hovered state.
    pub on_hover: Option<Box<dyn Fn(&bool, &mut gpui::Window, &mut gpui::App)>>,
}

/// Shared motion state for a workspace's rising notices: flow-row positions
/// keyed by notice id, and the glide pace broadcast by the newest docked row.
/// Owned by the host and handed to [`rising_notice_stack`], so the view struct
/// and the queue carry no shared-cell plumbing. Row entries for notices that
/// are no longer rendered are pruned each frame.
#[derive(Clone, Default)]
pub struct RisingNoticeMotion {
    rows: Rc<RefCell<std::collections::HashMap<u64, Rc<Cell<f32>>>>>,
    /// Last painted exit offset per flow row; a reopened row starts its enter
    /// spring from here so an aggregated mid-drift notice descends from where
    /// it visibly was instead of teleporting to the enter line.
    exit_offsets: Rc<RefCell<std::collections::HashMap<u64, Rc<Cell<f32>>>>>,
    glide_hint_ms: Rc<Cell<f32>>,
}

impl RisingNoticeMotion {
    fn row(&self, id: u64) -> Rc<Cell<f32>> {
        self.rows
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| Rc::new(Cell::new(f32::NAN)))
            .clone()
    }

    fn exit_offset(&self, id: u64) -> Rc<Cell<f32>> {
        self.exit_offsets
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| Rc::new(Cell::new(f32::NAN)))
            .clone()
    }

    /// Glide pace the pile and squeezed rows move at: the hint broadcast by
    /// the newest landed row, or the nominal squeeze pace before any landing.
    /// The queue arms a squeezed row's removal deadline from this same value
    /// so the row can never unmount while it is still gliding on screen.
    pub fn glide_duration(&self) -> Duration {
        Duration::from_secs_f32(glide_seconds_from_hint(self.glide_hint_ms.get()))
    }

    fn prune_rows(&self, keep: &[u64]) {
        self.rows.borrow_mut().retain(|id, _| keep.contains(id));
        self.exit_offsets
            .borrow_mut()
            .retain(|id, _| keep.contains(id));
    }
}

/// Severity badge shown at the leading edge of a notice: a filled circle with
/// a contrasting glyph, the same visual language as system error dialogs. Both
/// glyphs are purpose-built assets so their strokes stay bold at this size.
pub fn rising_notice_icon(tokens: &ThemeTokens, kind: RisingNoticeKind) -> Div {
    let (path, color) = match kind {
        RisingNoticeKind::Info => ("status/info-i.svg", tokens.ui.success),
        RisingNoticeKind::Error => ("status/error-x.svg", tokens.ui.error),
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(VARIANT_ICON_CHIP))
        .rounded_full()
        .bg(rgb(color))
        .child(
            svg()
                .path(path)
                .size(px(VARIANT_ICON_SIZE))
                .text_color(rgb(0xff_ffff)),
        )
}

fn rising_notice_badge(tokens: &ThemeTokens, kind: RisingNoticeKind, count: u32) -> Div {
    let color = match kind {
        // Match the leading tile so one notice never mixes two severity hues.
        RisingNoticeKind::Info => tokens.ui.success,
        RisingNoticeKind::Error => tokens.ui.error,
    };
    let height = tokens.metrics.ui_text_xs + tokens.spacing.two;
    // A soft tinted pill keeps the title dominant while the severity color
    // still carries the count.
    let label = if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(height))
        .h(px(height))
        .px(px(tokens.spacing.one))
        // A little extra separation from the title keeps the pill from reading
        // as part of the message text.
        .ml(px(tokens.spacing.one))
        .rounded_full()
        .bg(rgba((color << 8) | BADGE_BACKGROUND_ALPHA))
        .text_size(px(tokens.metrics.ui_text_xs))
        .font_weight(FontWeight::MEDIUM)
        // The fill is a 10% severity tint, so the label must follow the theme's
        // body color; white would vanish on light themes such as paper-oxide.
        .text_color(rgb(tokens.ui.text))
        .child(label)
}

/// A persistent notice whose dwell ended lives in the dock stack. The stack
/// split, the per-notice motion branch, and the queue's dock accounting must
/// agree on this predicate, so it is shared instead of copied.
pub fn is_docked_notice(persistent: bool, phase: ExitPhase) -> bool {
    persistent && phase == ExitPhase::Exiting
}

/// `exit_offset` drives the fade-out travel for transient notices resting in
/// the main stack. A persistent notice whose dwell ended moves into the dock
/// stack and instead performs a bounds-aware dock rise (see [`DockRiseElement`])
/// from its former resting row to its dock slot, without fading.
pub fn rising_notice(
    tokens: &ThemeTokens,
    view: RisingNoticeView,
    exit_offset: f32,
    motion: &RisingNoticeMotion,
) -> AnyElement {
    let border_color = match view.kind {
        RisingNoticeKind::Info => rgb(tokens.ui.border),
        RisingNoticeKind::Error => rgba((tokens.ui.error << 8) | 0x80),
    };
    // Notices sit over terminal content, so the surface stays nearly opaque
    // instead of tinting the text background with the severity color.
    let surface_bg = rgba((tokens.ui.bg_elevated << 8) | SURFACE_ALPHA);
    let foreground = view
        .foreground
        .unwrap_or_else(|| rising_notice_foreground(tokens, view.kind));
    let has_close = view.close.is_some();
    // Place the chip centre on the 45° point of the corner arc: the arc sits
    // `radius - radius/√2` inside each edge, so the body grows by whatever the
    // chip needs beyond that to keep its whole circle hoverable.
    let radius = tokens.radii.md;
    let corner_arc_inset = radius - radius / std::f32::consts::SQRT_2;
    let close_reach = (CLOSE_CHIP_SIZE / 2.0 - corner_arc_inset).max(0.0);
    let text = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(tokens.spacing.one))
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(view.title),
        )
        .when_some(view.description, |column, description| {
            column.child(div().min_w_0().opacity(0.85).child(description))
        });
    // The arrival flash reuses the terminal bell's soft-flash decay shape
    // (immediate attack, smooth exponential-ish decay) so a new notice draws
    // the eye like BEL does on the terminal. It renders in both stacks, and
    // the aggregation generation embedded in its id replays it whenever the
    // counter grows — including for notices already docked at the top.
    let flash_accent = match view.kind {
        RisingNoticeKind::Info => tokens.ui.accent,
        RisingNoticeKind::Error => tokens.ui.error,
    };
    let surface = div()
        .relative()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.two))
        .min_w_0()
        .max_w(px(tokens.metrics.ui_toast_width))
        .overflow_hidden()
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(border_color)
        .bg(surface_bg)
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.one))
        .text_size(px(tokens.metrics.ui_text_sm))
        .text_color(rgb(foreground))
        .shadow_lg()
        .when(
            tokens.motion.enabled && view.flash && view.flash_replay,
            |surface| {
                surface.child(
                    div()
                        .absolute()
                        .inset_0()
                        // The surface's overflow_hidden does not clip absolute
                        // children in GPUI, so the flash must round itself.
                        .rounded(px(tokens.radii.md))
                        .with_animations(
                            // The generation in the id remounts the animation whenever
                            // the counter grows, replaying the flash on aggregates.
                            gpui::ElementId::Name(
                                format!("rising-notice-flash-{}-{}", view.id, view.generation)
                                    .into(),
                            ),
                            vec![Animation::new(std::time::Duration::from_millis(
                                NOTICE_FLASH_DURATION_MS,
                            ))],
                            move |flash, _, delta| {
                                // Two bell-style blinks per flash: a fast attack
                                // into the peak, then the bell's smooth decay,
                                // with a dark gap between the blinks.
                                let blink = |local: f32| -> f32 {
                                    if local <= NOTICE_FLASH_ATTACK {
                                        (local / NOTICE_FLASH_ATTACK).powf(0.8)
                                    } else {
                                        (1.0 - (local - NOTICE_FLASH_ATTACK)
                                            / (1.0 - NOTICE_FLASH_ATTACK))
                                            .powf(1.6)
                                    }
                                };
                                let pulse = |delta: f32, start: f32| -> f32 {
                                    blink(
                                        ((delta - start) / NOTICE_FLASH_PULSE_SPAN).clamp(0.0, 1.0),
                                    )
                                };
                                let fade = pulse(delta, 0.0)
                                    .max(pulse(delta, NOTICE_FLASH_SECOND_PULSE_START));
                                let alpha =
                                    (fade * NOTICE_FLASH_MAX_ALPHA).round().clamp(0.0, 255.0)
                                        as u32;
                                flash.bg(rgba((flash_accent << 8) | alpha))
                            },
                        ),
                )
            },
        )
        .child(rising_notice_icon(tokens, view.kind))
        .child(text)
        .when(view.count > 1, |surface| {
            surface.child(rising_notice_badge(tokens, view.kind, view.count))
        });
    // The hover body is stateful so it can report pointer entry/exit; the
    // plain wrapper keeps the animation element's type independent of that.
    let body = div()
        .relative()
        .id(gpui::ElementId::Name(
            format!("rising-notice-{}", view.id).into(),
        ))
        // Grow the hover bounds around the protruding chip without moving the
        // surface: the negative margins cancel the padding in layout.
        .when(has_close, |body| {
            body.pt(px(close_reach))
                .pr(px(close_reach))
                .mt(px(-close_reach))
                .mr(px(-close_reach))
        })
        .child(surface)
        .when_some(view.close, |body, close| {
            // The chip overlaps the rounded corner instead of taking row space;
            // it is revealed by the host hover state rather than group hover so
            // the same state can also freeze the drift.
            body.child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .right(px(0.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(CLOSE_CHIP_SIZE))
                    .rounded_full()
                    .border_1()
                    .border_color(border_color)
                    .bg(surface_bg)
                    .opacity(if view.hovered { 1.0 } else { 0.0 })
                    .child(close),
            )
        })
        .when_some(view.on_hover, |body, on_hover| {
            body.on_hover(move |hovered, window, cx| on_hover(hovered, window, cx))
        });
    let pill = div().child(body);
    if is_docked_notice(view.persistent, view.phase) {
        if view.dock_evicted {
            // Squeezed out by the depth cap once the newest arrival landed:
            // the row already left the dock column's layout (so the pile can
            // glide up at the same time) and glides up by exactly one row
            // plus the column gap — the same motion the pile makes — until it
            // clears the window top. No fade: these are opaque persistent
            // notices being pushed out, not fading transients.
            return DockSqueezeElement {
                id: gpui::ElementId::Name(format!("rising-notice-squeeze-{}", view.id).into()),
                child: Some(pill.into_any_element()),
                gap: tokens.spacing.two,
                animate: tokens.motion.enabled && tokens.motion.spatial_enabled,
                glide_hint_ms: motion.glide_hint_ms.clone(),
            }
            .into_any_element();
        }
        // The notice now lives in the dock stack; its travel is a bounds-aware
        // opaque rise that starts where it left the flow stack and lands on
        // its own dock slot, staying visible until it is explicitly closed.
        return DockRiseElement {
            id: gpui::ElementId::Name(format!("rising-notice-dock-{}", view.id).into()),
            child: Some(pill.into_any_element()),
            paused: view.hovered,
            // The exit tier keeps the dock rise as brisk as the transient
            // fade-out ascent instead of drifting at the slower enter pace.
            base_seconds: phase_duration(tokens, MotionDuration::Drift, MotionPhase::Exit)
                .as_secs_f32(),
            animate: tokens.motion.enabled && tokens.motion.spatial_enabled,
            rise_from_y: motion.row(view.id),
            on_completed: view.on_dock_complete,
            gap: tokens.spacing.two,
            glide_hint_ms: motion.glide_hint_ms.clone(),
        }
        .into_any_element();
    }
    // Transient exits use the ambient drift tier so the notice floats away
    // slowly; the enter uses the control tier. The row keeps the notice's space
    // until the queue drops it right after the exit ends; the row glide in
    // `RowGlide` absorbs the resulting column reflow.
    let visible = view.phase == ExitPhase::Visible;
    RowGlide {
        id: gpui::ElementId::Name(format!("rising-notice-row-{}", view.id).into()),
        row_y: motion.row(view.id),
        child: Some(rise_fade_y(
            tokens,
            gpui::ElementId::Name(format!("rising-notice-motion-{}", view.id).into()),
            pill,
            RiseFadeY {
                enter_offset: ENTER_OFFSET_Y,
                exit_offset,
                tier: if visible {
                    MotionDuration::Control
                } else {
                    MotionDuration::Drift
                },
                visible,
                paused: view.hovered,
                offset_feedback: motion.exit_offset(view.id),
            },
        )),
    }
    .into_any_element()
}

pub fn rising_notice_close(tokens: &ThemeTokens) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(CLOSE_BUTTON_SIZE))
        .cursor_pointer()
        .rounded(px(tokens.radii.xs))
        .group("rising-notice-close")
        // GPUI SVG elements do not inherit the parent text color, so the hover
        // restyle must land on the svg itself via the group state.
        .child(
            svg()
                .path("lucide/x.svg")
                .size(px(CLOSE_ICON_SIZE))
                .text_color(rgb(tokens.ui.text_muted))
                .group_hover("rising-notice-close", |icon| {
                    icon.text_color(rgb(tokens.ui.text))
                }),
        )
}

/// Splits the queue into two layers: resting and transiently exiting notices
/// stay in the stack anchored at the resting line, while docked persistent
/// notices live in a column anchored at the window top. Splitting the flow
/// keeps docked rows from pushing later notices below the resting line, and
/// the dock column keeps arrival order.
pub fn rising_notice_stack(
    tokens: &ThemeTokens,
    notices: Vec<RisingNoticeView>,
    exit_offset: f32,
    motion: &RisingNoticeMotion,
) -> Div {
    // Drop registry entries for notices that left the queue; present ids are
    // re-inserted on demand by the row wrappers below.
    let ids = notices.iter().map(|view| view.id).collect::<Vec<_>>();
    motion.prune_rows(&ids);
    let (docked_all, flowing): (Vec<_>, Vec<_>) = notices
        .into_iter()
        .partition(|view| is_docked_notice(view.persistent, view.phase));
    // Squeezed rows are already leaving: they must not occupy dock slots, or
    // the remaining rows could not glide up while they fade. They render in an
    // absolute layer pinned to the dock column's top slot, which is where the
    // oldest row always sat.
    let (squeezed, docked): (Vec<_>, Vec<_>) =
        docked_all.into_iter().partition(|view| view.dock_evicted);
    let mut squeeze_layer = div().absolute().top_0().left_0().right_0();
    for notice in squeezed {
        squeeze_layer = squeeze_layer.child(
            div()
                .absolute()
                .top(px(DOCK_TOP_MARGIN))
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .items_center()
                .px(px(tokens.metrics.ui_toast_padding))
                .child(rising_notice(tokens, notice, exit_offset, motion)),
        );
    }
    let mut dock = div()
        .id("rising-notice-dock-stack")
        .absolute()
        .top(px(DOCK_TOP_MARGIN))
        .left_0()
        .right_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(tokens.spacing.two))
        .px(px(tokens.metrics.ui_toast_padding));
    for notice in docked {
        dock = dock.child(rising_notice(tokens, notice, exit_offset, motion));
    }
    let mut flow = div()
        // Named so a notice moving from the flow stack into the dock stack
        // changes its global element-id path: the dock rise must start a fresh
        // element state (its rise origin and clock) instead of inheriting the
        // settled flow-row state.
        .id("rising-notice-flow-stack")
        .absolute()
        // Rest 0.75 of the way up from the bottom; exits drift to the top edge.
        .top(relative(RISING_NOTICE_TOP_RATIO))
        .left_0()
        .right_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(tokens.spacing.two))
        .px(px(tokens.metrics.ui_toast_padding));
    for notice in flowing {
        flow = flow.child(rising_notice(tokens, notice, exit_offset, motion));
    }
    // The wrapper itself spans the host layer: GPUI positions absolute
    // children against their direct parent, so a zero-height static wrapper
    // would anchor both stacks wherever flow leaves it instead of the window.
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .child(dock)
        .child(flow)
        // Last so the squeezed rows paint above the gliding pile.
        .child(squeeze_layer)
}

/// Floor for the distance-scaled duration. A short hop must still read as a
/// motion rather than a snap, but it must not stretch into a slow crawl that
/// breaks the constant-speed feel.
const DOCK_RISE_MIN_SECONDS: f32 = 0.12;
/// Bounds for the glide pace a landing row broadcasts. The pile may slow for
/// a long rise or quicken for a short hop, but the squeeze and slot glides
/// must stay within this readable range.
const GLIDE_HINT_MIN_SECONDS: f32 = 0.3;
const GLIDE_HINT_MAX_SECONDS: f32 = 2.0;

/// Bounds-aware dock rise for a persistent notice. The notice's layout slot in
/// the dock column depends on the rendered heights of the rows docked before
/// it, which the host cannot predict, so this element reads its real laid-out
/// bounds in prepaint: on the first frame it offsets itself down onto the row
/// the notice last occupied in the flow stack, then eases back to its own slot.
/// Both ends are therefore exact no matter where the slot sits. The travel
/// uses an ease-out curve instead of a spring: a critically damped spring
/// spends a long asymptotic tail crawling into the target, which reads as a
/// sluggish, jittery finish. The duration scales with the actual travel
/// distance against the transient exit reference (resting row plus headroom),
/// and uses the exit tier, so the dock rise moves at the same speed as the
/// transient fade-out ascent.
struct DockRiseElement {
    id: ElementId,
    child: Option<AnyElement>,
    /// Pointer rests on this notice: freeze the travel mid-flight.
    paused: bool,
    /// Exit-tier duration for the reference travel distance, matching the
    /// transient exit speed.
    base_seconds: f32,
    /// Motion is enabled; otherwise the notice snaps straight to its slot.
    animate: bool,
    /// Window-space row the notice last painted in the flow stack.
    rise_from_y: Rc<Cell<f32>>,
    /// Invoked once when the rise lands on its slot, so the queue can evict
    /// the overflow row after the arrival instead of during the flight.
    on_completed: Option<Rc<dyn Fn(&mut App)>>,
    /// Spacing between dock rows; part of the final-approach distance used for
    /// the glide hint.
    gap: f32,
    /// Shared glide pace written at landing; see
    /// [`RisingNoticeMotion::glide_duration`].
    glide_hint_ms: Rc<Cell<f32>>,
}

#[derive(Clone, Copy)]
struct DockRiseState {
    /// Smoothed dock slot. Shifts of the slot (the depth-cap squeeze, or a row
    /// closed by the user) glide over the arriving rise's final-approach pace
    /// instead of snapping or outrunning it.
    slot_y: f32,
    /// Travel still owed at the first frame, released by the eased progress.
    distance: f32,
    /// Duration scaled to the travel distance, in seconds.
    duration: f32,
    clock: MotionClock,
    /// The completion callback has fired; it must run exactly once per mount.
    completed: bool,
    /// In-progress slot glide, if the slot moved away from the visual position.
    glide: Option<DockSlotGlide>,
}

#[derive(Clone, Copy)]
struct DockSlotGlide {
    from_y: f32,
    to_y: f32,
    started_at: std::time::Instant,
    duration: f32,
}

/// Resting row position in window space for a viewport height. The host's
/// exit offset and the dock rise reference must agree on this line, so the
/// formula lives here once instead of being re-derived per call site.
pub fn rest_row(window_height: f32) -> f32 {
    window_height * RISING_NOTICE_TOP_RATIO
}

/// Resting row position in window space for the current viewport height.
fn rest_row_f32(window: &Window) -> f32 {
    rest_row(f32::from(window.viewport_size().height))
}

/// Wraps every notice in the flow stack. Dropping a row (a notice finishing
/// its exit) shrinks the column by a whole row in one frame, so this wrapper
/// glides each row to its new position instead of snapping — otherwise a notice
/// that is still floating away would receive a visible upward shove. It also
/// records the settled row so a dock rise starts where the box was drawn.
struct RowGlide {
    id: ElementId,
    child: Option<AnyElement>,
    row_y: Rc<Cell<f32>>,
}

#[derive(Clone, Copy)]
struct RowGlideState {
    row_y: f32,
    updated_at: std::time::Instant,
}

impl IntoElement for RowGlide {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for RowGlide {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child = self.child.take().expect("row glide renders once");
        let layout_id = child.request_layout(window, cx);
        (layout_id, child)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout_y = f32::from(bounds.origin.y);
        let now = std::time::Instant::now();
        let global_id = global_id.expect("row glide requires an element id");
        let row_y = window.with_element_state(global_id, |state: Option<RowGlideState>, window| {
            let mut state = state.unwrap_or(RowGlideState {
                row_y: layout_y,
                updated_at: now,
            });
            let dt = now
                .saturating_duration_since(state.updated_at)
                .as_secs_f32();
            state.updated_at = now;
            if (layout_y - state.row_y).abs() < 0.5 {
                state.row_y = layout_y;
            } else {
                state.row_y += (layout_y - state.row_y) * reflow_blend(dt);
                // Keep frames coming until the glide settles; an otherwise idle
                // row would otherwise stall a few pixels off its row.
                window.request_animation_frame();
            }
            (state.row_y, state)
        });
        self.row_y.set(row_y);
        window.with_element_offset(point(px(0.0), px(row_y - layout_y)), |window| {
            child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}

impl IntoElement for DockRiseElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for DockRiseElement {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child = self.child.take().expect("dock rise element renders once");
        let layout_id = child.request_layout(window, cx);
        (layout_id, child)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let now = std::time::Instant::now();
        let global_id = global_id.expect("dock rise state requires an element id");
        let animate = self.animate && !cx.reduce_motion();
        let slot_y = f32::from(bounds.origin.y);
        let on_completed = self.on_completed.clone();
        let glide_hint_ms = self.glide_hint_ms.clone();
        let gap = self.gap;
        let offset_y =
            window.with_element_state(global_id, |state: Option<DockRiseState>, window| {
                let mut state = state.unwrap_or_else(|| {
                    // The first frame starts on the row the notice occupied in
                    // the flow stack, even though its dock slot sits higher.
                    // The duration scales with the actual travel distance so
                    // the rise speed stays constant as the dock pile grows.
                    let recorded = self.rise_from_y.get();
                    let from_y = if recorded.is_finite() {
                        recorded
                    } else {
                        slot_y
                    };
                    let distance = if animate {
                        (from_y - slot_y).max(0.0)
                    } else {
                        0.0
                    };
                    // The reference travel is the transient exit distance
                    // (resting row plus headroom): shorter hops shorten the
                    // duration so the rise speed matches the fade-out ascent.
                    let reference = (rest_row_f32(window) + EXIT_HEADROOM).max(1.0);
                    let ratio = (distance / reference).clamp(0.0, 1.0);
                    DockRiseState {
                        slot_y,
                        distance,
                        duration: (self.base_seconds * ratio).max(DOCK_RISE_MIN_SECONDS),
                        clock: MotionClock::started(now),
                        completed: false,
                        glide: None,
                    }
                });
                let progress =
                    state
                        .clock
                        .advance(window, now, state.duration, animate, self.paused);
                // Ease-out front-loads the travel so the visible completion
                // matches the transient exit, which fades out early.
                let eased = ease_out_cubic(progress);
                // Slot reflow (depth-cap squeeze, or a row closed by the user):
                // glide to the new slot over the pace the last landing row
                // broadcast, so the pile moves as one block without ever
                // outrunning the notice that just arrived.
                let target_y = slot_y;
                if (target_y - state.slot_y).abs() < 0.5 {
                    state.slot_y = target_y;
                    state.glide = None;
                } else {
                    let keep = state
                        .glide
                        .is_some_and(|glide| (target_y - glide.to_y).abs() < 0.5);
                    if !keep {
                        let duration = glide_seconds_from_hint(glide_hint_ms.get());
                        state.glide = Some(DockSlotGlide {
                            from_y: state.slot_y,
                            to_y: target_y,
                            started_at: now,
                            duration,
                        });
                    }
                    let glide = state.glide.expect("glide just ensured");
                    let glide_progress =
                        ((now - glide.started_at).as_secs_f32() / glide.duration).clamp(0.0, 1.0);
                    state.slot_y =
                        glide.from_y + (glide.to_y - glide.from_y) * ease_out_cubic(glide_progress);
                    if glide_progress >= 1.0 {
                        state.slot_y = target_y;
                        state.glide = None;
                    } else {
                        // Keep frames coming until the glide settles.
                        window.request_animation_frame();
                    }
                }
                if progress >= 1.0 && !state.completed {
                    state.completed = true;
                    // Broadcast this rise's final-approach pace: the time it
                    // took to cover its last row height, derived from its own
                    // duration and distance. Squeezes and slot glides use it so
                    // the pile moves at (or just below) the arriving row's
                    // landing speed.
                    let row_travel = f32::from(bounds.size.height) + gap;
                    let hint_seconds = if state.distance > 1.0 {
                        let ratio = row_travel / state.distance;
                        let tail = if ratio <= 1.0 {
                            state.duration * ratio.powf(1.0 / 3.0)
                        } else {
                            // A shorter hop than a row: match its cruise speed.
                            state.duration * ratio
                        };
                        tail.clamp(GLIDE_HINT_MIN_SECONDS, GLIDE_HINT_MAX_SECONDS)
                    } else {
                        SQUEEZE_RISE_SECONDS
                    };
                    glide_hint_ms.set(hint_seconds * 1000.0);
                    if let Some(on_completed) = on_completed {
                        on_completed(cx);
                    }
                }
                (
                    (state.slot_y - slot_y) + state.distance * (1.0 - eased),
                    state,
                )
            });
        window.with_element_offset(point(px(0.0), px(offset_y)), |window| {
            child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}

/// Nominal pace for the depth-cap squeeze before any landing has broadcast a
/// glide hint. Once a row has landed, the squeeze glide and the queue's removal
/// deadline both arm from that hint (see [`RisingNoticeMotion::glide_duration`])
/// so the row is never dropped while it is still visible.
pub const DOCK_SQUEEZE_DURATION_MS: u64 = 250;
const SQUEEZE_RISE_SECONDS: f32 = DOCK_SQUEEZE_DURATION_MS as f32 / 1000.0;

/// Hint milliseconds translated to seconds, falling back to the nominal
/// squeeze pace before the first landing broadcasts one. One mapping keeps the
/// element durations and the queue's removal deadline consistent.
fn glide_seconds_from_hint(hint_ms: f32) -> f32 {
    if hint_ms > 0.0 {
        hint_ms / 1000.0
    } else {
        SQUEEZE_RISE_SECONDS
    }
}

/// Exit motion for a row squeezed out of the dock column by the depth cap. The
/// row glides up past the window top — its slot offset plus its own height and
/// the column gap — matching the pile's upward glide until the visible travel
/// is done. Bounds-aware because the row height depends on wrapped text, and
/// the dock column's top margin means one row height alone would leave a thin
/// strip on screen. Opaque by design: persistent notices are pushed out, not
/// faded.
struct DockSqueezeElement {
    id: ElementId,
    child: Option<AnyElement>,
    /// Spacing between dock rows, added so the row exits past the gap too.
    gap: f32,
    /// Motion is enabled; otherwise the row is out of the window immediately.
    animate: bool,
    /// Shared glide pace written by the newest landed row; the squeezed row
    /// moves with the pile, never faster.
    glide_hint_ms: Rc<Cell<f32>>,
}

#[derive(Clone, Copy)]
struct DockSqueezeState {
    height: f32,
    duration: f32,
    clock: MotionClock,
}

impl IntoElement for DockSqueezeElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for DockSqueezeElement {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child = self.child.take().expect("dock squeeze renders once");
        let layout_id = child.request_layout(window, cx);
        (layout_id, child)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let now = std::time::Instant::now();
        let global_id = global_id.expect("dock squeeze requires an element id");
        let animate = self.animate && !cx.reduce_motion();
        let offset_y =
            window.with_element_state(global_id, |state: Option<DockSqueezeState>, window| {
                let mut state = state.unwrap_or(DockSqueezeState {
                    height: f32::from(bounds.size.height),
                    // Move with the pile: the same hint-driven pace the other
                    // rows glide at, not an independent fixed duration.
                    duration: glide_seconds_from_hint(self.glide_hint_ms.get()),
                    clock: MotionClock::started(now),
                });
                state.height = f32::from(bounds.size.height);
                let progress = state.clock.advance(
                    window,
                    now,
                    state.duration,
                    animate,
                    // The row is already leaving; a stray pointer must not
                    // freeze it over the gliding pile.
                    false,
                );
                let eased = if animate {
                    ease_out_cubic(progress)
                } else {
                    1.0
                };
                // Travel far enough that the row's bottom edge clears the
                // window top: the slot's own offset (dock top margin) plus the
                // row and the gap. Anything shorter leaves a thin strip of the
                // pill on screen until the queue drops it.
                (
                    -(f32::from(bounds.origin.y) + state.height + self.gap) * eased,
                    state,
                )
            });
        window.with_element_offset(point(px(0.0), px(offset_y)), |window| {
            child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}
