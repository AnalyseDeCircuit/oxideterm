// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::time::Instant;

use oxideterm_gpui_terminal_view::TerminalCursorTrail;
use oxideterm_settings::{
    CursorTrailSettings, MAX_CURSOR_TRAIL_DECAY_MS, MAX_CURSOR_TRAIL_OPACITY,
    MAX_CURSOR_TRAIL_START_THRESHOLD, MIN_CURSOR_TRAIL_DECAY_MS, MIN_CURSOR_TRAIL_OPACITY,
    parse_cursor_trail_color,
};
use oxideterm_terminal::TerminalCursorShape;

/// `ln(100) ≈ 4.605`: reaches ~99% of target displacement at `t = decay_ms`.
const DECAY_LN_99: f32 = 4.605_17;
/// Clamp frame delta so tab suspension or system stalls never cause a wild step.
const MAX_FRAME_DT_MS: f32 = 64.0;
/// Stop requesting animation frames once every corner is within half a logical pixel.
const CONVERGENCE_EPSILON_PX: f32 = 0.5;
/// Bar/underline cursor thickness in logical pixels, matching `paint_cursor`.
const THIN_CURSOR_STROKE_PX: f32 = 2.0;

const CORNER_OFFSETS: [(f32, f32); 4] = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CursorTrailViewportKey {
    pub cols: usize,
    pub rows: usize,
    pub cell_width_bits: u32,
    pub line_height_bits: u32,
    pub alt_screen: bool,
    pub scale_factor_bits: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CursorTrailFrameInput {
    pub viewport: CursorTrailViewportKey,
    pub visual_col: usize,
    pub row: usize,
    pub cell_span: usize,
    pub shape: TerminalCursorShape,
    pub cell_width: f32,
    pub line_height: f32,
}

#[derive(Clone, Copy, Debug)]
struct CursorTrailAnchor {
    col: usize,
    row: usize,
    cell_span: usize,
    shape: TerminalCursorShape,
    corners: [(f32, f32); 4],
}

#[derive(Clone, Copy, Debug)]
struct CursorTrailAnimation {
    vertices: [(f32, f32); 4],
    decay_ms: [f32; 4],
    last_frame: Instant,
    last_move: Instant,
}

/// Per-pane cursor trail state. Constant-size (`Copy`-backed), allocation-free,
/// and strictly event-driven: only returns `Some` while vertices are converging.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CursorTrailState {
    viewport: Option<CursorTrailViewportKey>,
    anchor: Option<CursorTrailAnchor>,
    animation: Option<CursorTrailAnimation>,
}

impl CursorTrailState {
    pub(crate) fn reset(&mut self) {
        self.viewport = None;
        self.anchor = None;
        self.animation = None;
    }

