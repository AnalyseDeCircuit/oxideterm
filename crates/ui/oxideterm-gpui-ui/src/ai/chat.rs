use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, Div, ElementId, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Path, PathBuilder, Pixels, Point, Rgba, Stateful,
    StatefulInteractiveElement, Styled, canvas, div, point, prelude::*, px, rgb, rgba,
    transparent_black,
};
use oxideterm_theme::ThemeTokens;

use crate::button::tauri_focus_visible_ring;

use super::tokens::*;

pub fn ai_sidebar_shell(tokens: &ThemeTokens, width: f32, content: impl IntoElement) -> Div {
    div()
        .relative()
        .w(px(width))
        .h_full()
        .flex()
        .flex_col()
        .bg(rgb(tokens.ui.bg))
        .border_l_1()
        .border_color(bg_alpha(tokens, tokens.ui.border, AI_PANEL_BORDER_ALPHA))
        .child(content)
}

pub fn ai_sidebar_header(
    tokens: &ThemeTokens,
    title: impl Into<String>,
    icon: impl IntoElement,
    action: impl IntoElement,
) -> Div {
    div()
        .h(px(AI_SIDEBAR_HEADER_HEIGHT))
        .flex()
        .items_center()
        .justify_between()
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.two))
        .border_b_1()
        .border_color(if tokens.is_modern_shell() {
            crate::surface::hairline_divider_color(tokens, false)
        } else {
            bg_alpha(tokens, tokens.ui.border, AI_HEADER_BORDER_ALPHA)
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens.spacing.two))
                .child(icon)
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(tokens.ui.text))
                        .child(title.into()),
                ),
        )
        .child(action)
}

pub fn ai_chat_panel(tokens: &ThemeTokens) -> Div {
    // Tauri's root is `h-full flex flex-col bg-theme-bg relative`.
    // GPUI does not inherit the same flex min-size defaults, so make the native
    // panel an explicit full-width clipping flex root.
    div()
        .w_full()
        .min_w_0()
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(rgb(tokens.ui.bg))
        .text_color(rgb(tokens.ui.text))
}

pub fn ai_chat_scroll_area(tokens: &ThemeTokens, id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.two))
}

pub fn ai_header_action_button(tokens: &ThemeTokens, icon: impl IntoElement) -> Div {
    div()
        .size(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(tokens.radii.md))
        .text_color(rgb(tokens.ui.text_muted))
        .cursor_pointer()
        .hover(|style| style.bg(bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA)))
        .child(icon)
}

pub fn ai_context_chip(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    tone: AiTone,
    selected: bool,
    icon: impl IntoElement,
) -> Div {
    let border = if selected {
        tone_border(tokens, tone, AI_CHIP_BORDER_ALPHA)
    } else {
        bg_alpha(tokens, tokens.ui.border, AI_HEADER_BORDER_ALPHA)
    };
    let bg = if selected {
        tone_bg(tokens, tone, AI_CHIP_BG_ALPHA)
    } else {
        rgba(0x00000000)
    };
    let text = if selected {
        rgb(tone_color(tokens, tone))
    } else {
        rgb(tokens.ui.text_muted)
    };

    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(tokens.spacing.one))
        .px(px(tokens.spacing.two))
        .py(px(tokens.spacing.one / 2.0))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::BOLD)
        .text_color(text)
        .child(icon)
        .child(label.into())
}

pub fn ai_chat_input_root(tokens: &ThemeTokens) -> Div {
    ai_chat_input_root_with_background(tokens, rgb(tokens.ui.bg))
}

pub fn ai_chat_input_root_with_background(tokens: &ThemeTokens, background: Rgba) -> Div {
    // The sidebar caller resolves image-background transparency while previews
    // and standalone consumers keep the default opaque chat surface.
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .overflow_hidden()
        .bg(background)
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.two + tokens.spacing.one / 2.0))
}

