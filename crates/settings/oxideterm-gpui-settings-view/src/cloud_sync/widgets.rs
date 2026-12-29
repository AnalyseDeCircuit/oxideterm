// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Presentational builders for the GPUI Cloud Sync panel.
//!
//! Hosts provide localized text, focus and actions; both targets use these controls.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, CursorStyle, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Styled, Window, div, px, relative, rgb, rgba,
};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
};
use oxideterm_gpui_ui::select::{
    select_inline_menu, select_inline_trigger_chrome, select_option_action,
    select_option_element_highlighted, with_select_chevron,
};
use oxideterm_gpui_ui::{
    StatusPillOptions, StatusTone, SurfaceKind, SurfaceOptions, SurfacePadding,
    control_border_color, control_field_fill_color, control_soft_hover_color, semantic_surface,
    status_pill_element,
};
use oxideterm_theme::ThemeTokens;

// Panel padding is the horizontal gutter around every section inside the
// virtual list. Card padding comes from the settings metrics token so cards
// match the rest of the settings UI.
pub const CLOUD_SYNC_PANEL_PADDING: f32 = 16.0;
pub const CLOUD_SYNC_GRID_GAP: f32 = 12.0;
pub const CLOUD_SYNC_FORM_GRID_GAP: f32 = 14.0;
pub const CLOUD_SYNC_FORM_FIELD_MIN_WIDTH: f32 = 320.0;
pub const CLOUD_SYNC_STAT_PADDING: f32 = 12.0;
pub const CLOUD_SYNC_SECTION_GAP: f32 = 14.0;
pub const CLOUD_SYNC_TOGGLE_GRID_GAP: f32 = 4.0;
pub const CLOUD_SYNC_TOGGLE_OPTION_MIN_WIDTH: f32 = 240.0;
pub const CLOUD_SYNC_TOGGLE_OPTION_PADDING_X: f32 = 8.0;
pub const CLOUD_SYNC_TOGGLE_OPTION_PADDING_Y: f32 = 2.0;

// Alpha values for translucent soft-surface layering.
pub const CLOUD_SYNC_LIST_BORDER_ALPHA: u32 = 0x5C;
pub const CLOUD_SYNC_LIST_BG_ALPHA: u32 = 0x66;
pub const CLOUD_SYNC_SOFT_SURFACE_ALPHA: u32 = 0x73;
pub const CLOUD_SYNC_ACCENT_TINT_ALPHA: u32 = 0x1F;
pub const CLOUD_SYNC_ACCENT_BORDER_ALPHA: u32 = 0x66;
pub const CLOUD_SYNC_ERROR_TINT_ALPHA: u32 = 0x14;
pub const CLOUD_SYNC_WARNING_TINT_ALPHA: u32 = 0x18;
pub const CLOUD_SYNC_WARNING_BORDER_ALPHA: u32 = 0x4D;

pub fn cloud_sync_hairline_color(tokens: &ThemeTokens) -> gpui::Rgba {
    if tokens.is_modern_shell() {
        control_border_color(tokens)
    } else {
        rgba((tokens.ui.border << 8) | 0x66)
    }
}

pub fn cloud_sync_nested_radius(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        tokens.radii.modern_scaled(8.0, 12.0)
    } else {
        tokens.radii.md
    }
}

pub fn cloud_sync_chip_radius(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        tokens.radii.modern_capsule(20.0)
    } else {
        tokens.radii.sm
    }
}

pub fn cloud_sync_nested_fill(tokens: &ThemeTokens) -> gpui::Rgba {
    if tokens.is_modern_shell() {
        control_field_fill_color(tokens)
    } else {
        rgba((tokens.ui.bg_panel << 8) | CLOUD_SYNC_SOFT_SURFACE_ALPHA)
    }
}

pub fn cloud_sync_nested_border(tokens: &ThemeTokens) -> gpui::Rgba {
    if tokens.is_modern_shell() {
        control_border_color(tokens)
    } else {
        rgba((tokens.ui.border << 8) | CLOUD_SYNC_LIST_BORDER_ALPHA)
    }
}

pub fn cloud_sync_button_radius(tokens: &ThemeTokens, height: f32) -> f32 {
    if tokens.is_modern_shell() {
        tokens.radii.modern_capsule(height)
    } else {
        tokens.radii.md
    }
}

