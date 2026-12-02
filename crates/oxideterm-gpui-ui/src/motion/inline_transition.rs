use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, Instant,
    IntoElement, LayoutId, ParentElement, Pixels, SharedString, Styled, Window, div, prelude::*,
    px,
};
use oxideterm_theme::ThemeTokens;

use super::{
    MotionDuration, MotionPhase, hermite_window, phase_spring_config, spring_config,
    staggered_reveal_factors,
};

const WIDTH_SETTLE_EPSILON: f32 = 0.5;
const PROGRESS_SETTLE_EPSILON: f32 = 0.002;
const CROSSFADE_HANDOFF_SPLIT: f32 = 0.35;

/// Computes `(outgoing_opacity, incoming_opacity)` across a single `[0, 1]`
/// crossfade progress so the previous label clears before the new label enters,
/// preventing double-exposed overlapping glyphs.
pub fn crossfade_opacities(progress: f32) -> (f32, f32) {
    let progress = progress.clamp(0.0, 1.0);
    let outgoing = 1.0 - hermite_window(progress, 0.0, CROSSFADE_HANDOFF_SPLIT);
    let incoming = hermite_window(progress, CROSSFADE_HANDOFF_SPLIT, 1.0);
    (outgoing, incoming)
}

#[derive(Default)]
struct InlinePresenceState {
    initialized: bool,
    visible: bool,
    progress: gpui::SpringState,
    measured_width: Option<f32>,
    updated_at: Option<Instant>,
}

/// Self-contained horizontal show/hide transition for dynamic toolbar buttons,
/// status badges, and auxiliary tab controls.
///
/// The element measures its child's natural width automatically and drives an
/// asymmetric two-stage spring (`staggered_reveal_factors`) so entering items
/// open space before revealing glyphs and exiting items fade glyphs before
/// collapsing space.
pub struct InlinePresence {
    id: ElementId,
    tokens: ThemeTokens,
    visible: bool,
    content: Option<AnyElement>,
    rendered: Option<AnyElement>,
}

pub fn inline_presence(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    visible: bool,
    content: Option<AnyElement>,
) -> InlinePresence {
    InlinePresence {
        id: id.into(),
        tokens: *tokens,
        visible,
        content,
        rendered: None,
    }
}

impl IntoElement for InlinePresence {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for InlinePresence {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let state = window.with_element_state(
            id.unwrap(),
            |state: Option<Rc<RefCell<InlinePresenceState>>>, _| {
                let state = state.unwrap_or_default();
                (state.clone(), state)
            },
        );

        let animated = self.tokens.motion.enabled && !cx.reduce_motion();
        let spatial = animated && self.tokens.motion.spatial_enabled;
        let now = cx.background_executor().now();
        let target = if self.visible { 1.0 } else { 0.0 };
        let phase = if self.visible {
            MotionPhase::Enter
        } else {
            MotionPhase::Exit
        };
        let config = phase_spring_config(&self.tokens, MotionDuration::Control, phase);

        let (progress, running, measured_width) = {
            let mut current = state.borrow_mut();
            if !current.initialized {
                // First paint starts settled so initial mounts never animate in on startup.
                current.initialized = true;
                current.visible = self.visible;
                current.progress = gpui::SpringState {
                    position: target,
                    velocity: 0.0,
                };
                current.updated_at = None;
            } else if !animated {
                current.visible = self.visible;
                current.progress = gpui::SpringState {
                    position: target,
                    velocity: 0.0,
                };
                current.updated_at = None;
            } else {
                if let Some(updated_at) = current.updated_at {
                    let dt = now.saturating_duration_since(updated_at).as_secs_f32();
                    let prev_target = if current.visible { 1.0 } else { 0.0 };
                    current.progress = config.step(current.progress, prev_target, dt);
                }
                current.visible = self.visible;
            }

            let settled =
                !animated || config.is_settled(current.progress, target, PROGRESS_SETTLE_EPSILON);
            if settled {
                current.progress = gpui::SpringState {
                    position: target,
                    velocity: 0.0,
                };
                current.updated_at = None;
            } else {
                current.updated_at = Some(now);
            }
            (
                current.progress.position.clamp(0.0, 1.0),
                !settled,
                current.measured_width,
            )
        };

        if running {
            window.request_animation_frame();
        }

