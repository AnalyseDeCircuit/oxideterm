// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! One-time macOS-style appearance prompt for existing users upgrading into a
//! release with the Modern workspace shell.
//!
//! Renders a single continuous floating surface with generous concentric radii,
//! frameless selectable miniature previews (live-switching the workspace behind
//! the backdrop), and equal-width full-capsule action pills.

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, Div, FontWeight, MouseButton, MouseDownEvent,
    ParentElement, Rgba, Styled, Window, div, hsla, point, prelude::*, px, rgb, rgba,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::{ThemeTokens, UiShellStyle};

const DIALOG_WIDTH: f32 = 396.0;
const TILE_HEIGHT: f32 = 94.0;
const BUTTON_HEIGHT: f32 = 36.0;

pub struct ModernUiPromptHandlers {
    pub on_select_classic: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_select_modern: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_keep_classic: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_use_modern: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub on_dismiss: Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>,
}

fn contrasting_accent_text(accent: u32) -> Rgba {
    let r = ((accent >> 16) & 0xff) as f32 / 255.0;
    let g = ((accent >> 8) & 0xff) as f32 / 255.0;
    let b = (accent & 0xff) as f32 / 255.0;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luma >= 0.62 {
        rgb(0x111111)
    } else {
        rgb(0xffffff)
    }
}

