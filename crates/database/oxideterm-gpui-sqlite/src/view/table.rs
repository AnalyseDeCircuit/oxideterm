// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{PAGE_SIZE_OPTIONS, TableTabState, TableViewMode};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement,
    button::{ButtonTone, button},
    icons::LucideIcon,
    segmented_control, surface,
};

const SQLITE_TABLE_MODE_SELECTOR_ID: &str = "sqlite-table-mode-selector";
use oxideterm_i18n::I18n;
use oxideterm_sqlite::SqliteOpenMode;
use oxideterm_theme::ThemeTokens;

impl SqliteWorkbenchView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_table_tab(
        &self,
        inner_id: u64,
        table: &TableTabState,
        mode: SqliteOpenMode,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        has_background: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let data_entity = entity.clone();
        let struct_entity = entity.clone();
        let apply_where_entity = entity.clone();
        let clear_where_entity = entity.clone();
        let prev_entity = entity.clone();
        let next_entity = entity.clone();
        let insert_entity = entity.clone();
        let del_entity = entity.clone();

        let total_rows = table
            .result
            .as_ref()
            .and_then(|r| r.total_rows)
            .unwrap_or(0) as usize;
        let start_row = if total_rows == 0 {
            0
        } else {
            table.page_index * table.page_size + 1
        };
        let end_row = ((table.page_index + 1) * table.page_size).min(total_rows);
        let can_prev = table.page_index > 0;
        let can_next = end_row < total_rows;
        let can_edit_rows = mode == SqliteOpenMode::ReadWrite
            && !table.is_view
            && table.structure.as_ref().is_some_and(|s| s.has_rowid);

        let active_mode_index = usize::from(table.mode == TableViewMode::Structure);
        let previous_mode_index = self
            .user_motion
            .previous_index_for(SQLITE_TABLE_MODE_SELECTOR_ID, active_mode_index)
            .unwrap_or(active_mode_index)
            .min(1);
        let mode_transitioning = self
            .user_motion
            .is_active_for(SQLITE_TABLE_MODE_SELECTOR_ID, active_mode_index);
        let mode_indicator = segmented_control::selection_indicator(
            tokens,
            SQLITE_TABLE_MODE_SELECTOR_ID,
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(0.5))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(theme.bg_card)),
            previous_mode_index as f32 * 0.5,
            active_mode_index as f32 * 0.5,
            mode_transitioning,
        );
        let tokens_copy = *tokens;

        let mut toolbar = div()
            .h(px(38.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .border_b_1()
            .border_color(border)
            .bg(self.canvas_bg(tokens, has_background))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .p(px(2.0))
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(border)
                    .bg(self.chrome_bg(tokens, has_background))
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .grid()
                            .grid_cols(2)
                            .child(mode_indicator)
                            .child(
                                div()
                                    .id(("sqlite-mode-data", inner_id))
                                    .relative()
                                    .px(px(10.0))
                                    .py(px(2.0))
                                    .rounded(px(tokens.radii.xs))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(if table.mode == TableViewMode::Data {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if table.mode == TableViewMode::Data {
                                        rgb(theme.text_heading)
                                    } else {
                                        rgb(theme.text_muted)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.begin_segmented_transition(
                                                SQLITE_TABLE_MODE_SELECTOR_ID,
                                                active_mode_index,
                                                0,
                                                &tokens_copy,
                                                cx,
                                            );
                                            data_entity.update(cx, |s, cx| {
                                                s.set_table_mode(
                                                    tab_id,
                                                    inner_id,
                                                    TableViewMode::Data,
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(i18n.t("sqlite.table.data")),
                            )
                            .child(
                                div()
                                    .id(("sqlite-mode-struct", inner_id))
                                    .relative()
                                    .px(px(10.0))
                                    .py(px(2.0))
                                    .rounded(px(tokens.radii.xs))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(if table.mode == TableViewMode::Structure {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if table.mode == TableViewMode::Structure {
                                        rgb(theme.text_heading)
                                    } else {
                                        rgb(theme.text_muted)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.begin_segmented_transition(
                                                SQLITE_TABLE_MODE_SELECTOR_ID,
                                                active_mode_index,
                                                1,
                                                &tokens_copy,
                                                cx,
                                            );
                                            struct_entity.update(cx, |s, cx| {
                                                s.set_table_mode(
                                                    tab_id,
                                                    inner_id,
                                                    TableViewMode::Structure,
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(i18n.t("sqlite.table.structure")),
                            ),
                    ),
            );

        if table.mode == TableViewMode::Data {
            toolbar = toolbar
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_none()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child("WHERE"),
                        )
                        .child(div().flex_1().min_w_0().child(table.where_field.clone()))
                        .child(
                            button(
                                tokens,
                                i18n.t("sqlite.table.apply_filter"),
                                ButtonTone::Secondary,
                            )
                            .h(px(24.0))
                            .px(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    apply_where_entity.update(cx, |s, cx| {
                                        s.apply_table_where(tab_id, inner_id, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .when(!table.applied_where.is_empty(), |row| {
                            row.child(
                                div()
                                    .id(("sqlite-where-clear", inner_id))
                                    .size(px(22.0))
                                    .rounded(px(tokens.radii.xs))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(theme.bg_hover)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            clear_where_entity.update(cx, |s, cx| {
                                                s.clear_table_where(tab_id, inner_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(
                                        svg()
                                            .path(LucideIcon::X.path())
                                            .size(px(12.0))
                                            .text_color(rgb(theme.text_muted)),
                                    ),
                            )
                        }),
                )
                .when(can_edit_rows, |row| {
                    row.child(
                        button(
                            tokens,
                            format!("+ {}", i18n.t("sqlite.edits.insert_row")),
                            if table.insert_draft.is_some() {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Secondary
                            },
                        )
                        .h(px(24.0))
                        .px(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                insert_entity.update(cx, |s, cx| {
                                    s.toggle_insert_row_form(tab_id, inner_id, cx);
                                });
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        button(
                            tokens,
                            i18n.t("sqlite.edits.delete_row"),
                            ButtonTone::Secondary,
                        )
                        .h(px(24.0))
                        .px(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                del_entity.update(cx, |s, cx| {
                                    s.toggle_delete_selected_row(tab_id, inner_id, cx);
                                });
                                cx.stop_propagation();
                            }),
                        ),
                    )
                })
                .child({
                    let mut size_group = div()
                        .flex_none()
                        .p(px(2.0))
                        .rounded(px(tokens.radii.sm))
                        .border_1()
                        .border_color(border)
                        .bg(self.chrome_bg(tokens, has_background))
                        .flex()
                        .items_center()
                        .gap(px(2.0));
                    for &size in PAGE_SIZE_OPTIONS {
                        let active = table.page_size == size;
                        let size_entity = entity.clone();
                        size_group = size_group.child(
                            div()
                                .id(("sqlite-page-size", (inner_id << 10) | size as u64))
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(tokens.radii.xs))
                                .cursor_pointer()
                                .bg(if active {
                                    rgb(theme.bg_card)
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(if active {
                                    rgb(theme.text_heading)
                                } else {
                                    rgb(theme.text_muted)
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        size_entity.update(cx, |s, cx| {
                                            s.set_table_page_size(tab_id, inner_id, size, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(size.to_string()),
                        );
                    }
                    size_group
                })
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("{start_row}–{end_row} / {total_rows}"))
                        .child(
                            div()
                                .id(("sqlite-page-prev", inner_id))
                                .size(px(22.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(can_prev, |el| {
                                    el.cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme.bg_hover)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                prev_entity.update(cx, |s, cx| {
                                                    s.step_table_page(tab_id, inner_id, -1, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                })
                                .when(!can_prev, |el| el.opacity(0.35))
                                .child(
                                    svg()
                                        .path(LucideIcon::ChevronLeft.path())
                                        .size(px(12.0))
                                        .text_color(rgb(theme.text_muted)),
                                ),
                        )
                        .child(
                            div()
                                .id(("sqlite-page-next", inner_id))
                                .size(px(22.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(can_next, |el| {
                                    el.cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme.bg_hover)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                next_entity.update(cx, |s, cx| {
                                                    s.step_table_page(tab_id, inner_id, 1, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                })
                                .when(!can_next, |el| el.opacity(0.35))
                                .child(
                                    svg()
                                        .path(LucideIcon::ChevronRight.path())
                                        .size(px(12.0))
                                        .text_color(rgb(theme.text_muted)),
                                ),
                        ),
                );
        }

        let mut body = div().flex_1().min_h_0().w_full().flex().flex_col();
        body = body.child(toolbar);

        if let Some(err) = &table.last_error {
            body = body.child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(border)
                    .bg(rgba((theme.error << 8) | 0x18))
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.error))
                    .child(err.clone()),
            );
        }

        if table.mode == TableViewMode::Data {
            if let Some(draft) = &table.insert_draft {
                let stage_insert_entity = entity.clone();
                let cancel_insert_entity = entity.clone();
                let mut fields_grid = div().flex().flex_wrap().gap(px(8.0));
                for field in &draft.fields {
                    let meta = if field.primary_key {
                        format!("PK {}", field.data_type)
                    } else if field.not_null {
                        format!("{}*", field.data_type)
                    } else {
                        field.data_type.clone()
                    };
                    fields_grid = fields_grid.child(
                        div()
                            .w(px(176.0))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(rgb(theme.text))
                                            .child(field.column_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_color(rgb(theme.text_muted))
                                            .child(meta),
                                    ),
                            )
                            .child(field.field.clone()),
                    );
                }
                body = body.child(
                    div()
                        .max_h(px(180.0))
                        .px(px(10.0))
                        .py(px(8.0))
                        .border_b_1()
                        .border_color(border)
                        .bg(self.chrome_bg(tokens, has_background))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id(("sqlite-insert-fields", inner_id))
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(fields_grid),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(6.0))
                                .child(
                                    button(tokens, i18n.t("common.cancel"), ButtonTone::Secondary)
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                cancel_insert_entity.update(cx, |s, cx| {
                                                    s.toggle_insert_row_form(tab_id, inner_id, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        ),
                                )
                                .child(
                                    button(
                                        tokens,
                                        i18n.t("sqlite.edits.stage_insert"),
                                        ButtonTone::Primary,
                                    )
                                    .h(px(24.0))
                                    .px(px(10.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            stage_insert_entity.update(cx, |s, cx| {
                                                s.stage_insert_row(tab_id, inner_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                ),
                        ),
                );
            }

            if !table.pending_edits.is_empty() {
                let preview_entity = entity.clone();
                let commit_entity = entity.clone();
                let discard_entity = entity.clone();
                let count = table.pending_edits.change_count();
                body = body.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(border)
                        .bg(rgba((theme.warning << 8) | 0x16))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.warning))
                                .child(
                                    i18n.t("sqlite.edits.pending_count")
                                        .replace("{{count}}", &count.to_string()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    button(
                                        tokens,
                                        i18n.t("sqlite.edits.preview_sql"),
                                        ButtonTone::Secondary,
                                    )
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            preview_entity.update(cx, |s, cx| {
                                                s.toggle_sql_preview(tab_id, inner_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                                .child(
                                    button(
                                        tokens,
                                        i18n.t("sqlite.edits.discard"),
                                        ButtonTone::Secondary,
                                    )
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            discard_entity.update(cx, |s, cx| {
                                                s.discard_pending_edits(tab_id, inner_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                                .child(
                                    button(
                                        tokens,
                                        i18n.t("sqlite.edits.commit"),
                                        ButtonTone::Primary,
                                    )
                                    .h(px(24.0))
                                    .px(px(10.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            commit_entity.update(cx, |s, cx| {
                                                s.commit_pending_edits(tab_id, inner_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                ),
                        ),
                );
                if table.show_sql_preview {
                    body = body.child(
                        div()
                            .max_h(px(120.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(border)
                            .bg(rgb(theme.bg_panel))
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text))
                            .child(table.pending_edits.preview_sql(&table.table_name)),
                    );
                }
            }

            body = body.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(table.data_grid.clone()),
            );
        } else {
            let copy_ddl_entity = entity.clone();
            let mut scroll = div()
                .id(("sqlite-struct-scroll", inner_id))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(14.0));

            scroll = scroll.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("sqlite.structure.columns")),
                    )
                    .child(table.structure_grid.clone()),
            );

            if let Some(structure) = &table.structure {
                if !structure.indexes.is_empty() {
                    let mut idx_card = div()
                        .rounded(px(tokens.radii.md))
                        .border_1()
                        .border_color(border)
                        .bg(rgb(theme.bg_panel))
                        .flex()
                        .flex_col();
                    for ix in &structure.indexes {
                        idx_card = idx_card.child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .border_b_1()
                                .border_color(border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .child(div().text_color(rgb(theme.text)).child(ix.name.clone()))
                                .child(div().text_color(rgb(theme.text_muted)).child(format!(
                                    "({}){}",
                                    ix.columns.join(", "),
                                    if ix.unique { " · UNIQUE" } else { "" }
                                ))),
                        );
                    }
                    scroll = scroll.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_muted))
                                    .child(i18n.t("sqlite.tree.indexes")),
                            )
                            .child(idx_card),
                    );
                }

                if !structure.foreign_keys.is_empty() {
                    let mut fk_card = div()
                        .rounded(px(tokens.radii.md))
                        .border_1()
                        .border_color(border)
                        .bg(rgb(theme.bg_panel))
                        .flex()
                        .flex_col();
                    for fk in &structure.foreign_keys {
                        fk_card = fk_card.child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .border_b_1()
                                .border_color(border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .child(div().text_color(rgb(theme.text)).child(format!(
                                    "{} → {}.{}",
                                    fk.from_column, fk.to_table, fk.to_column
                                )))
                                .child(
                                    div()
                                        .text_color(rgb(theme.text_muted))
                                        .child(format!("ON DELETE {}", fk.on_delete)),
                                ),
                        );
                    }
                    scroll = scroll.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_muted))
                                    .child(i18n.t("sqlite.structure.foreign_keys")),
                            )
                            .child(fk_card),
                    );
                }
            }

            scroll = scroll.child(
                div()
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
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_muted))
                                    .child("DDL"),
                            )
                            .child(
                                button(
                                    tokens,
                                    i18n.t("sqlite.structure.copy_ddl"),
                                    ButtonTone::Secondary,
                                )
                                .h(px(22.0))
                                .px(px(8.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        copy_ddl_entity.update(cx, |s, cx| {
                                            s.copy_ddl(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .h(px(180.0))
                            .w_full()
                            .rounded(px(tokens.radii.md))
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(table.ddl_editor.clone()),
                    ),
            );

            body = body.child(scroll);
        }

        body.into_any_element()
    }
}
