use gpui::{AnyElement, BoxShadow, Div, Rgba, Styled, div, point, prelude::*, px, rgb, rgba};
use oxideterm_theme::ThemeTokens;

/// Uniform base tint painted behind non-terminal tab content when an image or
/// shader background is active, matching the sidebar vibrancy level.
pub fn tab_base_background(tokens: &ThemeTokens) -> Rgba {
    let opacity = if crate::modal::in_app_frosted_glass_enabled() {
        crate::modal::in_app_frosted_glass_opacity()
    } else {
        tokens.metrics.sidebar_vibrancy_alpha
    };
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    color_with_alpha(tokens.ui.bg, alpha)
}

/// Wraps non-terminal tab content with the uniform base tint and a shared panel
/// tint budget so raw background imagery never shows through un-tinted while
/// cards and nested panels step cleanly up to `panel_vibrancy_alpha`.
pub fn tab_canvas_surface(tokens: &ThemeTokens, content: AnyElement) -> AnyElement {
    let canvas = div()
        .size_full()
        .when_some(
            crate::modal::in_app_frosted_glass_blur(12.0),
            |canvas, radius| {
                // Single outer pass blurs the wallpaper behind settings/manager tabs
                // without incurring per-card GPU blur passes.
                canvas.backdrop_blur(radius)
            },
        )
        .bg(tab_base_background(tokens))
        .child(content)
        .into_any_element();
    tab_surface(tokens, canvas)
}

const TAB_HOVER_MAX_ALPHA: f32 = 0.5;

/// Tab content shares a tint budget capped at `panel_vibrancy_alpha`; hover
/// fills are capped independently so they stay translucent without vanishing
/// inside saturated cards.
pub fn tab_surface(tokens: &ThemeTokens, content: AnyElement) -> AnyElement {
    let max_alpha = if crate::modal::in_app_frosted_glass_enabled() {
        (crate::modal::in_app_frosted_glass_opacity() + 0.08).clamp(0.08, 1.0)
    } else {
        tokens.metrics.panel_vibrancy_alpha.clamp(0.0, 1.0)
    };
    TabSurface {
        content,
        limit: (max_alpha * 255.0).round() / 255.0,
        colors: Some(
            [
                tokens.ui.bg,
                tokens.ui.bg_panel,
                tokens.ui.bg_card,
                tokens.ui.bg_elevated,
                tokens.ui.bg_sunken,
            ]
            .map(|color| rgb(color).into()),
        ),
        hover: Some((rgb(tokens.ui.bg_hover).into(), TAB_HOVER_MAX_ALPHA)),
    }
    .into_any_element()
}

/// Exempts opaque interactive knobs (such as switch and slider thumbs) from an
/// enclosing `tab_surface` tint budget so white or elevated thumbs are not
/// mistaken for nested background panels and clamped to zero alpha on light themes.
pub fn opaque_control_surface(content: impl IntoElement) -> AnyElement {
    TabSurface {
        content: content.into_any_element(),
        limit: 1.0,
        colors: None,
        hover: None,
    }
    .into_any_element()
}

struct TabSurface {
    content: AnyElement,
    limit: f32,
    colors: Option<[gpui::Hsla; 5]>,
    hover: Option<(gpui::Hsla, f32)>,
}

impl gpui::Element for TabSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, ()) {
        (self.content.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        self.content.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        let colors: &[gpui::Hsla] = self.colors.as_ref().map_or(&[], |colors| colors.as_slice());
        window.with_surface_tint_limit(self.limit, colors, self.hover, |window| {
            self.content.paint(window, cx);
        });
    }
}