fn dialog_shadows(is_light: bool) -> Vec<BoxShadow> {
    if is_light {
        vec![
            BoxShadow {
                color: hsla(0.61, 0.42, 0.12, 0.18),
                offset: point(px(0.0), px(22.0)),
                blur_radius: px(56.0),
                spread_radius: px(-8.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.61, 0.42, 0.12, 0.07),
                offset: point(px(0.0), px(3.0)),
                blur_radius: px(12.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.56),
                offset: point(px(0.0), px(24.0)),
                blur_radius: px(60.0),
                spread_radius: px(-6.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.28),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(14.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }
}

fn mini_line(width: f32, color: Rgba) -> Div {
    div().h(px(5.0)).w(px(width)).rounded_full().bg(color)
}

fn classic_miniature(tokens: &ThemeTokens, tile_radius: f32) -> Div {
    let theme = tokens.ui;
    let border = rgba((theme.border << 8) | if theme.is_light() { 0xc0 } else { 0x99 });
    let bar_muted = rgba((theme.text_muted << 8) | 0x48);
    let line_strong = rgba((theme.text << 8) | 0x52);
    let line_mid = rgba((theme.text << 8) | 0x30);
    let line_soft = rgba((theme.text << 8) | 0x22);

    div()
        .w_full()
        .h(px(TILE_HEIGHT))
        .rounded(px(tile_radius))
        .clip_rounded()
        .overflow_hidden()
        .border_1()
        .border_color(rgba((theme.border_strong << 8) | 0x99))
        .bg(rgb(theme.bg_panel))
        .flex()
        .flex_col()
        // Squared top tab bar
        .child(
            div()
                .h(px(16.0))
                .px(px(8.0))
                .border_b_1()
                .border_color(border)
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(div().size(px(5.0)).rounded_full().bg(bar_muted))
                .child(div().size(px(5.0)).rounded_full().bg(bar_muted))
                .child(
                    div()
                        .ml(px(6.0))
                        .h(px(11.0))
                        .w(px(44.0))
                        .rounded_t(px(2.0))
                        .border_t_1()
                        .border_l_1()
                        .border_r_1()
                        .border_color(border)
                        .bg(rgb(theme.bg)),
                ),
        )
        // Flat three-column body
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_row()
                .child(
                    div()
                        .w(px(14.0))
                        .border_r_1()
                        .border_color(border)
                        .py(px(6.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(div().size(px(6.0)).rounded(px(2.0)).bg(rgb(theme.accent)))
                        .child(div().size(px(6.0)).rounded(px(2.0)).bg(bar_muted)),
                )
                .child(
                    div()
                        .w(px(46.0))
                        .border_r_1()
                        .border_color(border)
                        .p(px(5.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .h(px(10.0))
                                .w_full()
                                .rounded(px(2.0))
                                .border_l_2()
                                .border_color(rgb(theme.accent))
                                .bg(rgba((theme.accent << 8) | 0x24)),
                        )
                        .child(div().h(px(5.0)).w(px(26.0)).rounded(px(2.0)).bg(bar_muted))
                        .child(
                            div()
                                .h(px(5.0))
                                .w(px(20.0))
                                .rounded(px(2.0))
                                .bg(rgba((theme.text_muted << 8) | 0x30)),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .bg(rgb(theme.bg))
                        .p(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(mini_line(42.0, line_strong))
                        .child(mini_line(54.0, line_mid))
                        .child(mini_line(30.0, line_soft)),
                ),
        )
}

fn modern_miniature(tokens: &ThemeTokens, tile_radius: f32) -> Div {
    let theme = tokens.ui;
    let elevated = if theme.is_light() {
        rgb(theme.bg_card)
    } else {
        rgb(theme.bg_elevated)
    };
    let sheet_border = if theme.is_light() {
        rgba((theme.border_strong << 8) | 0xb3)
    } else {
        rgba(0xffffff24)
    };
    let pill_border = if theme.is_light() {
        rgba((theme.border_strong << 8) | 0x66)
    } else {
        rgba(0xffffff1c)
    };
    let bar_muted = rgba((theme.text_muted << 8) | 0x45);
    let line_strong = rgba((theme.text << 8) | 0x52);
    let line_mid = rgba((theme.text << 8) | 0x30);
    let line_soft = rgba((theme.text << 8) | 0x22);

    div()
        .w_full()
        .h(px(TILE_HEIGHT))
        .rounded(px(tile_radius))
        .clip_rounded()
        .overflow_hidden()
        .border_1()
        .border_color(rgba((theme.border_strong << 8) | 0x99))
        .bg(rgb(theme.shell_bg()))
        .flex()
        .flex_col()
        // Borderless Modern header with traffic dots and floating pill tab
        .child(
            div()
                .h(px(16.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .gap(px(3.5))
                .child(div().size(px(5.0)).rounded_full().bg(rgb(0xff5f57)))
                .child(div().size(px(5.0)).rounded_full().bg(rgb(0xfebc2e)))
                .child(div().size(px(5.0)).rounded_full().bg(rgb(0x28c840)))
                .child(
                    div()
                        .ml(px(24.0))
                        .h(px(9.0))
                        .w(px(44.0))
                        .rounded_full()
                        .border_1()
                        .border_color(pill_border)
                        .bg(elevated),
                ),
        )
        // Matte outer navigation + unified rounded workbench sheet
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_row()
                .child(
                    div()
                        .w(px(14.0))
                        .py(px(5.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .size(px(7.5))
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(pill_border)
                                .bg(elevated),
                        )
                        .child(div().size(px(5.5)).rounded(px(2.0)).bg(bar_muted)),
                )
                .child(
                    div()
                        .w(px(44.0))
                        .px(px(4.0))
                        .py(px(4.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.5))
                        .child(
                            div()
                                .h(px(10.0))
                                .w_full()
                                .rounded(px(5.0))
                                .border_1()
                                .border_color(pill_border)
                                .bg(elevated),
                        )
                        .child(mini_line(26.0, bar_muted))
                        .child(mini_line(18.0, rgba((theme.text_muted << 8) | 0x30))),
                )
                .child(
                    div()
                        .flex_1()
                        .rounded_tl(px(10.0))
                        .clip_rounded()
                        .border_t_1()
                        .border_l_1()
                        .border_color(sheet_border)
                        .bg(rgb(theme.bg))
                        .p(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(mini_line(42.0, line_strong))
                        .child(mini_line(54.0, line_mid))
                        .child(mini_line(30.0, line_soft)),
                ),
        )
}

fn preview_tile(
    id: &'static str,
    tokens: &ThemeTokens,
    ring_radius: f32,
    label: String,
    active: bool,
    miniature: Div,
    on_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
) -> AnyElement {
    let theme = tokens.ui;
    let ring_color = if active {
        rgb(theme.accent)
    } else {
        rgba(0x00000000)
    };
    let hover_ring = if active {
        rgb(theme.accent)
    } else {
        rgba((theme.border_strong << 8) | if theme.is_light() { 0x80 } else { 0x66 })
    };

    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .child(
            div()
                .w_full()
                .p(px(2.5))
                .rounded(px(ring_radius))
                .border_2()
                .border_color(ring_color)
                .hover(move |style| style.border_color(hover_ring))
                .child(miniature),
        )
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(rgb(if active {
                    theme.text_heading
                } else {
                    theme.text_muted
                }))
                .child(label),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .into_any_element()
}

pub fn render_modern_ui_prompt(
    tokens: &ThemeTokens,
    i18n: &I18n,
    preview_style: UiShellStyle,
    handlers: ModernUiPromptHandlers,
) -> AnyElement {
    let theme = tokens.ui;
    let is_light = theme.is_light();
    let is_modern = preview_style.is_modern();

    let modal_bg = if is_light {
        rgba((theme.bg_card << 8) | 0xf4)
    } else {
        rgba((theme.bg_elevated << 8) | 0xf5)
    };
    let modal_border = if is_light {
        rgba(0x0f172a1c)
    } else {
        rgba(0xffffff22)
    };

    let secondary_bg = if is_light {
        rgba(0x0f172a0f)
    } else {
        rgba(0xffffff17)
    };
    let secondary_hover = if is_light {
        rgba(0x0f172a18)
    } else {
        rgba(0xffffff24)
    };
    let secondary_border = if is_light {
        rgba(0x0f172a14)
    } else {
        rgba(0xffffff14)
    };

    let primary_fg = contrasting_accent_text(theme.accent);
    let primary_hover = rgba((theme.accent << 8) | 0xe3);

    let dialog_radius = tokens.modern_scaled_radius(28.0, 32.0);
    let ring_radius = tokens.modern_scaled_radius(17.0, 21.0);
    let tile_radius = oxideterm_theme::UiRadii::modern_concentric(ring_radius, 4.0);
    let button_radius = tokens.modern_scaled_radius(BUTTON_HEIGHT * 0.5, BUTTON_HEIGHT * 0.5);

    let subtitle = if is_modern {
        i18n.t("modals.modern_ui_prompt.subtitle_modern")
    } else {
        i18n.t("modals.modern_ui_prompt.subtitle_classic")
    };

    let shell = div()
        .id("modern-ui-prompt-card")
        .w(px(DIALOG_WIDTH))
        .max_w(px(DIALOG_WIDTH))
        .rounded(px(dialog_radius))
        .clip_rounded()
        .overflow_hidden()
        .border_1()
        .border_color(modal_border)
        .bg(modal_bg)
        .shadow(dialog_shadows(is_light))
        .px(px(24.0))
        .pt(px(24.0))
        .pb(px(20.0))
        .flex()
        .flex_col()
        .items_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        // Centered Apple-style title + single quiet subtitle
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(5.0))
                .mb(px(20.0))
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(22.0))
                        .text_color(rgb(theme.text_heading))
                        .text_center()
                        .child(i18n.t("modals.modern_ui_prompt.title")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(rgb(theme.text_muted))
                        .text_center()
                        .child(subtitle),
                ),
        )
        // Two frameless appearance preview tiles
        .child(
            div()
                .w_full()
                .mb(px(22.0))
                .flex()
                .flex_row()
                .gap(px(16.0))
                .child(preview_tile(
                    "modern-ui-prompt-tile-classic",
                    tokens,
                    ring_radius,
                    i18n.t("settings_view.appearance.ui_style_classic"),
                    !is_modern,
                    classic_miniature(tokens, tile_radius),
                    handlers.on_select_classic,
                ))
                .child(preview_tile(
                    "modern-ui-prompt-tile-modern",
                    tokens,
                    ring_radius,
                    i18n.t("settings_view.appearance.ui_style_modern"),
                    is_modern,
                    modern_miniature(tokens, tile_radius),
                    handlers.on_select_modern,
                )),
        )
        // Equal-width concentric full-capsule action buttons
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(
                    div()
                        .id("modern-ui-prompt-keep-classic")
                        .flex_1()
                        .h(px(BUTTON_HEIGHT))
                        .px(px(14.0))
                        .rounded(px(button_radius))
                        .border_1()
                        .border_color(secondary_border)
                        .bg(secondary_bg)
                        .hover(move |style| style.bg(secondary_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_heading))
                        .whitespace_nowrap()
                        .child(i18n.t("modals.modern_ui_prompt.keep_classic"))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(handlers.on_keep_classic),
                )
                .child(
                    div()
                        .id("modern-ui-prompt-use-modern")
                        .flex_1()
                        .h(px(BUTTON_HEIGHT))
                        .px(px(14.0))
                        .rounded(px(button_radius))
                        .bg(rgb(theme.accent))
                        .hover(move |style| style.bg(primary_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(primary_fg)
                        .whitespace_nowrap()
                        .child(i18n.t("modals.modern_ui_prompt.use_modern"))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(handlers.on_use_modern),
                ),
        );

    oxideterm_gpui_ui::modal::dialog_backdrop()
        .on_mouse_down(MouseButton::Left, handlers.on_dismiss)
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(oxideterm_gpui_ui::modal::dialog_enter(
            tokens,
            "modern-ui-upgrade-prompt",
            shell,
        ))
        .into_any_element()
}
