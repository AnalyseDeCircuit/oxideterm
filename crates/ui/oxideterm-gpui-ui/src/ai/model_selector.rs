use gpui::{
    AnyElement, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
    div, prelude::*, px, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

use super::tokens::{
    AI_HOVER_BG_ALPHA, AI_MUTED_TEXT_70_ALPHA, AiTone, ai_text_2xs, ai_text_xs, bg_alpha,
    muted_text, tone_color,
};
use crate::button::button_focus_visible;

const MODEL_SELECTOR_DROPDOWN_WIDTH: f32 = 256.0; // Tauri w-64.
const MODEL_SELECTOR_LIST_MAX_HEIGHT: f32 = 320.0; // Tauri max-h-80.
const MODEL_SELECTOR_TRIGGER_DOT_SIZE: f32 = 6.0; // Tauri w-1.5 h-1.5.
const MODEL_SELECTOR_SEARCH_ICON_SIZE: f32 = 12.0; // Tauri w-3 h-3.
const MODEL_SELECTOR_HEADER_ICON_SIZE: f32 = 12.0; // Tauri provider chevron w-3 h-3.
const MODEL_SELECTOR_REFRESH_ICON_SIZE: f32 = 10.0; // Tauri refresh w-2.5 h-2.5.
const MODEL_SELECTOR_STATUS_DOT_SIZE: f32 = 8.0; // Tauri local status w-2 h-2.
const MODEL_SELECTOR_ACTIVE_CHECK_SIZE: f32 = 12.0; // Tauri Check w-3 h-3.
const MODEL_SELECTOR_PROVIDER_TOP_RULE_HEIGHT: f32 = 2.0; // Tauri h-[2px].
const MODEL_SELECTOR_SEARCH_BORDER_ALPHA: u32 = 0x80; // Tauri border-theme-border/50.
const MODEL_SELECTOR_OPEN_BG_ALPHA: u32 = 0x1a; // Tauri bg-theme-accent/10.
const MODEL_SELECTOR_PROVIDER_BORDER_ALPHA: u32 = 0x33; // Tauri border-theme-border/20.
const MODEL_SELECTOR_ACTIVE_CHIP_BG_ALPHA: u32 = 0x66; // Tauri bg-theme-bg-hover/40.
const MODEL_SELECTOR_ACTIVE_CHIP_TEXT_ALPHA: f32 = 0.80; // Tauri text-theme-text-muted/80.
const MODEL_SELECTOR_MODELS_BG_ALPHA: u32 = 0x26; // Group tint stays below the shared popover material.
const MODEL_SELECTOR_MODEL_ACTIVE_TEXT_ALPHA: f32 = 0.85; // Tauri text-theme-text/85.
const MODEL_SELECTOR_MODEL_INACTIVE_TEXT_ALPHA: f32 = 0.70; // Tauri text-theme-text-muted/70.
const MODEL_SELECTOR_NO_KEY_TEXT_ALPHA: u32 = 0xcc; // Tauri text-amber-400/80.
const MODEL_SELECTOR_FOOTER_BORDER_ALPHA: u32 = 0x4d; // Tauri border-theme-border/30.
const MODEL_SELECTOR_INACTIVE_MODEL_INDENT: f32 = 20.0; // Tauri inactive model ml-5.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AiModelSelectorPlacement {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AiModelSelectorProviderState {
    Ready,
    MissingKey,
    Offline,
}

pub fn ai_model_selector_root() -> Div {
    div().relative().min_w_0().max_w_full()
}