/// Base card surface.
///
/// Uses the standard settings card padding from the design tokens so cloud sync
/// cards match the rest of the settings UI visually.
pub fn cloud_sync_card(tokens: &ThemeTokens, has_background_image: bool) -> Div {
    semantic_surface(
        tokens,
        SurfaceOptions::new(SurfaceKind::Inspector)
            .padding(SurfacePadding::Spacious)
            .has_background_image(has_background_image),
    )
    .w_full()
    .min_w(px(0.0))
    .flex()
    .flex_col()
    .gap(px(tokens.metrics.settings_card_gap))
}

/// Wraps a Cloud Sync card with an external Settings-style section header
/// (title, optional muted description, and optional trailing status/actions)
/// sitting above the bordered inspector surface.
pub fn cloud_sync_titled_card(
    tokens: &ThemeTokens,
    title: AnyElement,
    description: Option<AnyElement>,
    trailing: Option<AnyElement>,
    card: Div,
) -> AnyElement {
    let has_description = description.is_some();
    let heading = div()
        .w_full()
        .min_w(px(0.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(tokens.ui.text_heading))
        .child(title);

    let left = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(heading)
        .when_some(description, |col, description| {
            col.child(
                div()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(description),
            )
        });

    let header = div()
        .w_full()
        .min_w(px(0.0))
        .px(px(2.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .justify_between()
        .gap(px(12.0));
    let header = if has_description {
        header.items_start()
    } else {
        header.items_center()
    }
    .child(left)
    .when_some(trailing, |row, trailing| row.child(trailing));

    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(header)
        .child(card)
        .into_any_element()
}

pub fn cloud_sync_section_item(
    tokens: &ThemeTokens,
    index: usize,
    section_count: usize,
    child: AnyElement,
) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.0))
        .px(px(CLOUD_SYNC_PANEL_PADDING))
        .pb(px(CLOUD_SYNC_SECTION_GAP))
        .when(index == 0, |item| item.pt(px(CLOUD_SYNC_PANEL_PADDING)))
        .when(index + 1 == section_count, |item| {
            item.pb(px(CLOUD_SYNC_PANEL_PADDING))
        })
        .child(child)
        .text_size(px(tokens.metrics.ui_text_sm))
        .into_any_element()
}

pub fn cloud_sync_header(
    tokens: &ThemeTokens,
    icon: AnyElement,
    title: AnyElement,
    subtitle: AnyElement,
    status: AnyElement,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.0))
        .pt(px(4.0))
        .pb(px(2.0))
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .flex()
                .items_start()
                .gap(px(10.0))
                .child(
                    div()
                        .pt(px(2.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_sm))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.text_heading))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .line_height(px(18.0))
                                .text_color(rgb(theme.text_muted))
                                .child(subtitle),
                        ),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .rounded(px(999.0))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgba((theme.bg_panel << 8) | CLOUD_SYNC_SOFT_SURFACE_ALPHA))
                .px(px(9.0))
                .py(px(3.0))
                .text_size(px(tokens.metrics.ui_text_xs))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme.accent))
                .child(status),
        )
        .into_any_element()
}

pub fn cloud_sync_sidebar_empty(
    tokens: &ThemeTokens,
    icon: AnyElement,
    title: AnyElement,
    subtitle: AnyElement,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .flex_1()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(px(tokens.metrics.empty_sidebar_padding_x))
        .text_color(rgb(theme.text_muted))
        .child(div().mb_3().child(icon))
        .child(
            div()
                .w_full()
                .text_center()
                .text_size(px(tokens.metrics.empty_sidebar_title_font_size))
                .text_color(rgb(theme.text_muted))
                .child(title),
        )
        .child(
            div()
                .mt_1()
                .w_full()
                .text_center()
                .text_size(px(tokens.metrics.empty_sidebar_subtitle_font_size))
                .text_color(rgb(theme.text_muted))
                .child(subtitle),
        )
        .into_any_element()
}

pub struct CloudSyncGuideExampleElements {
    pub label: AnyElement,
    pub value: AnyElement,
}

