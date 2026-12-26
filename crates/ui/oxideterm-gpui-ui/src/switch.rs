// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Arc;

use gpui::{
    AnimationExt, BoxShadow, CursorStyle, Div, ElementId, InteractiveElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, div, point, prelude::FluentBuilder,
    px, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

use crate::motion::{MotionDuration, lerp, spatial_spring};

const SWITCH_TRACK_WIDTH: f32 = 34.0;
const SWITCH_TRACK_HEIGHT: f32 = 20.0;
const SWITCH_THUMB_SIZE: f32 = 16.0;
const SWITCH_THUMB_INSET: f32 = 1.0;
const SWITCH_THUMB_TRAVEL: f32 =
    SWITCH_TRACK_WIDTH - 2.0 - SWITCH_THUMB_SIZE - SWITCH_THUMB_INSET * 2.0;
// Modern elongated pill-thumb switch proportions (38x20 track with 21x16 capsule thumb).
const MODERN_SWITCH_TRACK_WIDTH: f32 = 38.0;
const MODERN_SWITCH_TRACK_HEIGHT: f32 = 20.0;
const MODERN_SWITCH_THUMB_WIDTH: f32 = 21.0;
const MODERN_SWITCH_THUMB_HEIGHT: f32 = 16.0;
const MODERN_SWITCH_THUMB_INSET: f32 = 1.0;
const MODERN_SWITCH_THUMB_TRAVEL: f32 =
    MODERN_SWITCH_TRACK_WIDTH - 2.0 - MODERN_SWITCH_THUMB_WIDTH - MODERN_SWITCH_THUMB_INSET * 2.0;
const SWITCH_UNCHECKED_BG_ALPHA: u32 = 0x24;
const SWITCH_UNCHECKED_DARK_BORDER_ALPHA: u32 = 0x99;
const SWITCH_UNCHECKED_LIGHT_BORDER_ALPHA: u32 = 0x2e;
const SWITCH_THUMB_COLOR: u32 = 0xffffff;
const SWITCH_THUMB_RIM_SHADOW_ALPHA: u32 = 0x1f;
const SWITCH_THUMB_DROP_SHADOW_ALPHA: u32 = 0x33;
const SWITCH_FOCUS_RING_OFFSET: f32 = 2.0;
const SWITCH_FOCUS_RING_WIDTH: f32 = 2.0;
const SWITCH_FOCUS_RING_ALPHA: u32 = 0xb3;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SwitchOptions {
    pub focused: bool,
    pub disabled: bool,
}

impl SwitchOptions {
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

pub fn switch(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    switch_with(tokens, id, label, checked, SwitchOptions::default())
}

pub fn switch_with(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    options: SwitchOptions,
) -> Stateful<Div> {
    let label = label.into();
    let theme = tokens.ui;
    let id = id.into();
    let thumb_id = ElementId::NamedChild(Arc::new(id.clone()), "switch-thumb".into());

    let modern = tokens.is_modern_shell();
    let (track_width, track_height, thumb_width, thumb_height, thumb_inset, thumb_travel) =
        if modern {
            (
                MODERN_SWITCH_TRACK_WIDTH,
                MODERN_SWITCH_TRACK_HEIGHT,
                MODERN_SWITCH_THUMB_WIDTH,
                MODERN_SWITCH_THUMB_HEIGHT,
                MODERN_SWITCH_THUMB_INSET,
                MODERN_SWITCH_THUMB_TRAVEL,
            )
        } else {
            (
                SWITCH_TRACK_WIDTH,
                SWITCH_TRACK_HEIGHT,
                SWITCH_THUMB_SIZE,
                SWITCH_THUMB_SIZE,
                SWITCH_THUMB_INSET,
                SWITCH_THUMB_TRAVEL,
            )
        };

    let track_bg = if checked {
        rgba((theme.accent << 8) | 0xff)
    } else if modern {
        rgba((theme.text << 8) | if theme.is_light() { 0x22 } else { 0x28 })
    } else {
        rgba((theme.text << 8) | SWITCH_UNCHECKED_BG_ALPHA)
    };
    let track_border = if checked {
        rgba((theme.accent << 8) | 0xff)
    } else if modern {
        rgba((theme.text << 8) | if theme.is_light() { 0x18 } else { 0x1f })
    } else if theme.is_light() {
        // Light glass cards over bright wallpaper wash out `theme.border`; a low-alpha
        // ink hairline keeps the off-track silhouette crisp without darkening the well.
        rgba((theme.text << 8) | SWITCH_UNCHECKED_LIGHT_BORDER_ALPHA)
    } else {
        rgba((theme.border << 8) | SWITCH_UNCHECKED_DARK_BORDER_ALPHA)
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
                blur_radius: px(2.5),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: rgba(SWITCH_THUMB_RIM_SHADOW_ALPHA).into(),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(0.5),
                spread_radius: px(0.5),
                inset: false,
            },
            BoxShadow {
                color: rgba(SWITCH_THUMB_DROP_SHADOW_ALPHA).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    };

    let thumb = crate::surface::opaque_control_surface(
        div()
            .relative()
            .flex_none()
            .w(px(thumb_width))
            .h(px(thumb_height))
            .rounded_full()
            .bg(rgb(SWITCH_THUMB_COLOR))
            .when(modern, |thumb| {
                thumb.border_1().border_color(if theme.is_light() {
                    rgba(0x00000018)
                } else {
                    rgba(0xffffff28)
                })
            })
            .shadow(thumb_shadows)
            .with_spring(
                thumb_id,
                spatial_spring(
                    tokens,
                    MotionDuration::Micro,
                    if checked { 1.0 } else { 0.0 },
                ),
                move |thumb, progress| {
                    let left = lerp(
                        thumb_inset,
                        thumb_inset + thumb_travel,
                        progress.clamp(0.0, 1.0),
                    );
                    thumb.left(px(left))
                },
            ),
    );

    let mut track = div()
        .flex()
        .items_center()
        .flex_none()
        .w(px(track_width))
        .h(px(track_height))
        .rounded_full()
        .border_1()
        .border_color(track_border)
        .bg(track_bg)
        .child(thumb);

    if options.focused {
        track = track.shadow(switch_focus_ring(tokens));
    }

    let mut root = div()
        .id(id)
        .role(gpui::Role::Switch)
        .aria_toggled(if checked {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .flex()
        .items_center()
        .gap(px(8.0))
        .opacity(if options.disabled { 0.5 } else { 1.0 })
        .cursor(if options.disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .child(track);

    if !label.is_empty() {
        root = root.aria_label(label.clone()).child(
            div()
                .text_size(px(tokens.metrics.ui_text_sm))
                .text_color(rgb(theme.text))
                .child(label),
        );
    }

    root
}

fn switch_focus_ring(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    let zero = point(px(0.0), px(0.0));
    vec![
        BoxShadow {
            color: rgb(tokens.ui.bg).into(),
            offset: zero,
            blur_radius: px(0.0),
            spread_radius: px(SWITCH_FOCUS_RING_OFFSET),
            inset: false,
        },
        BoxShadow {
            color: rgba((tokens.ui.accent << 8) | SWITCH_FOCUS_RING_ALPHA).into(),
            offset: zero,
            blur_radius: px(0.0),
            spread_radius: px(SWITCH_FOCUS_RING_OFFSET + SWITCH_FOCUS_RING_WIDTH),
            inset: false,
        },
    ]
}
