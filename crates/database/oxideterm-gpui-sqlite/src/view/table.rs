// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{SqliteWorkbenchView, WorkbenchDrag};
use crate::session::{InsertMode, StructureDetailTab, TableTabState, TableViewMode};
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
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let data_entity = entity.clone();
        let struct_entity = entity.clone();
        let apply_where_entity = entity.clone();
        let clear_where_entity = entity.clone();
        let insert_entity = entity.clone();
        let del_entity = entity.clone();

        let can_edit_rows = mode == SqliteOpenMode::ReadWrite
            && !table.is_view
            && table.structure.as_ref().is_some_and(|s| {
                !s.is_view && (s.rowid_alias.is_some() || !s.key_columns.is_empty())
            });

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
            .h(px(36.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .border_b_1()
            .border_color(seam)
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
                });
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
                for (col, field) in draft.fields.iter().enumerate() {
                    let input_mode = entity.clone();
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
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(div().min_w_0().flex_1().child(field.field.clone()))
                                    .child({
                                        let mode_tip = match field.mode {
                                            InsertMode::Auto => i18n.t("sqlite.edits.mode_auto"),
                                            InsertMode::Value => i18n.t("sqlite.edits.mode_value"),
                                            InsertMode::Null => "NULL".to_string(),
                                            InsertMode::Default => "DEFAULT".to_string(),
                                        };
                                        div()
                                            .id(("sqlite-ins-mode", (inner_id << 8) | col as u64))
                                            .h(px(24.0))
                                            .px(px(6.0))
                                            .rounded(px(tokens.radii.xs))
                                            .border_1()
                                            .border_color(border)
                                            .bg(self.canvas_bg(tokens, has_background))
                                            .hover(|s| s.bg(rgb(theme.bg_hover)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .font_family(mono_font.clone())
                                            .text_size(px(tokens.metrics.ui_text_2xs))
                                            .text_color(match field.mode {
                                                InsertMode::Auto => rgb(theme.text_muted),
                                                InsertMode::Value => rgb(theme.text),
                                                InsertMode::Null => rgb(theme.warning),
                                                InsertMode::Default => rgb(theme.accent),
                                            })
                                            .tooltip(move |_window, cx| {
                                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                                    tokens_copy,
                                                    mode_tip.clone(),
                                                    None,
                                                    cx,
                                                )
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |_, _, _, cx| {
                                                    input_mode.update(cx, |s, cx| {
                                                        s.cycle_insert_mode(
                                                            tab_id, inner_id, col, cx,
                                                        )
                                                    });
                                                    cx.stop_propagation();
                                                }),
                                            )
                                            .child(field.mode.label())
                                    }),
                            ),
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
                            .child(gpui::SharedString::from(
                                table.pending_edits.shared_preview(&table.table_name),
                            )),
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
            let detail_height = self.clamp_structure_detail_height(window);
            let resizing_struct =
                matches!(self.active_drag, Some(WorkbenchDrag::StructureSplit { .. }));
            let split_hover_bar = surface::color_with_alpha(theme.accent, 0xcc);
            let idx_count = table
                .structure
                .as_ref()
                .map(|s| s.indexes.len())
                .unwrap_or(0);
            let fk_count = table
                .structure
                .as_ref()
                .map(|s| s.foreign_keys.len())
                .unwrap_or(0);

            let mut detail_tabs = div()
                .h(px(30.0))
                .w_full()
                .flex_none()
                .px(px(10.0))
                .border_t_1()
                .border_b_1()
                .border_color(seam)
                .bg(self.chrome_bg(tokens, has_background))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0));

            let mut tabs_row = div().flex().items_center().gap(px(4.0));
            for (tab_kind, label) in [
                (StructureDetailTab::Ddl, "DDL".to_string()),
                (
                    StructureDetailTab::Indexes,
                    format!("{} ({idx_count})", i18n.t("sqlite.tree.indexes")),
                ),
                (
                    StructureDetailTab::ForeignKeys,
                    format!("{} ({fk_count})", i18n.t("sqlite.structure.foreign_keys")),
                ),
            ] {
                let active = table.structure_detail_tab == tab_kind;
                let tab_entity = entity.clone();
                tabs_row = tabs_row.child(
                    div()
                        .id(("sqlite-struct-tab", (inner_id << 3) | tab_kind as u64))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(tokens.radii.xs))
                        .cursor_pointer()
                        .bg(if active {
                            rgb(theme.bg_card)
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(|s| if active { s } else { s.bg(rgb(theme.bg_hover)) })
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            rgb(theme.text_heading)
                        } else {
                            rgb(theme.text_muted)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                tab_entity.update(cx, |s, cx| {
                                    s.set_structure_detail_tab(tab_id, inner_id, tab_kind, cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(label),
                );
            }
            detail_tabs = detail_tabs.child(tabs_row).when(
                table.structure_detail_tab == StructureDetailTab::Ddl,
                |bar| {
                    bar.child(
                        button(
                            tokens,
                            i18n.t("sqlite.structure.copy_ddl"),
                            ButtonTone::Secondary,
                        )
                        .h(px(20.0))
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
                    )
                },
            );

            let detail_content: AnyElement = match table.structure_detail_tab {
                StructureDetailTab::Ddl => div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(table.ddl_editor.clone())
                    .into_any_element(),
                StructureDetailTab::Indexes => {
                    let mut rows = div()
                        .id(("sqlite-struct-idx-scroll", inner_id))
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col();
                    if let Some(structure) = &table.structure
                        && !structure.indexes.is_empty()
                    {
                        for (idx, ix) in structure.indexes.iter().enumerate() {
                            if idx > 0 {
                                rows = rows.child(div().w_full().h(px(1.0)).bg(seam));
                            }
                            rows = rows.child(
                                div()
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(rgb(theme.text))
                                            .child(ix.name.clone()),
                                    )
                                    .child(
                                        div().flex_none().text_color(rgb(theme.text_muted)).child(
                                            format!(
                                                "({}){}",
                                                ix.columns.join(", "),
                                                if ix.unique { " · UNIQUE" } else { "" }
                                            ),
                                        ),
                                    ),
                            );
                        }
                    } else {
                        rows = rows.items_center().justify_center().child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(i18n.t("sqlite.table.empty")),
                        );
                    }
                    rows.into_any_element()
                }
                StructureDetailTab::ForeignKeys => {
                    let mut rows = div()
                        .id(("sqlite-struct-fk-scroll", inner_id))
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col();
                    if let Some(structure) = &table.structure
                        && !structure.foreign_keys.is_empty()
                    {
                        for (idx, fk) in structure.foreign_keys.iter().enumerate() {
                            if idx > 0 {
                                rows = rows.child(div().w_full().h(px(1.0)).bg(seam));
                            }
                            rows = rows.child(
                                div()
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(rgb(theme.text))
                                            .child(format!(
                                                "{} → {}.{}",
                                                fk.from_column, fk.to_table, fk.to_column
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_color(rgb(theme.text_muted))
                                            .child(format!("ON DELETE {}", fk.on_delete)),
                                    ),
                            );
                        }
                    } else {
                        rows = rows.items_center().justify_center().child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(i18n.t("sqlite.table.empty")),
                        );
                    }
                    rows.into_any_element()
                }
            };

            let split_handle = div()
                .id(("sqlite-struct-split-handle", inner_id))
                .group("sqlite-struct-split-handle")
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(detail_height - 3.5))
                .h(px(7.0))
                .flex()
                .items_center()
                .cursor(CursorStyle::ResizeRow)
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.reset_structure_split_height(cx);
                        } else {
                            this.begin_structure_split_resize(
                                f32::from(event.position.y),
                                window,
                                cx,
                            );
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(if resizing_struct { 2.0 } else { 1.0 }))
                        .bg(if resizing_struct {
                            rgb(theme.accent)
                        } else {
                            rgba(0x00000000)
                        })
                        .group_hover("sqlite-struct-split-handle", move |bar| {
                            bar.h(px(2.0)).bg(split_hover_bar)
                        }),
                );

            let pane = div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_h(px(120.0))
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(table.structure_grid.clone()),
                )
                .child(
                    div()
                        .h(px(detail_height))
                        .flex_none()
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(detail_tabs)
                        .child(detail_content),
                )
                .child(split_handle);

            body = body.child(pane);
        }

        body.into_any_element()
    }
}
