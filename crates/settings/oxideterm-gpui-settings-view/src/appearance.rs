// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Presentational builders for the settings appearance page.
//!
//! This module deliberately accepts already-resolved labels, icons, and callback
//! targets from the app crate. It owns reusable GPUI structure and sizing, while
//! workspace state transitions stay in `oxideterm-gpui-app`.

use gpui::{
    AnyElement, Div, IntoElement, ObjectFit, ParentElement, SharedString, Styled, div, img,
    prelude::*, px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_i18n::I18n;
use oxideterm_settings::PersistedSettings;
use oxideterm_theme::{AppUiColors, TerminalTheme, ThemeTokens};

const SETTINGS_BG_ACTIVE_SURFACE_ALPHA: u32 = 0x66;
const THEME_EDITOR_CHROME_DOT_SIZE: f32 = 10.0;
const THEME_EDITOR_STATUS_DOT_SIZE: f32 = 8.0;
const THEME_EDITOR_PREVIEW_CURSOR_WIDTH: f32 = 8.0;
const THEME_EDITOR_PREVIEW_CURSOR_HEIGHT: f32 = 16.0;
const THEME_EDITOR_SWATCH_LABEL_SIZE: f32 = 10.0;
const THEME_EDITOR_INLINE_COLOR_INPUT_WIDTH: f32 = 60.0;
const THEME_EDITOR_INLINE_COLOR_INPUT_HEIGHT: f32 = 20.0;
const THEME_EDITOR_INLINE_COLOR_INPUT_PADDING_X: f32 = 4.0;
const BACKGROUND_THUMBNAIL_ASPECT_RATIO: f32 = 16.0 / 9.0;
const BACKGROUND_GALLERY_COLUMNS: usize = 4;
pub const BACKGROUND_GALLERY_COMPACT_THRESHOLD: usize = BACKGROUND_GALLERY_COLUMNS * 2;
pub const SETTINGS_THEME_EDITOR_INPUT_HEIGHT: f32 = 32.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeEditorTextInputKind {
    // The theme name participates in the normal settings form layout.
    Form,
    // Color values edit in place and should stay close to their read-only size.
    InlineColor,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemePreviewPage {
    Connections,
    #[default]
    Terminal,
    Sftp,
    NewConnection,
}

pub fn settings_appearance_card_shell(
    tokens: &ThemeTokens,
    background_active: bool,
    header: AnyElement,
    rows: Vec<AnyElement>,
) -> AnyElement {
    // Inset-grouped layout keeps section headers above flat surface groups so
    // labels and controls remain visually paired across both light and dark themes.
    let card = div()
        .w_full()
        .min_w(px(0.0))
        .rounded(px(tokens.radii.lg))
        .border_1()
        .border_color(rgb(tokens.ui.border))
        .px(px(tokens.metrics.settings_card_padding))
        .py(px(12.0))
        .flex()
        .flex_col()
        .gap(px(tokens.metrics.settings_card_gap))
        .children(rows);
    let surface = crate::components::settings_card_surface_chrome(
        tokens,
        background_active,
        card,
        tokens.ui.bg_card,
    );
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(div().w_full().min_w(px(0.0)).px(px(2.0)).child(header))
        .child(surface)
        .into_any_element()
}

pub fn settings_appearance_card_title(
    tokens: &ThemeTokens,
    title: String,
    icon: Option<AnyElement>,
) -> AnyElement {
    // The title builder takes a rendered icon so the app crate can keep owning
    // its Lucide asset enum without leaking that type into this view crate.
    let title_el = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(tokens.ui.text_heading))
        .when_some(icon, |title, icon| title.child(icon));
    title_el.child(title).into_any_element()
}

pub fn settings_appearance_card_header(
    tokens: &ThemeTokens,
    title: String,
    icon: Option<AnyElement>,
    actions: Option<AnyElement>,
) -> AnyElement {
    // Header layout is presentational; callers supply rendered icons/actions
    // so app-specific asset and event types do not cross this crate boundary.
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(settings_appearance_card_title(tokens, title, icon))
        .when_some(actions, |header, actions| header.child(actions))
        .into_any_element()
}

pub fn settings_appearance_row(
    tokens: &ThemeTokens,
    i18n: &I18n,
    label_key: &str,
    hint_key: &str,
    control: AnyElement,
) -> AnyElement {
    settings_row(
        tokens,
        div().child(i18n.t(label_key)).into_any_element(),
        (!hint_key.is_empty()).then(|| div().child(i18n.t(hint_key)).into_any_element()),
        control,
    )
}

/// Shared row geometry accepts plain or selectable copy without owning input state.
pub fn settings_row(
    tokens: &ThemeTokens,
    label: AnyElement,
    hint: Option<AnyElement>,
    control: AnyElement,
) -> AnyElement {
    const LABEL_MIN_WIDTH: f32 = 200.0;
    let has_hint = hint.is_some();
    div()
        .w_full()
        .min_w(px(0.0))
        .min_h(px(if has_hint { 52.0 } else { 40.0 }))
        .py(px(2.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(tokens.metrics.settings_row_gap))
        .child(
            div()
                .flex_1()
                .min_w(px(LABEL_MIN_WIDTH))
                .flex_basis(px(LABEL_MIN_WIDTH))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(tokens.ui.text))
                        .child(label),
                )
                .when_some(hint, |label, hint| {
                    label.child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .line_height(px((tokens.metrics.ui_text_xs + 4.0).max(16.0)))
                            .text_color(rgb(tokens.ui.text_muted))
                            .child(hint),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .max_w_full()
                .min_w(px(0.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(control),
        )
        .into_any_element()
}

pub fn settings_appearance_radius_control(
    tokens: &ThemeTokens,
    radius: i64,
    slider: AnyElement,
) -> AnyElement {
    // Keep the preview larger than twice the maximum radius so it never becomes
    // a circle, which deliberately retains circular corners in either mode.
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .size(px(40.0))
                .rounded(px(radius as f32))
                .border_1()
                .border_color(rgb(tokens.ui.border))
                .bg(rgb(tokens.ui.bg_secondary)),
        )
        .child(slider)
        .child(
            div()
                .w(px(48.0))
                .text_align(gpui::TextAlign::Right)
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(tokens.ui.text_muted))
                .child(format!("{radius}px")),
        )
        .into_any_element()
}

fn theme_preview_icon(icon: LucideIcon, size: f32, color: gpui::Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

pub fn settings_appearance_theme_preview(
    tokens: &ThemeTokens,
    settings: &PersistedSettings,
    application_name: String,
    terminal_name: String,
    i18n: &I18n,
    page: ThemePreviewPage,
    background: Option<AnyElement>,
    background_scope: oxideterm_settings::BackgroundScope,
    on_select: impl Fn(ThemePreviewPage, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
) -> AnyElement {
    // The caller resolves the candidate application and terminal palettes independently.
    // Sharing one miniature workspace frame makes shell, chrome, and terminal contrast
    // visible without mutating the live window.
    let ui = tokens.ui;
    let modern = tokens.is_modern_shell();
    let window_background =
        background.is_some() && background_scope == oxideterm_settings::BackgroundScope::Window;
    let (window_layer, content_layer) = if window_background {
        (background, None)
    } else {
        (None, background)
    };
    let sidebar_alpha =
        (tokens.metrics.sidebar_vibrancy_alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    let chrome_bg = if window_background {
        rgba((ui.shell_bg() << 8) | sidebar_alpha)
    } else {
        rgb(ui.shell_bg())
    };
    let seam_color = if modern {
        rgba((ui.border_strong << 8) | if ui.is_light() { 0x66 } else { 0x55 })
    } else {
        rgb(ui.border)
    };
    let outer_border = if modern {
        rgba((ui.border_strong << 8) | if ui.is_light() { 0x78 } else { 0x66 })
    } else {
        rgb(ui.border)
    };
    let active_tab_bg = if window_background {
        rgba((ui.bg << 8) | SETTINGS_BG_ACTIVE_SURFACE_ALPHA)
    } else if page == ThemePreviewPage::Terminal {
        rgb(tokens.terminal.background)
    } else {
        rgb(ui.bg)
    };

    let rail_button =
        |id: &'static str, icon: LucideIcon, active: bool, target: ThemePreviewPage| {
            let on_select = on_select.clone();
            let hover_bg = if modern {
                rgba((ui.text << 8) | 0x10)
            } else {
                rgb(ui.bg_hover)
            };
            div()
                .id(id)
                .size(px(22.0))
                .rounded(px(if modern { 6.0 } else { tokens.radii.xs }))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(active, |el| el.bg(rgba((ui.accent << 8) | 0x1f)))
                .when(!active, |el| el.hover(move |s| s.bg(hover_bg)))
                .on_click(move |_, window, cx| {
                    on_select(target, window, cx);
                    cx.stop_propagation();
                })
                .child(theme_preview_icon(
                    icon,
                    12.0,
                    rgb(if active { ui.accent } else { ui.text_muted }),
                ))
        };

    let sidebar_item = |id: &'static str,
                        icon: LucideIcon,
                        key: &str,
                        status_dot: Option<u32>,
                        target: ThemePreviewPage| {
        let on_select = on_select.clone();
        let active = page == target;
        let active_bg = if window_background {
            rgba((ui.bg_active << 8) | 0xa8)
        } else if modern {
            rgba((ui.accent << 8) | if ui.is_light() { 0x18 } else { 0x22 })
        } else {
            rgb(ui.bg_active)
        };
        let hover_bg = if modern {
            rgba((ui.text << 8) | 0x0e)
        } else {
            rgb(ui.bg_hover)
        };
        div()
            .id(id)
            .debug_selector(move || id.into())
            .h(px(26.0))
            .px(px(8.0))
            .rounded(px(if modern { 6.0 } else { tokens.radii.xs }))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .when(active, |el| el.bg(active_bg))
            .when(!active, |el| el.hover(move |s| s.bg(hover_bg)))
            .on_click(move |_, window, cx| {
                on_select(target, window, cx);
                cx.stop_propagation();
            })
            .child(theme_preview_icon(
                icon,
                12.0,
                rgb(if active { ui.accent } else { ui.text_muted }),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.0))
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(rgb(if active { ui.text_heading } else { ui.text }))
                    .child(i18n.t(key)),
            )
            .when_some(status_dot, |el, dot| {
                el.child(div().flex_none().size(px(5.0)).rounded_full().bg(rgb(dot)))
            })
    };

    let compact_tab =
        |id: &'static str, icon: LucideIcon, label: String, target: ThemePreviewPage| {
            let on_select = on_select.clone();
            let active = page == target;
            let active_fg = if active && target == ThemePreviewPage::Terminal && !window_background
            {
                tokens.terminal.foreground
            } else if active {
                ui.text_heading
            } else {
                ui.text_muted
            };
            let hover_bg = rgba((ui.text << 8) | 0x0d);
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h(px(if modern { 26.0 } else { 24.0 }))
                .max_w(px(164.0))
                .px(px(9.0))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.0))
                .cursor_pointer()
                .when(modern && active, |el| {
                    el.rounded_t(px(7.0))
                        .bg(active_tab_bg)
                        .border_t_1()
                        .border_l_1()
                        .border_r_1()
                        .border_color(seam_color)
                })
                .when(modern && !active, |el| {
                    el.rounded(px(6.0)).hover(move |s| s.bg(hover_bg))
                })
                .when(!modern, |el| {
                    el.border_r_1()
                        .border_color(seam_color)
                        .when(active, |el| {
                            el.bg(active_tab_bg)
                                .border_t_2()
                                .border_color(rgb(ui.accent))
                        })
                        .when(!active, |el| el.hover(move |s| s.bg(hover_bg)))
                })
                .on_click(move |_, window, cx| {
                    on_select(target, window, cx);
                    cx.stop_propagation();
                })
                .child(theme_preview_icon(
                    icon,
                    11.0,
                    rgb(if active { ui.accent } else { ui.text_muted }),
                ))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.0))
                        .font_weight(if active {
                            gpui::FontWeight::MEDIUM
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(rgb(active_fg))
                        .child(label),
                )
        };

    let traffic_lights = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.0))
        .children([0xff5f57u32, 0xfebc2e, 0x28c840].map(|dot| {
            div()
                .size(px(8.0))
                .rounded_full()
                .bg(rgba((dot << 8) | 0xd9))
        }));

    let theme_badge = div()
        .flex_none()
        .max_w(px(140.0))
        .px(px(7.0))
        .py(px(2.0))
        .rounded_full()
        .border_1()
        .border_color(seam_color)
        .bg(if window_background {
            rgba((ui.bg_elevated << 8) | 0x99)
        } else {
            rgb(ui.bg_elevated)
        })
        .text_size(px(10.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(rgb(ui.text_secondary))
        .truncate()
        .child(application_name);

    let terminal_tab_label = terminal_name.clone();
    let sftp_tab_label = i18n.t("settings_view.tabs.sftp");

    let titlebar_base = div()
        .relative()
        .h(px(32.0))
        .flex_none()
        .w_full()
        .bg(chrome_bg)
        .flex()
        .items_center();
    let titlebar = if modern {
        // Align the merged tab strip flush with the workbench left seam (32px rail + 148px sidebar).
        titlebar_base
            .child(
                div()
                    .w(px(180.0))
                    .flex_none()
                    .h_full()
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .child(traffic_lights),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_end()
                    .gap(px(3.0))
                    .overflow_hidden()
                    .child(compact_tab(
                        "theme-preview-terminal-tab",
                        LucideIcon::Terminal,
                        terminal_tab_label.clone(),
                        ThemePreviewPage::Terminal,
                    ))
                    .child(compact_tab(
                        "theme-preview-sftp-tab",
                        LucideIcon::FolderOpen,
                        sftp_tab_label.clone(),
                        ThemePreviewPage::Sftp,
                    )),
            )
            .child(div().pr(px(10.0)).child(theme_badge))
    } else {
        titlebar_base
            .border_b_1()
            .border_color(seam_color)
            .px(px(10.0))
            .gap(px(8.0))
            .child(traffic_lights)
            .child(div().flex_1())
            .child(theme_badge)
            .child(div().flex_1())
    };

    let new_conn_active = page == ThemePreviewPage::NewConnection;
    let new_conn_hover = if modern {
        rgba((ui.text << 8) | 0x10)
    } else {
        rgb(ui.bg_hover)
    };
    let sidebar_add_button = div()
        .id("theme-preview-new-connection")
        .debug_selector(|| "theme-preview-new-connection".into())
        .size(px(20.0))
        .rounded(px(if modern { 5.0 } else { tokens.radii.xs }))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(new_conn_active, |el| el.bg(rgb(ui.accent)))
        .when(!new_conn_active, |el| {
            el.hover(move |s| s.bg(new_conn_hover))
        })
        .on_click({
            let on_select = on_select.clone();
            move |_, window, cx| {
                on_select(ThemePreviewPage::NewConnection, window, cx);
                cx.stop_propagation();
            }
        })
        .child(theme_preview_icon(
            LucideIcon::Plus,
            12.0,
            rgb(if new_conn_active {
                ui.accent_text
            } else {
                ui.text_muted
            }),
        ));

    let activity_rail = div()
        .w(px(32.0))
        .flex_none()
        .h_full()
        .bg(chrome_bg)
        .border_r_1()
        .border_color(seam_color)
        .py(px(6.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0))
        .child(rail_button(
            "theme-preview-rail-sessions",
            LucideIcon::Link2,
            page == ThemePreviewPage::Terminal,
            ThemePreviewPage::Terminal,
        ))
        .child(rail_button(
            "theme-preview-rail-connections",
            LucideIcon::LayoutList,
            page == ThemePreviewPage::Connections,
            ThemePreviewPage::Connections,
        ))
        .child(rail_button(
            "theme-preview-rail-sftp",
            LucideIcon::FolderOpen,
            page == ThemePreviewPage::Sftp,
            ThemePreviewPage::Sftp,
        ))
        .child(div().flex_1())
        .child(
            div()
                .size(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .child(theme_preview_icon(
                    LucideIcon::Settings,
                    12.0,
                    rgb(ui.text_muted),
                )),
        );

    let mini_sidebar = div()
        .w(px(148.0))
        .flex_none()
        .min_w_0()
        .h_full()
        .bg(chrome_bg)
        .px(px(6.0))
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .h(px(22.0))
                .px(px(4.0))
                .mb(px(2.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(10.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(ui.text_secondary))
                        .child(i18n.t("sidebar.panels.sessions_header")),
                )
                .child(sidebar_add_button),
        )
        .child(sidebar_item(
            "theme-preview-connections",
            LucideIcon::Server,
            "settings_view.tabs.connections",
            None,
            ThemePreviewPage::Connections,
        ))
        .child(sidebar_item(
            "theme-preview-terminal",
            LucideIcon::Terminal,
            "settings_view.tabs.terminal",
            Some(ui.success),
            ThemePreviewPage::Terminal,
        ))
        .child(sidebar_item(
            "theme-preview-sftp",
            LucideIcon::FolderOpen,
            "settings_view.tabs.sftp",
            None,
            ThemePreviewPage::Sftp,
        ))
        .child(div().flex_1())
        .child(
            div()
                .px(px(6.0))
                .pt(px(6.0))
                .border_t_1()
                .border_color(seam_color)
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(div().size(px(5.0)).rounded_full().bg(rgb(ui.success)))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(10.0))
                        .text_color(rgb(ui.text_muted))
                        .child("SSH · 22"),
                ),
        );

    let content = match page {
        ThemePreviewPage::Terminal => settings_terminal_theme_sample(
            tokens,
            settings,
            terminal_name,
            i18n,
            content_layer,
            window_background,
        ),
        _ => {
            settings_application_theme_sample(tokens, page, i18n, content_layer, window_background)
        }
    };

    let flush_leading_tab = modern && page == ThemePreviewPage::Terminal;
    let workbench = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .when(modern && !flush_leading_tab, |sheet| {
            sheet
                .rounded_tl(px(10.0))
                .clip_rounded()
                .border_l_1()
                .border_color(seam_color)
        })
        .when(flush_leading_tab, |sheet| {
            sheet.border_l_1().border_color(seam_color)
        })
        .when(!modern, |pane| {
            pane.border_l_1().border_color(seam_color).child(
                div()
                    .h(px(26.0))
                    .flex_none()
                    .w_full()
                    .bg(chrome_bg)
                    .border_b_1()
                    .border_color(seam_color)
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(compact_tab(
                        "theme-preview-terminal-tab",
                        LucideIcon::Terminal,
                        terminal_tab_label,
                        ThemePreviewPage::Terminal,
                    ))
                    .child(compact_tab(
                        "theme-preview-sftp-tab",
                        LucideIcon::FolderOpen,
                        sftp_tab_label,
                        ThemePreviewPage::Sftp,
                    )),
            )
        })
        .child(content);

    let preview_card = div()
        .relative()
        .w_full()
        .min_w_0()
        .flex_none()
        .rounded(px(if modern {
            tokens.radii.lg
        } else {
            tokens.radii.md
        }))
        .border_1()
        .border_color(outer_border)
        // Background media and effects share one rounded clip with the preview chrome.
        .clip_rounded()
        .bg(chrome_bg)
        .text_size(px(tokens.metrics.ui_text_xs))
        .text_color(rgb(ui.text))
        .overflow_hidden()
        .flex()
        .flex_col()
        .when_some(window_layer, |preview, background| {
            preview.child(background)
        })
        .child(titlebar)
        .child(
            div()
                .relative()
                .h(px(184.0))
                .w_full()
                .flex()
                .flex_row()
                .child(activity_rail)
                .child(mini_sidebar)
                .child(workbench),
        );
    // Isolate the preview card from the enclosing Settings TabSurface tint budget
    // so its own candidate theme colors render at true opacity over its preview wallpaper.
    oxideterm_gpui_ui::surface::opaque_control_surface(preview_card)
}