/// Builds the Cloud Sync quick-start content inside the collapsible guide card.
pub fn cloud_sync_guide_body(
    tokens: &ThemeTokens,
    description: AnyElement,
    steps: AnyElement,
    examples_title: Option<AnyElement>,
    examples: impl IntoIterator<Item = CloudSyncGuideExampleElements>,
    warning: Option<AnyElement>,
    mono_font_family: gpui::SharedString,
) -> AnyElement {
    let theme = tokens.ui;
    let mut body = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_sm))
                .line_height(px(20.0))
                .text_color(rgb(theme.text_muted))
                .child(description),
        )
        .child(steps);

    let examples = examples.into_iter().collect::<Vec<_>>();
    if let Some(examples_title) = examples_title.filter(|_| !examples.is_empty()) {
        let mut example_card = div()
            .rounded(px(cloud_sync_nested_radius(tokens)))
            .border_1()
            .border_color(cloud_sync_nested_border(tokens))
            .bg(cloud_sync_nested_fill(tokens))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text_heading))
                    .child(examples_title),
            );
        for example in examples {
            example_card = example_card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .line_height(px(18.0))
                    .text_color(rgb(theme.text_muted))
                    .child(example.label)
                    .child(
                        div()
                            .font_family(mono_font_family.clone())
                            .text_color(rgb(theme.accent))
                            .child(example.value),
                    ),
            );
        }
        body = body.child(example_card);
    }

    if let Some(warning) = warning {
        body = body.child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .line_height(px(18.0))
                .text_color(rgb(theme.accent))
                .child(warning),
        );
    }
    body.into_any_element()
}

pub fn cloud_sync_section_title(tokens: &ThemeTokens, title: AnyElement) -> AnyElement {
    div()
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(tokens.ui.text_heading))
        .child(title)
        .into_any_element()
}

pub fn cloud_sync_action_grid(children: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    children
        .into_iter()
        .fold(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0)),
            |row, child| row.child(child),
        )
        .into_any_element()
}

pub fn cloud_sync_main_action_grid(children: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    children
        .into_iter()
        .fold(
            div()
                .w_full()
                .min_w(px(0.0))
                .grid()
                .grid_cols(3)
                .gap(px(CLOUD_SYNC_GRID_GAP)),
            |grid, child| grid.child(child),
        )
        .into_any_element()
}

pub fn cloud_sync_action_panel(tokens: &ThemeTokens, actions: AnyElement) -> AnyElement {
    // The action strip stays light; the toolbar buttons already own their chrome.
    div()
        .w_full()
        .min_w(px(0.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .child(actions)
        .into_any_element()
}

/// Compact pill-style tab bar used beside the Cloud Sync page title.
pub fn cloud_sync_tab_bar(children: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.0))
        .children(children)
}

/// Single tab button for the Cloud Sync tab bar. The caller supplies the
/// label/icon child and attaches the mouse handler so the builder stays free
/// of `WorkspaceApp` dependencies.
pub fn cloud_sync_tab_button(tokens: &ThemeTokens, active: bool, child: AnyElement) -> Div {
    let theme = tokens.ui;
    div()
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(if active {
            rgba((theme.accent << 8) | CLOUD_SYNC_ACCENT_BORDER_ALPHA)
        } else {
            rgba(theme.border << 8)
        })
        .bg(if active {
            rgba((theme.accent << 8) | CLOUD_SYNC_ACCENT_TINT_ALPHA)
        } else {
            rgba(theme.bg_panel << 8)
        })
        .px(px(12.0))
        .py(px(8.0))
        .flex()
        .items_center()
        .gap(px(7.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .text_color(rgb(if active {
            theme.accent
        } else {
            theme.text_muted
        }))
        .when(!active, |button| {
            button.hover(|style| style.bg(rgb(theme.bg_hover)))
        })
        .child(child)
}

pub fn cloud_sync_form_grid(children: impl IntoIterator<Item = AnyElement>) -> Div {
    children.into_iter().fold(
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .gap(px(CLOUD_SYNC_FORM_GRID_GAP)),
        |grid, child| {
            grid.child(
                div()
                    .min_w(px(CLOUD_SYNC_FORM_FIELD_MIN_WIDTH))
                    .flex_1()
                    .child(child),
            )
        },
    )
}

pub fn cloud_sync_toggle_grid(
    tokens: &ThemeTokens,
    children: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let hover_bg = if tokens.is_modern_shell() {
        control_soft_hover_color(tokens)
    } else {
        rgb(tokens.ui.bg_hover)
    };
    let row_radius = if tokens.is_modern_shell() {
        tokens.radii.modern_row()
    } else {
        tokens.radii.sm
    };
    children
        .into_iter()
        .fold(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .gap_x(px(14.0))
                .gap_y(px(CLOUD_SYNC_TOGGLE_GRID_GAP)),
            |grid, child| {
                grid.child(
                    div()
                        .min_w(px(CLOUD_SYNC_TOGGLE_OPTION_MIN_WIDTH))
                        .flex_1()
                        .rounded(px(row_radius))
                        .px(px(CLOUD_SYNC_TOGGLE_OPTION_PADDING_X))
                        .py(px(CLOUD_SYNC_TOGGLE_OPTION_PADDING_Y))
                        .hover(move |item| item.bg(hover_bg))
                        .child(child),
                )
            },
        )
        .into_any_element()
}

pub fn cloud_sync_status_list(
    tokens: &ThemeTokens,
    title: AnyElement,
    rows: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    rows.into_iter()
        .fold(cloud_sync_preview_block(tokens, title), |list, row| {
            list.child(row)
        })
        .into_any_element()
}

pub fn cloud_sync_status_row(
    tokens: &ThemeTokens,
    label: AnyElement,
    detail: Option<AnyElement>,
    status: AnyElement,
    accent: bool,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .w_full()
        .min_w(px(0.0))
        .py(px(4.0))
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(label),
                )
                .when_some(detail, |content, detail| {
                    content.child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(detail),
                    )
                }),
        )
        .child(
            status_pill_element(
                tokens,
                status,
                StatusPillOptions::new(if accent {
                    StatusTone::Accent
                } else {
                    StatusTone::Neutral
                })
                .compact(),
            )
            .flex_shrink_0(),
        )
        .into_any_element()
}

