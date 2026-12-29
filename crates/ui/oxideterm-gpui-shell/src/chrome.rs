use gpui::{div, prelude::*, px, rgb, svg};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    control_border_color,
    icons::LucideIcon,
};
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::TabKind;

// Quiet idle rail chrome keeps peripheral icons secondary to foreground
// terminal/editor content, lifting cleanly to full brightness on hover.
const CONTEXT_RAIL_IDLE_OPACITY: f32 = 0.78;
// Modern mode lowers peripheral rail noise further so the right tools rail
// stays quiet until hovered or active.
const CONTEXT_RAIL_MODERN_IDLE_OPACITY: f32 = 0.48;
// Recess unavailable context-rail buttons further when AI is off or the
// workspace is not focused on a terminal/host surface.
const CONTEXT_RAIL_MUTED_IDLE_OPACITY: f32 = 0.45;
const CONTEXT_RAIL_MODERN_MUTED_IDLE_OPACITY: f32 = 0.28;
const CONTEXT_RAIL_MUTED_HOVER_OPACITY: f32 = 0.85;

pub fn context_rail_icon_color_hex(tokens: &ThemeTokens, active: bool, dimmed: bool) -> u32 {
    if active {
        tokens.ui.accent
    } else if dimmed {
        tokens.ui.text_muted
    } else {
        tokens.ui.text_secondary
    }
}

pub fn context_rail_icon_button_options(
    tokens: &ThemeTokens,
    active_background: gpui::Rgba,
    active: bool,
    dimmed: bool,
) -> IconButtonOptions {
    let muted = !active && dimmed;
    let modern = tokens.is_modern_shell();
    let active_bg = if modern {
        if tokens.ui.is_light() {
            rgb(tokens.ui.bg_card)
        } else {
            rgb(tokens.ui.bg_elevated)
        }
    } else {
        active_background
    };
    let active_border = if modern {
        gpui::rgba((tokens.ui.border_strong << 8) | if tokens.ui.is_light() { 0x88 } else { 0x78 })
    } else {
        control_border_color(tokens)
    };
    IconButtonOptions {
        radius: ButtonRadius::Md,
        has_background: active,
        background: active.then_some(active_bg),
        border: active.then_some(active_border),
        hover_background: Some(rgb(tokens.ui.bg_hover)),
        hover_opacity: if active {
            None
        } else if muted {
            Some(CONTEXT_RAIL_MUTED_HOVER_OPACITY)
        } else {
            Some(1.0)
        },
        idle_opacity: if active {
            1.0
        } else if muted {
            if modern {
                CONTEXT_RAIL_MODERN_MUTED_IDLE_OPACITY
            } else {
                CONTEXT_RAIL_MUTED_IDLE_OPACITY
            }
        } else if modern {
            CONTEXT_RAIL_MODERN_IDLE_OPACITY
        } else {
            CONTEXT_RAIL_IDLE_OPACITY
        },
        ..IconButtonOptions::compact(tokens.metrics.activity_icon_size)
    }
}