fn settings_application_theme_sample(
    tokens: &ThemeTokens,
    page: ThemePreviewPage,
    i18n: &I18n,
    background: Option<AnyElement>,
    window_background: bool,
) -> AnyElement {
    let ui = tokens.ui;
    let card_bg = if window_background {
        rgba((ui.bg_card << 8) | 0xb3)
    } else {
        rgb(ui.bg_card)
    };
    let field_bg = if window_background {
        rgba((ui.bg_sunken << 8) | 0x99)
    } else {
        rgb(ui.bg_sunken)
    };
    let card_border = rgba((ui.border_strong << 8) | if ui.is_light() { 0x66 } else { 0x55 });

    let body: AnyElement = match page {
        ThemePreviewPage::Connections => div()
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(ui.text_heading))
                            .child(i18n.t("settings_view.tabs.connections")),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded_full()
                            .bg(rgba((ui.accent << 8) | 0x1a))
                            .text_size(px(10.0))
                            .text_color(rgb(ui.accent))
                            .child("SSH"),
                    ),
            )
            .child(
                div()
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(card_border)
                    .bg(card_bg)
                    .overflow_hidden()
                    .clip_rounded()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(5.0))
                            .border_b_1()
                            .border_color(card_border)
                            .flex()
                            .justify_between()
                            .text_size(px(10.0))
                            .text_color(rgb(ui.text_muted))
                            .child(i18n.t("sessionManager.table.host"))
                            .child(i18n.t("sessionManager.table.username")),
                    )
                    .children(
                        [
                            ("prod.example.com", "ops", ui.success),
                            ("build.example.com", "builder", ui.warning),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (host, user, dot))| {
                            div()
                                .px(px(10.0))
                                .py(px(7.0))
                                .when(idx > 0, |row| row.border_t_1().border_color(card_border))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(div().size(px(6.0)).rounded_full().bg(rgb(dot)))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(rgb(ui.text))
                                                .child(host),
                                        ),
                                )
                                .child(div().flex_none().text_color(rgb(ui.text_muted)).child(user))
                        }),
                    ),
            )
            .into_any_element(),
        ThemePreviewPage::Sftp => div()
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(ui.text_heading))
                            .child(i18n.t("settings_view.tabs.sftp")),
                    )
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(tokens.radii.xs))
                            .border_1()
                            .border_color(card_border)
                            .bg(field_bg)
                            .text_size(px(10.0))
                            .text_color(rgb(ui.text_secondary))
                            .child("/srv/app"),
                    ),
            )
            .child(
                div()
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(card_border)
                    .bg(card_bg)
                    .overflow_hidden()
                    .clip_rounded()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(5.0))
                            .border_b_1()
                            .border_color(card_border)
                            .flex()
                            .justify_between()
                            .text_size(px(10.0))
                            .text_color(rgb(ui.text_muted))
                            .child(i18n.t("sftp.file_list.col_name"))
                            .child(i18n.t("sftp.file_list.col_size")),
                    )
                    .children(
                        [
                            (LucideIcon::FolderOpen, "src/", "—", ui.accent),
                            (LucideIcon::FileCode, "theme.toml", "2.4 KB", ui.text_muted),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (icon, name, size, icon_color))| {
                            div()
                                .px(px(10.0))
                                .py(px(7.0))
                                .when(idx > 0, |row| row.border_t_1().border_color(card_border))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(theme_preview_icon(icon, 12.0, rgb(icon_color)))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(rgb(ui.text))
                                                .child(name),
                                        ),
                                )
                                .child(div().flex_none().text_color(rgb(ui.text_muted)).child(size))
                        }),
                    ),
            )
            .into_any_element(),
        ThemePreviewPage::NewConnection => {
            let mini_field = |label_key: &str, value: &str| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(ui.text_muted))
                            .child(i18n.t(label_key)),
                    )
                    .child(
                        div()
                            .h(px(24.0))
                            .px(px(7.0))
                            .rounded(px(tokens.radii.xs))
                            .border_1()
                            .border_color(card_border)
                            .bg(field_bg)
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(ui.text))
                                    .child(value.to_owned()),
                            ),
                    )
            };
            div()
                .relative()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(ui.text_heading))
                        .child(i18n.t("layout.empty.new_connection")),
                )
                .child(
                    div()
                        .rounded(px(tokens.radii.sm))
                        .border_1()
                        .border_color(card_border)
                        .bg(card_bg)
                        .p(px(10.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(mini_field("ssh.form.host", "prod.example.com"))
                                .child(div().w(px(64.0)).child(mini_field("ssh.form.port", "22"))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_end()
                                .gap(px(8.0))
                                .child(mini_field("ssh.form.username", "ops"))
                                .child(
                                    div()
                                        .flex_none()
                                        .h(px(24.0))
                                        .px(px(10.0))
                                        .rounded(px(if tokens.is_modern_shell() {
                                            12.0
                                        } else {
                                            tokens.radii.xs
                                        }))
                                        .bg(rgb(ui.accent))
                                        .flex()
                                        .items_center()
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(ui.accent_text))
                                        .child(i18n.t("sessionManager.actions.connect")),
                                ),
                        ),
                )
                .into_any_element()
        }
        ThemePreviewPage::Terminal => unreachable!(),
    };

    div()
        .relative()
        .id("theme-preview-application-sample")
        .debug_selector(move || match page {
            ThemePreviewPage::Connections => "theme-preview-connections-sample".into(),
            ThemePreviewPage::Sftp => "theme-preview-sftp-sample".into(),
            ThemePreviewPage::NewConnection => "theme-preview-new-connection-sample".into(),
            ThemePreviewPage::Terminal => unreachable!(),
        })
        .flex_1()
        .min_w_0()
        .h_full()
        .p(px(12.0))
        .bg(if window_background {
            oxideterm_gpui_ui::surface::tab_base_background(tokens)
        } else {
            rgb(ui.bg)
        })
        .flex()
        .flex_col()
        .when_some(background, |sample, background| sample.child(background))
        .child(body)
        .into_any_element()
}

