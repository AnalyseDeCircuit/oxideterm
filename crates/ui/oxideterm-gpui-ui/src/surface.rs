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

/// Main canvas tint for in-app frosted glass: ~5% more opaque than docked sidebars
/// so center background gaps match sidebar frosted density instead of looking clear.
pub fn in_app_frosted_glass_canvas_background(tokens: &ThemeTokens) -> Rgba {
    let opacity = (crate::modal::in_app_frosted_glass_opacity() + 0.05).clamp(0.0, 1.0);
    color_with_alpha(tokens.ui.bg, (opacity * 255.0).round() as u32)
}

fn frosted_glass_card_budget_limit(base_opacity: f32, target_opacity: f32) -> f32 {
    let base = base_opacity.clamp(0.0, 1.0);
    // TabSurface.limit caps card fills, so 0 would erase cards once the canvas is opaque.
    if base >= 0.999 {
        return 1.0;
    }
    ((target_opacity.clamp(0.0, 1.0) - base) / (1.0 - base)).clamp(0.0, 1.0)
}

const GLASS_CANVAS_TINT_STEP: f32 = 0.05;
const GLASS_CARD_STEP_OVER_CANVAS: f32 = 0.05;
const GLASS_CONTEXT_CARD_STEP: f32 = 0.10;

fn glass_budget_colors(tokens: &ThemeTokens) -> Vec<gpui::Hsla> {
    [
        tokens.ui.bg,
        tokens.ui.bg_panel,
        tokens.ui.bg_card,
        tokens.ui.bg_elevated,
        tokens.ui.bg_sunken,
        tokens.ui.bg_secondary,
    ]
    .into_iter()
    .map(|color| rgb(color).into())
    .collect()
}

fn frosted_glass_tab_budget(tokens: &ThemeTokens, limit: f32, content: AnyElement) -> AnyElement {
    TabSurface {
        content,
        limit: (limit.clamp(0.0, 1.0) * 255.0).round() / 255.0,
        colors: Some(glass_budget_colors(tokens)),
        hover: Some((rgb(tokens.ui.bg_hover).into(), TAB_HOVER_MAX_ALPHA)),
    }
    .into_any_element()
}

/// Budget over the workbench canvas tint so cards reach (canvas + step) effective
/// opacity over backdrop without painting a second base tint or blur pass.
pub fn frosted_glass_page_surface(tokens: &ThemeTokens, content: AnyElement) -> AnyElement {
    let base_opacity =
        (crate::modal::in_app_frosted_glass_opacity() + GLASS_CANVAS_TINT_STEP).clamp(0.0, 1.0);
    let target_opacity = base_opacity + GLASS_CARD_STEP_OVER_CANVAS;
    let limit = frosted_glass_card_budget_limit(base_opacity, target_opacity);
    frosted_glass_tab_budget(tokens, limit, content)
}

/// Budget for docked context regions that paint their own base tint inside.
pub fn frosted_glass_context_budget(tokens: &ThemeTokens, content: AnyElement) -> AnyElement {
    let limit = crate::modal::in_app_frosted_glass_opacity() + GLASS_CONTEXT_CARD_STEP;
    frosted_glass_tab_budget(tokens, limit, content)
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
            .into_iter()
            .map(|color| rgb(color).into())
            .collect(),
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
    colors: Option<Vec<gpui::Hsla>>,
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

/// Whisper contact elevation for Modern raised controls (select triggers and
/// elevated control buttons) without hard inset highlight artifacts.
pub fn modern_control_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba(if tokens.ui.is_light() {
            0x0000000a
        } else {
            0x00000022
        })
        .into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// Subtle grounded lift for Modern primary/destructive CTA buttons.
pub fn modern_primary_button_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba(if tokens.ui.is_light() {
            0x00000014
        } else {
            0x0000002c
        })
        .into(),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(3.0),
        spread_radius: px(0.0),
        inset: false,
    }]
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
            MaterialRole::Popover => {
                if cfg!(target_os = "macos") {
                    (tokens.ui.bg_elevated, glass_opacity, 16.0)
                } else {
                    (
                        tokens.ui.bg_elevated,
                        (glass_opacity + 0.12).clamp(0.12, 1.0),
                        16.0,
                    )
                }
            }
            MaterialRole::Dialog => {
                if cfg!(target_os = "macos") {
                    // The modal scrim blurs the window backdrop on macOS; keep the card to its tint.
                    (tokens.ui.bg_elevated, glass_opacity, 0.0)
                } else {
                    (
                        tokens.ui.bg_elevated,
                        (glass_opacity + 0.12).clamp(0.12, 1.0),
                        16.0,
                    )
                }
            }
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
    // Flat in-plane cards rely on surface stepping and hairline borders rather
    // than drop shadows.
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
        _ => surface,
    }
}