pub fn cloud_sync_button_options(variant: ButtonVariant, disabled: bool) -> ToolbarButtonOptions {
    ToolbarButtonOptions {
        button: ButtonOptions {
            variant,
            size: ButtonSize::Sm,
            radius: ButtonRadius::Md,
            disabled,
        },
        ..ToolbarButtonOptions::default()
    }
}

pub fn cloud_sync_inline_button_options(tokens: &ThemeTokens) -> ToolbarButtonOptions {
    ToolbarButtonOptions {
        button: ButtonOptions {
            variant: ButtonVariant::Outline,
            size: ButtonSize::Sm,
            radius: ButtonRadius::Md,
            disabled: false,
        },
        padding_x: Some(10.0),
        font_size: Some(tokens.metrics.ui_text_xs),
        ..ToolbarButtonOptions::default()
    }
}

pub fn cloud_sync_secret_clear_button_options(tokens: &ThemeTokens) -> ToolbarButtonOptions {
    ToolbarButtonOptions {
        height: Some(tokens.metrics.ui_control_height),
        padding_x: Some(12.0),
        ..cloud_sync_inline_button_options(tokens)
    }
}

pub fn cloud_sync_status_card(
    tokens: &ThemeTokens,
    has_background_image: bool,
    progress: Option<AnyElement>,
    error: Option<AnyElement>,
    facts: AnyElement,
    meta: AnyElement,
) -> AnyElement {
    let theme = tokens.ui;
    // Status card with progress/error above, then stat grid, then metadata.
    cloud_sync_card(tokens, has_background_image)
        .when_some(progress, |card, progress| card.child(progress))
        .when_some(error, |card, error| card.child(error))
        .child(facts)
        .child(
            div()
                .w_full()
                .h(px(1.0))
                .bg(rgba((theme.border << 8) | 0x40)),
        )
        .child(meta)
        .into_any_element()
}

pub fn cloud_sync_fact_grid(children: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    children
        .into_iter()
        .fold(
            div()
                .w_full()
                .min_w(px(0.0))
                .grid()
                .grid_cols(2)
                .gap(px(CLOUD_SYNC_GRID_GAP)),
            |grid, child| grid.child(child),
        )
        .into_any_element()
}

/// A single stat item — label above value, no border, clean typography.
pub fn cloud_sync_fact_card(
    tokens: &ThemeTokens,
    label: AnyElement,
    value: AnyElement,
    value_uses_mono: bool,
    mono_font: Option<gpui::SharedString>,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child(label),
        )
        .child(
            div()
                .min_w(px(0.0))
                .text_size(px(tokens.metrics.ui_text_sm))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text_heading))
                .when(value_uses_mono, |item| {
                    item.font_family(mono_font.unwrap_or_else(|| "monospace".into()))
                })
                .child(value),
        )
        .into_any_element()
}

