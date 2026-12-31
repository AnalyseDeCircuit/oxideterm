// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{SqliteWorkbenchView, toolbar_action, toolbar_sep, toolbar_strip};
use crate::session::{OverviewTabState, SqliteContextMenuTarget, SqliteTabSession};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement, StatusPillOptions, StatusTone,
    button::{ButtonTone, button},
    icons::LucideIcon,
    status_pill, surface,
    typography::tabular_nums_features,
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::SqliteOpenMode;
use oxideterm_theme::ThemeTokens;

// Keep both cards in the existing outer scroll area. Fixed-height rows can
// reserve their full extent while only the part inside the clip is laid out.
fn overview_rows(
    count: usize,
    height: f32,
    row: impl Fn(usize, &App) -> AnyElement + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let clip = window.content_mask().bounds;
            let start = (f32::from(clip.top() - bounds.top()) / height)
                .floor()
                .max(0.) as usize;
            let end = ((f32::from(clip.bottom() - bounds.top()) / height)
                .ceil()
                .max(0.) as usize)
                .min(count);
            let space = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::Definite(px(height)),
            );
            let mut items = Vec::with_capacity(end.saturating_sub(start));
            for i in start..end {
                let mut item = row(i, cx);
                item.layout_as_root(space, window, cx);
                item.prepaint_at(
                    bounds.origin + point(px(0.), px(i as f32 * height)),
                    window,
                    cx,
                );
                items.push(item);
            }
            items
        },
        |_, mut items, window, cx| {
            for item in &mut items {
                item.paint(window, cx);
            }
        },
    )
    .w_full()
    .h(px(count as f32 * height))
    .flex_none()
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn format_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, &ch) in bytes.iter().enumerate() {
        if idx > 0 && (bytes.len() - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch as char);
    }
    out
}