        let (extent, opacity) = if running {
            staggered_reveal_factors(progress, self.visible)
        } else {
            (target, target)
        };

        let show_child = self.visible || running;
        let measured = state.clone();
        let child = if show_child {
            self.content.take().map(|content| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .opacity(opacity)
                    .child(content)
            })
        } else {
            None
        };

        let mut container = div()
            .flex_none()
            .flex()
            .items_center()
            .when(running || !self.visible, |el| el.overflow_hidden())
            .children(child)
            .on_children_prepainted(move |bounds, window, cx| {
                let Some(first) = bounds.first() else {
                    return;
                };
                let natural_width = f32::from(first.size.width);
                if natural_width <= 0.0 {
                    return;
                }
                let mut current = measured.borrow_mut();
                let changed = current
                    .measured_width
                    .is_none_or(|prev| (prev - natural_width).abs() > WIDTH_SETTLE_EPSILON);
                if changed {
                    current.measured_width = Some(natural_width);
                    if current.updated_at.is_some() && !cx.reduce_motion() {
                        window.request_animation_frame();
                    }
                }
            });

        if !self.visible && !running {
            container = container.w(px(0.0));
        } else if spatial && running {
            if let Some(width) = measured_width {
                container = container.w(px((width * extent).max(0.0)));
            }
        }

        let mut rendered = container.into_any_element();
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
        self.rendered.as_mut().unwrap().prepaint(window, cx);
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
        self.rendered.as_mut().unwrap().paint(window, cx);
    }
}

#[derive(Default)]
struct StatusCrossfadeState {
    initialized: bool,
    current_text: SharedString,
    previous_text: Option<SharedString>,
    fade: gpui::SpringState,
    width: gpui::SpringState,
    target_width: Option<f32>,
    updated_at: Option<Instant>,
}

/// Smooth width + two-stage text crossfade for status bar items whose label
/// changes dynamically (e.g. encoding, line ending, git branch).
///
/// The outgoing label fades out completely during the first 35% of the transition
/// while the incoming label fades in across the remaining 65%, and the container
/// width eases via a critically damped spring when width changes by at least 0.5px.
pub struct StatusCrossfade {
    id: ElementId,
    tokens: ThemeTokens,
    text: SharedString,
    render_label: Option<Box<dyn Fn(&SharedString) -> AnyElement>>,
    rendered: Option<AnyElement>,
}

pub fn status_crossfade(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    render_label: impl Fn(&SharedString) -> AnyElement + 'static,
) -> StatusCrossfade {
    StatusCrossfade {
        id: id.into(),
        tokens: *tokens,
        text: text.into(),
        render_label: Some(Box::new(render_label)),
        rendered: None,
    }
}

impl IntoElement for StatusCrossfade {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for StatusCrossfade {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let state = window.with_element_state(
            id.unwrap(),
            |state: Option<Rc<RefCell<StatusCrossfadeState>>>, _| {
                let state = state.unwrap_or_default();
                (state.clone(), state)
            },
        );

        let animated = self.tokens.motion.enabled && !cx.reduce_motion();
        let spatial = animated && self.tokens.motion.spatial_enabled;
        let now = cx.background_executor().now();
        let config = spring_config(&self.tokens, MotionDuration::Control);