pub fn ai_chat_input_chips(tokens: &ThemeTokens) -> Div {
    div()
        .mb(px(tokens.spacing.two))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiComposerActivity {
    Idle,
    Streaming,
    AwaitingInput,
}

pub fn ai_chat_input_frame(tokens: &ThemeTokens, focused: bool) -> Div {
    ai_chat_input_frame_inner(tokens, focused, false)
}

pub fn ai_chat_input_frame_inner(tokens: &ThemeTokens, focused: bool, has_rim: bool) -> Div {
    let modern = tokens.is_modern_shell();
    let theme = tokens.ui;
    let radius = if modern {
        tokens.radii.modern_menu()
    } else {
        tokens.radii.lg
    };
    let fill = if modern {
        if theme.is_light() {
            rgb(theme.bg_card)
        } else {
            rgb(theme.bg_elevated)
        }
    } else {
        crate::surface::control_field_fill_color(tokens)
    };
    let idle_border = if modern {
        crate::surface::modern_popover_border_color(tokens)
    } else {
        crate::surface::control_border_color(tokens)
    };
    // The frame owns the only input surface; editor and footer remain transparent.
    // Use `modern_menu()` in Modern so nested send/stop capsules stay concentric.
    // Keep the 1px border footprint when the streaming rim overlay is active so
    // composer height never shifts between idle and streaming states.
    div()
        .relative()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .rounded(px(radius))
        .border_1()
        .border_color(if has_rim {
            transparent_black()
        } else if focused {
            rgb(theme.accent).into()
        } else {
            idle_border.into()
        })
        .when(modern, |frame| {
            frame.shadow(crate::surface::modern_pill_shadow(tokens))
        })
        .bg(fill)
}

/// Builds a hollow closed rounded-rectangle stroke inset by half the stroke
/// width so the rim sits cleanly inside `bounds` without painting the interior.
fn ai_composer_rim_path(
    bounds: Bounds<Pixels>,
    outer_radius: f32,
    stroke_width: f32,
) -> Option<Path> {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let inset = stroke_width * 0.5;
    let rect_w = width - stroke_width;
    let rect_h = height - stroke_width;
    if rect_w <= 0.0 || rect_h <= 0.0 {
        return None;
    }

    let left = f32::from(bounds.origin.x) + inset;
    let top = f32::from(bounds.origin.y) + inset;
    let right = left + rect_w;
    let bottom = top + rect_h;
    let radius = (outer_radius - inset).clamp(0.0, (rect_w * 0.5).min(rect_h * 0.5));

    let mut builder = PathBuilder::stroke(px(stroke_width));
    if radius <= 0.01 {
        builder.move_to(point(px(left), px(top)));
        builder.line_to(point(px(right), px(top)));
        builder.line_to(point(px(right), px(bottom)));
        builder.line_to(point(px(left), px(bottom)));
        builder.close();
        return builder.build().ok();
    }

    let radii = point(px(radius), px(radius));
    builder.move_to(point(px(left + radius), px(top)));
    if right - radius > left + radius + 0.01 {
        builder.line_to(point(px(right - radius), px(top)));
    }
    builder.arc_to(
        radii,
        px(0.0),
        false,
        true,
        point(px(right), px(top + radius)),
    );
    if bottom - radius > top + radius + 0.01 {
        builder.line_to(point(px(right), px(bottom - radius)));
    }
    builder.arc_to(
        radii,
        px(0.0),
        false,
        true,
        point(px(right - radius), px(bottom)),
    );
    if right - radius > left + radius + 0.01 {
        builder.line_to(point(px(left + radius), px(bottom)));
    }
    builder.arc_to(
        radii,
        px(0.0),
        false,
        true,
        point(px(left), px(bottom - radius)),
    );
    if bottom - radius > top + radius + 0.01 {
        builder.line_to(point(px(left), px(top + radius)));
    }
    builder.arc_to(
        radii,
        px(0.0),
        false,
        true,
        point(px(left + radius), px(top)),
    );
    builder.close();
    builder.build().ok()
}

/// Evaluates a point at arc-length distance `s` (clockwise from top-left tangent)
/// along a rounded rectangle inset inside `bounds`, guaranteeing constant linear
/// speed around both long horizontal edges and short vertical edges.
fn rounded_rect_point_at(
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    radius: f32,
    perimeter: f32,
    distance: f32,
) -> Point<Pixels> {
    let mut s = distance.rem_euclid(perimeter);
    let top_len = (right - left - 2.0 * radius).max(0.0);
    let side_len = (bottom - top - 2.0 * radius).max(0.0);
    let arc_len = std::f32::consts::FRAC_PI_2 * radius;

    // Top edge: left -> right
    if s <= top_len {
        return point(px(left + radius + s), px(top));
    }
    s -= top_len;

    // Top-right corner arc: -PI/2 -> 0
    if s <= arc_len && radius > 0.01 {
        let angle = -std::f32::consts::FRAC_PI_2 + (s / radius);
        let (sin, cos) = angle.sin_cos();
        return point(
            px(right - radius + radius * cos),
            px(top + radius + radius * sin),
        );
    }
    s -= arc_len;

    // Right edge: top -> bottom
    if s <= side_len {
        return point(px(right), px(top + radius + s));
    }
    s -= side_len;

    // Bottom-right corner arc: 0 -> PI/2
    if s <= arc_len && radius > 0.01 {
        let angle = s / radius;
        let (sin, cos) = angle.sin_cos();
        return point(
            px(right - radius + radius * cos),
            px(bottom - radius + radius * sin),
        );
    }
    s -= arc_len;

    // Bottom edge: right -> left
    if s <= top_len {
        return point(px(right - radius - s), px(bottom));
    }
    s -= top_len;

    // Bottom-left corner arc: PI/2 -> PI
    if s <= arc_len && radius > 0.01 {
        let angle = std::f32::consts::FRAC_PI_2 + (s / radius);
        let (sin, cos) = angle.sin_cos();
        return point(
            px(left + radius + radius * cos),
            px(bottom - radius + radius * sin),
        );
    }
    s -= arc_len;

    // Left edge: bottom -> top
    if s <= side_len {
        return point(px(left), px(bottom - radius - s));
    }
    s -= side_len;

    // Top-left corner arc: PI -> 3*PI/2
    if radius > 0.01 {
        let angle = std::f32::consts::PI + (s / radius).min(std::f32::consts::FRAC_PI_2);
        let (sin, cos) = angle.sin_cos();
        return point(
            px(left + radius + radius * cos),
            px(top + radius + radius * sin),
        );
    }

    point(px(left), px(top))
}

/// Paints a quiet 1px perimeter base stroke plus an optional constant-speed
/// arc-length highlight traveling smoothly around the rounded rectangle.
fn ai_composer_rim_canvas(
    outer_radius: f32,
    stroke_width: f32,
    progress: Option<f32>,
    accent_hex: u32,
    peak_alpha: f32,
    base_color: Rgba,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let Some(base_path) = ai_composer_rim_path(bounds, outer_radius, stroke_width) else {
                return;
            };
            window.paint_path(base_path, base_color);

            let Some(progress) = progress else {
                return;
            };
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let inset = stroke_width * 0.5;
            let rect_w = width - stroke_width;
            let rect_h = height - stroke_width;
            if rect_w <= 0.0 || rect_h <= 0.0 {
                return;
            }
            let left = f32::from(bounds.origin.x) + inset;
            let top = f32::from(bounds.origin.y) + inset;
            let right = left + rect_w;
            let bottom = top + rect_h;
            let radius = (outer_radius - inset).clamp(0.0, (rect_w * 0.5).min(rect_h * 0.5));
            let perimeter = 2.0 * (rect_w - 2.0 * radius).max(0.0)
                + 2.0 * (rect_h - 2.0 * radius).max(0.0)
                + 2.0 * std::f32::consts::PI * radius;
            if perimeter <= 1.0 {
                return;
            }

            // Short, quiet highlight arc moving at uniform pixels-per-second speed.
            const SEGMENTS: usize = 10;
            const SUBSTEPS_PER_SEGMENT: usize = 3;
            let arc_span = (perimeter * 0.22).clamp(48.0, 160.0);
            let head_s = progress.rem_euclid(1.0) * perimeter;
            let tail_s = head_s - arc_span;

            for seg in 0..SEGMENTS {
                let t0 = seg as f32 / SEGMENTS as f32;
                let t1 = (seg + 1) as f32 / SEGMENTS as f32;
                let t_mid = (t0 + t1) * 0.5;
                // Soft bell-tapered tail so neither end cuts abruptly.
                let envelope =
                    (t_mid * std::f32::consts::PI).sin().powf(1.35) * (0.35 + 0.65 * t_mid);
                let alpha = (peak_alpha * envelope).clamp(0.0, 1.0);
                if alpha < 0.01 {
                    continue;
                }
                let mut builder = PathBuilder::stroke(px(stroke_width));
                for step in 0..=SUBSTEPS_PER_SEGMENT {
                    let frac = step as f32 / SUBSTEPS_PER_SEGMENT as f32;
                    let s = tail_s + (t0 + (t1 - t0) * frac) * arc_span;
                    let pt = rounded_rect_point_at(left, top, right, bottom, radius, perimeter, s);
                    if step == 0 {
                        builder.move_to(pt);
                    } else {
                        builder.line_to(pt);
                    }
                }
                if let Ok(path) = builder.build() {
                    let alpha_u8 = (alpha * 255.0).round() as u32;
                    window.paint_path(path, rgba((accent_hex << 8) | alpha_u8));
                }
            }
        },
    )
    .size_full()
}