    pub(crate) fn advance(
        &mut self,
        input: Option<CursorTrailFrameInput>,
        settings: &CursorTrailSettings,
        default_color: u32,
        now: Instant,
    ) -> Option<TerminalCursorTrail> {
        let Some(input) = input else {
            self.reset();
            return None;
        };
        if input.shape == TerminalCursorShape::Hidden
            || input.cell_width <= 0.0
            || input.line_height <= 0.0
        {
            self.reset();
            return None;
        }

        let target_corners = cursor_rect_corners(
            input.visual_col,
            input.row,
            input.cell_span.max(1),
            input.shape,
            input.cell_width,
            input.line_height,
        );

        let same_viewport = self.viewport == Some(input.viewport);
        let Some(previous) = self
            .anchor
            .filter(|anchor| same_viewport && anchor.shape == input.shape)
        else {
            self.viewport = Some(input.viewport);
            self.anchor = Some(CursorTrailAnchor {
                col: input.visual_col,
                row: input.row,
                cell_span: input.cell_span.max(1),
                shape: input.shape,
                corners: target_corners,
            });
            self.animation = None;
            return None;
        };

        let moved = previous.col != input.visual_col
            || previous.row != input.row
            || previous.cell_span != input.cell_span.max(1);

        if moved {
            let dx_cells = input.visual_col as f32 - previous.col as f32;
            let dy_cells = input.row as f32 - previous.row as f32;
            let jump_cells = dx_cells.abs().max(dy_cells.abs());
            let threshold = settings
                .start_threshold
                .clamp(0, MAX_CURSOR_TRAIL_START_THRESHOLD) as f32;
            let meets_threshold = if threshold <= 0.0 {
                dx_cells != 0.0 || dy_cells != 0.0
            } else {
                jump_cells >= threshold
            };

            if self.animation.is_some() || meets_threshold {
                let start_vertices = self
                    .animation
                    .map_or(previous.corners, |animation| animation.vertices);
                let (from_cx, from_cy) = quad_center(start_vertices);
                let (to_cx, to_cy) = quad_center(target_corners);
                let decay_ms = corner_decays(
                    to_cx - from_cx,
                    to_cy - from_cy,
                    settings.fast_decay_ms,
                    settings.slow_decay_ms,
                );
                if let Some(animation) = self.animation.as_mut() {
                    animation.decay_ms = decay_ms;
                    animation.last_move = now;
                } else {
                    self.animation = Some(CursorTrailAnimation {
                        vertices: start_vertices,
                        decay_ms,
                        last_frame: now,
                        last_move: now,
                    });
                }
            }

            self.anchor = Some(CursorTrailAnchor {
                col: input.visual_col,
                row: input.row,
                cell_span: input.cell_span.max(1),
                shape: input.shape,
                corners: target_corners,
            });
        }

        let animation = self.animation.as_mut()?;
        let dt_ms = (now
            .saturating_duration_since(animation.last_frame)
            .as_secs_f32()
            * 1000.0)
            .clamp(0.0, MAX_FRAME_DT_MS);
        animation.last_frame = now;

        let mut max_error = 0.0_f32;
        for i in 0..4 {
            if dt_ms > 0.0 {
                let alpha =
                    (-(-DECAY_LN_99 * dt_ms / animation.decay_ms[i]).exp_m1()).clamp(0.0, 1.0);
                animation.vertices[i].0 += (target_corners[i].0 - animation.vertices[i].0) * alpha;
                animation.vertices[i].1 += (target_corners[i].1 - animation.vertices[i].1) * alpha;
            }
            let err_x = target_corners[i].0 - animation.vertices[i].0;
            let err_y = target_corners[i].1 - animation.vertices[i].1;
            max_error = max_error.max(err_x.hypot(err_y));
        }

        let max_decay_ms = animation.decay_ms.iter().copied().fold(0.0_f32, f32::max);
        let elapsed_since_move_ms = now
            .saturating_duration_since(animation.last_move)
            .as_secs_f32()
            * 1000.0;
        // Hard lifetime cap guarantees convergence even under irregular frame pacing.
        if max_error < CONVERGENCE_EPSILON_PX || elapsed_since_move_ms >= max_decay_ms * 1.5 + 50.0
        {
            self.animation = None;
            return None;
        }

        let color = parse_cursor_trail_color(&settings.color).unwrap_or(default_color);
        let opacity = (settings.opacity as f32).clamp(
            MIN_CURSOR_TRAIL_OPACITY as f32,
            MAX_CURSOR_TRAIL_OPACITY as f32,
        );
        Some(TerminalCursorTrail {
            vertices: animation.vertices,
            color,
            opacity,
        })
    }
}

fn cursor_rect_corners(
    visual_col: usize,
    row: usize,
    cell_span: usize,
    shape: TerminalCursorShape,
    cell_width: f32,
    line_height: f32,
) -> [(f32, f32); 4] {
    let left = visual_col as f32 * cell_width;
    let top = row as f32 * line_height;
    let span_width = cell_span as f32 * cell_width;
    let (x, y, width, height) = match shape {
        TerminalCursorShape::Block | TerminalCursorShape::Hollow | TerminalCursorShape::Hidden => {
            (left, top, span_width, line_height)
        }
        TerminalCursorShape::Bar => (
            left,
            top,
            THIN_CURSOR_STROKE_PX.min(cell_width),
            line_height,
        ),
        TerminalCursorShape::Underline => {
            let stroke = THIN_CURSOR_STROKE_PX.min(line_height);
            (left, top + line_height - stroke, span_width, stroke)
        }
    };
    [
        (x, y),
        (x + width, y),
        (x + width, y + height),
        (x, y + height),
    ]
}

fn quad_center(vertices: [(f32, f32); 4]) -> (f32, f32) {
    let sum_x = vertices[0].0 + vertices[1].0 + vertices[2].0 + vertices[3].0;
    let sum_y = vertices[0].1 + vertices[1].1 + vertices[2].1 + vertices[3].1;
    (sum_x * 0.25, sum_y * 0.25)
}