pub fn ai_model_selector_no_provider_button(
    tokens: &ThemeTokens,
    icon: impl IntoElement,
    label: impl Into<String>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one))
        .rounded(px(tokens.radii.md))
        .px(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .py(px(tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(tokens.ui.warning))
        .cursor_pointer()
        .hover(|style| {
            style.bg(rgba(
                (tokens.ui.warning << 8) | MODEL_SELECTOR_OPEN_BG_ALPHA,
            ))
        })
        .child(icon)
        .child(label.into())
}

pub fn ai_model_selector_trigger_compact(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    ready: bool,
    open: bool,
    focus_visible: bool,
    chevron: impl IntoElement,
) -> Div {
    let trigger = div()
        .flex()
        .max_w_full()
        .min_w_0()
        .items_center()
        .gap(px(tokens.spacing.one))
        .rounded(px(tokens.radii.md))
        .px(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .py(px(tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if open {
            rgb(tokens.ui.text)
        } else {
            rgb(tokens.ui.text_muted)
        })
        .bg(if open {
            bg_alpha(tokens, tokens.ui.accent, MODEL_SELECTOR_OPEN_BG_ALPHA)
        } else {
            rgba(0x00000000)
        })
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(bg_alpha(
                    tokens,
                    tokens.ui.accent,
                    MODEL_SELECTOR_OPEN_BG_ALPHA,
                ))
                .text_color(rgb(tokens.ui.text))
        })
        .child(
            div()
                .flex_none()
                .size(px(MODEL_SELECTOR_TRIGGER_DOT_SIZE))
                .rounded_full()
                .bg(rgb(if ready {
                    tokens.ui.success
                } else {
                    tokens.ui.warning
                })),
        )
        .child(div().min_w_0().truncate().child(label.into()))
        .child(div().flex_none().child(chevron));
    // The model selector is visually a compact select trigger. Keep its
    // browser focus-visible ring inside the primitive so page renderers only
    // decide keyboard-vs-pointer origin, not ring styling.
    button_focus_visible(tokens, trigger, focus_visible)
}

pub fn ai_model_selector_dropdown(
    tokens: &ThemeTokens,
    placement: AiModelSelectorPlacement,
) -> Div {
    let modern = tokens.is_modern_shell();
    let panel =
        crate::surface::material_surface(tokens, div(), crate::surface::MaterialRole::Popover)
            .w(px(MODEL_SELECTOR_DROPDOWN_WIDTH))
            .overflow_hidden()
            .rounded(px(if modern {
                tokens.radii.lg.max(14.0)
            } else {
                tokens.radii.lg
            }))
            .when(modern, |panel| panel.clip_rounded())
            .border_1()
            .border_color(if modern {
                crate::surface::modern_popover_border_color(tokens)
            } else {
                rgb(tokens.ui.border)
            })
            // Tauri dropdown menus are wheel boundaries: scrolling over the model
            // selector must never move the chat/sidebar underneath the overlay.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .when(placement == AiModelSelectorPlacement::Down, |panel| panel)
            .when(placement == AiModelSelectorPlacement::Up, |panel| panel);
    crate::surface::theme_overlay_surface_shadow(panel, tokens)
}

pub fn ai_model_selector_search_bar(
    tokens: &ThemeTokens,
    focused: bool,
    input: impl IntoElement,
    clear_button: Option<AnyElement>,
) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .px(px(tokens.spacing.two))
        .pt(px(tokens.spacing.two))
        .pb(px(if modern { 6.0 } else { tokens.spacing.one }))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
                .rounded(px(if modern {
                    tokens.radii.md.max(8.0)
                } else {
                    tokens.radii.xs
                }))
                .border_1()
                .border_color(if focused {
                    rgb(tokens.ui.accent)
                } else if modern {
                    crate::surface::control_border_color(tokens)
                } else {
                    rgba(0x00000000)
                })
                .bg(if modern {
                    crate::surface::control_field_fill_color(tokens)
                } else {
                    rgba(0x00000000)
                })
                .px(px(if modern { 10.0 } else { tokens.spacing.two }))
                .py(px(tokens.spacing.one + tokens.spacing.one / 2.0))
                .child(div().min_w_0().flex_1().child(input))
                .when_some(clear_button, |bar, clear_button| {
                    bar.child(
                        div()
                            .flex_none()
                            .text_color(rgb(tokens.ui.text_muted))
                            .hover(|style| style.text_color(rgb(tokens.ui.text)))
                            .child(clear_button),
                    )
                }),
        )
}

pub fn ai_model_selector_list(id: impl Into<ElementId>) -> crate::scroll::Scrollable<Div> {
    use crate::scroll::ScrollableElement;
    div()
        .max_h(px(MODEL_SELECTOR_LIST_MAX_HEIGHT))
        .py(px(4.0))
        .overflow_y_scrollbar()
        .id(id)
        .stop_scroll_propagation()
}