        let (previous_text, fade_progress, animated_width, running) = {
            let mut current = state.borrow_mut();
            if !current.initialized {
                current.initialized = true;
                current.current_text = self.text.clone();
                current.previous_text = None;
                current.fade = gpui::SpringState {
                    position: 1.0,
                    velocity: 0.0,
                };
                current.updated_at = None;
            } else if !animated {
                current.current_text = self.text.clone();
                current.previous_text = None;
                current.fade = gpui::SpringState {
                    position: 1.0,
                    velocity: 0.0,
                };
                if let Some(target_w) = current.target_width {
                    current.width = gpui::SpringState {
                        position: target_w,
                        velocity: 0.0,
                    };
                }
                current.updated_at = None;
            } else {
                if let Some(updated_at) = current.updated_at {
                    let dt = now.saturating_duration_since(updated_at).as_secs_f32();
                    current.fade = config.step(current.fade, 1.0, dt);
                    if let Some(target_w) = current.target_width {
                        current.width = config.step(current.width, target_w, dt);
                    }
                }
                if current.current_text != self.text {
                    let (outgoing_alpha, incoming_alpha) =
                        crossfade_opacities(current.fade.position);
                    // When interrupted mid-crossfade while the older label is still clearer,
                    // keep fading that older label out instead of flashing the half-visible text.
                    let keep_previous = current.previous_text.is_some()
                        && outgoing_alpha > incoming_alpha
                        && outgoing_alpha > 0.0;
                    if !keep_previous {
                        current.previous_text = Some(current.current_text.clone());
                    }
                    current.current_text = self.text.clone();
                    current.fade = gpui::SpringState {
                        position: 0.0,
                        velocity: 0.0,
                    };
                }
            }

            let fade_done = !animated
                || current.previous_text.is_none()
                || config.is_settled(current.fade, 1.0, PROGRESS_SETTLE_EPSILON);
            if fade_done {
                current.fade = gpui::SpringState {
                    position: 1.0,
                    velocity: 0.0,
                };
                current.previous_text = None;
            }

            let width_done = !spatial
                || current.target_width.is_none_or(|target_w| {
                    config.is_settled(current.width, target_w, WIDTH_SETTLE_EPSILON)
                });
            if width_done {
                if let Some(target_w) = current.target_width {
                    current.width = gpui::SpringState {
                        position: target_w,
                        velocity: 0.0,
                    };
                }
            }

            let running = !fade_done || !width_done;
            current.updated_at = running.then_some(now);
            let animated_width =
                (spatial && !width_done).then_some(current.width.position.max(0.0));
            (
                current.previous_text.clone(),
                current.fade.position.clamp(0.0, 1.0),
                animated_width,
                running,
            )
        };

        if running {
            window.request_animation_frame();
        }

        let render_label = self.render_label.take().expect("status crossfade renderer");
        let (outgoing_alpha, incoming_alpha) = if previous_text.is_some() {
            crossfade_opacities(fade_progress)
        } else {
            (0.0, 1.0)
        };

        let incoming = div()
            .flex_none()
            .opacity(incoming_alpha)
            .child(render_label(&self.text));
        let outgoing = previous_text.filter(|_| outgoing_alpha > 0.0).map(|prev| {
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .opacity(outgoing_alpha)
                .child(render_label(&prev))
        });

        let measured = state.clone();
        let mut container = div()
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .when(animated_width.is_some(), |el| el.overflow_hidden())
            .child(incoming)
            .children(outgoing)
            .on_children_prepainted(move |bounds, window, cx| {
                let Some(first) = bounds.first() else {
                    return;
                };
                let natural_width = f32::from(first.size.width);
                if natural_width <= 0.0 {
                    return;
                }
                let mut current = measured.borrow_mut();
                match current.target_width {
                    None => {
                        current.target_width = Some(natural_width);
                        current.width = gpui::SpringState {
                            position: natural_width,
                            velocity: 0.0,
                        };
                    }
                    Some(prev_target)
                        if !spatial
                            || (natural_width - prev_target).abs() < WIDTH_SETTLE_EPSILON =>
                    {
                        current.target_width = Some(natural_width);
                        if !spatial {
                            current.width = gpui::SpringState {
                                position: natural_width,
                                velocity: 0.0,
                            };
                        }
                    }
                    Some(_) => {
                        current.target_width = Some(natural_width);
                        current.updated_at = Some(cx.background_executor().now());
                        window.request_animation_frame();
                    }
                }
            });

        if let Some(width) = animated_width {
            container = container.w(px(width));
        }

        let mut rendered = container.into_any_element();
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
        self.rendered.as_mut().unwrap().prepaint(window, cx);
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
        self.rendered.as_mut().unwrap().paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, InteractiveElement, Render, TestAppContext, size};
    use oxideterm_theme::UiMotionProfile;
    use std::time::Duration;