pub fn cloud_sync_progress_view(
    tokens: &ThemeTokens,
    stage: AnyElement,
    count: AnyElement,
    ratio: f32,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .text_size(px(tokens.metrics.ui_text_sm))
                .text_color(rgb(theme.text))
                .child(stage)
                .child(count),
        )
        .child(
            div()
                .h(px(4.0))
                .w_full()
                .rounded(px(999.0))
                .bg(rgb(theme.bg_hover))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(ratio.clamp(0.0, 1.0)))
                        .rounded(px(999.0))
                        .bg(rgb(theme.accent)),
                ),
        )
        .into_any_element()
}

pub fn cloud_sync_error_view(
    tokens: &ThemeTokens,
    message: impl Into<gpui::SharedString>,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .rounded(px(cloud_sync_nested_radius(tokens)))
        .border_1()
        .border_color(rgba((theme.error << 8) | 0x66))
        .bg(rgba((theme.error << 8) | CLOUD_SYNC_ERROR_TINT_ALPHA))
        .px(px(12.0))
        .py(px(8.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .line_height(px(20.0))
        .text_color(rgb(theme.error))
        .child(message.into())
        .into_any_element()
}

pub fn cloud_sync_meta_block(
    tokens: &ThemeTokens,
    lines: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    lines
        .into_iter()
        .fold(
            div()
                .w_full()
                .min_w(px(0.0))
                .pt(px(4.0))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .text_size(px(tokens.metrics.ui_text_xs))
                .line_height(px(18.0))
                .text_color(rgb(tokens.ui.text_muted)),
            |block, line| block.child(line),
        )
        .into_any_element()
}

pub fn cloud_sync_meta_line(content: AnyElement) -> AnyElement {
    div()
        .min_w(px(0.0))
        .overflow_hidden()
        .child(content)
        .into_any_element()
}

pub fn cloud_sync_preview_card(
    tokens: &ThemeTokens,
    has_background_image: bool,
    title: AnyElement,
    fact_rows: impl IntoIterator<Item = AnyElement>,
    warning: Option<String>,
    body: impl IntoIterator<Item = AnyElement>,
    actions: AnyElement,
) -> AnyElement {
    let theme = tokens.ui;
    let card = fact_rows.into_iter().fold(
        cloud_sync_card(tokens, has_background_image).gap(px(12.0)),
        |card, row| card.child(row),
    );
    let card = warning.into_iter().fold(card, |card, warning| {
        card.child(
            div()
                .rounded(px(cloud_sync_nested_radius(tokens)))
                .border_1()
                .border_color(rgba((theme.warning << 8) | CLOUD_SYNC_WARNING_BORDER_ALPHA))
                .bg(rgba((theme.warning << 8) | CLOUD_SYNC_WARNING_TINT_ALPHA))
                .px(px(12.0))
                .py(px(8.0))
                .text_size(px(tokens.metrics.ui_text_xs))
                .line_height(px(18.0))
                .text_color(rgb(theme.text))
                .child(warning),
        )
    });
    let card = body
        .into_iter()
        .fold(card, |card, child| card.child(child))
        .child(
            div()
                .w_full()
                .pt(px(10.0))
                .border_t_1()
                .border_color(cloud_sync_hairline_color(tokens))
                .child(actions),
        );
    cloud_sync_titled_card(tokens, title, None, None, card)
}

pub fn cloud_sync_preview_block(tokens: &ThemeTokens, title: AnyElement) -> Div {
    let theme = tokens.ui;
    div()
        .w_full()
        .min_w(px(0.0))
        .rounded(px(cloud_sync_nested_radius(tokens)))
        .border_1()
        .border_color(cloud_sync_nested_border(tokens))
        .bg(cloud_sync_nested_fill(tokens))
        .p(px(CLOUD_SYNC_STAT_PADDING))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text_heading))
                .child(title),
        )
}