pub fn settings_application_palette_swatch(tokens: &ThemeTokens, ui: AppUiColors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(3.0))
        .rounded(px(tokens.radii.xs))
        .border_1()
        .border_color(rgb(ui.border))
        .bg(rgb(ui.bg))
        .px(px(5.0))
        .py(px(2.0))
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(ui.text))
                .child("Aa"),
        )
        .child(
            div()
                .px(px(5.0))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(ui.accent))
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(ui.accent_text))
                .child("Aa"),
        )
        .children([ui.bg_panel, ui.border, ui.text_muted].map(|color| {
            div()
                .flex_none()
                .size(px(9.0))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(color))
        }))
}

fn settings_terminal_theme_sample(
    tokens: &ThemeTokens,
    settings: &PersistedSettings,
    terminal_name: String,
    i18n: &I18n,
    background: Option<AnyElement>,
    window_background: bool,
) -> AnyElement {
    // This is a static terminal sample, so it can live outside WorkspaceApp
    // without knowing anything about panes, sessions, or live terminal state.
    let terminal = tokens.terminal;
    let mono_font = settings
        .terminal
        .font_family
        .terminal_family_name(&settings.terminal.custom_font_family);
    let ansi_dots = [
        terminal.black,
        terminal.red,
        terminal.green,
        terminal.yellow,
        terminal.blue,
        terminal.magenta,
        terminal.cyan,
        terminal.white,
    ];
    div()
        .relative()
        .id("theme-preview-terminal-sample")
        .debug_selector(|| "theme-preview-terminal-sample".into())
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(if window_background {
            let alpha =
                (tokens.metrics.terminal_vibrancy_alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
            rgba((terminal.background << 8) | alpha)
        } else {
            rgb(terminal.background)
        })
        .px(px(14.0))
        .pt(px(12.0))
        .pb(px(9.0))
        .flex()
        .flex_col()
        .justify_between()
        .when_some(background, |sample, background| sample.child(background))
        .child(
            div()
                .relative()
                .font_family(mono_font.clone())
                .text_size(px(tokens.metrics.ui_text_xs))
                .line_height(px(tokens.metrics.settings_theme_preview_line_height))
                .text_color(rgb(terminal.foreground))
                .whitespace_nowrap()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().text_color(rgb(terminal.cyan)).child("~/project"))
                        .child(
                            div()
                                .px(px(5.0))
                                .rounded(px(4.0))
                                .bg(rgba((terminal.magenta << 8) | 0x22))
                                .text_size(px(10.0))
                                .line_height(px(15.0))
                                .text_color(rgb(terminal.magenta))
                                .child("main"),
                        )
                        .child(div().text_color(rgb(terminal.blue)).child("git"))
                        .child(div().text_color(rgb(terminal.foreground)).child("status")),
                )
                .child(
                    div()
                        .text_color(rgb(terminal.green))
                        .child(i18n.t("settings_view.appearance.theme_preview_added")),
                )
                .child(
                    div()
                        .text_color(rgb(terminal.yellow))
                        .child(i18n.t("settings_view.appearance.theme_preview_modified")),
                )
                .child(
                    div()
                        .text_color(rgb(terminal.red))
                        .child(i18n.t("settings_view.appearance.theme_preview_deleted")),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().text_color(rgb(terminal.green)).child("❯"))
                        .child(
                            div()
                                .w(px(7.0))
                                .h(px(14.0))
                                .rounded(px(1.5))
                                .bg(rgb(terminal.cursor)),
                        ),
                ),
        )
        .child(
            div()
                .relative()
                .pt(px(7.0))
                .border_t_1()
                .border_color(rgba((terminal.foreground << 8) | 0x18))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(mono_font)
                        .text_size(px(10.0))
                        .text_color(rgba((terminal.foreground << 8) | 0x8c))
                        .child(terminal_name),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .children(ansi_dots.into_iter().map(|color| {
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .border_1()
                                .border_color(rgba((terminal.foreground << 8) | 0x24))
                                .bg(rgb(color))
                        })),
                ),
        )
        .into_any_element()
}

