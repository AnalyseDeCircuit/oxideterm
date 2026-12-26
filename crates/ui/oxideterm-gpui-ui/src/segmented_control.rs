use std::time::Duration;

use gpui::{
    AnimationExt, AnyElement, Div, ElementId, IntoElement, Styled, div, prelude::*, px, relative,
    rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

use crate::{color_for_background, theme_card_shadow, theme_glass_card_background_alpha};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentedControlOptions {
    pub active_index: usize,
    pub previous_index: usize,
    pub item_count: usize,
    pub user_transition_active: bool,
    pub has_background_image: bool,
    pub layout: SegmentedControlLayout,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SegmentedControlLayout {
    Fill,
    Sunken,
    Compact { width: f32 },
    Underline { width: f32 },
}

impl SegmentedControlOptions {
    pub const fn new(active_index: usize, previous_index: usize, item_count: usize) -> Self {
        Self {
            active_index,
            previous_index,
            item_count,
            user_transition_active: false,
            has_background_image: false,
            layout: SegmentedControlLayout::Fill,
        }
    }

    pub const fn user_transition_active(mut self, user_transition_active: bool) -> Self {
        self.user_transition_active = user_transition_active;
        self
    }

    pub const fn has_background_image(mut self, has_background_image: bool) -> Self {
        self.has_background_image = has_background_image;
        self
    }

    pub const fn sunken(mut self) -> Self {
        self.layout = SegmentedControlLayout::Sunken;
        self
    }

    pub const fn underline(mut self, width: f32) -> Self {
        self.layout = SegmentedControlLayout::Underline { width };
        self
    }

    pub const fn compact(mut self, width: f32) -> Self {
        self.layout = SegmentedControlLayout::Compact { width };
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentedControlMotion {
    pub duration: Duration,
    pub spatial: bool,
}

/// Disabled motion returns no transition at all. Callers must not construct a
/// zero-duration GPUI animation because it still participates in scheduling.
pub fn segmented_control_motion(tokens: &ThemeTokens) -> Option<SegmentedControlMotion> {
    tokens.motion.enabled.then_some(SegmentedControlMotion {
        duration: Duration::from_millis(tokens.motion.normal_duration_ms),
        spatial: tokens.motion.spatial_enabled,
    })
}

fn should_animate_selection(
    options: SegmentedControlOptions,
    active_index: usize,
    previous_index: usize,
) -> bool {
    options.user_transition_active && previous_index != active_index
}

pub fn segmented_control(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    options: SegmentedControlOptions,
    items: Vec<AnyElement>,
) -> Div {
    let item_count = options.item_count.max(1);
    let active_index = options.active_index.min(item_count - 1);
    let previous_index = options.previous_index.min(item_count - 1);
    let item_width = 1.0 / item_count as f32;
    let active_left = active_index as f32 * item_width;
    let previous_left = previous_index as f32 * item_width;
    let animate = should_animate_selection(options, active_index, previous_index);
    let id = id.into();
    let modern = tokens.is_modern_shell();
    let sunken_pill_radius = if modern {
        tokens.radii.sm.max(7.0)
    } else {
        tokens.radii.sm
    };
    let compact_pill_radius = if modern {
        tokens.radii.md.max(10.0)
    } else {
        tokens.radii.md
    };
    let active_pill_border = if modern && !tokens.ui.is_light() {
        rgba(0xffffff22)
    } else {
        crate::surface::control_border_color(tokens)
    };
    let active_pill_shadow = if modern {
        crate::surface::modern_control_shadow(tokens)
    } else {
        theme_card_shadow(tokens)
    };
    // The outer control already supplies its inset. The moving highlight must
    // fill the option cell so its size matches the pre-animation selection.
    let indicator = div()
        .absolute()
        .top(px(0.0))
        .bottom(px(0.0))
        .w(relative(item_width))
        .rounded(px(compact_pill_radius));
    let indicator = match options.layout {
        SegmentedControlLayout::Underline { .. } => indicator
            .top(gpui::auto())
            .h(px(2.0))
            .rounded_none()
            .bg(rgb(tokens.ui.accent)),
        SegmentedControlLayout::Sunken => {
            let active_pill_bg = if tokens.ui.is_light() {
                tokens.ui.bg_card
            } else {
                tokens.ui.bg_elevated
            };
            indicator
                .rounded(px(sunken_pill_radius))
                .child(crate::surface::opaque_control_surface(
                    div()
                        .size_full()
                        .rounded(px(sunken_pill_radius))
                        .bg(rgb(active_pill_bg))
                        .border_1()
                        .border_color(active_pill_border)
                        .shadow(active_pill_shadow),
                ))
        }
        SegmentedControlLayout::Fill => indicator.bg(rgba((tokens.ui.accent << 8) | 0x26)),
        SegmentedControlLayout::Compact { .. } => {
            let active_pill_bg = if tokens.ui.is_light() {
                tokens.ui.bg_card
            } else {
                tokens.ui.bg_elevated
            };
            indicator.child(crate::surface::opaque_control_surface(
                div()
                    .size_full()
                    .rounded(px(compact_pill_radius))
                    .border_1()
                    .border_color(active_pill_border)
                    .bg(rgb(active_pill_bg))
                    .shadow(active_pill_shadow),
            ))
        }
    };
    let indicator_id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "indicator".into());
    let tablist_id = ElementId::NamedChild(std::sync::Arc::new(id), "tablist".into());
    let indicator = selection_indicator(
        tokens,
        indicator_id,
        indicator,
        previous_left,
        active_left,
        animate,
    );

    let mut inner = div()
        .id(tablist_id)
        .role(gpui::Role::TabList)
        .relative()
        .w_full()
        .flex()
        .flex_row()
        .child(indicator);
    for item in items {
        inner = inner.child(item);
    }

    match options.layout {
        SegmentedControlLayout::Sunken => sunken_segmented_track(tokens).child(inner.h_full()),
        SegmentedControlLayout::Fill => div()
            .w_full()
            .rounded(px(if modern {
                tokens.radii.lg.max(14.0)
            } else {
                tokens.radii.lg
            }))
            .border_1()
            .border_color(if modern {
                crate::surface::control_border_color(tokens)
            } else {
                rgb(tokens.ui.border)
            })
            .bg(color_for_background(
                tokens.ui.bg_card,
                options.has_background_image,
                theme_glass_card_background_alpha(tokens),
            ))
            .shadow(if modern {
                crate::surface::modern_pill_shadow(tokens)
            } else {
                theme_card_shadow(tokens)
            })
            .p(px(8.0))
            .child(inner),
        SegmentedControlLayout::Compact { width } | SegmentedControlLayout::Underline { width } => {
            div().flex_none().w(px(width)).max_w_full().child(inner)
        }
    }
}

/// A stable position track carries velocity through repeated selections. Only
/// user navigation animates; restoring a page or changing policy settles it.
pub fn selection_indicator(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    indicator: Div,
    previous_left: f32,
    active_left: f32,
    animate: bool,
) -> AnyElement {
    let id = id.into();
    let mut policy =
        crate::motion::spatial_spring(tokens, crate::motion::MotionDuration::Control, active_left);
    if !animate {
        policy = policy.playback(gpui::SpringPlayback::Completed);
    }
    let reduced = tokens.motion.enabled && !tokens.motion.spatial_enabled && animate;
    let indicator = if reduced {
        crate::motion::fade_in(
            tokens,
            (id.clone(), format!("fade-{active_left}")),
            indicator,
            crate::motion::MotionDuration::Control,
        )
    } else {
        indicator.into_any_element()
    };
    // The outer positioned element remains the same in all four profiles.
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .w_full()
        .child(indicator)
        .with_spring(
            (id, "position"),
            policy.from(previous_left).with_epsilon(0.0005),
            |element, left| element.left(relative(left)),
        )
        .into_any_element()
}

/// Computes a total width for an equal-width compact/underline segmented
/// control in `[min_total_width, max_total_width]` so the widest localized
/// segment (including optional leading icon and trailing badge) fits without
/// clipping inside its `1 / item_count` cell.
pub fn estimate_segmented_control_width<'a>(
    tokens: &ThemeTokens,
    min_total_width: f32,
    max_total_width: f32,
    has_icon: bool,
    items: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> f32 {
    let mut count = 0usize;
    let mut widest_item = 0.0_f32;
    let font_size = tokens.metrics.ui_text_sm;
    let badge_font = tokens.metrics.ui_text_xs;
    // Match segmented_control_item_content horizontal padding (px(12) * 2),
    // optional 16px icon + 8px gap, and breathing room around text.
    let icon_chrome = if has_icon { 24.0 } else { 0.0 };
    let base_chrome = 24.0 + icon_chrome + 16.0;

    for (label, badge) in items {
        count += 1;
        let label_w = crate::estimate_text_width(label, font_size);
        let badge_w = badge
            .filter(|text| !text.is_empty())
            .map(|text| 4.0 + 16.0 + crate::estimate_text_width(text, badge_font))
            .unwrap_or(0.0);
        widest_item = widest_item.max((label_w + badge_w + base_chrome).ceil());
    }

    if count == 0 {
        return min_total_width;
    }
    let total = (widest_item * count as f32).ceil();
    total.clamp(min_total_width, max_total_width.max(min_total_width))
}

pub fn sunken_segmented_track(tokens: &ThemeTokens) -> Div {
    crate::segmented_tabs(tokens)
}

pub fn sunken_segmented_item(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    // SegmentedControl paints its own sliding indicator behind items, so keep
    // each cell's fill transparent while preserving typography and focus ring.
    let theme = tokens.ui;
    let focus_ring = crate::button::tauri_focus_visible_ring(tokens);
    div()
        .flex_1()
        .h_full()
        .min_h_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .rounded(px(tokens.radii.sm))
        .px(px(tokens.metrics.ui_tabs_trigger_padding_x))
        .py_0()
        .whitespace_normal()
        .text_align(gpui::TextAlign::Center)
        .text_size(px(tokens.metrics.ui_text_sm))
        .line_height(px(tokens.metrics.ui_text_sm + 2.0))
        .font_weight(if selected {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .text_color(if selected {
            rgb(theme.text_heading)
        } else {
            rgb(theme.text_muted)
        })
        .when(!selected, |trigger| {
            trigger.hover(move |style| style.text_color(rgb(theme.text)))
        })
        .focus_visible(move |style| style.shadow(focus_ring))
        .child(label)
}

pub fn segmented_control_item(tokens: &ThemeTokens, label: String, active: bool) -> Div {
    segmented_control_item_content(
        tokens,
        active,
        div()
            .w_full()
            .min_w_0()
            .truncate()
            .text_align(gpui::TextAlign::Center)
            .child(label)
            .into_any_element(),
    )
}

pub fn segmented_control_item_content(
    tokens: &ThemeTokens,
    active: bool,
    child: AnyElement,
) -> Div {
    let theme = tokens.ui;
    div()
        .relative()
        .flex()
        .flex_1()
        .min_w(px(0.0))
        .items_center()
        .justify_center()
        .rounded(px(tokens.radii.md))
        .overflow_hidden()
        .px(px(12.0))
        .py(px(6.0))
        .whitespace_nowrap()
        .text_align(gpui::TextAlign::Center)
        .text_size(px(tokens.metrics.ui_text_sm))
        .text_color(if active {
            rgb(theme.accent)
        } else {
            rgb(theme.text_muted)
        })
        .cursor_pointer()
        .hover(move |style| {
            if active {
                style
            } else {
                style.bg(rgb(theme.bg_hover)).text_color(rgb(theme.text))
            }
        })
        .child(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_transition_suppresses_stale_previous_index_motion() {
        let settled = SegmentedControlOptions::new(3, 0, 5);
        let user_transition = settled.user_transition_active(true);

        assert!(!should_animate_selection(settled, 3, 0));
        assert!(should_animate_selection(user_transition, 3, 0));
    }
}
