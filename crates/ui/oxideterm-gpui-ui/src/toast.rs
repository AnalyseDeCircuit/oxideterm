use gpui::{
    AnimationExt, AnyElement, Div, FontWeight, ParentElement, Styled, div, prelude::*, px, rgb,
    rgba, svg,
};
use oxideterm_theme::ThemeTokens;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToastVariant {
    Default,
    Success,
    Error,
    Warning,
}

pub struct ToastView {
    pub id: String,
    pub phase: crate::motion::ExitPhase,
    pub title: String,
    pub description: Option<String>,
    pub status_text: Option<String>,
    pub progress: Option<f32>,
    pub variant: ToastVariant,
    pub actions: Option<AnyElement>,
    pub close: Option<AnyElement>,
}

struct ToastLayoutMetrics {
    pad_x: f32,
    pad_y: f32,
    pad_right: f32,
    icon_box: f32,
    icon_size: f32,
    gap: f32,
    content_width: f32,
}

fn toast_layout_metrics(tokens: &ThemeTokens) -> ToastLayoutMetrics {
    let pad_x = (tokens.metrics.ui_toast_padding * 0.875).round();
    let pad_y = (tokens.metrics.ui_toast_padding * 0.75).round();
    let pad_right = (tokens.metrics.ui_toast_padding * 2.25).round();
    let icon_box = (tokens.metrics.ui_toast_close_size + tokens.spacing.two).max(24.0);
    let icon_size = (tokens.metrics.ui_toast_close_size - 2.0).max(13.0);
    let gap = tokens.spacing.two + 2.0;
    // Keep the text column explicitly bounded inside the toast width so GPUI's
    // line wrapper wraps long descriptions without colliding with the close button.
    let content_width =
        (tokens.metrics.ui_toast_width - pad_x - pad_right - icon_box - gap).max(0.0);
    ToastLayoutMetrics {
        pad_x,
        pad_y,
        pad_right,
        icon_box,
        icon_size,
        gap,
        content_width,
    }
}

fn toast_text(content_width: f32, font_size: f32, line_height: f32, text: String) -> Div {
    div()
        .w_full()
        .max_w(px(content_width))
        .min_w_0()
        .whitespace_normal()
        .text_size(px(font_size))
        .line_height(px(line_height))
        .child(text)
}

const TOAST_SEMANTIC_TINT_MIX: f32 = 0.06;
const TOAST_ERROR_TINT_MIX: f32 = 0.07;