pub fn ai_model_selector_empty_search(tokens: &ThemeTokens, label: impl Into<String>) -> Div {
    div()
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.three))
        .text_size(px(ai_text_2xs(tokens)))
        .italic()
        .text_color(rgb(tokens.ui.text_muted))
        .child(label.into())
}

pub fn ai_model_selector_provider_header(
    tokens: &ThemeTokens,
    provider_name: impl Into<String>,
    expanded_icon: impl IntoElement,
    active_model: Option<String>,
    status: impl IntoElement,
    refresh_button: Option<AnyElement>,
    has_key: bool,
    first: bool,
) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_b_1()
        .border_color(if modern {
            crate::surface::hairline_divider_color(tokens, false)
        } else {
            bg_alpha(
                tokens,
                tokens.ui.border,
                MODEL_SELECTOR_PROVIDER_BORDER_ALPHA,
            )
        })
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .when(first, |header| {
            header.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .h(px(MODEL_SELECTOR_PROVIDER_TOP_RULE_HEIGHT))
                    .bg(bg_alpha(
                        tokens,
                        tokens.ui.border,
                        MODEL_SELECTOR_SEARCH_BORDER_ALPHA,
                    )),
            )
        })
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
                .text_color(bg_alpha(tokens, tokens.ui.accent, 0xcc))
                .cursor_pointer()
                .child(
                    div()
                        .flex_none()
                        .size(px(MODEL_SELECTOR_HEADER_ICON_SIZE))
                        .child(expanded_icon),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(ai_text_2xs(tokens)))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if has_key {
                            rgb(tokens.ui.text_heading)
                        } else {
                            rgb(tokens.ui.text_muted)
                        })
                        .child(provider_name.into()),
                )
                .when_some(active_model, |row, active_model| {
                    row.child(ai_model_selector_active_model_chip(tokens, active_model))
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
                .when_some(refresh_button, |actions, refresh| actions.child(refresh))
                .child(status),
        )
}

pub fn ai_model_selector_refresh_button(tokens: &ThemeTokens, icon: impl IntoElement) -> Div {
    div()
        .p(px(tokens.spacing.one / 2.0))
        .text_color(rgb(tokens.ui.text_muted))
        .cursor_pointer()
        .hover(|style| style.text_color(rgb(tokens.ui.text)))
        .child(div().size(px(MODEL_SELECTOR_REFRESH_ICON_SIZE)).child(icon))
}

pub fn ai_model_selector_local_status(
    tokens: &ThemeTokens,
    online: bool,
    label: impl Into<String>,
) -> Div {
    ai_model_selector_status_label(
        tokens,
        label,
        if online {
            AiModelSelectorProviderState::Ready
        } else {
            AiModelSelectorProviderState::Offline
        },
        true,
    )
}

pub fn ai_model_selector_key_status(
    tokens: &ThemeTokens,
    has_key: bool,
    key_icon: impl IntoElement,
    label: impl Into<String>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(rgb(if has_key {
            tokens.ui.success
        } else {
            tokens.ui.warning
        }))
        .child(
            div()
                .size(px(MODEL_SELECTOR_REFRESH_ICON_SIZE))
                .child(key_icon),
        )
        .child(label.into())
}

pub fn ai_model_selector_models_panel(tokens: &ThemeTokens) -> Div {
    div().bg(bg_alpha(
        tokens,
        tokens.ui.bg_panel,
        MODEL_SELECTOR_MODELS_BG_ALPHA,
    ))
}

pub fn ai_model_selector_provider_message(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    state: AiModelSelectorProviderState,
    clickable: bool,
) -> Div {
    let text = match state {
        AiModelSelectorProviderState::Ready | AiModelSelectorProviderState::Offline => {
            rgb(tokens.ui.text_muted)
        }
        AiModelSelectorProviderState::MissingKey => {
            rgba((tokens.ui.warning << 8) | MODEL_SELECTOR_NO_KEY_TEXT_ALPHA)
        }
    };
    let message = div()
        .w_full()
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.two))
        .text_size(px(ai_text_2xs(tokens)))
        .italic()
        .text_color(text)
        .child(label.into());

    if clickable {
        message
            .cursor_pointer()
            .hover(|style| style.bg(bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA)))
    } else {
        message
    }
}