/// Overlays a subtle, constant-speed hollow perimeter highlight around the AI
/// composer frame while the assistant is actively streaming or awaiting input.
///
/// Using a stroked path instead of a gradient-filled wrapper keeps the
/// composer interior completely unpainted so `tab_surface` wallpaper and
/// frosted-glass translucency never bleed across the box.
///
/// Power discipline:
/// - `Idle` mounts no wrapper, no path, and no animation (0 GPU redraws).
/// - Backgrounded windows (`!window_active`) or reduced/disabled motion degrade
///   to a quiet static rim stroke with zero repeating frames.
pub fn ai_chat_input_shell(
    tokens: &ThemeTokens,
    activity: AiComposerActivity,
    window_active: bool,
    inner: Div,
) -> AnyElement {
    if activity == AiComposerActivity::Idle {
        return inner.into_any_element();
    }
    let modern = tokens.is_modern_shell();
    let theme = tokens.ui;
    let light = theme.is_light();
    let rim_width = 1.0_f32;
    let radius = if modern {
        tokens.radii.modern_menu()
    } else {
        tokens.radii.lg
    };
    let (accent_hex, baseline_ms) = match activity {
        AiComposerActivity::Streaming => (theme.accent, 5200),
        AiComposerActivity::AwaitingInput => (theme.warning, 6400),
        AiComposerActivity::Idle => unreachable!(),
    };
    let peak_alpha = if light { 0.42 } else { 0.50 };
    let base_color = rgba((theme.border << 8) | if light { 0x52 } else { 0x42 });
    let static_color = rgba((accent_hex << 8) | if light { 0x55 } else { 0x66 });

    let rim_overlay = if !window_active || !tokens.motion.enabled || !tokens.motion.spatial_enabled
    {
        div()
            .absolute()
            .inset_0()
            .child(ai_composer_rim_canvas(
                radius,
                rim_width,
                None,
                accent_hex,
                0.0,
                static_color,
            ))
            .into_any_element()
    } else {
        div()
            .absolute()
            .inset_0()
            .with_animation(
                ("ai-composer-rim", activity as usize),
                Animation::new(crate::motion::scaled_duration(tokens, baseline_ms))
                    .repeat()
                    .with_easing(|progress| progress),
                move |overlay, progress| {
                    overlay.child(ai_composer_rim_canvas(
                        radius,
                        rim_width,
                        Some(progress),
                        accent_hex,
                        peak_alpha,
                        base_color,
                    ))
                },
            )
            .into_any_element()
    };

    div()
        .relative()
        .w_full()
        .min_w_0()
        .child(inner)
        .child(rim_overlay)
        .into_any_element()
}