fn corner_decays(dx: f32, dy: f32, fast_decay_ms: i64, slow_decay_ms: i64) -> [f32; 4] {
    let fast = fast_decay_ms.clamp(MIN_CURSOR_TRAIL_DECAY_MS, MAX_CURSOR_TRAIL_DECAY_MS) as f32;
    let slow = (slow_decay_ms.clamp(MIN_CURSOR_TRAIL_DECAY_MS, MAX_CURSOR_TRAIL_DECAY_MS) as f32)
        .max(fast);
    let mid = 0.5 * (fast + slow);
    let mut decays = [slow; 4];
    for (i, (cx, cy)) in CORNER_OFFSETS.iter().enumerate() {
        let dot = cx * dx + cy * dy;
        decays[i] = if dot > 1e-3 {
            fast
        } else if dot < -1e-3 {
            slow
        } else {
            mid
        };
    }
    decays
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn viewport(cols: usize, rows: usize, alt_screen: bool) -> CursorTrailViewportKey {
        CursorTrailViewportKey {
            cols,
            rows,
            cell_width_bits: 10.0_f32.to_bits(),
            line_height_bits: 20.0_f32.to_bits(),
            alt_screen,
            scale_factor_bits: 2.0_f32.to_bits(),
        }
    }

    fn frame_input(
        viewport: CursorTrailViewportKey,
        visual_col: usize,
        row: usize,
    ) -> CursorTrailFrameInput {
        CursorTrailFrameInput {
            viewport,
            visual_col,
            row,
            cell_span: 1,
            shape: TerminalCursorShape::Block,
            cell_width: 10.0,
            line_height: 20.0,
        }
    }

    #[test]
    fn cursor_trail_respects_threshold_stretches_leading_edges_and_converges() {
        let mut state = CursorTrailState::default();
        let settings = CursorTrailSettings {
            enabled: true,
            start_threshold: 2,
            fast_decay_ms: 80,
            slow_decay_ms: 320,
            ..CursorTrailSettings::default()
        };
        let vp = viewport(80, 24, false);
        let t0 = Instant::now();

        // Initial placement establishes anchor without animating.
        assert!(
            state
                .advance(Some(frame_input(vp, 0, 0)), &settings, 0xffffff, t0)
                .is_none()
        );

        // Ordinary 1-cell typing stays below start_threshold=2 and emits no trail.
        assert!(
            state
                .advance(
                    Some(frame_input(vp, 1, 0)),
                    &settings,
                    0xffffff,
                    t0 + Duration::from_millis(16),
                )
                .is_none()
        );

        // Jumping 10 cells to the right starts a trail.
        let t_jump = t0 + Duration::from_millis(32);
        let first = state
            .advance(Some(frame_input(vp, 11, 0)), &settings, 0xabcdef, t_jump)
            .expect("jump above threshold starts animation");
        assert_eq!(first.color, 0xabcdef);
        assert!((first.opacity - 0.6).abs() < 0.01);

        // After 32ms, right (leading) corners must be ahead of left (trailing) corners.
        let mid = state
            .advance(
                Some(frame_input(vp, 11, 0)),
                &settings,
                0xabcdef,
                t_jump + Duration::from_millis(32),
            )
            .expect("trail stays active mid-flight");
        let leading_progress = mid.vertices[1].0 - 20.0; // TR started at x=20, targets x=120
        let trailing_progress = mid.vertices[0].0 - 10.0; // TL started at x=10, targets x=110
        assert!(
            leading_progress > trailing_progress,
            "leading edge ({leading_progress}) should advance faster than trailing edge ({trailing_progress})"
        );

        // Stepping frames until well past slow_decay_ms terminates cleanly with None.
        let mut t = t_jump + Duration::from_millis(32);
        let mut active = true;
        for _ in 0..30 {
            t += Duration::from_millis(32);
            if state
                .advance(Some(frame_input(vp, 11, 0)), &settings, 0xabcdef, t)
                .is_none()
            {
                active = false;
                break;
            }
        }
        assert!(!active, "trail must converge and stop requesting frames");
    }

    #[test]
    fn cursor_trail_resets_on_viewport_change_alt_screen_or_disabled() {
        let mut state = CursorTrailState::default();
        let settings = CursorTrailSettings {
            enabled: true,
            color: "#38bdf8".to_string(),
            opacity: 0.75,
            ..CursorTrailSettings::default()
        };
        let vp = viewport(80, 24, false);
        let t0 = Instant::now();

        state.advance(Some(frame_input(vp, 0, 0)), &settings, 0xffffff, t0);
        let trail = state
            .advance(
                Some(frame_input(vp, 20, 4)),
                &settings,
                0xffffff,
                t0 + Duration::from_millis(16),
            )
            .expect("jump activates trail");
        assert_eq!(trail.color, 0x38bdf8);
        assert!((trail.opacity - 0.75).abs() < 0.01);

        // Entering alt screen clears any active trail without ghosting.
        let alt_vp = viewport(80, 24, true);
        assert!(
            state
                .advance(
                    Some(frame_input(alt_vp, 0, 0)),
                    &settings,
                    0xffffff,
                    t0 + Duration::from_millis(32),
                )
                .is_none()
        );

        // Passing None (hidden cursor / scrollback / reduce motion) clears state completely.
        state.advance(
            Some(frame_input(alt_vp, 15, 2)),
            &settings,
            0xffffff,
            t0 + Duration::from_millis(48),
        );
        assert!(
            state
                .advance(None, &settings, 0xffffff, t0 + Duration::from_millis(64))
                .is_none()
        );
    }
}