    #[test]
    fn crossfade_opacities_separate_outgoing_and_incoming_phases() {
        assert_eq!(crossfade_opacities(0.0), (1.0, 0.0));
        assert_eq!(crossfade_opacities(1.0), (0.0, 1.0));

        // During the leading segment, outgoing fades out while incoming stays hidden.
        let (out_early, in_early) = crossfade_opacities(0.2);
        assert!(out_early > 0.0 && out_early < 1.0);
        assert_eq!(in_early, 0.0);

        // At the handoff boundary, both are clear so the two labels never double-expose.
        assert_eq!(crossfade_opacities(CROSSFADE_HANDOFF_SPLIT), (0.0, 0.0));

        // After the handoff boundary, outgoing is gone and incoming fades in smoothly.
        let (out_late, in_late) = crossfade_opacities(0.65);
        assert_eq!(out_late, 0.0);
        assert!(in_late > 0.0 && in_late < 1.0);
    }

    struct InlinePresenceView {
        tokens: ThemeTokens,
        visible: bool,
    }

    impl Render for InlinePresenceView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.0))
                .h(px(40.0))
                .flex()
                .items_center()
                .child(inline_presence(
                    &self.tokens,
                    "badge-presence",
                    self.visible,
                    Some(
                        div()
                            .w(px(80.0))
                            .h(px(24.0))
                            .debug_selector(|| "badge-inner".into())
                            .into_any_element(),
                    ),
                ))
                .child(
                    div()
                        .w(px(20.0))
                        .h(px(24.0))
                        .debug_selector(|| "trailing-sibling".into()),
                )
        }
    }

    #[gpui::test]
    fn inline_presence_animates_sibling_position_and_stops_when_settled(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| InlinePresenceView {
            tokens: oxideterm_theme::default_tokens(),
            visible: true,
        });
        cx.simulate_resize(size(px(300.0), px(40.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // First paint starts settled at full width (80px) without startup animation.
        assert_eq!(
            cx.debug_bounds("trailing-sibling").unwrap().left(),
            px(80.0)
        );
        cx.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));

        // Hiding collapses smoothly rather than snapping immediately to 0px.
        view.update(cx, |view, cx| {
            view.visible = false;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.executor().advance_clock(Duration::from_millis(45));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let mid_left = f32::from(cx.debug_bounds("trailing-sibling").unwrap().left());
        assert!(mid_left > 0.0 && mid_left < 80.0, "mid_left={mid_left}");

        // After settling, width reaches 0 and no further animation frames are requested.
        cx.executor().advance_clock(Duration::from_millis(350));
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(cx.debug_bounds("trailing-sibling").unwrap().left(), px(0.0));
        cx.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));

        // Motion::Off jumps immediately without requesting frames.
        view.update(cx, |view, cx| {
            view.tokens.apply_motion(UiMotionProfile::Off);
            view.visible = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            cx.debug_bounds("trailing-sibling").unwrap().left(),
            px(80.0)
        );
        cx.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));
    }

    struct StatusCrossfadeView {
        tokens: ThemeTokens,
        label: SharedString,
        width: f32,
    }

    impl Render for StatusCrossfadeView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let width = self.width;
            div()
                .w(px(300.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(status_crossfade(
                    &self.tokens,
                    "status-item",
                    self.label.clone(),
                    move |text| {
                        let w = if text.as_ref() == "UTF-8" {
                            40.0
                        } else {
                            width
                        };
                        div()
                            .w(px(w))
                            .h(px(20.0))
                            .child(text.clone())
                            .into_any_element()
                    },
                ))
                .child(
                    div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .debug_selector(|| "status-neighbor".into()),
                )
        }
    }

    #[gpui::test]
    fn status_crossfade_eases_width_and_stops_when_settled(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| StatusCrossfadeView {
            tokens: oxideterm_theme::default_tokens(),
            label: "UTF-8".into(),
            width: 40.0,
        });
        cx.simulate_resize(size(px(300.0), px(32.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(cx.debug_bounds("status-neighbor").unwrap().left(), px(40.0));
        cx.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));

        // Switch to a wider label and verify smooth intermediate width.
        view.update(cx, |view, cx| {
            view.label = "UTF-16LE BOM".into();
            view.width = 100.0;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.executor().advance_clock(Duration::from_millis(55));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let mid_left = f32::from(cx.debug_bounds("status-neighbor").unwrap().left());
        assert!(mid_left > 40.0 && mid_left < 100.0, "mid_left={mid_left}");

        // Settle and verify final width + zero pending animation frames.
        cx.executor().advance_clock(Duration::from_millis(450));
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            cx.debug_bounds("status-neighbor").unwrap().left(),
            px(100.0)
        );
        cx.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));
    }
}
