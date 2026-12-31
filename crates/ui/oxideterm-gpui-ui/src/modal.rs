use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Rgba, Styled,
    div, prelude::FluentBuilder, px, relative, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const TW_BLACK: u32 = 0x000000;
const DIALOG_BACKDROP_ALPHA: u32 = 0x59; // Softened modal scrim (~35% black) so underlying workspace stays legible.
const COMMAND_PALETTE_BACKDROP_ALPHA: u32 = 0x66; // Tauri CommandPalette overlayClassName bg-black/40.
const QUICKLOOK_BACKDROP_ALPHA: u32 = 0xcc; // Tauri QuickLook bg-black/80.
const TRANSPARENT_BACKDROP_ALPHA: u32 = 0x00; // Radix popover outside-hit-test layer.
const TAILWIND_BACKDROP_BLUR_SM_PX: f32 = 4.0; // Tailwind backdrop-blur-sm.
const IN_APP_SCRIM_BLUR_BASE_PX: f32 = 16.0;
const GPUI_BORDER_1_WIDTH: f32 = 1.0; // GPUI border_1() occupies one logical pixel inside rounded shells.
const GPUI_EDGE_CHILD_OVERDRAW_PX: f32 = 1.0; // Covers GPUI's rectangular overflow mask edge.
static TAURI_BACKDROP_BLUR_ALLOWED: AtomicBool = AtomicBool::new(true);
static IN_APP_FROSTED_GLASS_ENABLED: AtomicBool = AtomicBool::new(false);
static IN_APP_FROSTED_GLASS_OPACITY_BITS: AtomicU32 = AtomicU32::new(0.78_f32.to_bits());
static IN_APP_BLUR_SCALE_BITS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