pub fn settings_theme_palette_swatch(tokens: &ThemeTokens, terminal: TerminalTheme) -> Div {
    let mut swatch = div()
        .flex()
        .items_center()
        .gap(px(3.0))
        .rounded(px(tokens.radii.xs))
        .border_1()
        .border_color(rgb(tokens.ui.border))
        .bg(rgb(terminal.background))
        .px(px(5.0))
        .py(px(2.0))
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(terminal.foreground))
                .child("Aa"),
        );
    for color in [
        terminal.red,
        terminal.green,
        terminal.yellow,
        terminal.blue,
        terminal.magenta,
        terminal.cyan,
    ] {
        swatch = swatch.child(
            div()
                .flex_none()
                .size(px(9.0))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(color)),
        );
    }
    swatch
}

pub fn settings_theme_editor_preview(
    tokens: &ThemeTokens,
    editor_name: &str,
    terminal: TerminalTheme,
    ui: AppUiColors,
    mono_font_family: SharedString,
    background: Option<AnyElement>,
    background_scope: oxideterm_settings::BackgroundScope,
) -> AnyElement {
    // The editor preview renders candidate colors directly from the draft
    // palette; save/delete/cancel behavior remains in the app modal wrapper.
    let window_background =
        background.is_some() && background_scope == oxideterm_settings::BackgroundScope::Window;
    div()
        .relative()
        // The scroll body may contain a much taller UI palette. Keep the
        // preview at its intrinsic height instead of letting flexbox collapse it.
        .flex_none()
        .rounded(px(tokens.radii.sm))
        .clip_rounded()
        .border_1()
        .border_color(rgb(tokens.ui.border))
        .bg(rgb(terminal.background))
        .overflow_hidden()
        .flex()
        .flex_col()
        .when_some(background, |preview, background| preview.child(background))
        .child(
            div()
                .relative()
                .px(px(12.0))
                .py(px(6.0))
                .bg(if window_background {
                    rgba(0x00000000)
                } else {
                    rgb(ui.bg_panel)
                })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(settings_appearance_preview_dot(
                    terminal.red,
                    THEME_EDITOR_CHROME_DOT_SIZE,
                ))
                .child(settings_appearance_preview_dot(
                    terminal.yellow,
                    THEME_EDITOR_CHROME_DOT_SIZE,
                ))
                .child(settings_appearance_preview_dot(
                    terminal.green,
                    THEME_EDITOR_CHROME_DOT_SIZE,
                ))
                .child(
                    div()
                        .ml(px(8.0))
                        .text_size(px(THEME_EDITOR_SWATCH_LABEL_SIZE))
                        .text_color(rgb(ui.text_muted))
                        .child(format!("Terminal - {editor_name}")),
                ),
        )
        .child(
            div()
                .relative()
                .p(px(12.0))
                .font_family(mono_font_family)
                .text_size(px(tokens.metrics.ui_text_xs))
                .line_height(px(20.0))
                .text_color(rgb(terminal.foreground))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .child(div().text_color(rgb(terminal.green)).child("user@oxide"))
                        .child(":")
                        .child(div().text_color(rgb(terminal.blue)).child("~/projects"))
                        .child("$ ")
                        .child(div().text_color(rgb(terminal.magenta)).child("git"))
                        .child(" status"),
                )
                .child(
                    div()
                        .text_color(rgb(terminal.yellow))
                        .child("On branch main"),
                )
                .child(
                    div()
                        .text_color(rgb(terminal.cyan))
                        .child("Changes not staged for commit:"),
                )
                .child(
                    div()
                        .flex()
                        .child(div().text_color(rgb(terminal.red)).child("  modified: "))
                        .child("src/main.rs"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().text_color(rgb(terminal.green)).child("user@oxide"))
                        .child(":")
                        .child(div().text_color(rgb(terminal.blue)).child("~"))
                        .child("$ ")
                        .child(
                            div()
                                .w(px(THEME_EDITOR_PREVIEW_CURSOR_WIDTH))
                                .h(px(THEME_EDITOR_PREVIEW_CURSOR_HEIGHT))
                                .bg(rgb(terminal.cursor)),
                        ),
                ),
        )
        .child(
            div()
                .relative()
                .px(px(12.0))
                .py(px(6.0))
                .border_t_1()
                .border_color(rgb(ui.border))
                .bg(if window_background {
                    rgba(0x00000000)
                } else {
                    rgb(ui.bg)
                })
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(settings_theme_editor_preview_badge(
                    tokens,
                    "Active",
                    ui.accent,
                    ui.accent_text,
                    false,
                ))
                .child(settings_theme_editor_preview_badge(
                    tokens,
                    "Hover",
                    ui.bg_hover,
                    ui.text_muted,
                    false,
                ))
                .child(settings_theme_editor_preview_badge(
                    tokens,
                    "Panel",
                    ui.bg_panel,
                    ui.text,
                    true,
                ))
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(settings_appearance_preview_dot(
                            ui.success,
                            THEME_EDITOR_STATUS_DOT_SIZE,
                        ))
                        .child(settings_appearance_preview_dot(
                            ui.warning,
                            THEME_EDITOR_STATUS_DOT_SIZE,
                        ))
                        .child(settings_appearance_preview_dot(
                            ui.error,
                            THEME_EDITOR_STATUS_DOT_SIZE,
                        ))
                        .child(settings_appearance_preview_dot(
                            ui.info,
                            THEME_EDITOR_STATUS_DOT_SIZE,
                        )),
                ),
        )
        .into_any_element()
}