const TAURI_CARD_DARK_SHADOW_1_ALPHA: u32 = 0x66; // Tauri --theme-card-shadow rgba(0,0,0,0.4).
const TAURI_CARD_DARK_SHADOW_2_ALPHA: u32 = 0x40; // Tauri --theme-card-shadow rgba(0,0,0,0.25).
const TAURI_CARD_LIGHT_SHADOW_1_ALPHA: u32 = 0x14; // Tauri light --theme-card-shadow rgba(0,0,0,0.08).
const TAURI_CARD_LIGHT_SHADOW_2_ALPHA: u32 = 0x0d; // Tauri light --theme-card-shadow rgba(0,0,0,0.05).
const TAURI_CARD_LIGHT_LUMA_THRESHOLD: f32 = 0.55;
const LOW_SURFACE_SEPARATION: f32 = 0.035;
const MEDIUM_SURFACE_SEPARATION: f32 = 0.08;
const SEMANTIC_SURFACE_STRONG_ALPHA: u32 = 0xf2;
const SEMANTIC_SURFACE_PANEL_ALPHA: u32 = 0xe6;
const SEMANTIC_SURFACE_INSET_ALPHA: u32 = 0x99;
const SEMANTIC_SURFACE_BORDER_ALPHA: u32 = 0x80;
const SEMANTIC_SURFACE_STRONG_BORDER_ALPHA: u32 = 0x99;
const SEMANTIC_SURFACE_ACTIVE_ALPHA: u32 = 0x33;

/// Shared 3-tier border/divider alpha vocabulary across crates:
/// - `HAIRLINE_DIVIDER_ALPHA`: subtle in-card / list row hairlines
/// - `CHROME_SEAM_ALPHA`: structural panel / tabbar / sidebar seams
/// - `CONTROL_BORDER_ALPHA`: whisper silhouette on soft-fill controls
pub const HAIRLINE_DIVIDER_ALPHA: u32 = 0x2e;
pub const CHROME_SEAM_ALPHA: u32 = 0x45;
pub const CONTROL_BORDER_ALPHA: u32 = 0x4d;
pub const CONTROL_HOVER_BORDER_ALPHA: u32 = 0x80;

pub fn hairline_divider_color(tokens: &ThemeTokens, has_background: bool) -> Rgba {
    let alpha = if has_background {
        0x1c
    } else {
        HAIRLINE_DIVIDER_ALPHA
    };
    color_with_alpha(tokens.ui.border, alpha)
}

pub fn chrome_seam_color(tokens: &ThemeTokens, has_background: bool) -> Rgba {
    let alpha = if has_background {
        0x20
    } else {
        CHROME_SEAM_ALPHA
    };
    color_with_alpha(tokens.ui.border, alpha)
}

pub fn control_border_color(tokens: &ThemeTokens) -> Rgba {
    color_with_alpha(tokens.ui.border, CONTROL_BORDER_ALPHA)
}

pub fn control_hover_border_color(tokens: &ThemeTokens) -> Rgba {
    color_with_alpha(tokens.ui.border_strong, CONTROL_HOVER_BORDER_ALPHA)
}

/// Crisp outer border for Modern floating menus, select popovers, and model pickers.
pub fn modern_popover_border_color(tokens: &ThemeTokens) -> Rgba {
    if tokens.ui.is_light() {
        color_with_alpha(tokens.ui.border_strong, 0x66)
    } else {
        rgba(0xffffff24)
    }
}