// Tauri/Radix portals use z-50 for dialog/select/popover surfaces; GPUI uses
// deferred priority instead of CSS stacking, so keep the source z-index value
// named and centralized for every migrated floating layer.
pub const MODAL_KEY_CONTEXT: &str = "Modal";
pub const TAURI_POPOVER_LAYER_PRIORITY: usize = 50;
pub const TAURI_SELECT_LAYER_PRIORITY: usize = 50;
// Tauri TooltipContent uses z-[9999], intentionally above normal portals.
pub const TAURI_TOOLTIP_LAYER_PRIORITY: usize = 9_999;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TauriBackdropRole {
    Dialog,
    CommandPalette,
    QuickLook,
    Popover,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayDismissPolicy {
    ProtectedDialog,
    DismissibleDialog,
    ProtectedCommandPalette,
    DismissibleCommandPalette,
    DismissibleQuickLook,
    DismissiblePopover,
}

impl OverlayDismissPolicy {
    pub fn backdrop_role(self) -> TauriBackdropRole {
        match self {
            Self::ProtectedDialog | Self::DismissibleDialog => TauriBackdropRole::Dialog,
            Self::ProtectedCommandPalette | Self::DismissibleCommandPalette => {
                TauriBackdropRole::CommandPalette
            }
            Self::DismissibleQuickLook => TauriBackdropRole::QuickLook,
            Self::DismissiblePopover => TauriBackdropRole::Popover,
        }
    }

    pub fn dismisses_on_outside_pointer(self) -> bool {
        // Protected auth/editor states still need the modal event island, but
        // outside pointer-down must not silently cancel them unless the Tauri
        // source proves that behavior for that exact dialog.
        !matches!(self, Self::ProtectedDialog | Self::ProtectedCommandPalette)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TauriBackdropEffect {
    pub color: Rgba,
    pub blur_px: Option<f32>,
}

pub fn set_tauri_backdrop_blur_allowed(allowed: bool) {
    // Native render-profile changes are global app appearance state, the same
    // way Tauri writes data-frosted/data-animation attributes on the root.
    TAURI_BACKDROP_BLUR_ALLOWED.store(allowed, Ordering::Relaxed);
}

pub fn set_in_app_frosted_glass_state(enabled: bool, opacity: f32, blur_strength: f32) {
    let clamped = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        0.78
    };
    IN_APP_FROSTED_GLASS_ENABLED.store(enabled, Ordering::Relaxed);
    IN_APP_FROSTED_GLASS_OPACITY_BITS.store(clamped.to_bits(), Ordering::Relaxed);
    // At the midpoint every surface keeps its original logical-pixel radius.
    let scale = if blur_strength.is_finite() {
        2.0 * blur_strength.clamp(0.0, 1.0)
    } else {
        1.0
    };
    IN_APP_BLUR_SCALE_BITS.store(scale.to_bits(), Ordering::Relaxed);
}

pub fn in_app_frosted_glass_enabled() -> bool {
    IN_APP_FROSTED_GLASS_ENABLED.load(Ordering::Relaxed)
}

pub fn in_app_frosted_glass_opacity() -> f32 {
    f32::from_bits(IN_APP_FROSTED_GLASS_OPACITY_BITS.load(Ordering::Relaxed)).clamp(0.0, 1.0)
}

fn scaled_glass_blur(base_px: f32) -> Option<f32> {
    let radius = base_px * f32::from_bits(IN_APP_BLUR_SCALE_BITS.load(Ordering::Relaxed));
    (radius > 0.0).then_some(radius)
}

/// An opaque fill hides its backdrop. Zero strength keeps the tint but skips the GPU filter.
pub fn in_app_frosted_glass_blur(base_px: f32) -> Option<gpui::Pixels> {
    if !backdrop_blur_allowed()
        || !in_app_frosted_glass_enabled()
        || in_app_frosted_glass_opacity() >= 0.999
    {
        return None;
    }
    scaled_glass_blur(base_px).map(px)
}

pub fn backdrop_blur_allowed() -> bool {
    TAURI_BACKDROP_BLUR_ALLOWED.load(Ordering::Relaxed)
}

pub fn backdrop_source_effect(role: TauriBackdropRole) -> TauriBackdropEffect {
    let blur_px = match role {
        // Tauri DialogOverlay always includes linuxBackdropBlurClass("backdrop-blur-sm");
        // CommandPalette only overrides the overlay color, and QuickLook has its own
        // fixed overlay that also keeps the same blur class.
        TauriBackdropRole::Dialog
        | TauriBackdropRole::CommandPalette
        | TauriBackdropRole::QuickLook => Some(TAILWIND_BACKDROP_BLUR_SM_PX),
        TauriBackdropRole::Popover => None,
    };
    TauriBackdropEffect {
        color: backdrop_color(role),
        blur_px,
    }
}

pub fn backdrop_effect_with_blur_allowed(
    role: TauriBackdropRole,
    blur_allowed: bool,
) -> TauriBackdropEffect {
    let mut effect = backdrop_source_effect(role);
    if !blur_allowed {
        effect.blur_px = None;
    } else if in_app_frosted_glass_enabled() {
        if cfg!(target_os = "macos") {
            // The modal scrim owns backdrop blur so blur strength controls the dialog
            // backdrop instead of hiding a second blur pass under the card's tint.
            effect.blur_px = if role != TauriBackdropRole::Popover {
                scaled_glass_blur(IN_APP_SCRIM_BLUR_BASE_PX)
            } else {
                None
            };
        } else {
            effect.blur_px =
                if role == TauriBackdropRole::Dialog && in_app_frosted_glass_opacity() < 0.999 {
                    None
                } else {
                    effect.blur_px.and_then(scaled_glass_blur)
                };
        }
    }
    effect
}

pub fn backdrop_effect(role: TauriBackdropRole) -> TauriBackdropEffect {
    backdrop_effect_with_blur_allowed(role, backdrop_blur_allowed())
}

pub fn backdrop_color(role: TauriBackdropRole) -> Rgba {
    let alpha = match role {
        TauriBackdropRole::Dialog => DIALOG_BACKDROP_ALPHA,
        TauriBackdropRole::CommandPalette => COMMAND_PALETTE_BACKDROP_ALPHA,
        TauriBackdropRole::QuickLook => QUICKLOOK_BACKDROP_ALPHA,
        TauriBackdropRole::Popover => TRANSPARENT_BACKDROP_ALPHA,
    };
    rgba((TW_BLACK << 8) | alpha)
}

pub fn dialog_backdrop_color() -> Rgba {
    backdrop_color(TauriBackdropRole::Dialog)
}

pub fn quicklook_backdrop_color() -> Rgba {
    backdrop_color(TauriBackdropRole::QuickLook)
}

pub fn modal_overlay(tokens: &ThemeTokens, dialog: impl IntoElement) -> AnyElement {
    dialog_overlay(tokens, dialog)
}

pub fn modal_backdrop(backdrop: Rgba) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(backdrop)
        .occlude()
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

pub fn dialog_backdrop() -> Div {
    // Radix DialogOverlay is modal: pointer and wheel events cannot fall through
    // to the background surface while the dialog is open.
    modal_backdrop_for_policy(OverlayDismissPolicy::ProtectedDialog)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn modal_backdrop_for_policy(policy: OverlayDismissPolicy) -> Div {
    let effect = backdrop_effect(policy.backdrop_role());
    // Tauri paints these top-layer overlays with CSS backdrop-filter, which
    // samples the already-rendered app behind the element. GPUI now receives an
    // order-aware backdrop primitive here; backends without framebuffer sampling
    // still fallback to the source overlay color.
    match effect.blur_px {
        Some(blur_px) => modal_backdrop_with_effect(effect.color, blur_px),
        None => modal_backdrop(effect.color),
    }
}

pub fn staged_overlay_root() -> Div {
    modal_backdrop(rgba(TW_BLACK << 8 | TRANSPARENT_BACKDROP_ALPHA))
}

pub fn staged_overlay_scrim(
    tokens: &ThemeTokens,
    id: impl Into<gpui::ElementId>,
    role: TauriBackdropRole,
    visible: bool,
) -> AnyElement {
    let effect = backdrop_effect(role);
    let mut scrim = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .bg(effect.color);
    if let Some(blur_px) = effect.blur_px {
        scrim = scrim.backdrop_blur(px(blur_px));
    }
    crate::motion::fade(
        tokens,
        id,
        scrim,
        crate::motion::MotionDuration::Micro,
        visible,
    )
}

fn modal_backdrop_with_effect(backdrop: Rgba, blur_px: f32) -> Div {
    modal_backdrop(backdrop).backdrop_blur(px(blur_px))
}

fn dismissible_modal_backdrop(policy: OverlayDismissPolicy) -> Div {
    // Tauri shadcn/Radix Dialog keeps the overlay modal, but pointer-down on
    // the overlay itself drives onOpenChange(false). Callers attach their close
    // callback here and stop propagation on the dialog content.
    debug_assert!(policy.dismisses_on_outside_pointer());
    modal_backdrop_for_policy(policy)
}

pub fn dismissible_dialog_backdrop() -> Div {
    dismissible_modal_backdrop(OverlayDismissPolicy::DismissibleDialog)
}

pub fn command_palette_backdrop() -> Div {
    // Tauri CommandPalette overrides DialogOverlay with overlayClassName
    // "bg-black/40"; keep that as a named top-layer role instead of letting
    // feature code hand-pick a translucent black.
    modal_backdrop_for_policy(OverlayDismissPolicy::ProtectedCommandPalette)
}

pub fn dismissible_command_palette_backdrop() -> Div {
    // Same outside-dismiss contract as Radix Dialog, but with CommandPalette's
    // lighter overlayClassName rather than the default DialogOverlay color.
    dismissible_modal_backdrop(OverlayDismissPolicy::DismissibleCommandPalette)
}

pub fn quicklook_backdrop() -> Div {
    // Tauri QuickLook uses bg-black/80 with the same backdrop-blur-sm class as
    // DialogOverlay; left-clicking the backdrop itself closes the preview.
    dismissible_modal_backdrop(OverlayDismissPolicy::DismissibleQuickLook)
}

pub fn popover_backdrop() -> Div {
    // Radix popovers/context menus dismiss on outside pointer activity while
    // their portal content remains interactive.
    let role = OverlayDismissPolicy::DismissiblePopover.backdrop_role();
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .bg(backdrop_color(role))
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

pub fn viewport_popover_backdrop(viewport: gpui::Size<gpui::Pixels>) -> Div {
    // Deferred window-anchored overlays lay out against their mount parent
    // before moving to window origin, so `absolute().inset_0()` would stay
    // clipped to narrow sidebars. Size the backdrop explicitly to the viewport
    // so outside pointer and wheel input is occluded across the entire window.
    let role = OverlayDismissPolicy::DismissiblePopover.backdrop_role();
    div()
        .relative()
        .w(viewport.width)
        .h(viewport.height)
        .bg(backdrop_color(role))
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

pub fn overlay_content_boundary<E>(content: E) -> E
where
    E: InteractiveElement,
{
    // Browser/Radix overlay content is an event island: pointer and wheel input
    // inside the panel must not bubble to the outside-dismiss layer or pass
    // through to sibling panes (such as a terminal) behind it.
    content
        .occlude()
        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

pub fn staged_dialog_overlay(
    tokens: &ThemeTokens,
    id: impl Into<gpui::ElementId>,
    role: TauriBackdropRole,
    root: Div,
    card: Div,
    offset_y: f32,
    tier: crate::motion::MotionDuration,
    visible: bool,
) -> AnyElement {
    let id = id.into();
    root.child(staged_overlay_scrim(
        tokens,
        (id.clone(), "scrim"),
        role,
        visible,
    ))
    .child(crate::motion::zoom_fade_y(
        tokens,
        (id, "card"),
        card,
        offset_y,
        0.965,
        gpui::point(0.5, 0.5),
        tier,
        visible,
    ))
    .into_any_element()
}

pub fn dialog_enter(
    tokens: &ThemeTokens,
    id: impl Into<gpui::ElementId>,
    card: impl IntoElement,
) -> AnyElement {
    crate::motion::zoom_fade_y(
        tokens,
        id,
        // Constrain the animated wrapper to the backdrop viewport so tall modals
        // with internal scroll regions shrink and scroll instead of overflowing.
        div()
            .max_w(relative(0.94))
            .max_h(relative(0.90))
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(card),
        8.0,
        0.965,
        gpui::point(0.5, 0.5),
        crate::motion::MotionDuration::Control,
        true,
    )
}

pub fn dialog_overlay(tokens: &ThemeTokens, dialog: impl IntoElement) -> AnyElement {
    staged_dialog_overlay(
        tokens,
        "dialog-content",
        TauriBackdropRole::Dialog,
        staged_overlay_root().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
        div().child(dialog),
        8.0,
        crate::motion::MotionDuration::Control,
        true,
    )
}

pub fn modal_container(tokens: &ThemeTokens) -> Div {
    dialog_content(tokens)
}

pub fn rounded_shell_child_radius(radius: f32) -> f32 {
    // Browser border-radius clips child backgrounds through the border box.
    // GPUI 0.2.2 only applies a rectangular overflow mask, so edge children
    // need a one-pixel inner overdraw to avoid parent-color seams at corners.
    (radius - GPUI_BORDER_1_WIDTH - GPUI_EDGE_CHILD_OVERDRAW_PX).max(0.0)
}

pub fn dialog_content(tokens: &ThemeTokens) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let radius = if modern {
        tokens.radii.modern_modal()
    } else {
        tokens.radii.lg
    };
    let border = if modern {
        if theme.is_light() {
            rgba(0x0f172a1c)
        } else {
            rgba(0xffffff22)
        }
    } else {
        rgba((theme.border << 8) | 0xb3)
    };
    let content =
        crate::surface::material_surface(tokens, div(), crate::surface::MaterialRole::Dialog)
            .w(px(tokens.metrics.modal_width))
            .rounded(px(radius))
            .overflow_hidden()
            .border_1()
            .border_color(border);
    let content = if modern {
        content.clip_rounded()
    } else {
        content
    };
    crate::surface::theme_overlay_surface_shadow(content, tokens)
}

pub fn modal_header(tokens: &ThemeTokens, title: String, subtitle: String) -> AnyElement {
    dialog_header(tokens)
        .child(dialog_title(tokens, title))
        .child(dialog_description(tokens, subtitle))
        .into_any_element()
}

pub fn dialog_header(tokens: &ThemeTokens) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let radius = if modern {
        tokens.radii.modern_modal()
    } else {
        tokens.radii.lg
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .justify_center()
        .px(px(tokens.metrics.modal_header_padding_x))
        .py(px(tokens.metrics.modal_header_padding_y))
        // Tauri DialogContent uses rounded + overflow-hidden; GPUI edge
        // children need matching corners so painted header backgrounds cannot
        // show rectangular pixels outside the shell radius.
        .rounded_t(px(rounded_shell_child_radius(radius)))
        .when(!modern, |header| {
            header.bg(rgba((theme.bg_panel << 8) | 0x26))
        })
        .border_b_1()
        .border_color(if modern {
            crate::surface::hairline_divider_color(tokens, false)
        } else {
            rgba((theme.border << 8) | 0x80)
        })
}

pub fn dialog_title(tokens: &ThemeTokens, title: String) -> Div {
    div()
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .line_height(px((tokens.metrics.ui_text_sm * 1.35).round()))
        .text_color(rgb(tokens.ui.text_heading))
        .child(title)
}

pub fn dialog_description(tokens: &ThemeTokens, description: String) -> Div {
    div()
        .mt(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .text_color(rgb(tokens.ui.text_muted))
        .child(description)
}

pub fn modal_body(tokens: &ThemeTokens) -> Div {
    div()
        .p(px(tokens.metrics.modal_body_padding))
        .flex()
        .flex_col()
        .gap(px(tokens.metrics.modal_body_gap))
}

pub fn modal_footer(tokens: &ThemeTokens) -> Div {
    dialog_footer(tokens)
}

pub fn dialog_footer(tokens: &ThemeTokens) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let radius = if modern {
        tokens.radii.modern_modal()
    } else {
        tokens.radii.lg
    };
    div()
        .h(px(tokens.metrics.modal_footer_height))
        .px(px(tokens.metrics.modal_footer_padding_x))
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2()
        .border_t_1()
        .border_color(if modern {
            crate::surface::hairline_divider_color(tokens, false)
        } else {
            rgba((theme.border << 8) | 0x80)
        })
        // Mirrors browser clipping for the footer background at the bottom
        // edge of shared DialogContent surfaces.
        .rounded_b(px(rounded_shell_child_radius(radius)))
        .when(!modern, |footer| {
            footer.bg(rgba((theme.bg_panel << 8) | 0x26))
        })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use gpui::{Render, TestAppContext};

    struct GlassDialogProbe {
        tokens: oxideterm_theme::ThemeTokens,
        has_wallpaper: bool,
    }

    impl Render for GlassDialogProbe {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            let card = dialog_content(&self.tokens).h(px(180.));
            let root = div().relative().size_full();
            let root = if self.has_wallpaper {
                root.child(div().absolute().inset_0().bg(rgb(0x405060)))
            } else {
                root
            };
            root.child(dialog_overlay(&self.tokens, card))
        }
    }

    #[gpui::test]
    fn glass_dialog_backdrop_blur_tracks_strength_and_render_policy(cx: &mut TestAppContext) {
        let _globals_guard = SavedGlassGlobals::lock();

        set_in_app_frosted_glass_state(false, 0.78, 0.5);
        assert_eq!(
            backdrop_effect_with_blur_allowed(TauriBackdropRole::Dialog, true).blur_px,
            Some(TAILWIND_BACKDROP_BLUR_SM_PX)
        );
        assert_eq!(
            backdrop_effect_with_blur_allowed(TauriBackdropRole::Dialog, false).blur_px,
            None
        );

        set_in_app_frosted_glass_state(true, 0.78, 0.0);
        for role in [
            TauriBackdropRole::Dialog,
            TauriBackdropRole::CommandPalette,
            TauriBackdropRole::QuickLook,
        ] {
            assert_eq!(
                backdrop_effect_with_blur_allowed(role, true).blur_px,
                None,
                "0% strength must skip scrim blur: {role:?}"
            );
        }

        for (strength, expected_px) in [(0.25, 8.0), (0.5, 16.0), (1.0, 32.0)] {
            set_in_app_frosted_glass_state(true, 0.78, strength);
            assert_eq!(
                backdrop_effect_with_blur_allowed(TauriBackdropRole::Dialog, true).blur_px,
                Some(expected_px)
            );
        }

        // Card opacity 100% hides the card backdrop, but the scrim around it still blurs.
        set_in_app_frosted_glass_state(true, 1.0, 0.5);
        assert_eq!(
            backdrop_effect_with_blur_allowed(TauriBackdropRole::Dialog, true).blur_px,
            Some(16.0)
        );
        assert_eq!(
            backdrop_effect_with_blur_allowed(TauriBackdropRole::Popover, true).blur_px,
            None
        );
        assert_eq!(
            backdrop_effect_with_blur_allowed(TauriBackdropRole::Dialog, false).blur_px,
            None
        );

        // Scene-level check on the real dialog overlay: blur lives on the full-window scrim
        // exactly once (not duplicated behind the card tint), with or without a background layer.
        for has_wallpaper in [false, true] {
            for (strength, allowed, expected_filters) in [
                (0.0_f32, true, 0_usize),
                (0.5_f32, true, 1_usize),
                (1.0_f32, true, 1_usize),
                (0.5_f32, false, 0_usize),
            ] {
                set_tauri_backdrop_blur_allowed(allowed);
                set_in_app_frosted_glass_state(true, 0.78, strength);
                let mut tokens = oxideterm_theme::default_tokens();
                tokens.apply_shell_style(oxideterm_theme::UiShellStyle::Modern);
                tokens.apply_motion(oxideterm_theme::UiMotionProfile::Off);
                let (_, window) = cx.add_window_view(move |_, _| GlassDialogProbe {
                    tokens,
                    has_wallpaper,
                });
                window.simulate_resize(gpui::size(px(600.0), px(400.0)));
                window.update(|w, app| {
                    w.draw(app).clear(app);
                    let scene = w.rendered_scene();
                    assert_eq!(scene.backdrop_filters.len(), expected_filters);
                    for filter in &scene.backdrop_filters {
                        let expected_w = f32::from(w.bounds().size.width) * w.scale_factor();
                        assert!(
                            filter.bounds.origin.x.0.abs() < 1.0
                                && filter.bounds.origin.y.0.abs() < 1.0
                        );
                        assert!((filter.bounds.size.width.0 - expected_w).abs() < 1.0);
                    }
                });
            }
        }
    }

    static TEST_GLOBALS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct SavedGlassGlobals {
        _lock: std::sync::MutexGuard<'static, ()>,
        backdrop_allowed: bool,
        glass_enabled: bool,
        opacity_bits: u32,
        blur_scale_bits: u32,
    }

    impl SavedGlassGlobals {
        fn lock() -> Self {
            let lock = TEST_GLOBALS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            Self {
                _lock: lock,
                backdrop_allowed: TAURI_BACKDROP_BLUR_ALLOWED.load(Ordering::Relaxed),
                glass_enabled: IN_APP_FROSTED_GLASS_ENABLED.load(Ordering::Relaxed),
                opacity_bits: IN_APP_FROSTED_GLASS_OPACITY_BITS.load(Ordering::Relaxed),
                blur_scale_bits: IN_APP_BLUR_SCALE_BITS.load(Ordering::Relaxed),
            }
        }
    }

    impl Drop for SavedGlassGlobals {
        fn drop(&mut self) {
            // Restore exact prior atomic values before releasing the test lock.
            TAURI_BACKDROP_BLUR_ALLOWED.store(self.backdrop_allowed, Ordering::Relaxed);
            IN_APP_FROSTED_GLASS_ENABLED.store(self.glass_enabled, Ordering::Relaxed);
            IN_APP_FROSTED_GLASS_OPACITY_BITS.store(self.opacity_bits, Ordering::Relaxed);
            IN_APP_BLUR_SCALE_BITS.store(self.blur_scale_bits, Ordering::Relaxed);
        }
    }

    struct BudgetPageView {
        build: Box<dyn Fn() -> AnyElement>,
    }

    impl Render for BudgetPageView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            (self.build)()
        }
    }

    #[gpui::test]
    fn glass_page_budget_caps_opaque_card_without_blur_pass(cx: &mut TestAppContext) {
        let _guard = SavedGlassGlobals::lock();
        set_tauri_backdrop_blur_allowed(true);
        let tokens = oxideterm_theme::default_tokens();
        let card_color = tokens.ui.bg_card;
        for (glass_opacity, expected) in [(0.7_f32, Some(0.80_f32)), (0.95_f32, None)] {
            set_in_app_frosted_glass_state(true, glass_opacity, 0.5);
            let (_, window) = cx.add_window_view(move |_, _| BudgetPageView {
                build: Box::new(move || {
                    let card = div()
                        .w(px(200.))
                        .h(px(100.))
                        .bg(rgb(card_color))
                        .into_any_element();
                    let budgeted = crate::surface::frosted_glass_page_surface(&tokens, card);
                    div()
                        .size_full()
                        .bg(crate::surface::in_app_frosted_glass_canvas_background(
                            &tokens,
                        ))
                        .child(budgeted)
                        .into_any_element()
                }),
            });
            window.simulate_resize(gpui::size(px(600.0), px(400.0)));
            window.update(|w, app| {
                w.draw(app).clear(app);
                let scene = w.rendered_scene();
                assert!(
                    scene.backdrop_filters.is_empty(),
                    "glass budget must not add a blur pass"
                );
                let scale = w.scale_factor();
                let mut quads: Vec<_> = scene
                    .quads
                    .iter()
                    .filter(|q| {
                        q.bounds.size.width.0 > 10.0
                            && q.background.as_solid().is_some_and(|c| c.a > 0.0)
                    })
                    .collect();
                quads.sort_by(|a, b| {
                    a.bounds
                        .size
                        .width
                        .partial_cmp(&b.bounds.size.width)
                        .unwrap()
                });
                assert_eq!(quads.len(), 2, "expected base tint and card quads only");
                let card_alpha = quads[0].background.as_solid().unwrap().a;
                let base_alpha = quads[1].background.as_solid().unwrap().a;
                let card_w_logical = quads[0].bounds.size.width.0 / scale;
                assert!(
                    (card_w_logical - 200.0).abs() < 1.0,
                    "card width={card_w_logical}"
                );
                assert!(
                    card_alpha > 0.05,
                    "card fill must survive, card alpha={card_alpha}"
                );
                if let Some(expected_effective) = expected {
                    assert!((base_alpha - 0.75).abs() < 0.01, "base alpha={base_alpha}");
                    let effective = base_alpha + (1.0 - base_alpha) * card_alpha;
                    assert!(
                        (effective - expected_effective).abs() < 0.01,
                        "effective={effective}"
                    );
                } else {
                    assert!((base_alpha - 1.0).abs() < 0.01, "base alpha={base_alpha}");
                }
            });
        }
    }
}