pub fn ai_chat_input_editor(tokens: &ThemeTokens, editor: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .min_h(px(AI_CHAT_INPUT_MIN_HEIGHT))
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.two))
        .text_size(px(AI_INPUT_TEXT_SIZE))
        .line_height(px(20.0))
        .text_color(rgb(tokens.ui.text))
        .child(editor)
}

pub fn ai_chat_input_footer(
    tokens: &ThemeTokens,
    leading: impl IntoElement,
    trailing: impl IntoElement,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(tokens.spacing.two))
        .px(px(tokens.spacing.three))
        .pt(px(tokens.spacing.one))
        .pb(px(tokens.spacing.two))
        .child(leading)
        .child(trailing)
}

pub fn ai_chat_input_status(tokens: &ThemeTokens, label: impl Into<String>, active: bool) -> Div {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(tokens.spacing.two))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::BOLD)
        .text_color(if active {
            rgb(tokens.ui.accent)
        } else {
            muted_text(tokens, AI_MUTED_TEXT_30_ALPHA)
        })
        .child(label.into())
}

pub fn ai_send_button(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    disabled: bool,
    focus_visible: bool,
) -> Div {
    // Tauri ChatInput uses bespoke footer buttons, but keyboard focus still
    // follows browser :focus-visible. Keep that ring centralized in the button layer.
    let modern = tokens.is_modern_shell();
    let (bg, fg) = if modern {
        if tokens.ui.is_light() {
            (rgb(tokens.ui.text_heading), rgb(tokens.ui.bg_card))
        } else {
            (rgb(tokens.ui.text_heading), rgb(tokens.ui.bg_panel))
        }
    } else {
        (rgb(tokens.ui.accent), rgb(tokens.ui.accent_text))
    };
    div()
        .px(px(if modern {
            10.0
        } else {
            tokens.spacing.two + tokens.spacing.one / 2.0
        }))
        .py(px(if modern {
            tokens.spacing.one
        } else {
            tokens.spacing.one / 2.0
        }))
        .rounded(px(if modern {
            tokens.radii.modern_capsule(24.0)
        } else {
            tokens.radii.md
        }))
        .bg(bg)
        .text_color(fg)
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::BOLD)
        .opacity(if disabled { 0.35 } else { 1.0 })
        .cursor(if disabled {
            gpui::CursorStyle::OperationNotAllowed
        } else {
            gpui::CursorStyle::PointingHand
        })
        .when(focus_visible, |button| {
            button.shadow(tauri_focus_visible_ring(tokens))
        })
        .child(label.into())
}