/// Subtle tactile elevation for Modern raised controls (select triggers and
/// elevated control buttons): crisp top specular rim plus a whisper contact shadow.
pub fn modern_control_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    if tokens.ui.is_light() {
        vec![
            BoxShadow {
                color: rgba(0xffffffe0).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
            BoxShadow {
                color: rgba(0x00000010).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(2.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: rgba(0x0000000a).into(),
                offset: point(px(0.0), px(0.5)),
                blur_radius: px(0.5),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: rgba(0xffffff16).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
            BoxShadow {
                color: rgba(0x00000038).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }
}

/// Top specular highlight + soft lift for Modern primary/destructive CTA buttons.
pub fn modern_primary_button_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: rgba(if tokens.ui.is_light() {
                0xffffff38
            } else {
                0xffffff24
            })
            .into(),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.0),
            inset: true,
        },
        BoxShadow {
            color: rgba(if tokens.ui.is_light() {
                0x0000001c
            } else {
                0x00000048
            })
            .into(),
            offset: point(px(0.0), px(1.5)),
            blur_radius: px(4.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// Recessed field shadow for Modern text inputs and segmented control tracks,
/// plus a gentle accent focus halo when the field is actively focused.
pub fn modern_input_shadow(tokens: &ThemeTokens, focused: bool) -> Vec<BoxShadow> {
    let mut shadows = vec![BoxShadow {
        color: rgba(if tokens.ui.is_light() {
            0x0000000d
        } else {
            0x00000038
        })
        .into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.0),
        spread_radius: px(0.0),
        inset: true,
    }];
    if focused {
        shadows.push(BoxShadow {
            color: color_with_alpha(
                tokens.ui.accent,
                if tokens.ui.is_light() { 0x33 } else { 0x45 },
            )
            .into(),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(2.5),
            inset: false,
        });
    }
    shadows
}

/// Soft ink-tinted fill for routine controls (select triggers, secondary/field
/// buttons, segmented tracks). Using foreground ink at low alpha lifts subtly
/// above any card or panel surface and stays exempt from `TabSurface` clamping.
pub fn control_soft_fill_color(tokens: &ThemeTokens) -> Rgba {
    let alpha = if tokens.ui.is_light() { 0x0e } else { 0x10 };
    color_with_alpha(tokens.ui.text, alpha)
}

pub fn control_soft_hover_color(tokens: &ThemeTokens) -> Rgba {
    let alpha = if tokens.ui.is_light() { 0x17 } else { 0x1a };
    color_with_alpha(tokens.ui.text, alpha)
}

/// Recessed field fill for editable text inputs: subtle dark ink wash on
/// light themes and pure-black scrim on dark themes so `TabSurface` panel tint
/// clamping never turns inputs transparent beside `control_soft_fill_color`.
pub fn control_field_fill_color(tokens: &ThemeTokens) -> Rgba {
    if tokens.ui.is_light() {
        color_with_alpha(tokens.ui.text, 0x0d)
    } else {
        rgba(0x00000038)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterialRole {
    StickyHeader,
    Popover,
    Dialog,
}

/// Only overlapping surfaces sample the framebuffer; fixed panels retain their cached wallpaper.
pub fn material_surface(tokens: &ThemeTokens, surface: Div, role: MaterialRole) -> Div {
    // StickyHeader sits directly over scrolling transcript lines inside an already-styled
    // sidebar; keep it solidly opaque with no backdrop blur pass so scrolled text stays
    // cleanly occluded without triggering an extra framebuffer blur pass.
    if role == MaterialRole::StickyHeader {
        return surface.bg(rgb(tokens.ui.bg));
    }
    // Floating overlays sit over arbitrary UI text rather than just the
    // wallpaper, so keep a minimum tint even when the user lowers background
    // surface opacity toward 0%.
    const FLOATING_OVERLAY_MIN_ALPHA: f32 = 0.72;
    if crate::modal::in_app_frosted_glass_enabled() {
        let glass_opacity = crate::modal::in_app_frosted_glass_opacity();
        let (color, opacity, blur) = match role {
            MaterialRole::StickyHeader => unreachable!(),
            MaterialRole::Popover => (
                tokens.ui.bg_elevated,
                (glass_opacity + 0.12).clamp(0.12, 1.0),
                16.0,
            ),
            MaterialRole::Dialog => (
                tokens.ui.bg_elevated,
                (glass_opacity + 0.12).clamp(0.12, 1.0),
                16.0,
            ),
        };
        if let Some(radius) = crate::modal::in_app_frosted_glass_blur(blur) {
            return surface
                .backdrop_blur(radius)
                .bg(rgba((color << 8) | (opacity * 255.0).round() as u32));
        }
        if crate::modal::backdrop_blur_allowed() {
            return surface.bg(rgba((color << 8) | (opacity * 255.0).round() as u32));
        }
        return surface.bg(rgb(color));
    }
    let (color, opacity, blur) = match role {
        MaterialRole::StickyHeader => unreachable!(),
        MaterialRole::Popover => (
            tokens.ui.bg_elevated,
            tokens
                .metrics
                .panel_vibrancy_alpha
                .max(FLOATING_OVERLAY_MIN_ALPHA),
            12.0,
        ),
        // The modal backdrop already blurs the window. A second pass inside the dialog
        // would compound both its tint and the cost of sampling the framebuffer.
        MaterialRole::Dialog => (
            tokens.ui.bg_elevated,
            tokens
                .metrics
                .panel_vibrancy_alpha
                .max(FLOATING_OVERLAY_MIN_ALPHA),
            0.0,
        ),
    };
    if crate::modal::backdrop_blur_allowed() {
        surface
            .when(blur > 0.0, |surface| surface.backdrop_blur(px(blur)))
            .bg(rgba((color << 8) | (opacity * 255.0).round() as u32))
    } else {
        // A translucent fallback would reveal sharp content underneath floating text.
        surface.bg(rgb(color))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ThemeElevationSpec {
    panel_border_alpha: u32,
    card_border_alpha: u32,
    card_near_shadow_alpha: u32,
    card_far_shadow_alpha: u32,
    overlay_near_shadow_alpha: u32,
    overlay_far_shadow_alpha: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceKind {
    Panel,
    ElevatedPopover,
    InsetGroup,
    EntityRow,
    Inspector,
    TerminalOverlay,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfacePadding {
    None,
    Compact,
    Normal,
    Spacious,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceOptions {
    pub kind: SurfaceKind,
    pub padding: SurfacePadding,
    pub active: bool,
    pub has_background_image: bool,
}

impl SurfaceOptions {
    pub const fn new(kind: SurfaceKind) -> Self {
        Self {
            kind,
            padding: default_surface_padding(kind),
            active: false,
            has_background_image: false,
        }
    }

    pub const fn padding(mut self, padding: SurfacePadding) -> Self {
        self.padding = padding;
        self
    }

    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub const fn has_background_image(mut self, has_background_image: bool) -> Self {
        self.has_background_image = has_background_image;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceChrome {
    pub background: Rgba,
    pub border: Rgba,
    pub bordered: bool,
    pub radius: f32,
    pub padding: f32,
    pub shadow_color: Option<u32>,
}

pub const fn default_surface_padding(kind: SurfaceKind) -> SurfacePadding {
    match kind {
        SurfaceKind::EntityRow => SurfacePadding::Compact,
        SurfaceKind::ElevatedPopover | SurfaceKind::TerminalOverlay => SurfacePadding::Normal,
        SurfaceKind::Panel | SurfaceKind::InsetGroup | SurfaceKind::Inspector => {
            SurfacePadding::Spacious
        }
    }
}

pub fn semantic_surface(tokens: &ThemeTokens, options: SurfaceOptions) -> Div {
    let chrome = surface_chrome(tokens, options);
    let modern = tokens.is_modern_shell();
    let surface = div()
        .rounded(px(chrome.radius))
        .bg(chrome.background)
        .when(chrome.bordered, |surface| {
            surface.border_1().border_color(
                if modern && matches!(options.kind, SurfaceKind::Inspector | SurfaceKind::Panel) {
                    control_border_color(tokens)
                } else {
                    chrome.border
                },
            )
        })
        .when(chrome.padding > 0.0, |surface| {
            surface.p(px(chrome.padding))
        });

    // Semantic surfaces keep old Tauri shadows available, but the caller now
    // chooses by native surface kind instead of by migration history.
    match options.kind {
        SurfaceKind::ElevatedPopover | SurfaceKind::TerminalOverlay => {
            let overlay = material_surface(tokens, surface, MaterialRole::Popover);
            let overlay = if modern {
                overlay.clip_rounded()
            } else {
                overlay
            };
            theme_overlay_surface_shadow(overlay, tokens)
        }
        SurfaceKind::Inspector if modern && !options.has_background_image => {
            surface.shadow(modern_pill_shadow(tokens))
        }
        _ => surface,
    }
}

pub fn surface_chrome(tokens: &ThemeTokens, options: SurfaceOptions) -> SurfaceChrome {
    let theme = tokens.ui;
    let elevation = theme_elevation_spec(tokens);
    let modern = tokens.is_modern_shell();
    let card_radius = if modern {
        tokens.radii.lg.max(14.0)
    } else {
        tokens.radii.lg
    };
    let row_radius = if modern {
        tokens.radii.md.max(8.0)
    } else {
        tokens.radii.md
    };
    let (base, alpha, border_alpha, radius, shadow_color) = match options.kind {
        SurfaceKind::Panel => (
            theme.bg_panel,
            SEMANTIC_SURFACE_PANEL_ALPHA,
            elevation.panel_border_alpha,
            card_radius,
            None,
        ),
        SurfaceKind::ElevatedPopover => (
            theme.bg_elevated,
            SEMANTIC_SURFACE_STRONG_ALPHA,
            elevation
                .card_border_alpha
                .max(SEMANTIC_SURFACE_STRONG_BORDER_ALPHA),
            card_radius,
            Some(theme.bg_elevated),
        ),
        SurfaceKind::InsetGroup => (
            theme.bg_sunken,
            SEMANTIC_SURFACE_INSET_ALPHA,
            elevation.panel_border_alpha,
            row_radius,
            None,
        ),
        SurfaceKind::EntityRow => (
            if options.active {
                theme.bg_active
            } else {
                theme.bg_panel
            },
            if options.active {
                SEMANTIC_SURFACE_ACTIVE_ALPHA
            } else {
                0x00
            },
            0x00,
            row_radius,
            None,
        ),
        SurfaceKind::Inspector => (
            theme.bg_card,
            theme_glass_card_background_alpha(tokens),
            elevation.card_border_alpha,
            card_radius,
            None,
        ),
        SurfaceKind::TerminalOverlay => (
            theme.bg_elevated,
            SEMANTIC_SURFACE_STRONG_ALPHA,
            SEMANTIC_SURFACE_BORDER_ALPHA,
            if modern { card_radius } else { tokens.radii.md },
            Some(theme.bg_elevated),
        ),
    };
    let background = if alpha == 0x00 {
        rgba(0x00000000)
    } else {
        color_for_background(base, options.has_background_image, alpha)
    };
    SurfaceChrome {
        background,
        border: if border_alpha == 0x00 {
            rgba(0x00000000)
        } else {
            color_with_alpha(theme.border, border_alpha)
        },
        bordered: border_alpha != 0x00,
        radius,
        padding: surface_padding_px(tokens, options.padding),
        shadow_color,
    }
}

/// Leave a small part of the sidebar tint budget for inset controls.
pub fn theme_glass_card_background_alpha(tokens: &ThemeTokens) -> u32 {
    ((tokens.metrics.sidebar_vibrancy_alpha - 0.04).clamp(0.0, 1.0) * 255.0).floor() as u32
}

pub fn surface_padding_px(tokens: &ThemeTokens, padding: SurfacePadding) -> f32 {
    match padding {
        SurfacePadding::None => 0.0,
        SurfacePadding::Compact => tokens.spacing.two,
        SurfacePadding::Normal => tokens.spacing.three,
        SurfacePadding::Spacious => tokens.spacing.three * 2.0,
    }
}

pub fn color_with_alpha(color: u32, alpha: u32) -> Rgba {
    rgba((color << 8) | alpha)
}

pub fn color_for_background(color: u32, has_background: bool, background_alpha: u32) -> Rgba {
    if has_background {
        color_with_alpha(color, background_alpha)
    } else {
        rgb(color)
    }
}

pub fn color_for_background_or_alpha(
    color: u32,
    has_background: bool,
    background_alpha: u32,
    plain_alpha: u32,
) -> Rgba {
    if has_background {
        color_with_alpha(color, background_alpha)
    } else {
        color_with_alpha(color, plain_alpha)
    }
}

pub fn color_with_background_scaled_alpha(
    color: u32,
    has_background: bool,
    alpha: u32,
    background_scale_alpha: u32,
) -> Rgba {
    let alpha = if has_background {
        scale_alpha_byte(alpha, background_scale_alpha)
    } else {
        alpha
    };
    color_with_alpha(color, alpha)
}

pub fn scale_alpha_byte(alpha: u32, scale_alpha: u32) -> u32 {
    ((alpha as f32) * (scale_alpha as f32 / 255.0)).round() as u32
}

pub fn tauri_card_surface(
    surface: Div,
    color: u32,
    has_background_image: bool,
    background_alpha: u32,
) -> Div {
    // Tauri maps bg-theme-bg-card through [data-bg-active] to a translucent
    // color-mix and globally adds --theme-card-shadow to every card. GPUI does
    // not currently expose CSS backdrop-filter, so this preserves the source
    // card opacity and elevation contract while leaving real background blur to
    // a renderer primitive.
    surface
        .bg(color_for_background(
            color,
            has_background_image,
            background_alpha,
        ))
        .shadow(tauri_card_shadow(color))
}

pub fn theme_card_surface(
    surface: Div,
    tokens: &ThemeTokens,
    has_background_image: bool,
    background_alpha: u32,
) -> Div {
    // In-plane cards rely on calibrated surface stepping rather than floating drop shadows.
    surface.bg(color_for_background(
        tokens.ui.bg_card,
        has_background_image,
        background_alpha,
    ))
}

pub fn tauri_glass_surface_shadow(surface: Div, color: u32) -> Div {
    // Some Tauri panels keep their own slash-opacity class, but bg-theme-bg-card
    // still receives the shared --theme-card-shadow. This helper lets callers
    // preserve their existing alpha math while sharing the same elevation.
    surface.shadow(tauri_card_shadow(color))
}

pub fn tauri_card_shadow(color: u32) -> Vec<BoxShadow> {
    let (near_alpha, far_alpha) = if color_luma(color) >= TAURI_CARD_LIGHT_LUMA_THRESHOLD {
        (
            TAURI_CARD_LIGHT_SHADOW_1_ALPHA,
            TAURI_CARD_LIGHT_SHADOW_2_ALPHA,
        )
    } else {
        (
            TAURI_CARD_DARK_SHADOW_1_ALPHA,
            TAURI_CARD_DARK_SHADOW_2_ALPHA,
        )
    };
    shadows_with_alpha(near_alpha, far_alpha, 3.0, 12.0, 4.0)
}

pub fn theme_card_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    let elevation = theme_elevation_spec(tokens);
    // Keep card elevation tight and grounded so cards do not float heavily on light canvases.
    shadows_with_alpha(
        elevation.card_near_shadow_alpha,
        elevation.card_far_shadow_alpha,
        2.0,
        6.0,
        2.0,
    )
}

/// Generous corner radius for the Modern inset workspace sheet so its outer
/// silhouette pairs concentrically with floating tab pills and command capsules.
pub const MODERN_WORKSPACE_SHEET_RADIUS: f32 = 20.0;

pub fn modern_workspace_sheet_radius(tokens: &ThemeTokens) -> f32 {
    (tokens.radii.lg + 10.0).max(MODERN_WORKSPACE_SHEET_RADIUS)
}

/// Soft multi-stop float shadow for the Modern workspace sheet so the central
/// canvas clearly lifts off the matte outer chrome in both light and dark themes.
pub fn modern_sheet_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    let light = tokens.ui.is_light();
    let mut shadows = if light {
        shadows_with_alpha(0x1f, 0x18, 4.0, 20.0, 6.0)
    } else {
        shadows_with_alpha(0x66, 0x45, 6.0, 26.0, 8.0)
    };
    if !light {
        shadows.push(BoxShadow {
            color: rgba(0xffffff24).into(),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.0),
            inset: true,
        });
    }
    shadows
}

/// Crisp tactile elevation shadow for Modern active pills (tabs, rail icons,
/// active session rows, and the compact command capsule).
pub fn modern_pill_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    if tokens.ui.is_light() {
        shadows_with_alpha(0x16, 0x0e, 2.0, 8.0, 2.0)
    } else {
        shadows_with_alpha(0x40, 0x26, 3.0, 10.0, 2.0)
    }
}

pub fn theme_overlay_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    let elevation = theme_elevation_spec(tokens);
    let light = tokens.ui.is_light();
    // Floating surfaces combine a crisp top-edge specular rim (`inset`) with
    // soft two-stop elevation shadows so popovers, menus, and dialogs read as
    // crafted glass layers above cards in every palette.
    let mut shadows = shadows_with_alpha(
        elevation.overlay_near_shadow_alpha,
        elevation.overlay_far_shadow_alpha,
        5.0,
        18.0,
        4.0,
    );
    shadows.push(BoxShadow {
        color: rgba(if light { 0xffffffcc } else { 0xffffff1c }).into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(0.0),
        spread_radius: px(0.0),
        inset: true,
    });
    shadows
}

/// Overlay shadow calibrated from a surface background RGB hex when full
/// `ThemeTokens` are not held by a lightweight popup or drag preview.
pub fn theme_overlay_shadow_for_color(color: u32) -> Vec<BoxShadow> {
    let (near_alpha, far_alpha) = if color_luma(color) >= TAURI_CARD_LIGHT_LUMA_THRESHOLD {
        (0x18, 0x10)
    } else {
        (0x52, 0x34)
    };
    shadows_with_alpha(near_alpha, far_alpha, 5.0, 18.0, 4.0)
}

/// Overlay shadow calibrated from an `Rgba` surface fill (e.g. drag previews).
pub fn theme_overlay_shadow_for_rgba(color: Rgba) -> Vec<BoxShadow> {
    let luma = color.r * 0.2126 + color.g * 0.7152 + color.b * 0.0722;
    let (near_alpha, far_alpha) = if luma >= TAURI_CARD_LIGHT_LUMA_THRESHOLD {
        (0x18, 0x10)
    } else {
        (0x52, 0x34)
    };
    shadows_with_alpha(near_alpha, far_alpha, 5.0, 18.0, 4.0)
}

pub fn theme_card_surface_shadow(surface: Div, tokens: &ThemeTokens) -> Div {
    surface.shadow(theme_card_shadow(tokens))
}

pub fn theme_overlay_surface_shadow(surface: Div, tokens: &ThemeTokens) -> Div {
    surface.shadow(theme_overlay_shadow(tokens))
}

fn shadows_with_alpha(
    near_alpha: u32,
    far_alpha: u32,
    near_blur: f32,
    far_blur: f32,
    far_offset_y: f32,
) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: rgba(near_alpha).into(),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(near_blur),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: rgba(far_alpha).into(),
            offset: point(px(0.0), px(far_offset_y)),
            blur_radius: px(far_blur),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

fn theme_elevation_spec(tokens: &ThemeTokens) -> ThemeElevationSpec {
    let ui = tokens.ui;
    let card_separation = (color_luma(ui.bg_card) - color_luma(ui.bg)).abs();
    let panel_separation = (color_luma(ui.bg_panel) - color_luma(ui.bg)).abs();
    let light = color_luma(ui.bg) >= TAURI_CARD_LIGHT_LUMA_THRESHOLD;

    let (card_border_alpha, panel_border_alpha) = if light {
        if card_separation < LOW_SURFACE_SEPARATION {
            (0x48, 0x3d)
        } else if card_separation < MEDIUM_SURFACE_SEPARATION {
            (0x3d, 0x33)
        } else {
            (0x33, 0x29)
        }
    } else if card_separation < LOW_SURFACE_SEPARATION {
        (0x8c, 0x70)
    } else if card_separation < MEDIUM_SURFACE_SEPARATION {
        (0x73, 0x5c)
    } else {
        (0x5c, 0x48)
    };
    let panel_border_alpha = if !light && panel_separation < LOW_SURFACE_SEPARATION {
        panel_border_alpha.max(0x66)
    } else {
        panel_border_alpha
    };
    let (card_near, card_far) = if light {
        (0x0d, 0x06)
    } else if card_separation < LOW_SURFACE_SEPARATION {
        (0x52, 0x30)
    } else {
        (0x3d, 0x24)
    };

    let (overlay_near, overlay_far) = if light {
        // Keep floating shadows crisp and airy on light canvases instead of muddy dark halos.
        (0x18, 0x10)
    } else {
        ((card_near + 0x14).min(0x66), (card_far + 0x10).min(0x40))
    };

    ThemeElevationSpec {
        panel_border_alpha,
        card_border_alpha,
        card_near_shadow_alpha: card_near,
        card_far_shadow_alpha: card_far,
        overlay_near_shadow_alpha: overlay_near,
        overlay_far_shadow_alpha: overlay_far,
    }
}

fn color_luma(color: u32) -> f32 {
    let red = ((color >> 16) & 0xff) as f32 / 255.0;
    let green = ((color >> 8) & 0xff) as f32 / 255.0;
    let blue = (color & 0xff) as f32 / 255.0;
    red * 0.2126 + green * 0.7152 + blue * 0.0722
}
