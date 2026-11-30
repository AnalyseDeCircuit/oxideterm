use std::time::Instant;

use gpui::{Pixels, SpringState, px};
use oxideterm_gpui_ui::motion::{MotionDuration, MotionPhase, phase_spring_config};
use oxideterm_theme::ThemeTokens;

use crate::terminal_ui::*;

#[derive(Clone, Copy, Debug, Default)]
struct ScrollbarChannel {
    value: f32,
    velocity: f32,
    target: f32,
    updated_at: Option<Instant>,
}

impl ScrollbarChannel {
    fn sample(
        &mut self,
        target: f32,
        tokens: &ThemeTokens,
        tier: MotionDuration,
        now: Instant,
        animated: bool,
    ) -> (f32, bool) {
        if !animated {
            self.value = target;
            self.velocity = 0.0;
            self.target = target;
            self.updated_at = None;
            return (target, false);
        }
        let phase = if target >= self.value {
            MotionPhase::Enter
        } else {
            MotionPhase::Exit
        };
        let config = phase_spring_config(tokens, tier, phase);
        if let Some(previous) = self.updated_at {
            let dt = now
                .saturating_duration_since(previous)
                .as_secs_f32()
                .min(0.05);
            let next = config.step(
                SpringState {
                    position: self.value,
                    velocity: self.velocity,
                },
                target,
                dt,
            );
            self.value = next.position.clamp(0.0, 1.0);
            self.velocity = next.velocity;
        }
        if (self.target - target).abs() > f32::EPSILON {
            self.target = target;
            self.updated_at = Some(now);
        }
        let running = !config.is_settled(
            SpringState {
                position: self.value,
                velocity: self.velocity,
            },
            target,
            0.005,
        );
        if running {
            self.updated_at = Some(now);
        } else {
            self.value = target;
            self.velocity = 0.0;
            self.updated_at = None;
        }
        (self.value, running)
    }
}

/// Coordinates continuous fade and hover-emphasis springs for a terminal pane's
/// transient scrollbar overlay without altering visibility state contracts.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ScrollbarMotionState {
    visibility: ScrollbarChannel,
    emphasis: ScrollbarChannel,
}

impl ScrollbarMotionState {
    pub(super) fn advance(
        &mut self,
        visible: bool,
        active: bool,
        tokens: &ThemeTokens,
        now: Instant,
        animated: bool,
    ) -> (f32, f32, bool) {
        let visibility_tier = if visible {
            MotionDuration::Micro
        } else {
            MotionDuration::Control
        };
        let (opacity, opacity_running) = self.visibility.sample(
            if visible { 1.0 } else { 0.0 },
            tokens,
            visibility_tier,
            now,
            animated,
        );
        let (emphasis, emphasis_running) = self.emphasis.sample(
            if active { 1.0 } else { 0.0 },
            tokens,
            MotionDuration::Micro,
            now,
            animated,
        );
        (opacity, emphasis, opacity_running || emphasis_running)
    }
}

#[cfg(test)]
mod tests {
    use super::ScrollbarMotionState;
    use std::time::{Duration, Instant};

    #[test]
    fn scrollbar_motion_transitions_visibility_and_emphasis_smoothly() {
        let tokens = oxideterm_theme::default_tokens();
        let mut motion = ScrollbarMotionState::default();
        let t0 = Instant::now();

        let (opacity0, emphasis0, running0) = motion.advance(true, false, &tokens, t0, true);
        assert_eq!(opacity0, 0.0);
        assert_eq!(emphasis0, 0.0);
        assert!(running0);

        let t_mid = t0 + Duration::from_millis(32);
        let (opacity_mid, _, running_mid) = motion.advance(true, true, &tokens, t_mid, true);
        assert!(opacity_mid > 0.0 && opacity_mid < 1.0);
        assert!(running_mid);

        let t_hover = t_mid + Duration::from_millis(32);
        let (_, emphasis_mid, _) = motion.advance(true, true, &tokens, t_hover, true);
        assert!(emphasis_mid > 0.0 && emphasis_mid < 1.0);

        // Disabled motion snaps immediately to endpoints without requesting extra frames.
        let (snapped_opacity, snapped_emphasis, snapped_running) =
            motion.advance(false, false, &tokens, t_hover, false);
        assert_eq!(snapped_opacity, 0.0);
        assert_eq!(snapped_emphasis, 0.0);
        assert!(!snapped_running);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ScrollbarDrag {
    pub(super) thumb_offset_y: Pixels,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HorizontalScrollbarDrag {
    pub(super) thumb_offset_x: Pixels,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ScrollbarGeometry {
    pub(super) x: Pixels,
    pub(super) y: Pixels,
    pub(super) top: Pixels,
    pub(super) height: Pixels,
    pub(super) track_height: Pixels,
}

impl ScrollbarGeometry {
    pub(super) fn contains_thumb(&self, position: gpui::Point<Pixels>) -> bool {
        // Only the thumb overlays input; the rest of this strip is terminal content.
        position.x >= self.x - px(SCROLLBAR_HIT_WIDTH - SCROLLBAR_WIDTH)
            && position.x <= self.x + px(SCROLLBAR_WIDTH)
            && position.y >= self.y + self.top
            && position.y <= self.y + self.top + self.height
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HorizontalScrollbarGeometry {
    pub(super) x: Pixels,
    pub(super) y: Pixels,
    pub(super) left: Pixels,
    pub(super) width: Pixels,
    pub(super) track_width: Pixels,
    pub(super) max_scroll: Pixels,
}

impl HorizontalScrollbarGeometry {
    pub(super) fn contains_thumb(&self, position: gpui::Point<Pixels>) -> bool {
        position.x >= self.x + self.left
            && position.x <= self.x + self.left + self.width
            && position.y >= self.y
            && position.y <= self.y + px(SCROLLBAR_WIDTH)
    }

    pub(super) fn contains_track(&self, position: gpui::Point<Pixels>) -> bool {
        position.x >= self.x
            && position.x <= self.x + self.track_width
            && position.y >= self.y - px(SCROLLBAR_GAP)
            && position.y <= self.y + px(SCROLLBAR_WIDTH) + px(SCROLLBAR_GAP)
    }
}