pub fn surface_chrome(tokens: &ThemeTokens, options: SurfaceOptions) -> SurfaceChrome {
    let theme = tokens.ui;
    let elevation = theme_elevation_spec(tokens);
    let modern = tokens.is_modern_shell();
    let card_radius = if modern {
        tokens.radii.lg
    } else {
        tokens.radii.lg
    };
    let row_radius = if modern {
        tokens.radii.md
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

/// Crisp corner radius for the Modern inset workspace sheet so corners stay
/// refined without biting into dense terminal, SFTP, or IDE edge content.
pub const MODERN_WORKSPACE_SHEET_RADIUS: f32 = 12.0;

pub fn modern_workspace_sheet_radius(tokens: &ThemeTokens) -> f32 {
    tokens
        .radii
        .modern_scaled(MODERN_WORKSPACE_SHEET_RADIUS, 20.0)
}

/// Tight, airy elevation for the Modern workspace sheet whose blur footprint
/// fits cleanly inside the outer gutter without getting clipped by `overflow_hidden`.
pub fn modern_sheet_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    if tokens.ui.is_light() {
        shadows_with_alpha(0x0d, 0x09, 2.0, 5.0, 2.0)
    } else {
        shadows_with_alpha(0x28, 0x18, 2.0, 5.0, 2.0)
    }
}

/// Tight micro-elevation shadow for Modern active pills (tabs, rail icons,
/// active sidebar rows, and segmented thumbs) that stays within compact paddings.
pub fn modern_pill_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    if tokens.ui.is_light() {
        vec![
            BoxShadow {
                color: rgba(0x0000000f).into(),
                offset: point(px(0.0), px(0.5)),
                blur_radius: px(1.5),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: rgba(0x00000008).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: rgba(0x00000024).into(),
                offset: point(px(0.0), px(0.5)),
                blur_radius: px(1.5),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: rgba(0x00000014).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }
}

pub fn theme_overlay_shadow(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    let elevation = theme_elevation_spec(tokens);
    let light = tokens.ui.is_light();
    // Clean, airy two-stop floating shadow without hard 0px-blur inset bars.
    let (near_alpha, far_alpha) = if light {
        (0x0e, 0x12)
    } else {
        (
            elevation.overlay_near_shadow_alpha.min(0x38),
            elevation.overlay_far_shadow_alpha.min(0x2a),
        )
    };
    vec![
        BoxShadow {
            color: rgba(near_alpha).into(),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: rgba(far_alpha).into(),
            offset: point(px(0.0), px(8.0)),
            blur_radius: px(20.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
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

#[cfg(test)]
mod frosted_budget_tests {
    use super::frosted_glass_card_budget_limit;

    #[test]
    fn card_budget_limit_reaches_target_without_erasing_cards() {
        let limit = frosted_glass_card_budget_limit(0.75, 0.80);
        let effective = 0.75 + (1.0 - 0.75) * limit;
        assert!((effective - 0.80).abs() < 1e-4, "effective={effective}");

        assert_eq!(frosted_glass_card_budget_limit(1.0, 1.05), 1.0);
        assert_eq!(frosted_glass_card_budget_limit(0.95 + 0.05, 1.05), 1.0);
    }
}