pub fn cloud_sync_list_item(
    tokens: &ThemeTokens,
    title: AnyElement,
    meta: Option<AnyElement>,
    title_uses_mono: bool,
    mono_font: Option<gpui::SharedString>,
) -> AnyElement {
    let theme = tokens.ui;
    let title_el = div()
        .min_w(px(0.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme.text))
        .when(title_uses_mono, |item| {
            item.font_family(mono_font.unwrap_or_else(|| "monospace".into()))
        })
        .child(title);
    div()
        .w_full()
        .min_w(px(0.0))
        .py(px(4.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(title_el)
        .when_some(meta, |item, meta| {
            item.child(
                div()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(meta),
            )
        })
        .into_any_element()
}

pub fn cloud_sync_list_more(
    tokens: &ThemeTokens,
    label: impl Into<gpui::SharedString>,
) -> AnyElement {
    div()
        .text_size(px(tokens.metrics.ui_text_xs))
        .text_color(rgb(tokens.ui.text_muted))
        .child(label.into())
        .into_any_element()
}

pub fn cloud_sync_check_row(
    tokens: &ThemeTokens,
    checked: bool,
    disabled: bool,
    label: AnyElement,
    meta: Option<AnyElement>,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(tokens.metrics.ui_text_sm))
        .cursor(if disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .opacity(if disabled { 0.5 } else { 1.0 })
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if !disabled {
                listener(event, window, cx);
            }
        })
        .child(
            div()
                .flex_none()
                .size(px(tokens.metrics.ui_checkbox_size))
                .p(px(((tokens.metrics.ui_checkbox_size
                    - 2.0
                    - tokens.metrics.ui_checkbox_icon_size)
                    / 2.0)
                    .max(0.0)))
                .rounded(px(999.0))
                .border_1()
                .border_color(if checked {
                    rgb(theme.accent)
                } else {
                    rgb(theme.border)
                })
                .when(checked, |mark| mark.bg(rgb(theme.accent)))
                .when(checked, |mark| {
                    mark.child(
                        gpui::svg()
                            .path(oxideterm_gpui_ui::icons::LucideIcon::Check.path())
                            .size_full()
                            .text_color(rgb(theme.accent_text)),
                    )
                }),
        )
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_color(if disabled {
                            rgb(theme.text_muted)
                        } else {
                            rgb(theme.text)
                        })
                        .child(label),
                )
                .when_some(meta, |row, meta| {
                    row.child(div().text_color(rgb(theme.text_muted)).child(meta))
                }),
        )
        .into_any_element()
}

pub fn cloud_sync_rollback_backup_row(
    tokens: &ThemeTokens,
    show_top_divider: bool,
    created_at: AnyElement,
    summary: AnyElement,
    action: AnyElement,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .w_full()
        .min_w(px(0.0))
        .py(px(10.0))
        .when(show_top_divider, |row| {
            row.border_t_1()
                .border_color(cloud_sync_hairline_color(tokens))
        })
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_heading))
                        .child(created_at),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(summary),
                ),
        )
        .child(action)
        .into_any_element()
}

pub fn cloud_sync_history_card(
    tokens: &ThemeTokens,
    has_background_image: bool,
    title: AnyElement,
    body: AnyElement,
) -> AnyElement {
    cloud_sync_titled_card(
        tokens,
        title,
        None,
        None,
        cloud_sync_card(tokens, has_background_image)
            .gap(px(8.0))
            .child(body),
    )
}

pub fn cloud_sync_history_empty(tokens: &ThemeTokens, label: AnyElement) -> AnyElement {
    div()
        .text_size(px(tokens.metrics.ui_text_sm))
        .text_color(rgb(tokens.ui.text_muted))
        .child(label)
        .into_any_element()
}