pub fn ai_stop_button(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    icon: impl IntoElement,
    focus_visible: bool,
) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one))
        .px(px(if modern { 9.0 } else { tokens.spacing.two }))
        .py(px(if modern {
            tokens.spacing.one
        } else {
            tokens.spacing.one / 2.0
        }))
        .rounded(px(if modern {
            tokens.radii.modern_capsule(24.0)
        } else {
            tokens.radii.md
        }))
        .bg(tone_bg(tokens, AiTone::Red, AI_CHIP_BG_ALPHA))
        .text_color(rgb(tokens.ui.error))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::BOLD)
        .when(focus_visible, |button| {
            button.shadow(tauri_focus_visible_ring(tokens))
        })
        .child(icon)
        .child(label.into())
}

pub fn ai_autocomplete_popup(tokens: &ThemeTokens, id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .max_h(px(AI_AUTOCOMPLETE_MAX_HEIGHT))
        .overflow_y_scroll()
        // The popup is mounted at the window overlay root. Keep pointer and
        // wheel input from falling through to the virtualized chat history.
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(bg_alpha(tokens, tokens.ui.border, 0x99))
        .bg(rgb(tokens.ui.bg))
        .shadow(crate::surface::theme_overlay_shadow(tokens))
}

pub fn ai_autocomplete_item(
    tokens: &ThemeTokens,
    prefix: impl Into<String>,
    label: impl Into<String>,
    description: impl Into<String>,
    active: bool,
) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.two))
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .text_size(px(ai_text_xs(tokens)))
        .text_color(if active {
            rgb(tokens.ui.accent)
        } else {
            rgb(tokens.ui.text)
        })
        .bg(if active {
            bg_alpha(tokens, tokens.ui.accent, 0x26)
        } else {
            rgba(0x00000000)
        })
        .cursor_pointer()
        .child(
            div()
                .flex_none()
                .text_color(bg_alpha(tokens, tokens.ui.accent, 0x99))
                .child(format!("{}{}", prefix.into(), label.into())),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(ai_text_2xs(tokens)))
                .text_color(muted_text(tokens, AI_MUTED_TEXT_50_ALPHA))
                .child(description.into()),
        )
}

pub fn ai_message(tokens: &ThemeTokens, role: AiMessageRole) -> Div {
    div()
        .w_full()
        .min_w_0()
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.three))
        .child(ai_message_header_row(tokens, role))
}

pub fn ai_message_header_row(tokens: &ThemeTokens, role: AiMessageRole) -> Div {
    div()
        .mb(px(tokens.spacing.one / 2.0))
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .when(role == AiMessageRole::User, |row| row.flex_row_reverse())
}