pub fn settings_theme_editor_label(tokens: &ThemeTokens, label: String) -> AnyElement {
    // Modal labels share the small-medium shadcn form label treatment.
    div()
        .text_size(px(tokens.metrics.ui_text_xs))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(rgb(tokens.ui.text))
        .child(label)
        .into_any_element()
}

pub fn next_terminal_theme(settings: &PersistedSettings, forward: bool) -> Option<String> {
    use crate::BUILT_IN_THEME_ORDER;
    let mut custom = settings
        .custom_themes
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    custom.sort_unstable();
    let builtins = &*BUILT_IN_THEME_ORDER;
    let count = custom.len() + builtins.oxide.len() + builtins.classic.len();
    if count == 0 {
        return None;
    }
    let mut ids = custom
        .into_iter()
        .chain(builtins.oxide.iter().copied())
        .chain(builtins.classic.iter().copied());
    let index = ids
        .clone()
        .position(|id| id == settings.terminal.theme)
        .unwrap_or(0);
    let offset = if forward { 1 } else { count - 1 };
    ids.nth((index + offset) % count).map(str::to_owned)
}

pub fn settings_theme_editor_name_duplicate_row(
    name_label: AnyElement,
    name_input: AnyElement,
    duplicate_row: Option<AnyElement>,
) -> AnyElement {
    // The name/base-theme row is pure form layout. The app owns the input focus
    // and select overlay behavior supplied through the child elements.
    div()
        .flex()
        .flex_row()
        .items_end()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(name_label)
                .child(name_input),
        )
        .when_some(duplicate_row, |row, duplicate| row.child(duplicate))
        .into_any_element()
}