fn mix_rgb(base: u32, toward: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let base = ((base >> shift) & 0xff) as f32;
        let toward = ((toward >> shift) & 0xff) as f32;
        (base * (1.0 - amount) + toward * amount)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

pub fn toast(tokens: &ThemeTokens, view: ToastView) -> AnyElement {
    let animation_id = gpui::ElementId::Name(format!("toast-motion-{}", view.id).into());
    let metrics = toast_layout_metrics(tokens);
    let modern = tokens.is_modern_shell();
    let default_border = if modern && !tokens.ui.is_light() {
        rgba(0xffffff22)
    } else if modern {
        crate::surface::control_border_color(tokens)
    } else {
        rgb(tokens.ui.border)
    };
    let (accent, surface_rgb, border_color, icon_path) = match view.variant {
        ToastVariant::Default => (
            tokens.ui.accent,
            tokens.ui.bg_elevated,
            default_border,
            "lucide/info.svg",
        ),
        ToastVariant::Success => (
            tokens.ui.success,
            mix_rgb(
                tokens.ui.bg_elevated,
                tokens.ui.success,
                TOAST_SEMANTIC_TINT_MIX,
            ),
            rgba((tokens.ui.success << 8) | 0x5c),
            "lucide/check-circle.svg",
        ),
        ToastVariant::Error => (
            tokens.ui.error,
            mix_rgb(tokens.ui.bg_elevated, tokens.ui.error, TOAST_ERROR_TINT_MIX),
            rgba((tokens.ui.error << 8) | 0x66),
            "lucide/alert-circle.svg",
        ),
        ToastVariant::Warning => (
            tokens.ui.warning,
            mix_rgb(
                tokens.ui.bg_elevated,
                tokens.ui.warning,
                TOAST_SEMANTIC_TINT_MIX,
            ),
            rgba((tokens.ui.warning << 8) | 0x5c),
            "lucide/alert-triangle.svg",
        ),
    };
    // Only run GPU backdrop blur when in-app frosted glass is explicitly enabled.
    // Outside frosted glass mode, a crisp opaque card avoids per-frame blur cost
    // over high-throughput terminal redraws while keeping text legibility high.
    let surface = if crate::modal::in_app_frosted_glass_enabled() {
        let alpha = ((crate::modal::in_app_frosted_glass_opacity() + 0.12).clamp(0.12, 1.0) * 255.0)
            .round() as u32;
        if let Some(radius) = crate::modal::in_app_frosted_glass_blur(14.0) {
            div()
                .backdrop_blur(radius)
                .bg(rgba((surface_rgb << 8) | alpha))
        } else if crate::modal::backdrop_blur_allowed() {
            div().bg(rgba((surface_rgb << 8) | alpha))
        } else {
            div().bg(rgb(surface_rgb))
        }
    } else {
        div().bg(rgb(surface_rgb))
    };

    let single_line = view.description.is_none()
        && view.status_text.is_none()
        && view.progress.is_none()
        && view.actions.is_none();
    let title_size = tokens.metrics.ui_text_sm;
    let body_size = (tokens.metrics.ui_text_sm - 1.0).max(11.0);
    let status_size = (tokens.metrics.ui_text_sm - 1.5).max(11.0);

    let icon_badge = div()
        .size(px(metrics.icon_box))
        .flex_none()
        .when(!single_line, |badge| badge.mt(px(1.0)))
        .rounded(px(if modern {
            tokens.radii.modern_capsule(metrics.icon_box)
        } else {
            tokens.radii.sm
        }))
        .bg(rgba((accent << 8) | 0x1a))
        .when(!modern, |badge| {
            badge.border_1().border_color(rgba((accent << 8) | 0x38))
        })
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .path(icon_path)
                .size(px(metrics.icon_size))
                .text_color(rgb(accent)),
        );

    let title_text = crate::privacy::mask_if_privacy_text(&view.title);
    let description_text = view
        .description
        .as_deref()
        .map(crate::privacy::mask_if_privacy_text);
    let status_text = view
        .status_text
        .as_deref()
        .map(crate::privacy::mask_if_privacy_text);

    let toast_role = match view.variant {
        ToastVariant::Error | ToastVariant::Warning => gpui::Role::Alert,
        ToastVariant::Default | ToastVariant::Success => gpui::Role::Status,
    };
    let toast_aria_label = match &description_text {
        Some(description) if !description.trim().is_empty() => {
            format!("{title_text} — {description}")
        }
        _ => title_text.clone(),
    };
    let toast = surface
        .id(gpui::ElementId::Name(format!("toast-{}", view.id).into()))
        .role(toast_role)
        .aria_label(toast_aria_label)
        .relative()
        .flex()
        .w_full()
        .max_w(px(tokens.metrics.ui_toast_width))
        .when(single_line, |toast| toast.items_center())
        .when(!single_line, |toast| toast.items_start())
        .gap(px(metrics.gap))
        .overflow_hidden()
        .rounded(px(if modern {
            if single_line {
                tokens.radii.modern_toast_pill()
            } else {
                tokens.radii.modern_toast()
            }
        } else {
            tokens.radii.lg
        }))
        .when(modern, |toast| toast.clip_rounded())
        .border_1()
        .border_color(border_color)
        .pl(px(metrics.pad_x))
        .py(px(metrics.pad_y))
        .pr(px(metrics.pad_right))
        .text_color(rgb(tokens.ui.text))
        .shadow(crate::surface::theme_overlay_shadow(tokens))
        .child(icon_badge)
        .child(
            div()
                .grid()
                .w_full()
                .max_w(px(metrics.content_width))
                .min_w_0()
                .flex_1()
                .gap(px(tokens.spacing.one))
                .child(
                    toast_text(
                        metrics.content_width,
                        title_size,
                        title_size + 5.0,
                        title_text,
                    )
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.ui.text_heading)),
                )
                .when_some(description_text, |content, description| {
                    content.child(
                        toast_text(
                            metrics.content_width,
                            body_size,
                            body_size + 5.0,
                            description,
                        )
                        .text_color(rgb(tokens.ui.text_secondary)),
                    )
                })
                .when_some(status_text, |content, status_text| {
                    content.child(
                        toast_text(
                            metrics.content_width,
                            status_size,
                            status_size + 4.5,
                            status_text,
                        )
                        .text_color(rgb(tokens.ui.text_muted)),
                    )
                })
                .when_some(view.progress, |content, progress| {
                    content.child(
                        div()
                            .mt(px(tokens.spacing.one + 2.0))
                            .h(px(tokens.spacing.one))
                            .w_full()
                            .overflow_hidden()
                            .rounded_full()
                            .bg(rgba((tokens.ui.border << 8) | 0x60))
                            .child(div().h_full().rounded_full().bg(rgb(accent)).with_spring(
                                "toast-progress",
                                crate::motion::spatial_spring(
                                    tokens,
                                    crate::motion::MotionDuration::Control,
                                    (progress / 100.0).clamp(0.0, 1.0),
                                ),
                                |bar, value| bar.w(gpui::relative(value.clamp(0.0, 1.0))),
                            )),
                    )
                })
                .when_some(view.actions, |content, actions| {
                    content.child(
                        div()
                            .mt(px(tokens.spacing.two))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(tokens.spacing.two))
                            .child(actions),
                    )
                }),
        )
        .when_some(view.close, |toast, close| toast.child(close));
    crate::motion::slide_fade_x(
        tokens,
        animation_id,
        div().w_full().child(toast),
        14.0,
        crate::motion::MotionDuration::Control,
        view.phase == crate::motion::ExitPhase::Visible,
    )
}