pub fn ai_message_author(tokens: &ThemeTokens, label: impl Into<String>) -> Div {
    div()
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted_text(tokens, AI_MUTED_TEXT_50_ALPHA))
        .child(label.into())
}

pub fn ai_message_time(tokens: &ThemeTokens, label: impl Into<String>, user: bool) -> Div {
    div()
        .flex_none()
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(muted_text(tokens, AI_MUTED_TEXT_55_ALPHA))
        .when(user, |time| time.mr_auto())
        .when(!user, |time| time.ml_auto())
        .child(label.into())
}

pub fn ai_message_model_label(tokens: &ThemeTokens, label: impl Into<String>) -> Div {
    div()
        .min_w_0()
        .max_w(px(180.0))
        .truncate()
        .border_l_1()
        .border_color(bg_alpha(tokens, tokens.ui.border, AI_HEADER_BORDER_ALPHA))
        .pl(px(tokens.spacing.two))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(muted_text(tokens, 0.45))
        .child(label.into())
}

pub fn ai_message_body(
    tokens: &ThemeTokens,
    role: AiMessageRole,
    content: impl IntoElement,
) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .w_full()
        .min_w_0()
        .mt(px(tokens.spacing.one))
        .when(role == AiMessageRole::User, |body| {
            body.rounded(px(if modern {
                tokens.radii.lg
            } else {
                tokens.radii.md
            }))
            .border_1()
            .border_color(bg_alpha(
                tokens,
                tokens.ui.accent,
                if modern {
                    0x38
                } else {
                    AI_USER_BUBBLE_BORDER_ALPHA
                },
            ))
            .bg(bg_alpha(
                tokens,
                tokens.ui.accent,
                if modern {
                    if tokens.ui.is_light() { 0x12 } else { 0x1c }
                } else {
                    AI_USER_BUBBLE_BG_ALPHA
                },
            ))
            .px(px(if modern { 14.0 } else { tokens.spacing.three }))
            .py(px(if modern { 10.0 } else { tokens.spacing.two }))
        })
        .child(content)
}

pub fn ai_message_action(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    icon: impl IntoElement,
    danger: bool,
) -> Div {
    let color = if danger {
        rgb(tokens.ui.error)
    } else {
        muted_text(tokens, AI_MUTED_TEXT_40_ALPHA)
    };
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one))
        .px(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .py(px(tokens.spacing.one / 2.0))
        .rounded(px(tokens.radii.md))
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(color)
        .cursor_pointer()
        .hover(|style| {
            style.bg(if danger {
                tone_bg(tokens, AiTone::Red, 0x0d)
            } else {
                bg_alpha(tokens, tokens.ui.border, AI_CHAT_INPUT_FOOTER_BORDER_ALPHA)
            })
        })
        .child(icon)
        .child(label.into())
}

pub fn ai_suggestion_chip(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    icon: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(bg_alpha(tokens, tokens.ui.border, AI_HEADER_BORDER_ALPHA))
        .px(px(tokens.spacing.two))
        .py(px(tokens.spacing.one))
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(muted_text(tokens, AI_MUTED_TEXT_70_ALPHA))
        .cursor_pointer()
        .hover(|style| {
            style
                .border_color(bg_alpha(
                    tokens,
                    tokens.ui.accent,
                    AI_CHAT_INPUT_BORDER_ALPHA,
                ))
                .bg(bg_alpha(tokens, tokens.ui.accent, 0x0d))
                .text_color(rgb(tokens.ui.accent))
        })
        .child(icon)
        .child(label.into())
}

pub fn ai_thinking_compact(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    brain_icon: impl IntoElement,
    chevron_icon: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .rounded(px(tokens.radii.sm))
        .px(px(tokens.spacing.one))
        .py(px(tokens.spacing.one))
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(rgb(tokens.ui.text_muted))
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA))
                .text_color(rgb(tokens.ui.text_muted))
        })
        .child(chevron_icon)
        .child(brain_icon)
        .child(label.into())
}

pub fn ai_thinking_block(tokens: &ThemeTokens, expanded: bool) -> Div {
    div()
        .mb(px(tokens.spacing.one))
        .min_w_0()
        .overflow_hidden()
        .rounded(px(tokens.radii.sm))
        .when(expanded, |block| block.mb(px(tokens.spacing.two)))
}