pub fn settings_theme_editor_duplicate_row(label: AnyElement, select: AnyElement) -> AnyElement {
    // Base-theme selection has a fixed width in Tauri; app-side select handling
    // still owns opening, anchors, and mutation.
    div()
        .w(px(180.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(label)
        .child(select)
        .into_any_element()
}

pub fn settings_theme_editor_text_input(
    tokens: &ThemeTokens,
    control: Div,
    kind: ThemeEditorTextInputKind,
    mono_font_family: SharedString,
) -> Div {
    // This builds only the visual text-input primitive. Mouse/IME handlers and
    // anchor probes are attached by the app around the returned control.
    let control = control
        .h(px(SETTINGS_THEME_EDITOR_INPUT_HEIGHT))
        .cursor(gpui::CursorStyle::IBeam);
    match kind {
        ThemeEditorTextInputKind::Form => control.w_full(),
        ThemeEditorTextInputKind::InlineColor => control
            .w(px(THEME_EDITOR_INLINE_COLOR_INPUT_WIDTH))
            .h(px(THEME_EDITOR_INLINE_COLOR_INPUT_HEIGHT))
            .px(px(THEME_EDITOR_INLINE_COLOR_INPUT_PADDING_X))
            .rounded(px(tokens.radii.sm))
            .text_size(px(THEME_EDITOR_SWATCH_LABEL_SIZE))
            .font_family(mono_font_family),
    }
}

pub fn settings_theme_editor_color_grid(cells: Vec<AnyElement>) -> AnyElement {
    // Terminal color editing uses one flat four-column grid, matching Tauri's
    // ThemeEditorModal color matrix.
    div()
        .w_full()
        .grid()
        .grid_cols(4)
        .gap_x(px(16.0))
        .gap_y(px(12.0))
        .children(cells)
        .into_any_element()
}

pub fn settings_theme_editor_color_section(
    tokens: &ThemeTokens,
    title: String,
    cells: Vec<AnyElement>,
) -> AnyElement {
    // UI colors are grouped under section headers, but individual cells still
    // use the same grid contract as terminal colors.
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .pb(px(4.0))
                .border_b_1()
                .border_color(rgba((tokens.ui.border << 8) | 0x66))
                .text_size(px(tokens.metrics.ui_text_xs))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(tokens.ui.text_muted))
                .child(title),
        )
        .child(settings_theme_editor_color_grid(cells))
        .into_any_element()
}

