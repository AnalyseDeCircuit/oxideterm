// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

const DATABASE_ROW_NUM_WIDTH: f32 = 52.0;
const DATABASE_COL_WIDTH: f32 = 176.0;
const DATABASE_ROWS_PER_PAGE: u64 = 50;

impl PluginFilePreview {
    pub(super) fn render_database(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let hairline = self.preview_hairline_color();
        let mono_font = self.tokens.metrics.markdown_code_font_family;

        let active_table_name = self
            .table
            .as_ref()
            .and_then(|table| table.selected_table.clone())
            .or_else(|| self.selected_table.clone());

        let mut toolbar_left = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(Self::preview_icon(
                LucideIcon::Database,
                14.0,
                rgb(theme.accent),
            ))
            .child(
                div()
                    .max_w(px(280.0))
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text_heading))
                    .child(active_table_name.unwrap_or_else(|| self.i18n.t("file_preview.tables"))),
            );
        if let Some(table) = self.table.as_ref() {
            toolbar_left = toolbar_left.child(
                status_pill(
                    &self.tokens,
                    self.i18n.t_count("file_preview.rows", table.row_count),
                    StatusPillOptions::new(StatusTone::Neutral).compact(),
                )
                .font_features(tabular_nums_features()),
            );
        }

        let current_page = if self.page_count == 0 {
            0
        } else {
            self.page + 1
        };
        let page_group = self
            .preview_control_group()
            .child(self.preview_icon_button(
                "db-prev-page",
                LucideIcon::ChevronLeft,
                self.i18n.t("file_preview.previous"),
                self.loading || self.page == 0,
                |this, cx| {
                    this.page -= 1;
                    this.render_page(cx);
                },
                cx,
            ))
            .child(
                div()
                    .min_w(px(64.0))
                    .px_2()
                    .text_center()
                    .font_family(mono_font)
                    .font_features(tabular_nums_features())
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.text))
                    .child(format!("{current_page} / {}", self.page_count)),
            )
            .child(self.preview_icon_button(
                "db-next-page",
                LucideIcon::ChevronRight,
                self.i18n.t("file_preview.next"),
                self.loading || self.page + 1 >= self.page_count,
                |this, cx| {
                    this.page += 1;
                    this.render_page(cx);
                },
                cx,
            ));

        let mut toolbar_right = div().flex().items_center().gap(px(8.0)).child(page_group);
        if self.loading && self.table.is_some() {
            toolbar_right =
                toolbar_right.child(self.preview_spinner("database-inline-loading", 14.0));
        }
        toolbar_right = toolbar_right.child(self.preview_icon_button(
            "db-reload",
            LucideIcon::RefreshCw,
            self.i18n.t("file_preview.retry"),
            self.loading,
            |this, cx| {
                this.page = 0;
                this.selected_table = None;
                this.render_page(cx);
            },
            cx,
        ));

        let toolbar = self
            .preview_toolbar_shell()
            .child(toolbar_left)
            .child(toolbar_right);

        let root = div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .text_color(rgb(theme.text))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .child(toolbar);

        if let Some(key) = self.error_key {
            return root.child(div().w_full().p_4().child(self.render_error_panel(
                key,
                |this, cx| {
                    this.page = 0;
                    this.selected_table = None;
                    this.render_page(cx);
                },
                cx,
            )));
        }
        if self.loading && self.table.is_none() {
            return root.child(
                div()
                    .w_full()
                    .p_4()
                    .child(self.render_loading_panel("database-stage-loading")),
            );
        }
        let Some(table) = self.table.clone() else {
            return root;
        };
        if table.tables.is_empty() {
            return root.child(div().w_full().p_4().child(
                self.render_empty_panel(
                    LucideIcon::Database,
                    self.i18n.t("file_preview.no_tables"),
                ),
            ));
        }

        let row_radius = self.preview_row_radius();
        let row_hover = control_soft_hover_color(&self.tokens);
        let active_bg = if modern {
            color_with_alpha(theme.accent, if theme.is_light() { 0x18 } else { 0x26 })
        } else {
            rgb(theme.bg_active)
        };
        let active_border = if modern {
            color_with_alpha(theme.accent, 0x55)
        } else {
            rgba(0x00000000)
        };
        let sidebar_bg = if theme.is_light() {
            rgb(theme.bg_secondary)
        } else {
            color_with_alpha(theme.bg_sunken, 0x73)
        };

        let mut table_list = div()
            .id("database-tables")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_2()
            .flex()
            .flex_col()
            .gap(px(2.0));
        for (index, name) in table.tables.iter().enumerate() {
            let selected = table.selected_table.as_ref() == Some(name);
            let target_name = name.clone();
            let disabled = self.loading;
            table_list = table_list.child(
                div()
                    .id(("database-table", index))
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .py(px(6.0))
                    .rounded(px(row_radius))
                    .border_1()
                    .border_color(if selected {
                        active_border
                    } else {
                        rgba(0x00000000)
                    })
                    .bg(if selected {
                        active_bg
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor(if disabled {
                        CursorStyle::OperationNotAllowed
                    } else {
                        CursorStyle::PointingHand
                    })
                    .when(!selected && !disabled, |row| {
                        row.hover(move |s| s.bg(row_hover))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if !this.loading
                                && this.selected_table.as_deref() != Some(target_name.as_str())
                            {
                                this.selected_table = Some(target_name.clone());
                                this.page = 0;
                                this.render_page(cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(Self::preview_icon(
                        LucideIcon::Table,
                        13.0,
                        rgb(if selected {
                            theme.accent
                        } else {
                            theme.text_muted
                        }),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(if selected {
                                theme.text_heading
                            } else {
                                theme.text
                            }))
                            .child(name.clone()),
                    ),
            );
        }

        let sidebar = div()
            .w(px(204.0))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(hairline)
            .bg(sidebar_bg)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("file_preview.tables")),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded_full()
                            .bg(control_soft_fill_color(&self.tokens))
                            .font_family(mono_font)
                            .font_features(tabular_nums_features())
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(table.tables.len().to_string()),
                    ),
            )
            .child(table_list);

        let tokens = self.tokens;
        let metrics = oxideterm_gpui_ui::TauriTableMetrics::from_tokens(&tokens);
        let col_hairline = color_with_alpha(theme.border, 0x20);
        let zebra_bg = color_with_alpha(theme.text, if theme.is_light() { 0x05 } else { 0x07 });
        let null_bg = control_soft_fill_color(&tokens);
        let colors = oxideterm_gpui_ui::TauriTableColors {
            header_border: hairline,
            header_bg: if theme.is_light() {
                rgb(theme.bg_secondary)
            } else {
                color_with_alpha(theme.bg_sunken, 0x99)
            },
            row_border: hairline,
            row_hover_bg: control_soft_fill_color(&tokens),
            row_selected_bg: rgb(theme.bg_active),
        };
        let width = DATABASE_ROW_NUM_WIDTH
            + (table.columns.len() as f32 * DATABASE_COL_WIDTH).max(DATABASE_COL_WIDTH)
            + metrics.padding_x * 2.0;

        let header = oxideterm_gpui_ui::tauri_table_header(&tokens, colors, metrics)
            .child(
                div()
                    .w(px(DATABASE_ROW_NUM_WIDTH))
                    .flex_none()
                    .pr_2()
                    .text_right()
                    .font_family(mono_font)
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .border_r_1()
                    .border_color(col_hairline)
                    .child("#"),
            )
            .children(table.columns.iter().enumerate().map(|(col_idx, name)| {
                let is_last = col_idx + 1 == table.columns.len();
                div()
                    .w(px(DATABASE_COL_WIDTH))
                    .flex_none()
                    .px_2()
                    .truncate()
                    .text_color(rgb(theme.text_heading))
                    .when(!is_last, |cell| {
                        cell.border_r_1().border_color(col_hairline)
                    })
                    .child(name.clone())
            }));

        let rows = table.clone();
        let page_offset = u64::from(table.page) * DATABASE_ROWS_PER_PAGE;
        let spec = TauriVirtualListSpec::new(px(metrics.row_min_height), 4);
        let state = self
            .table_scroll
            .clone()
            .unwrap_or_else(|| tauri_virtual_list_state(0, ListAlignment::Top, spec));

        let grid = div()
            .id("database-grid")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .child(
                div()
                    .min_w(px(width))
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(div().flex_1().min_h_0().w_full().child(tauri_virtual_list(
                        state,
                        spec,
                        move |index, _, _| {
                            let row_number = page_offset + index as u64 + 1;
                            let mut row =
                                oxideterm_gpui_ui::tauri_table_row(colors, metrics, false);
                            if index % 2 == 1 {
                                row = row.bg(zebra_bg);
                            }
                            row = row.child(
                                div()
                                    .w(px(DATABASE_ROW_NUM_WIDTH))
                                    .h(px(20.0))
                                    .flex_none()
                                    .pr_2()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .font_family(mono_font)
                                    .font_features(tabular_nums_features())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .border_r_1()
                                    .border_color(col_hairline)
                                    .child(row_number.to_string()),
                            );
                            if let Some(cells) = rows.rows.get(index) {
                                let col_count = cells.len();
                                for (col_idx, cell) in cells.iter().enumerate() {
                                    let is_last = col_idx + 1 == col_count;
                                    let cell_box = div()
                                        .w(px(DATABASE_COL_WIDTH))
                                        .h(px(20.0))
                                        .flex_none()
                                        .px_2()
                                        .flex()
                                        .items_center()
                                        .overflow_hidden()
                                        .when(!is_last, |c| {
                                            c.border_r_1().border_color(col_hairline)
                                        });
                                    row = row.child(match cell {
                                        Some(value) => cell_box.child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .truncate()
                                                .font_features(tabular_nums_features())
                                                .text_size(px(tokens.metrics.ui_text_xs))
                                                .text_color(rgb(theme.text))
                                                .child(value.clone()),
                                        ),
                                        None => cell_box.child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(tokens.radii.sm))
                                                .bg(null_bg)
                                                .font_family(mono_font)
                                                .text_size(px(tokens.metrics.ui_text_2xs))
                                                .text_color(rgb(theme.text_muted))
                                                .child("NULL"),
                                        ),
                                    });
                                }
                            }
                            row.into_any_element()
                        },
                    ))),
            );

        let split_card = self
            .preview_card()
            .h(px(468.0))
            .flex()
            .flex_row()
            .child(sidebar)
            .child(grid);

        let footer_hint = div()
            .w_full()
            .px_1()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(theme.text_muted))
            .child(Self::preview_icon(
                LucideIcon::Info,
                12.0,
                rgb(theme.text_muted),
            ))
            .child(self.i18n.t("file_preview.database_hint"));

        root.child(
            div()
                .id("plugin-database-viewport")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_y_scrollbar()
                .track_scroll(&self.stage_scroll)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(split_card)
                        .child(footer_hint),
                ),
        )
    }
}
