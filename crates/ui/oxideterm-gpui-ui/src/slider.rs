use gpui::{
    BoxShadow, CursorStyle, Div, ElementId, InteractiveElement, ParentElement, SharedString,
    Stateful, Styled, div, point, px, relative, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

const SLIDER_TRACK_UNFILLED_ALPHA: u32 = 0x24;
const SLIDER_THUMB_COLOR: u32 = 0xffffff;
const SLIDER_THUMB_LIGHT_BORDER_ALPHA: u32 = 0x29;
const SLIDER_THUMB_DARK_BORDER_ALPHA: u32 = 0x18;
const SLIDER_THUMB_DROP_SHADOW_ALPHA: u32 = 0x33;
// Modern elongated horizontal capsule slider thumb (24x14px over a 5px track).
const MODERN_SLIDER_THUMB_EXTRA_WIDTH: f32 = 8.0;
const MODERN_SLIDER_THUMB_MIN_WIDTH: f32 = 24.0;
const MODERN_SLIDER_THUMB_MIN_HEIGHT: f32 = 14.0;

/// Horizontal thumb width for the active shell style; pointer mapping must use
/// this width so dragging aligns with the thumb center at 0% and 100%.
pub fn slider_thumb_width(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        (tokens.metrics.ui_slider_thumb_size + MODERN_SLIDER_THUMB_EXTRA_WIDTH)
            .max(MODERN_SLIDER_THUMB_MIN_WIDTH)
    } else {
        tokens.metrics.ui_slider_thumb_size
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SliderView {
    pub min: f32,
    pub max: f32,
    pub value: f32,
    pub disabled: bool,
}

impl SliderView {
    pub fn percent(self) -> f32 {
        if (self.max - self.min).abs() <= f32::EPSILON {
            0.0
        } else {
            ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        }
    }
}

pub fn slider_pointer_percent(position: f32, width: f32, thumb_size: f32) -> f32 {
    // The thumb center travels between the two ends of the inset track.
    // Matching pointer math to that travel range keeps dragging under the thumb.
    let bounded_width = width.max(1.0);
    let bounded_thumb = thumb_size.clamp(0.0, bounded_width);
    let travel_width = (bounded_width - bounded_thumb).max(1.0);
    ((position - bounded_thumb / 2.0) / travel_width).clamp(0.0, 1.0)
}

pub fn slider(tokens: &ThemeTokens, view: SliderView) -> Div {
    let pct = view.percent();
    let modern = tokens.is_modern_shell();
    let thumb_width = slider_thumb_width(tokens);
    let thumb_height = if modern {
        (tokens.metrics.ui_slider_thumb_size - 2.0).max(MODERN_SLIDER_THUMB_MIN_HEIGHT)
    } else {
        tokens.metrics.ui_slider_thumb_size
    };
    let track_height = if modern {
        (tokens.metrics.ui_slider_track_height - 1.0).max(4.0)
    } else {
        tokens.metrics.ui_slider_track_height
    };
    let track_bg = if modern {
        rgba((tokens.ui.text << 8) | if tokens.ui.is_light() { 0x1f } else { 0x26 })
    } else {
        rgba((tokens.ui.text << 8) | SLIDER_TRACK_UNFILLED_ALPHA)
    };
    let thumb_border = if modern {
        if tokens.ui.is_light() {
            rgba((tokens.ui.text << 8) | 0x24)
        } else {
            rgba(0xffffff22)
        }
    } else {
        rgba(
            (tokens.ui.text << 8)
                | if tokens.ui.is_light() {
                    SLIDER_THUMB_LIGHT_BORDER_ALPHA
                } else {
                    SLIDER_THUMB_DARK_BORDER_ALPHA
                },
        )
    };
    let thumb_shadows = if modern {
        vec![
            BoxShadow {
                color: rgba(0x0000001a).into(),
                offset: point(px(0.0), px(0.5)),
                blur_radius: px(1.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: rgba(0x0000002e).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    } else {
        vec![BoxShadow {
            color: rgba(SLIDER_THUMB_DROP_SHADOW_ALPHA).into(),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(2.0),
            spread_radius: px(0.0),
            inset: false,
        }]
    };
    let focus_ring = crate::button::tauri_focus_visible_ring(tokens);
    div()
        .relative()
        .w_full()
        .h(px(tokens.metrics.ui_slider_thumb_size))
        .flex()
        .items_center()
        .px(px(thumb_width / 2.0))
        .rounded_full()
        .cursor(if view.disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .opacity(if view.disabled { 0.5 } else { 1.0 })
        .focus_visible(move |style| style.shadow(focus_ring))
        .child(
            div()
                .relative()
                .h(px(track_height))
                .w_full()
                .rounded_full()
                .bg(track_bg)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .rounded_full()
                        .bg(rgb(tokens.ui.accent))
                        .w(relative(pct)),
                )
                .child(crate::surface::opaque_control_surface(
                    div()
                        .absolute()
                        .w(px(thumb_width))
                        .h(px(thumb_height))
                        .rounded_full()
                        .border_1()
                        .border_color(thumb_border)
                        .bg(rgb(SLIDER_THUMB_COLOR))
                        .shadow(thumb_shadows)
                        .left(relative(pct))
                        .top(relative(0.5))
                        .ml(px(-thumb_width / 2.0))
                        .mt(px(-thumb_height / 2.0)),
                )),
        )
}

/// Renders a stateful slider with `Role::Slider` and numeric accessibility metadata.
pub fn slider_with_a11y(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    view: SliderView,
    step: f64,
) -> Stateful<Div> {
    crate::a11y::slider_a11y(slider(tokens, view).id(id), label, view, step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_percent_tracks_thumb_centers_and_clamps_boundaries() {
        let width = 128.0;
        let thumb = 16.0;

        assert_eq!(slider_pointer_percent(8.0, width, thumb), 0.0);
        assert_eq!(slider_pointer_percent(64.0, width, thumb), 0.5);
        assert_eq!(slider_pointer_percent(120.0, width, thumb), 1.0);
        assert_eq!(slider_pointer_percent(-20.0, width, thumb), 0.0);
        assert_eq!(slider_pointer_percent(200.0, width, thumb), 1.0);
    }
}