pub fn settings_theme_editor_color_swatch(tokens: &ThemeTokens, color: u32) -> Div {
    // The swatch is visual chrome only; app-side handlers decide whether it
    // focuses an input, opens a picker, or does nothing.
    div()
        .size(px(28.0))
        .rounded(px(tokens.radii.sm))
        .border_1()
        .border_color(rgba((tokens.ui.border << 8) | 0x99))
        .bg(rgb(color))
        .shadow_sm()
        .cursor_pointer()
}

pub fn settings_theme_editor_color_value(
    tokens: &ThemeTokens,
    color: String,
    mono_font_family: SharedString,
) -> Div {
    // Non-focused color values are rendered as clickable monospace text. The
    // app attaches focus behavior so IME state remains out of this view crate.
    div()
        .text_size(px(THEME_EDITOR_SWATCH_LABEL_SIZE))
        .line_height(px(12.0))
        .font_family(mono_font_family)
        .text_color(rgba((tokens.ui.text << 8) | 0xb3))
        .cursor(gpui::CursorStyle::IBeam)
        .hover(|hex| hex.text_color(rgb(tokens.ui.accent)))
        .child(color)
}

pub fn settings_theme_editor_color_cell(
    tokens: &ThemeTokens,
    label: String,
    swatch: AnyElement,
    value_control: AnyElement,
) -> AnyElement {
    // Color cells own the stable two-column layout. The caller supplies the
    // interactive swatch/value controls so focus and mutation stay app-local.
    div()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(swatch)
        .child(
            div()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(THEME_EDITOR_SWATCH_LABEL_SIZE))
                        .line_height(px(12.0))
                        .text_color(rgb(tokens.ui.text_muted))
                        .truncate()
                        .child(label),
                )
                .child(value_control),
        )
        .into_any_element()
}

pub fn settings_background_thumbnails_layout(thumbnails: Vec<AnyElement>) -> AnyElement {
    // Chunk thumbnails into fixed 4-column flex rows with trailing spacers so
    // gaps never force early wrapping and every row spans 100% width cleanly.
    let mut rows = div().w_full().min_w_0().flex().flex_col().gap(px(8.0));
    let mut iter = thumbnails.into_iter().peekable();
    while iter.peek().is_some() {
        let mut row = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_row()
            .gap(px(8.0));
        let mut filled = 0;
        while filled < BACKGROUND_GALLERY_COLUMNS
            && let Some(thumbnail) = iter.next()
        {
            row = row.child(div().flex_1().min_w_0().child(thumbnail));
            filled += 1;
        }
        while filled < BACKGROUND_GALLERY_COLUMNS {
            row = row.child(div().flex_1().min_w_0());
            filled += 1;
        }
        rows = rows.child(row);
    }
    rows.into_any_element()
}

pub fn settings_background_gallery_footer_toggle(
    tokens: &ThemeTokens,
    label: String,
    expanded: bool,
) -> gpui::Stateful<Div> {
    // Full-width low-chrome toggle bar lets users expand a capped 2-row
    // gallery without introducing a nested vertical scroll container.
    let mut chevron = gpui::svg()
        .path("lucide/chevron-down.svg")
        .size(px(14.0))
        .text_color(rgb(tokens.ui.text_muted));
    if expanded {
        chevron = chevron.with_transformation(gpui::Transformation::rotate(gpui::radians(
            std::f32::consts::PI,
        )));
    }
    div()
        .id("settings-bg-gallery-footer-toggle")
        .w_full()
        .h(px(30.0))
        .px(px(12.0))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(rgba((tokens.ui.border << 8) | 0x66))
        .bg(rgba((tokens.ui.bg_sunken << 8) | 0x4d))
        .hover(|style| {
            style
                .bg(rgb(tokens.ui.bg_hover))
                .border_color(rgb(tokens.ui.border))
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .cursor_pointer()
        .text_size(px(tokens.metrics.ui_text_xs))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(rgb(tokens.ui.text_secondary))
        .child(label)
        .child(chevron)
}

pub fn settings_background_gallery(
    tokens: &ThemeTokens,
    title: String,
    actions: AnyElement,
    thumbnails: AnyElement,
) -> AnyElement {
    // The gallery shell owns spacing and title/action placement. File picking
    // and clear-all behavior stay in the app-provided action elements.
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(tokens.ui.text))
                        .child(title),
                )
                .child(actions),
        )
        .child(thumbnails)
        .into_any_element()
}

pub fn settings_background_empty_hint(tokens: &ThemeTokens, label: String) -> AnyElement {
    // Empty gallery text is just display state; the app decides when no
    // background image exists.
    div()
        .text_size(px(tokens.metrics.ui_text_xs))
        .text_color(rgb(tokens.ui.text_muted))
        .child(label)
        .into_any_element()
}