pub fn ai_thinking_header(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    streaming: bool,
    chevron_icon: impl IntoElement,
    brain_icon: impl IntoElement,
) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .px(px(tokens.spacing.one))
        .py(px(tokens.spacing.one))
        .rounded(px(tokens.radii.sm))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(tokens.ui.text_muted))
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA))
                .text_color(rgb(tokens.ui.text_muted))
        })
        .child(chevron_icon)
        .child(brain_icon)
        .child(div().min_w_0().truncate().child(label.into()))
        .when(streaming, |header| {
            header.child(
                div()
                    .ml_auto()
                    .text_size(px(ai_text_2xs(tokens)))
                    .text_color(bg_alpha(tokens, tokens.ui.accent, 0x99))
                    .child("..."),
            )
        })
}

pub fn ai_thinking_content(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    content: impl Into<String>,
) -> Stateful<Div> {
    div()
        .id(id)
        .max_h(px(AI_THINKING_MAX_HEIGHT))
        .overflow_y_scroll()
        .ml(px(tokens.spacing.two))
        .border_l_1()
        .border_color(bg_alpha(tokens, tokens.ui.border, AI_HEADER_BORDER_ALPHA))
        .px(px(tokens.spacing.two))
        .py(px(tokens.spacing.one))
        .text_size(px(ai_text_xs(tokens)))
        .line_height(px(20.0))
        .text_color(muted_text(tokens, AI_MUTED_TEXT_80_ALPHA))
        .whitespace_normal()
        .child(content.into())
}

pub fn ai_warning_block(
    tokens: &ThemeTokens,
    kind: AiWarningKind,
    message: impl Into<String>,
    icon: impl IntoElement,
) -> Div {
    let tone = if kind == AiWarningKind::Error {
        AiTone::Red
    } else {
        AiTone::Yellow
    };
    div()
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(tone_border(tokens, tone, AI_BLOCK_BORDER_ALPHA))
        .bg(tone_bg(tokens, tone, AI_BLOCK_BG_ALPHA))
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.two))
        .text_color(rgb(tone_color(tokens, tone)))
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(tokens.spacing.two))
                .child(icon)
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(ai_text_xs(tokens)))
                        .line_height(px(20.0))
                        .child(message.into()),
                ),
        )
}

pub fn ai_guardrail_block(
    tokens: &ThemeTokens,
    message: impl Into<String>,
    strong: bool,
    icon: impl IntoElement,
) -> Div {
    let tone = if strong { AiTone::Amber } else { AiTone::Muted };
    div()
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(if strong {
            tone_border(tokens, tone, AI_BLOCK_BORDER_ALPHA)
        } else {
            bg_alpha(tokens, tokens.ui.border, AI_BLOCK_BORDER_ALPHA)
        })
        .bg(if strong {
            tone_bg(tokens, tone, AI_BLOCK_BG_ALPHA)
        } else {
            bg_alpha(tokens, tokens.ui.bg, AI_CHAT_INPUT_BORDER_ALPHA)
        })
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.two))
        .text_color(if strong {
            rgb(tokens.ui.warning)
        } else {
            rgb(tokens.ui.text_muted)
        })
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(tokens.spacing.two))
                .child(icon)
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(ai_text_xs(tokens)))
                        .line_height(px(20.0))
                        .text_color(muted_text(tokens, AI_MUTED_TEXT_85_ALPHA))
                        .child(message.into()),
                ),
        )
}

pub fn ai_raw_block(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    max_height: Option<f32>,
    content: impl Into<String>,
) -> Stateful<Div> {
    div()
        .id(id)
        .mt(px(tokens.spacing.two))
        .max_h(px(max_height.unwrap_or(AI_GUARDRAIL_RAW_MAX_HEIGHT)))
        .overflow_x_scroll()
        .overflow_y_scroll()
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(bg_alpha(tokens, tokens.ui.border, 0x26))
        .bg(bg_alpha(tokens, tokens.ui.bg, AI_PRE_BG_ALPHA))
        .px(px(tokens.spacing.two))
        .py(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(muted_text(tokens, 0.65))
        .whitespace_normal()
        .child(content.into())
}