pub fn cloud_sync_history_entry(
    tokens: &ThemeTokens,
    has_error: bool,
    show_top_divider: bool,
    action: AnyElement,
    timestamp: AnyElement,
    chips: Vec<AnyElement>,
    error: Option<AnyElement>,
) -> AnyElement {
    let theme = tokens.ui;
    let dot_color = if has_error {
        theme.error
    } else {
        theme.success
    };
    let chip_radius = cloud_sync_chip_radius(tokens);
    let chip_bg = cloud_sync_nested_fill(tokens);
    div()
        .w_full()
        .min_w(px(0.0))
        .py(px(10.0))
        .when(show_top_divider, |row| {
            row.border_t_1()
                .border_color(cloud_sync_hairline_color(tokens))
        })
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_shrink_0()
                                .size(px(7.0))
                                .rounded_full()
                                .bg(rgb(dot_color)),
                        )
                        .child(
                            div()
                                .min_w(px(0.0))
                                .text_size(px(tokens.metrics.ui_text_sm))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.text_heading))
                                .child(action),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(timestamp),
                ),
        )
        .when(!chips.is_empty(), |row| {
            row.child(
                div()
                    .pl(px(15.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .children(chips.into_iter().map(move |chip| {
                        div()
                            .rounded(px(chip_radius))
                            .bg(chip_bg)
                            .px(px(8.0))
                            .py(px(2.0))
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(chip)
                    })),
            )
        })
        .when_some(error, |item, error| {
            item.child(
                div()
                    .pl(px(15.0))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .line_height(px(18.0))
                    .text_color(rgb(theme.error))
                    .child(error),
            )
        })
        .into_any_element()
}

pub fn cloud_sync_notes_card(
    tokens: &ThemeTokens,
    has_background_image: bool,
    title: AnyElement,
    body: impl Into<gpui::SharedString>,
) -> AnyElement {
    let theme = tokens.ui;
    cloud_sync_titled_card(
        tokens,
        title,
        None,
        None,
        cloud_sync_card(tokens, has_background_image)
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(tokens.metrics.ui_text_sm))
                    .line_height(px(20.0))
                    .text_color(rgb(theme.text_muted))
                    .child(body.into()),
            ),
    )
}

pub fn cloud_sync_field_row(
    tokens: &ThemeTokens,
    label: AnyElement,
    control: AnyElement,
) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(tokens.metrics.settings_row_gap / 4.0))
        .child(label)
        .child(control)
        .into_any_element()
}

pub fn cloud_sync_secret_row(input: AnyElement, action: Option<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .gap(px(8.0))
        .items_end()
        .child(div().flex_1().min_w(px(0.0)).child(input))
        .when_some(action, |row, action| row.child(action))
        .into_any_element()
}

/// Clean toggle row matching the settings row pattern — no individual border.
pub fn cloud_sync_toggle(
    tokens: &ThemeTokens,
    id: impl Into<gpui::ElementId>,
    label: AnyElement,
    checked: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .py(px(5.0))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, listener)
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .text_size(px(tokens.metrics.ui_text_sm))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme.text))
                .child(label),
        )
        .child(oxideterm_gpui_ui::checkbox(tokens, id, String::new(), checked).flex_none())
        .into_any_element()
}

pub fn cloud_sync_form_toggle(
    tokens: &ThemeTokens,
    id: impl Into<gpui::ElementId>,
    label: String,
    checked: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    oxideterm_gpui_ui::checkbox(tokens, id, label, checked)
        .w_full()
        .h(px(tokens.metrics.ui_control_height))
        .on_mouse_down(MouseButton::Left, listener)
        .into_any_element()
}

pub fn cloud_sync_select_field(
    tokens: &ThemeTokens,
    label: AnyElement,
    trigger: AnyElement,
    menu: Option<AnyElement>,
) -> AnyElement {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(tokens.ui.text_muted))
                .child(label),
        )
        .child(trigger)
        .children(menu)
        .into_any_element()
}

pub fn cloud_sync_select_trigger(
    tokens: &ThemeTokens,
    open: bool,
    focused: bool,
    focus_visible: bool,
    value: AnyElement,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let trigger = select_inline_trigger_chrome(tokens, open, focused, focus_visible)
        .on_mouse_down(MouseButton::Left, listener)
        // Match the shared SelectTrigger primitive: the value owns the flexible
        // width and truncates instead of being measured at one-character width.
        .child(div().flex_1().min_w(px(0.0)).truncate().child(value));
    with_select_chevron(tokens, trigger).into_any_element()
}

pub fn cloud_sync_select_menu(
    tokens: &ThemeTokens,
    options: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let mut menu = select_inline_menu(tokens);
    for option in options {
        menu = menu.child(option);
    }
    menu.into_any_element()
}

pub fn cloud_sync_select_option(
    tokens: &ThemeTokens,
    selected: bool,
    highlighted: bool,
    label: AnyElement,
    on_mouse_move: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static,
    on_select: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let option_row = select_option_element_highlighted(tokens, label, selected, highlighted)
        .on_mouse_move(on_mouse_move);
    select_option_action(option_row, false, false, on_select).into_any_element()
}