pub fn ai_model_selector_model_row(
    tokens: &ThemeTokens,
    model: impl Into<String>,
    active: bool,
    highlighted: bool,
    check_icon: Option<AnyElement>,
) -> Div {
    let modern = tokens.is_modern_shell();
    let model = model.into();
    let active_bg = crate::surface::color_with_alpha(
        tokens.ui.accent,
        if tokens.ui.is_light() { 0x16 } else { 0x24 },
    );
    let hover_bg = if modern {
        crate::surface::control_soft_hover_color(tokens)
    } else {
        bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA)
    };
    let row = div()
        .relative()
        .w_full()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.two))
        .px(px(tokens.spacing.three))
        .py(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .text_size(px(ai_text_xs(tokens)))
        .cursor_pointer()
        .text_color(if active {
            if modern {
                rgb(tokens.ui.text_heading)
            } else {
                bg_alpha(
                    tokens,
                    tokens.ui.text,
                    (MODEL_SELECTOR_MODEL_ACTIVE_TEXT_ALPHA * 255.0).round() as u32,
                )
            }
        } else {
            muted_text(tokens, MODEL_SELECTOR_MODEL_INACTIVE_TEXT_ALPHA)
        })
        .when(!modern, |row| {
            row.bg(if highlighted {
                bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA)
            } else {
                rgba(0x00000000)
            })
            .hover(|style| {
                // Keyboard highlight and pointer hover use the same Radix menu
                // active-row treatment; active rows keep their checkmark emphasis.
                if active {
                    style
                } else {
                    style
                        .bg(bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA))
                        .text_color(muted_text(tokens, AI_MUTED_TEXT_70_ALPHA))
                }
            })
        })
        .when(modern, |row| {
            row.child(
                div()
                    .absolute()
                    .inset_0()
                    .mx(px(6.0))
                    .my(px(1.0))
                    .rounded(px(tokens.radii.md.max(8.0)))
                    .bg(if active {
                        active_bg
                    } else if highlighted {
                        hover_bg
                    } else {
                        rgba(0x00000000)
                    })
                    .when(!active, |surface| {
                        surface.hover(move |style| style.bg(hover_bg))
                    }),
            )
            .when(!active, |row| {
                row.hover(|style| style.text_color(rgb(tokens.ui.text)))
            })
        });

    if active {
        row.font_weight(FontWeight::MEDIUM)
            .when_some(check_icon, |row, icon| {
                row.child(
                    div()
                        .flex_none()
                        .size(px(MODEL_SELECTOR_ACTIVE_CHECK_SIZE))
                        .text_color(rgb(tokens.ui.accent))
                        .child(icon),
                )
            })
            .child(div().min_w_0().truncate().child(model))
    } else {
        row.child(
            div()
                .ml(px(MODEL_SELECTOR_INACTIVE_MODEL_INDENT))
                .min_w_0()
                .truncate()
                .child(model),
        )
    }
}

pub fn ai_model_selector_footer(
    tokens: &ThemeTokens,
    icon: impl IntoElement,
    label: impl Into<String>,
) -> Div {
    let modern = tokens.is_modern_shell();
    let outer_radius = if modern {
        tokens.radii.lg.max(14.0)
    } else {
        tokens.radii.lg
    };
    let child_radius =
        crate::modal::rounded_shell_child_radius((outer_radius - tokens.spacing.one).max(0.0));
    div()
        .border_t_1()
        .border_color(if modern {
            crate::surface::hairline_divider_color(tokens, false)
        } else {
            bg_alpha(tokens, tokens.ui.border, MODEL_SELECTOR_FOOTER_BORDER_ALPHA)
        })
        .p(px(if modern { 6.0 } else { tokens.spacing.one }))
        .child(
            div()
                .w_full()
                .h(px(if modern { 28.0 } else { 26.0 }))
                .flex()
                .items_center()
                .gap(px(tokens.spacing.two))
                .px(px(tokens.spacing.two))
                .rounded(px(child_radius))
                .text_size(px(ai_text_xs(tokens)))
                .text_color(rgb(tokens.ui.text_muted))
                .cursor_pointer()
                .hover({
                    let hover_bg = if modern {
                        crate::surface::control_soft_hover_color(tokens)
                    } else {
                        rgb(tokens.ui.bg_hover)
                    };
                    move |style| style.bg(hover_bg).text_color(rgb(tokens.ui.text))
                })
                .child(
                    div()
                        .flex_none()
                        .size(px(MODEL_SELECTOR_SEARCH_ICON_SIZE))
                        .child(icon),
                )
                .child(div().min_w_0().flex_1().truncate().child(label.into())),
        )
}