fn render_width_observer(
    view: EntityId,
    viewport_width: std::rc::Rc<std::cell::Cell<f32>>,
) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            if width > 1.0 {
                let prev = viewport_width.get();
                if (width - prev).abs() >= 2.0 {
                    viewport_width.set(width);
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

impl SqliteWorkbenchView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_overview_tab(
        &self,
        inner_id: u64,
        overview: &OverviewTabState,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        has_background: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let hairline = surface::hairline_divider_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let card_bg = self.card_bg(tokens, has_background);
        if let Some(b) = session.backend() {
            return div()
                .id(("db-metrics", inner_id))
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(b.driver.capabilities().engine_name.clone()),
                )
                .children(b.metrics.iter().map(|m| {
                    div()
                        .flex_none()
                        .flex()
                        .flex_wrap()
                        .justify_between()
                        .gap(px(8.))
                        .bg(card_bg)
                        .rounded(px(tokens.radii.sm))
                        .p(px(10.))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(
                            div()
                                .text_color(rgb(theme.text_muted))
                                .child(m.label.clone()),
                        )
                        .child(
                            div()
                                .font_family(mono_font.clone())
                                .text_color(rgb(theme.text))
                                .child(m.value.clone()),
                        )
                }))
                .into_any_element();
        }
        let card_radius = if tokens.is_modern_shell() {
            tokens.radii.modern_scaled(10.0, 14.0)
        } else {
            tokens.radii.md
        };

        // Use the measured canvas width when available, falling back to an
        // estimate from the window viewport on the initial frame to avoid flash.
        let measured_w = overview.viewport_width.get();
        let canvas_w = if measured_w > 1.0 {
            measured_w
        } else {
            let tree_w = if session.tree_visible {
                self.tree_width
            } else {
                0.0
            };
            let insp_w = if session.inspector_open {
                self.inspector_width
            } else {
                0.0
            };
            (f32::from(window.viewport_size().width) - tree_w - insp_w - 220.0).max(320.0)
        };
        let pad = if canvas_w < 520.0 { 10.0 } else { 14.0 };
        let content_w = (canvas_w - pad * 2.0).max(260.0);
        let two_col = content_w >= 780.0;
        let right_col_w = (content_w * 0.28).clamp(268.0, 420.0);
        let tables_w = if two_col {
            content_w - right_col_w - 12.0
        } else {
            content_w
        };
        let show_row_bar = tables_w >= 460.0;
        let show_row_pct = tables_w >= 620.0;
        let show_cols_idx = tables_w >= 410.0;
        let show_quick_actions = tables_w >= 330.0;

        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let is_rw = session.mode() == SqliteOpenMode::ReadWrite;
        let is_busy = session.busy.is_some();
        let pragma_opt = overview
            .info
            .as_ref()
            .map(|d| &d.pragma)
            .or(session.pragma.as_ref());
        let is_wal = pragma_opt.is_some_and(|p| p.journal_mode.eq_ignore_ascii_case("wal"));

        let integrity_e = entity.clone();
        let checkpoint_e = entity.clone();
        let vacuum_e = entity.clone();
        let er_e = entity.clone();
        let refresh_e = entity.clone();

        let header = toolbar_strip(
            ("sqlite-overview-toolbar", inner_id),
            tokens,
            self.canvas_bg(tokens, has_background),
            div()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            svg()
                                .path(LucideIcon::Database.path())
                                .size(px(13.5))
                                .flex_none()
                                .text_color(rgb(theme.accent)),
                        )
                        .when_some(pragma_opt, |row, p| {
                            row.child(
                                div()
                                    .whitespace_nowrap()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text_heading))
                                    .child(format!("SQLite {}", p.sqlite_version)),
                            )
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!("· {}", p.encoding)),
                            )
                            .child(status_pill(
                                tokens,
                                p.journal_mode.to_ascii_uppercase(),
                                StatusPillOptions::new(if is_wal {
                                    StatusTone::Info
                                } else {
                                    StatusTone::Neutral
                                })
                                .compact(),
                            ))
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            toolbar_action(
                                tokens,
                                i18n.t("sqlite.overview.integrity_check"),
                                None,
                                !is_busy,
                                false,
                            )
                            .when(!is_busy, |b| {
                                b.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        integrity_e.update(cx, |s, cx| {
                                            s.run_integrity_check(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                            }),
                        )
                        .when(is_rw && is_wal, |row| {
                            row.child(toolbar_sep(tokens)).child(
                                toolbar_action(
                                    tokens,
                                    i18n.t("sqlite.diagnostics.checkpoint"),
                                    None,
                                    !is_busy,
                                    false,
                                )
                                .when(!is_busy, |b| {
                                    b.on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            checkpoint_e.update(cx, |s, cx| {
                                                s.run_overview_checkpoint(tab_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                }),
                            )
                        })
                        .when(is_rw, |row| {
                            row.child(toolbar_sep(tokens)).child(
                                toolbar_action(tokens, "VACUUM".to_owned(), None, !is_busy, false)
                                    .when(!is_busy, |b| {
                                        b.on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                vacuum_e.update(cx, |s, cx| {
                                                    s.run_vacuum(tab_id, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                    }),
                            )
                        })
                        .child(toolbar_sep(tokens))
                        .child(
                            toolbar_action(
                                tokens,
                                i18n.t("sqlite.tools.er_diagram"),
                                None,
                                true,
                                false,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    er_e.update(cx, |s, cx| s.open_er_tab(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(toolbar_sep(tokens))
                        .child(
                            toolbar_action(
                                tokens,
                                i18n.t("sqlite.diagnostics.refresh"),
                                None,
                                !is_busy,
                                false,
                            )
                            .when(!is_busy, |b| {
                                b.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        refresh_e.update(cx, |s, cx| {
                                            s.refresh_overview_tab(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                            }),
                        ),
                ),
        );

        let body: AnyElement = if overview.loading && overview.info.is_none() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("plugin.status.loading"))
                .into_any_element()
        } else if let Some(err) = &overview.error
            && overview.info.is_none()
        {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.error))
                .child(err.clone())
                .into_any_element()
        } else if let Some(info) = &overview.info {
            let p = &info.pragma;
            let page_size = p.page_size.max(0) as u64;
            let page_count = p.page_count.max(0) as u64;
            let db_bytes = if p.file_size_bytes > 0 {
                p.file_size_bytes
            } else {
                page_size.saturating_mul(page_count)
            };
            let free_bytes = info.freelist_count.saturating_mul(page_size);
            let free_pct = if page_count > 0 {
                (info.freelist_count as f64 / page_count as f64) * 100.0
            } else {
                0.0
            };
            let total_rows: u64 = overview.total_rows;
            let total_objects =
                info.total_tables + info.total_views + info.total_indexes + info.total_triggers;

            let kpi_card = |icon: LucideIcon,
                            tint: u32,
                            label: String,
                            value: String,
                            meta: AnyElement|
             -> AnyElement {
                let badge_bg =
                    surface::color_with_alpha(tint, if theme.is_light() { 0x18 } else { 0x26 });
                div()
                    .flex_1()
                    .min_w_0()
                    .p(px(14.0))
                    .rounded(px(card_radius))
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .overflow_hidden()
                    .clip_rounded()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text_muted))
                                    .child(label),
                            )
                            .child(
                                div()
                                    .size(px(24.0))
                                    .flex_none()
                                    .rounded(px(tokens.radii.sm))
                                    .bg(badge_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        svg()
                                            .path(icon.path())
                                            .size(px(13.0))
                                            .text_color(rgb(tint)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(mono_font.clone())
                            .font_features(tabular_nums_features())
                            .text_size(px(tokens.metrics.ui_text_base + 6.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(value),
                    )
                    .child(meta)
                    .into_any_element()
            };

            let card_size = kpi_card(
                LucideIcon::HardDrive,
                theme.accent,
                i18n.t("sqlite.overview.db_size"),
                format_bytes(db_bytes),
                div()
                    .truncate()
                    .font_family(mono_font.clone())
                    .font_features(tabular_nums_features())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .child(format!(
                        "{} B × {}",
                        format_count(page_size),
                        format_count(page_count)
                    ))
                    .into_any_element(),
            );
            let card_rows = kpi_card(
                LucideIcon::Table,
                theme.success,
                i18n.t("sqlite.overview.total_rows"),
                format_count(total_rows),
                div()
                    .truncate()
                    .font_family(mono_font.clone())
                    .font_features(tabular_nums_features())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .child(format!(
                        "{} {}",
                        info.total_tables,
                        i18n.t("sqlite.tree.tables")
                    ))
                    .into_any_element(),
            );
            let obj_total_f = (total_objects.max(1)) as f32;
            let obj_segments: [(usize, u32, String); 4] = [
                (
                    info.total_tables,
                    theme.accent,
                    i18n.t("sqlite.tree.tables"),
                ),
                (info.total_views, theme.success, i18n.t("sqlite.tree.views")),
                (info.total_indexes, 0x8b5cf6, i18n.t("sqlite.tree.indexes")),
                (
                    info.total_triggers,
                    theme.warning,
                    i18n.t("sqlite.tree.triggers"),
                ),
            ];
            let mut seg_bar = div()
                .w_full()
                .h(px(4.0))
                .rounded_full()
                .bg(surface::control_soft_fill_color(tokens))
                .overflow_hidden()
                .flex()
                .gap(px(1.5));
            let mut seg_legend = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .font_family(mono_font.clone())
                .font_features(tabular_nums_features())
                .text_size(px(tokens.metrics.ui_text_2xs))
                .text_color(rgb(theme.text_muted));
            for (count, color, name) in &obj_segments {
                if *count > 0 {
                    seg_bar = seg_bar.child(
                        div()
                            .h_full()
                            .w(relative(*count as f32 / obj_total_f))
                            .bg(rgb(*color)),
                    );
                }
                seg_legend = seg_legend.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(div().size(px(5.0)).rounded_full().bg(rgb(*color)))
                        .child(format!("{count} {name}")),
                );
            }
            let card_objects = kpi_card(
                LucideIcon::Layers,
                0x8b5cf6,
                i18n.t("sqlite.overview.schema_objects"),
                format_count(total_objects as u64),
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(seg_bar)
                    .child(seg_legend)
                    .into_any_element(),
            );
            let free_tone_color = if info.freelist_count == 0 {
                theme.success
            } else if free_pct >= 15.0 {
                theme.warning
            } else {
                theme.accent
            };
            let used_ratio = ((100.0 - free_pct) / 100.0).clamp(0.0, 1.0) as f32;
            let card_free = kpi_card(
                LucideIcon::Gauge,
                free_tone_color,
                i18n.t("sqlite.overview.fragmentation"),
                format_bytes(free_bytes),
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(surface::control_soft_fill_color(tokens))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(used_ratio))
                                    .rounded_full()
                                    .bg(rgb(free_tone_color)),
                            ),
                    )
                    .child(if info.freelist_count == 0 {
                        div()
                            .flex()
                            .items_center()
                            .child(status_pill(
                                tokens,
                                i18n.t("sqlite.overview.clean"),
                                StatusPillOptions::new(StatusTone::Success).compact(),
                            ))
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(status_pill(
                                tokens,
                                format!("{free_pct:.1}%"),
                                StatusPillOptions::new(if free_pct >= 15.0 {
                                    StatusTone::Warning
                                } else {
                                    StatusTone::Neutral
                                })
                                .compact(),
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .font_features(tabular_nums_features())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!(
                                        "{} {}",
                                        format_count(info.freelist_count),
                                        i18n.t("sqlite.diagnostics.freelist")
                                    )),
                            )
                            .into_any_element()
                    })
                    .into_any_element(),
            );

            // Symmetrical responsive KPI layout: 4-col (>=760), 2x2 (>=380), 1-col (<380).
            let kpi_section: AnyElement = if content_w >= 760.0 {
                div()
                    .w_full()
                    .flex()
                    .gap(px(10.0))
                    .child(card_size)
                    .child(card_rows)
                    .child(card_objects)
                    .child(card_free)
                    .into_any_element()
            } else if content_w >= 380.0 {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap(px(10.0))
                            .child(card_size)
                            .child(card_rows),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap(px(10.0))
                            .child(card_objects)
                            .child(card_free),
                    )
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(card_size)
                    .child(card_rows)
                    .child(card_objects)
                    .child(card_free)
                    .into_any_element()
            };

            let sorted_tables = &info.table_stats;
            let max_rows = sorted_tables
                .first()
                .map(|t| t.row_count)
                .unwrap_or(0)
                .max(1);

            let create_table_e = entity.clone();
            let create_table_empty_e = entity.clone();
            let bar_fill_top =
                surface::color_with_alpha(theme.accent, if theme.is_light() { 0x99 } else { 0xb8 });
            let bar_fill =
                surface::color_with_alpha(theme.accent, if theme.is_light() { 0x38 } else { 0x52 });
            let bar_track = surface::control_soft_fill_color(tokens);
            let rows_col_w = if show_row_pct {
                (tables_w * 0.34).clamp(210.0, 320.0)
            } else if show_row_bar {
                (tables_w * 0.28).clamp(156.0, 260.0)
            } else {
                72.0
            };

            let mut tables_card = div()
                .when(two_col, |el| el.flex_1().min_w_0())
                .when(!two_col, |el| el.w_full().min_w_0())
                .rounded(px(card_radius))
                .border_1()
                .border_color(border)
                .bg(card_bg)
                .overflow_hidden()
                .clip_rounded()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(38.0))
                        .px(px(12.0))
                        .border_b_1()
                        .border_color(hairline)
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
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(tokens.metrics.ui_text_xs))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.text_heading))
                                        .child(i18n.t("sqlite.diagnostics.table_storage")),
                                )
                                .child(status_pill(
                                    tokens,
                                    sorted_tables.len().to_string(),
                                    StatusPillOptions::new(StatusTone::Neutral).compact(),
                                )),
                        )
                        .when(is_rw, |hdr| {
                            hdr.child(
                                button(
                                    tokens,
                                    i18n.t("sqlite.ddl.create_table"),
                                    ButtonTone::Secondary,
                                )
                                .h(px(22.0))
                                .px(px(8.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        create_table_e.update(cx, |s, cx| {
                                            s.open_create_table_dialog(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                        }),
                );

            if sorted_tables.is_empty() {
                tables_card = tables_card.child(
                    div()
                        .py(px(36.0))
                        .px(px(16.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.0))
                        .child(
                            svg()
                                .path(LucideIcon::Table.path())
                                .size(px(22.0))
                                .text_color(rgb(theme.text_muted)),
                        )
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(i18n.t("sqlite.overview.no_tables")),
                        )
                        .when(is_rw, |box_el| {
                            box_el.child(
                                button(
                                    tokens,
                                    i18n.t("sqlite.ddl.create_table"),
                                    ButtonTone::Primary,
                                )
                                .h(px(26.0))
                                .px(px(10.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        create_table_empty_e.update(cx, |s, cx| {
                                            s.open_create_table_dialog(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                        }),
                );
            } else {
                tables_card = tables_card.child(
                    div()
                        .h(px(26.0))
                        .px(px(12.0))
                        .border_b_1()
                        .border_color(hairline)
                        .bg(surface::control_soft_fill_color(tokens))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_muted))
                        .child(div().flex_1().min_w_0().child(i18n.t("sqlite.tree.tables")))
                        .child(
                            div()
                                .w(px(rows_col_w))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .child(i18n.t("sqlite.diagnostics.rows")),
                        )
                        .when(show_cols_idx, |hdr| {
                            hdr.child(
                                div()
                                    .w(px(56.0))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .child(i18n.t("sqlite.diagnostics.columns")),
                            )
                            .child(
                                div()
                                    .w(px(56.0))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .child(i18n.t("sqlite.diagnostics.indexes")),
                            )
                        })
                        .when(show_quick_actions, |hdr| {
                            hdr.child(div().w(px(52.0)).flex_none())
                        }),
                );

                let tokens_copy = *tokens;
                let struct_tip = i18n.t("sqlite.ctx.open_structure");
                let select_tip = i18n.t("sqlite.ctx.select_rows");

                let entity = entity.clone();
                let stats = info.clone();
                let tokens = *tokens;
                let mono_font = mono_font.clone();
                tables_card =
                    tables_card.child(overview_rows(sorted_tables.len(), 34., move |idx, _| {
                        let t = &stats.table_stats[idx];
                        let frac = if t.row_count == 0 {
                            0.0
                        } else {
                            ((t.row_count as f32) / (max_rows as f32)).clamp(0.03, 1.0)
                        };
                        let open_name = t.name.clone();
                        let ctx_name = t.name.clone();
                        let struct_name = t.name.clone();
                        let query_name = t.name.clone();
                        let open_e = entity.clone();
                        let ctx_e = entity.clone();
                        let struct_e = entity.clone();
                        let query_e = entity.clone();
                        let struct_tip_row = struct_tip.clone();
                        let select_tip_row = select_tip.clone();

                        div()
                            .w_full()
                            .id(SharedString::from(format!(
                                "sqlite-ov-tbl-{inner_id}-{idx}"
                            )))
                            .h(px(34.0))
                            .px(px(12.0))
                            .border_b_1()
                            .border_color(hairline)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                open_e.update(cx, |s, cx| {
                                    s.open_table_tab(tab_id, open_name.clone(), false, cx);
                                });
                                cx.stop_propagation();
                            })
                            .on_mouse_down(
                                MouseButton::Right,
                                move |event: &MouseDownEvent, _, cx| {
                                    ctx_e.update(cx, |s, cx| {
                                        s.open_context_menu(
                                            tab_id,
                                            event.position,
                                            SqliteContextMenuTarget::TreeTable {
                                                name: ctx_name.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                },
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    .child(
                                        svg()
                                            .path(LucideIcon::Table.path())
                                            .size(px(12.0))
                                            .flex_none()
                                            .text_color(rgb(theme.accent)),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(tokens.metrics.ui_text_xs))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(theme.text))
                                            .child(t.name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(rows_col_w))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .when(show_row_bar, |cell| {
                                        cell.child(
                                            div()
                                                .flex_1()
                                                .h(px(6.0))
                                                .rounded_full()
                                                .bg(bar_track)
                                                .overflow_hidden()
                                                .when(frac > 0.0, |bar| {
                                                    bar.child(
                                                        div()
                                                            .h_full()
                                                            .w(relative(frac))
                                                            .rounded_full()
                                                            .bg(if idx < 3 {
                                                                bar_fill_top
                                                            } else {
                                                                bar_fill
                                                            }),
                                                    )
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .w(px(64.0))
                                            .flex_none()
                                            .flex()
                                            .justify_end()
                                            .font_family(mono_font.clone())
                                            .font_features(tabular_nums_features())
                                            .text_size(px(tokens.metrics.ui_text_2xs))
                                            .font_weight(if idx < 3 && t.row_count > 0 {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(rgb(theme.text))
                                            .child(format_count(t.row_count)),
                                    )
                                    .when(show_row_pct, |cell| {
                                        let pct = if total_rows > 0 {
                                            (t.row_count as f64 / total_rows as f64) * 100.0
                                        } else {
                                            0.0
                                        };
                                        cell.child(
                                            div()
                                                .w(px(42.0))
                                                .flex_none()
                                                .flex()
                                                .justify_end()
                                                .font_family(mono_font.clone())
                                                .font_features(tabular_nums_features())
                                                .text_size(px(tokens.metrics.ui_text_2xs))
                                                .text_color(rgb(theme.text_muted))
                                                .child(format!("{pct:.1}%")),
                                        )
                                    }),
                            )
                            .when(show_cols_idx, |row| {
                                row.child(
                                    div()
                                        .w(px(56.0))
                                        .flex_none()
                                        .flex()
                                        .justify_end()
                                        .font_family(mono_font.clone())
                                        .font_features(tabular_nums_features())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(t.column_count.to_string()),
                                )
                                .child(
                                    div()
                                        .w(px(56.0))
                                        .flex_none()
                                        .flex()
                                        .justify_end()
                                        .font_family(mono_font.clone())
                                        .font_features(tabular_nums_features())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(t.index_count.to_string()),
                                )
                            })
                            .when(show_quick_actions, |row| {
                                row.child(
                                    div()
                                        .w(px(52.0))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "sqlite-ov-struct-{inner_id}-{idx}"
                                                )))
                                                .size(px(22.0))
                                                .rounded(px(tokens.radii.xs))
                                                .opacity(0.55)
                                                .cursor_pointer()
                                                .hover(move |s| s.opacity(1.0).bg(hover_bg))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .tooltip(move |_, cx| {
                                                    oxideterm_gpui_ui::tooltip::tooltip_view(
                                                        tokens_copy,
                                                        struct_tip_row.clone(),
                                                        None,
                                                        cx,
                                                    )
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_, _, cx| {
                                                        struct_e.update(cx, |s, cx| {
                                                            s.open_table_structure(
                                                                tab_id,
                                                                struct_name.clone(),
                                                                false,
                                                                cx,
                                                            );
                                                        });
                                                        cx.stop_propagation();
                                                    },
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::LayoutList.path())
                                                        .size(px(11.0))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "sqlite-ov-sql-{inner_id}-{idx}"
                                                )))
                                                .size(px(22.0))
                                                .rounded(px(tokens.radii.xs))
                                                .opacity(0.55)
                                                .cursor_pointer()
                                                .hover(move |s| s.opacity(1.0).bg(hover_bg))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .tooltip(move |_, cx| {
                                                    oxideterm_gpui_ui::tooltip::tooltip_view(
                                                        tokens_copy,
                                                        select_tip_row.clone(),
                                                        None,
                                                        cx,
                                                    )
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_, _, cx| {
                                                        query_e.update(cx, |s, cx| {
                                                            s.open_select_query_for_table(
                                                                tab_id,
                                                                &query_name,
                                                                cx,
                                                            );
                                                        });
                                                        cx.stop_propagation();
                                                    },
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::Terminal.path())
                                                        .size(px(11.0))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        ),
                                )
                            })
                            .into_any_element()
                    }));
            }

            // Engine & PRAGMA configuration: 3-tile status summary + 2-column localized spec grid
            let status_tile = |label: String, value: AnyElement| {
                div()
                    .flex_1()
                    .min_w_0()
                    .p(px(8.0))
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(hairline)
                    .bg(surface::control_soft_fill_color(tokens))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(label),
                    )
                    .child(value)
            };
            let spec_cell = |label: String, val: String| {
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(label),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(mono_font.clone())
                            .font_features(tabular_nums_features())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(val),
                    )
            };
            let spec_pair = |left: Div, right: Div| {
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(hairline)
                    .flex()
                    .child(left.border_r_1().border_color(hairline))
                    .child(right)
            };

            let engine_card = div()
                .flex_1()
                .min_w_0()
                .w_full()
                .rounded(px(card_radius))
                .border_1()
                .border_color(border)
                .bg(card_bg)
                .overflow_hidden()
                .clip_rounded()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(38.0))
                        .px(px(12.0))
                        .border_b_1()
                        .border_color(hairline)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            svg()
                                .path(LucideIcon::Info.path())
                                .size(px(12.0))
                                .text_color(rgb(theme.text_muted)),
                        )
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(i18n.t("sqlite.overview.engine")),
                        ),
                )
                .child(
                    div()
                        .p(px(10.0))
                        .flex()
                        .gap(px(6.0))
                        .child(status_tile(
                            i18n.t("sqlite.diagnostics.journal_mode"),
                            div()
                                .flex()
                                .items_center()
                                .child(status_pill(
                                    tokens,
                                    p.journal_mode.to_ascii_uppercase(),
                                    StatusPillOptions::new(if is_wal {
                                        StatusTone::Info
                                    } else {
                                        StatusTone::Neutral
                                    })
                                    .compact(),
                                ))
                                .into_any_element(),
                        ))
                        .child(status_tile(
                            i18n.t("sqlite.overview.foreign_keys"),
                            div()
                                .flex()
                                .items_center()
                                .child(status_pill(
                                    tokens,
                                    if p.foreign_keys { "ON" } else { "OFF" }.to_owned(),
                                    StatusPillOptions::new(if p.foreign_keys {
                                        StatusTone::Success
                                    } else {
                                        StatusTone::Warning
                                    })
                                    .compact(),
                                ))
                                .into_any_element(),
                        ))
                        .child(status_tile(
                            i18n.t("sqlite.overview.encoding"),
                            div()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(p.encoding.clone())
                                .into_any_element(),
                        )),
                )
                .child(spec_pair(
                    spec_cell(
                        i18n.t("sqlite.diagnostics.page_size"),
                        format!("{} B", format_count(page_size)),
                    ),
                    spec_cell(
                        i18n.t("sqlite.diagnostics.page_count"),
                        format_count(page_count),
                    ),
                ))
                .child(spec_pair(
                    spec_cell(
                        i18n.t("sqlite.diagnostics.freelist"),
                        format_count(info.freelist_count),
                    ),
                    spec_cell(
                        i18n.t("sqlite.diagnostics.cache_size"),
                        info.cache_size.to_string(),
                    ),
                ))
                .child(spec_pair(
                    spec_cell(
                        i18n.t("sqlite.diagnostics.wal_autocheckpoint"),
                        info.wal_autocheckpoint.to_string(),
                    ),
                    spec_cell(
                        i18n.t("sqlite.overview.busy_timeout"),
                        format!("{} ms", p.busy_timeout_ms),
                    ),
                ))
                .child(
                    div()
                        .w_full()
                        .border_t_1()
                        .border_color(hairline)
                        .px(px(12.0))
                        .py(px(7.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child(i18n.t("sqlite.overview.schema_version")),
                        )
                        .child(
                            div()
                                .font_family(mono_font.clone())
                                .font_features(tabular_nums_features())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.text))
                                .child(p.schema_version.to_string()),
                        ),
                );

            let views_card = (!session.schema.views.is_empty()).then(|| {
                let mut card = div()
                    .flex_1()
                    .min_w_0()
                    .w_full()
                    .rounded(px(card_radius))
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .overflow_hidden()
                    .clip_rounded()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(36.0))
                            .px(px(12.0))
                            .border_b_1()
                            .border_color(hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        svg()
                                            .path(LucideIcon::Eye.path())
                                            .size(px(12.0))
                                            .text_color(rgb(theme.text_muted)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(tokens.metrics.ui_text_xs))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme.text_heading))
                                            .child(i18n.t("sqlite.tree.views")),
                                    ),
                            )
                            .child(status_pill(
                                tokens,
                                session.schema.views.len().to_string(),
                                StatusPillOptions::new(StatusTone::Neutral).compact(),
                            )),
                    );

                let entity = entity.clone();
                let tokens = *tokens;
                card = card.child(overview_rows(
                    session.schema.views.len(),
                    30.,
                    move |idx, cx| {
                        let Some(view) = entity
                            .read(cx)
                            .session(tab_id)
                            .and_then(|s| s.schema.views.get(idx))
                        else {
                            return div().into_any_element();
                        };
                        let open_name = view.name.clone();
                        let ctx_name = view.name.clone();
                        let open_e = entity.clone();
                        let ctx_e = entity.clone();
                        div()
                            .w_full()
                            .id(SharedString::from(format!(
                                "sqlite-ov-view-{inner_id}-{idx}"
                            )))
                            .h(px(30.0))
                            .px(px(12.0))
                            .border_b_1()
                            .border_color(hairline)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                open_e.update(cx, |s, cx| {
                                    s.open_table_tab(tab_id, open_name.clone(), true, cx);
                                });
                                cx.stop_propagation();
                            })
                            .on_mouse_down(
                                MouseButton::Right,
                                move |event: &MouseDownEvent, _, cx| {
                                    ctx_e.update(cx, |s, cx| {
                                        s.open_context_menu(
                                            tab_id,
                                            event.position,
                                            SqliteContextMenuTarget::TreeView {
                                                name: ctx_name.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                },
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::Eye.path())
                                    .size(px(11.0))
                                    .flex_none()
                                    .text_color(rgb(theme.text_muted)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text))
                                    .child(view.name.clone()),
                            )
                            .into_any_element()
                    },
                ));
                card
            });

            let side_panel: AnyElement = if two_col {
                div()
                    .w(px(right_col_w))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(engine_card)
                    .when_some(views_card, |col, vc| col.child(vc))
                    .into_any_element()
            } else if content_w >= 560.0
                && let Some(vc) = views_card
            {
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(12.0))
                    .child(engine_card)
                    .child(vc)
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(engine_card)
                    .when_some(views_card, |col, vc| col.child(vc))
                    .into_any_element()
            };

            let clear_fb_e = entity.clone();
            let feedback_banner = overview.feedback.as_ref().map(|(msg, is_err)| {
                let accent = if *is_err { theme.error } else { theme.success };
                div()
                    .w_full()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(surface::color_with_alpha(accent, 0x55))
                    .bg(surface::color_with_alpha(
                        accent,
                        if theme.is_light() { 0x12 } else { 0x22 },
                    ))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .child(
                                svg()
                                    .path(if *is_err {
                                        LucideIcon::AlertTriangle.path()
                                    } else {
                                        LucideIcon::ShieldCheck.path()
                                    })
                                    .size(px(13.0))
                                    .flex_none()
                                    .text_color(rgb(accent)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(accent))
                                    .child(msg.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id(("sqlite-ov-fb-close", inner_id))
                            .size(px(20.0))
                            .rounded(px(tokens.radii.xs))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    clear_fb_e.update(cx, |s, cx| {
                                        s.clear_overview_feedback(tab_id, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::X.path())
                                    .size(px(11.0))
                                    .text_color(rgb(accent)),
                            ),
                    )
            });

            let main_grid: AnyElement = if two_col {
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(12.0))
                    .child(tables_card)
                    .child(side_panel)
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(tables_card)
                    .child(side_panel)
                    .into_any_element()
            };

            div()
                .id(("sqlite-overview-scroll", inner_id))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(
                    div()
                        .w_full()
                        .p(px(pad))
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .when_some(feedback_banner, |col, banner| col.child(banner))
                        .child(kpi_section)
                        .child(main_grid),
                )
                .into_any_element()
        } else {
            div().flex_1().into_any_element()
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .bg(self.canvas_bg(tokens, has_background))
            .child(render_width_observer(
                cx.entity_id(),
                overview.viewport_width.clone(),
            ))
            .child(header)
            .child(body)
            .into_any_element()
    }
}