pub fn activity_button(
    tokens: &ThemeTokens,
    icon: LucideIcon,
    active: bool,
    dimmed: bool,
    active_background: gpui::Rgba,
    badge_count: u32,
    badge_color: u32,
) -> gpui::Div {
    activity_button_with_pill(
        tokens,
        icon,
        active,
        dimmed,
        active_background,
        badge_count,
        badge_color,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn activity_button_with_pill(
    tokens: &ThemeTokens,
    icon: LucideIcon,
    active: bool,
    dimmed: bool,
    active_background: gpui::Rgba,
    badge_count: u32,
    badge_color: u32,
    paint_active_pill: bool,
) -> gpui::Div {
    let badge_text_color = if badge_color == tokens.ui.accent {
        tokens.ui.accent_text
    } else {
        tokens.ui.bg
    };
    let glyph_size = if tokens.is_modern_shell() {
        16.0
    } else {
        (tokens.metrics.activity_icon_glyph_size - 2.0).max(15.0)
    };
    let mut options = context_rail_icon_button_options(tokens, active_background, active, dimmed);
    if !paint_active_pill && tokens.is_modern_shell() && active {
        // The parent rail paints a shared spring-gliding capsule behind primary icons.
        options.has_background = false;
        options.background = None;
        options.border = None;
        options.hover_background = Some(gpui::rgba(0x00000000));
    }
    let button = icon_button(
        tokens,
        svg()
            .path(icon.path())
            .size(px(glyph_size))
            .text_color(rgb(context_rail_icon_color_hex(tokens, active, dimmed)))
            .into_any_element(),
        options,
    );
    button
        .relative()
        .mb(px(tokens.metrics.activity_icon_gap))
        .when(
            tokens.is_modern_shell() && active && paint_active_pill,
            |icon_el| {
                icon_el
                    .rounded(px(tokens.radii.modern_row()))
                    .shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(tokens))
            },
        )
        .when(badge_count > 0, |icon_el| {
            icon_el.child(
                div()
                    .absolute()
                    // Tauri badges sit outside the `h-9 w-9` Button
                    // (`-top-1 -right-1`) so the active button chrome and
                    // numeric pill do not visually collide.
                    .right(px(-4.0))
                    .top(px(-4.0))
                    .min_w(px(14.0))
                    .h(px(14.0))
                    .px(px(3.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(badge_color))
                    .text_color(rgb(badge_text_color))
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .child(if badge_count > 99 {
                        "99+".to_string()
                    } else {
                        badge_count.to_string()
                    }),
            )
        })
}

pub fn tab_icon(kind: &TabKind) -> LucideIcon {
    match kind {
        TabKind::Workspace => LucideIcon::AppWindow,
        TabKind::LocalTerminal => LucideIcon::Square,
        TabKind::SshTerminal => LucideIcon::Terminal,
        TabKind::MoshTerminal => LucideIcon::Terminal,
        TabKind::EtTerminal => LucideIcon::Terminal,
        TabKind::FileManager => LucideIcon::FolderOpen,
        TabKind::Graphics | TabKind::RemoteDesktop => LucideIcon::Monitor,
        TabKind::Runtime | TabKind::ConnectionPool => LucideIcon::Gauge,
        TabKind::Topology => LucideIcon::Network,
        TabKind::NotificationCenter => LucideIcon::Bell,
        TabKind::Sftp => LucideIcon::FolderInput,
        TabKind::Ide => LucideIcon::Code2,
        TabKind::Forwards => LucideIcon::ArrowLeftRight,
        TabKind::SessionManager => LucideIcon::LayoutList,
        TabKind::PluginManager | TabKind::Plugin { .. } => LucideIcon::Puzzle,
        TabKind::CloudSync => LucideIcon::Cloud,
        TabKind::Knowledge => LucideIcon::BookOpen,
        TabKind::Sqlite => LucideIcon::Database,
        TabKind::Settings => LucideIcon::Settings,
        TabKind::Onboarding => LucideIcon::Sparkles,
    }
}

pub fn titlebar_button_hover(background: u32) -> u32 {
    if relative_luminance(background) > 0.45 {
        mix_rgb(background, 0x000000, 0.10)
    } else {
        mix_rgb(background, 0xffffff, 0.12)
    }
}

pub fn readable_color(background: u32, preferred: u32, fallback: u32) -> u32 {
    if contrast_ratio(background, preferred) >= 3.0 {
        preferred
    } else {
        fallback
    }
}

pub fn mix_rgb(a: u32, b: u32, amount: f32) -> u32 {
    let amount = amount.clamp(0.0, 1.0);
    let mix = |shift: u32| {
        let left = ((a >> shift) & 0xffu32) as f32;
        let right = ((b >> shift) & 0xffu32) as f32;
        (left + (right - left) * amount).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let (light, dark) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (light + 0.05) / (dark + 0.05)
}

fn relative_luminance(color: u32) -> f32 {
    let channel = |shift: u32| {
        let value = ((color >> shift) & 0xffu32) as f32 / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    channel(16) * 0.2126 + channel(8) * 0.7152 + channel(0) * 0.0722
}