pub fn ai_model_selector_footer_primary(
    tokens: &ThemeTokens,
    icon: impl IntoElement,
    label: impl Into<String>,
) -> Div {
    let modern = tokens.is_modern_shell();
    let outer_radius = if modern {
        tokens.radii.lg.max(14.0)
    } else {
        tokens.radii.lg
    };
    let child_radius =
        crate::modal::rounded_shell_child_radius((outer_radius - tokens.spacing.one).max(0.0));
    div()
        .min_w_0()
        .flex_1()
        .h(px(if modern { 28.0 } else { 26.0 }))
        .flex()
        .items_center()
        .gap(px(tokens.spacing.two))
        .px(px(tokens.spacing.two))
        .rounded(px(child_radius))
        .text_size(px(ai_text_xs(tokens)))
        .text_color(rgb(tokens.ui.text_muted))
        .cursor_pointer()
        .hover({
            let hover_bg = if modern {
                crate::surface::control_soft_hover_color(tokens)
            } else {
                rgb(tokens.ui.bg_hover)
            };
            move |style| style.bg(hover_bg).text_color(rgb(tokens.ui.text))
        })
        .child(
            div()
                .flex_none()
                .size(px(MODEL_SELECTOR_SEARCH_ICON_SIZE))
                .child(icon),
        )
        .child(div().min_w_0().flex_1().truncate().child(label.into()))
}

/// Single-row inset footer bar so hover fills stay concentric inside the
/// rounded popover shell instead of bleeding square corners over the border.
pub fn ai_model_selector_footer_bar(
    tokens: &ThemeTokens,
    primary: impl IntoElement,
    trailing_actions: Vec<AnyElement>,
) -> Div {
    let modern = tokens.is_modern_shell();
    let border = if modern {
        crate::surface::hairline_divider_color(tokens, false)
    } else {
        bg_alpha(tokens, tokens.ui.border, MODEL_SELECTOR_FOOTER_BORDER_ALPHA)
    };
    div()
        .w_full()
        .border_t_1()
        .border_color(border)
        .p(px(if modern { 6.0 } else { tokens.spacing.one }))
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one))
        .child(primary)
        .when(!trailing_actions.is_empty(), |bar| {
            bar.child(div().flex_none().w(px(1.0)).h(px(14.0)).bg(border))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .children(trailing_actions),
                )
        })
}

fn ai_model_selector_active_model_chip(tokens: &ThemeTokens, label: impl Into<String>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .rounded(px(tokens.radii.sm))
        .bg(bg_alpha(
            tokens,
            tokens.ui.bg_hover,
            MODEL_SELECTOR_ACTIVE_CHIP_BG_ALPHA,
        ))
        .px(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .py(px(tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(muted_text(tokens, MODEL_SELECTOR_ACTIVE_CHIP_TEXT_ALPHA))
        .child(label.into())
}

fn ai_model_selector_status_label(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    state: AiModelSelectorProviderState,
    dot: bool,
) -> Div {
    let color = match state {
        AiModelSelectorProviderState::Ready => tone_color(tokens, AiTone::Green),
        AiModelSelectorProviderState::MissingKey => tone_color(tokens, AiTone::Amber),
        AiModelSelectorProviderState::Offline => tokens.ui.text_muted,
    };
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(rgb(color))
        .when(dot, |status| {
            status.child(
                div()
                    .size(px(MODEL_SELECTOR_STATUS_DOT_SIZE))
                    .rounded_full()
                    .bg(rgb(color)),
            )
        })
        .child(label.into())
}
