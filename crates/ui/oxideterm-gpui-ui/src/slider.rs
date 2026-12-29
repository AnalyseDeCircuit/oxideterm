use gpui::{
    BoxShadow, CursorStyle, Div, ElementId, InteractiveElement, ParentElement, SharedString,
    Stateful, Styled, div, point, prelude::FluentBuilder, px, relative, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

const SLIDER_TRACK_UNFILLED_ALPHA: u32 = 0x24;
const SLIDER_THUMB_COLOR: u32 = 0xffffff;
const SLIDER_THUMB_LIGHT_BORDER_ALPHA: u32 = 0x29;
const SLIDER_THUMB_DARK_BORDER_ALPHA: u32 = 0x18;
const SLIDER_THUMB_DROP_SHADOW_ALPHA: u32 = 0x33;
// Modern elongated horizontal capsule slider thumb (24x16px over a 4px track).
// Keeping the thumb width divisible by 8 ensures thumb_width / 2 stays an exact
// integer at 100%/125%/150%/175%/200% Windows DPI scales without 1px edge drift.
const MODERN_SLIDER_THUMB_EXTRA_WIDTH: f32 = 8.0;
const MODERN_SLIDER_THUMB_MIN_WIDTH: f32 = 24.0;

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
    let thumb_height = tokens.metrics.ui_slider_thumb_size;
    let track_height = if modern {
        (tokens.metrics.ui_slider_track_height - 2.0).max(4.0)
    } else {
        tokens.metrics.ui_slider_track_height
    };
    // Symmetric vertical padding on the track layer guarantees equal device-pixel
    // insets above and below the track relative to the full-height thumb at every DPI.
    let track_inset_y = ((thumb_height - track_height) / 2.0).max(0.0);
    let track_bg = if modern {
        rgba((tokens.ui.text << 8) | if tokens.ui.is_light() { 0x1f } else { 0x26 })
    } else {
        rgba((tokens.ui.text << 8) | SLIDER_TRACK_UNFILLED_ALPHA)
    };
    let classic_thumb_border = rgba(
        (tokens.ui.text << 8)
            | if tokens.ui.is_light() {
                SLIDER_THUMB_LIGHT_BORDER_ALPHA
            } else {
                SLIDER_THUMB_DARK_BORDER_ALPHA
            },
    );
    let thumb_shadows = if modern {
        vec![
            BoxShadow {
                color: rgba(0x0000001c).into(),
                offset: point(px(0.0), px(0.5)),
                blur_radius: px(1.2),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: rgba(0x00000026).into(),
                offset: point(px(0.0), px(1.5)),
                blur_radius: px(4.0),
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
    let thumb = crate::surface::opaque_control_surface(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(thumb_width))
            .rounded_full()
            .when(!modern, |thumb| {
                thumb.border_1().border_color(classic_thumb_border)
            })
            .bg(rgb(SLIDER_THUMB_COLOR))
            .shadow(thumb_shadows)
            .when(pct <= 0.0, |thumb| thumb.left_0())
            .when(pct >= 1.0, |thumb| thumb.right_0())
            .when(pct > 0.0 && pct < 1.0, |thumb| {
                thumb.left(relative(pct)).ml(px(-thumb_width / 2.0))
            }),
    );
    let thumb_layer = if pct > 0.0 && pct < 1.0 {
        div()
            .absolute()
            .inset_0()
            .px(px(thumb_width / 2.0))
            .child(div().relative().size_full().child(thumb))
    } else {
        div().absolute().inset_0().child(thumb)
    };
    // Keep the track and thumb inside a fixed-height core so callers that expand
    // the returned outer Div's `.h(...)` for a taller pointer hitbox never stretch
    // the track thickness or thumb height.
    let core = div()
        .relative()
        .w_full()
        .h(px(thumb_height))
        .rounded_full()
        .child(
            div()
                .absolute()
                .inset_0()
                .px(px(thumb_width / 2.0))
                .py(px(track_inset_y))
                .child(
                    div()
                        .relative()
                        .size_full()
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
                        ),
                ),
        )
        .child(thumb_layer);
    div()
        .relative()
        .w_full()
        .h(px(thumb_height))
        .flex()
        .items_center()
        .rounded_full()
        .cursor(if view.disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .opacity(if view.disabled { 0.5 } else { 1.0 })
        .focus_visible(move |style| style.shadow(focus_ring))
        .child(core)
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