pub fn toast_action(tokens: &ThemeTokens, label: impl Into<String>) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .h(px(tokens.metrics.ui_button_sm_height))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .rounded(px(if modern {
            tokens
                .radii
                .modern_capsule(tokens.metrics.ui_button_sm_height)
        } else {
            tokens.radii.sm
        }))
        .border_1()
        .border_color(rgba((tokens.ui.border << 8) | 0xb0))
        .bg(rgba((tokens.ui.bg_hover << 8) | 0x55))
        .px(px(tokens.metrics.ui_button_sm_padding_x))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(rgb(tokens.ui.text))
        .hover(|button| {
            button
                .bg(rgb(tokens.ui.bg_hover))
                .border_color(rgb(tokens.ui.border))
        })
        .child(label.into())
}

pub fn toast_close(tokens: &ThemeTokens) -> Div {
    let modern = tokens.is_modern_shell();
    let button_size = tokens.metrics.ui_toast_close_size + tokens.spacing.two;
    let icon_size = (tokens.metrics.ui_toast_close_size - 2.0).max(12.0);

    div()
        .absolute()
        .right(px(tokens.spacing.two))
        .top(px(tokens.spacing.two))
        .flex()
        .size(px(button_size))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .rounded(px(if modern {
            tokens.radii.modern_capsule(button_size)
        } else {
            tokens.radii.sm
        }))
        .opacity(0.75)
        .hover(|button| {
            button
                .opacity(1.0)
                .bg(rgba((tokens.ui.bg_hover << 8) | 0xcc))
        })
        .child(
            svg()
                .path("lucide/x.svg")
                .size(px(icon_size))
                // GPUI SVG elements do not inherit the parent text color.
                .text_color(rgb(tokens.ui.text_muted)),
        )
}