pub fn settings_background_thumbnail_frame(
    tokens: &ThemeTokens,
    image_path: &str,
    image_source: gpui::ImageSource,
    active: bool,
    active_label: String,
    format_label: String,
    image_fallback_icon: impl Fn() -> AnyElement + 'static,
) -> Div {
    // The frame owns crop, fallback, active border, and badge. Select/remove
    // mouse handlers are intentionally attached by the app after construction.
    let fallback_label = std::path::Path::new(image_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(image_path)
        .to_string();
    let fallback_text_size = tokens.metrics.ui_text_xs;
    let fallback_text_color = tokens.ui.text_muted;
    let fallback_bg = tokens.ui.bg_sunken;
    let thumbnail_radius = tokens.radii.md;
    let image = img(image_source)
        // An absolute image uses the resolved aspect-ratio frame height instead
        // of contributing its intrinsic height and losing its lower corners to overflow.
        .absolute()
        .inset_0()
        .w_full()
        .h_full()
        .object_fit(ObjectFit::Cover)
        // Tauri uses `rounded-md overflow-hidden` on the thumbnail wrapper.
        // GPUI does not clip image children through that wrapper reliably, so
        // the image owns the same rounded mask as the frame.
        .rounded(px(thumbnail_radius))
        .with_fallback(move || {
            div()
                .w_full()
                .h_full()
                .rounded(px(thumbnail_radius))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .bg(rgb(fallback_bg))
                .child(image_fallback_icon())
                .child(
                    div()
                        .max_w_full()
                        .px(px(8.0))
                        .text_size(px(fallback_text_size))
                        .text_color(rgb(fallback_text_color))
                        .truncate()
                        .child(fallback_label.clone()),
                )
                .into_any_element()
        });

    let mut thumbnail = div()
        .relative()
        .w_full()
        .rounded(px(thumbnail_radius))
        .overflow_hidden()
        .border_2()
        .border_color(rgb(if active {
            tokens.ui.accent
        } else {
            tokens.ui.border
        }))
        .cursor_pointer()
        // Keep the crop owned by the wrapper so the rounded border and image
        // match the browser BackgroundImageSection thumbnail.
        .child(image)
        .child(
            oxideterm_gpui_ui::badge::status_pill(
                tokens,
                format_label,
                oxideterm_gpui_ui::badge::StatusPillOptions::new(
                    oxideterm_gpui_ui::badge::StatusTone::Neutral,
                )
                .compact(),
            )
            .absolute()
            .top(px(6.0))
            .left(px(6.0))
            .rounded(px(tokens.radii.sm))
            .bg(rgba((tokens.ui.bg_elevated << 8) | 0xe6))
            .text_color(rgb(tokens.ui.text)),
        );
    thumbnail.style().aspect_ratio = Some(BACKGROUND_THUMBNAIL_ASPECT_RATIO);
    thumbnail.when(active, |thumb| {
        thumb.child(
            div()
                .absolute()
                .bottom(px(8.0))
                .left(px(8.0))
                .rounded(px(tokens.radii.sm))
                .bg(rgb(tokens.ui.accent))
                .px(px(tokens.metrics.settings_background_badge_padding_x))
                .py(px(tokens.metrics.settings_background_badge_padding_y))
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(tokens.ui.accent_text))
                .child(active_label),
        )
    })
}

pub fn settings_background_clear_all_button(
    tokens: &ThemeTokens,
    label: String,
    icon: AnyElement,
) -> Div {
    // Clear-all uses destructive styling, but the actual destructive mutation
    // is attached by the app after this visual builder returns.
    div()
        .h(px(tokens.metrics.settings_appearance_action_height))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(px(tokens.radii.md))
        .text_size(px(tokens.metrics.ui_text_xs))
        .text_color(rgb(tokens.ui.error))
        .cursor_pointer()
        .hover(|style| style.bg(rgba((tokens.ui.error << 8) | 0x14)))
        .child(icon)
        .child(label)
}

pub fn settings_background_thumbnail_remove_button(
    tokens: &ThemeTokens,
    close_icon: AnyElement,
) -> Div {
    // The close button is visual chrome only; callers attach the destructive
    // intent so file and gallery state remain in the owning settings Entity.
    div()
        .absolute()
        .top(px(6.0))
        .right(px(6.0))
        .p(px(3.0))
        .rounded(px(tokens.radii.sm))
        .bg(rgba(0x00000099))
        .text_color(rgb(tokens.ui.text))
        .child(close_icon)
}

pub(crate) fn background_tab_icon(icon: crate::SettingsBackgroundTabIcon) -> &'static str {
    use crate::SettingsBackgroundTabIcon;
    match icon {
        SettingsBackgroundTabIcon::Activity => "lucide/activity.svg",
        SettingsBackgroundTabIcon::ArrowLeftRight => "lucide/arrow-left-right.svg",
        SettingsBackgroundTabIcon::Bell => "lucide/bell.svg",
        SettingsBackgroundTabIcon::Cloud => "lucide/cloud.svg",
        SettingsBackgroundTabIcon::Code2 => "lucide/code-2.svg",
        SettingsBackgroundTabIcon::Folder => "lucide/folder.svg",
        SettingsBackgroundTabIcon::FolderInput => "lucide/folder-input.svg",
        SettingsBackgroundTabIcon::Gauge => "lucide/gauge.svg",
        SettingsBackgroundTabIcon::ListTree => "lucide/list-tree.svg",
        SettingsBackgroundTabIcon::Monitor => "lucide/monitor.svg",
        SettingsBackgroundTabIcon::Network => "lucide/network.svg",
        SettingsBackgroundTabIcon::Puzzle => "lucide/puzzle.svg",
        SettingsBackgroundTabIcon::Rocket => "lucide/rocket.svg",
        SettingsBackgroundTabIcon::Settings => "lucide/settings.svg",
        SettingsBackgroundTabIcon::Terminal => "lucide/terminal.svg",
    }
}

pub fn settings_background_tabs_section(
    tokens: &ThemeTokens,
    title: String,
    hint: String,
    pills: Vec<AnyElement>,
) -> AnyElement {
    // The tabs section owns the three-column visual layout. Callers build each
    // pill with app-owned toggle handlers.
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(tokens.ui.text))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(tokens.ui.text_muted))
                        .child(hint),
                ),
        )
        .child(
            div()
                .w_full()
                .grid()
                .grid_cols(3)
                .gap(px(10.0))
                .children(pills),
        )
        .into_any_element()
}

pub fn settings_background_tab_pill(
    tokens: &ThemeTokens,
    label: String,
    icon: AnyElement,
    enabled: bool,
) -> Div {
    // Background tab pills are static option rows. The app supplies translated
    // labels and rendered icons, then wires click-to-toggle behavior.
    div()
        .h(px(40.0))
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(rgb(if enabled {
            tokens.ui.accent
        } else {
            tokens.ui.border
        }))
        .bg(if enabled {
            rgba((tokens.ui.accent << 8) | 0x1a)
        } else {
            rgba(0x00000000)
        })
        .px(px(14.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .text_color(rgb(if enabled {
            tokens.ui.accent
        } else {
            tokens.ui.text_muted
        }))
        .cursor_pointer()
        .child(icon)
        .child(div().truncate().child(label))
}

fn settings_appearance_preview_dot(color: u32, size: f32) -> AnyElement {
    div()
        .size(px(size))
        .rounded_full()
        .bg(rgb(color))
        .into_any_element()
}

fn settings_theme_editor_preview_badge(
    tokens: &ThemeTokens,
    label: &'static str,
    background: u32,
    text: u32,
    bordered: bool,
) -> AnyElement {
    div()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(tokens.radii.sm))
        .text_size(px(9.0))
        .text_color(rgb(text))
        .bg(rgb(background))
        .when(bordered, |badge| {
            badge.border_1().border_color(rgb(tokens.ui.border))
        })
        .child(label)
        .into_any_element()
}
