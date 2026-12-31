// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    SqliteWorkbenchView, WorkbenchDrag, popover_surface, select_trigger, toolbar_action,
    toolbar_strip,
};
use crate::session::{
    DropdownTarget, InsertMode, StructureDetailTab, TableTabState, TableViewMode,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement,
    button::{ButtonTone, button},
    icons::LucideIcon,
    segmented_control, surface,
};

const SQLITE_TABLE_MODE_SELECTOR_ID: &str = "sqlite-table-mode-selector";
const SQLITE_FILTER_COMB_SELECTOR_ID: &str = "sqlite-filter-comb-selector";
use oxideterm_i18n::I18n;
use oxideterm_sqlite::{FilterCombinator, FilterOp, SqliteOpenMode};
use oxideterm_theme::ThemeTokens;

fn filter_op_label(op: FilterOp) -> &'static str {
    match op {
        FilterOp::Eq => "=",
        FilterOp::Ne => "≠",
        FilterOp::Gt => ">",
        FilterOp::Gte => "≥",
        FilterOp::Lt => "<",
        FilterOp::Lte => "≤",
        FilterOp::Like => "LIKE",
        FilterOp::NotLike => "NOT LIKE",
        FilterOp::In => "IN",
        FilterOp::IsNull => "IS NULL",
        FilterOp::IsNotNull => "NOT NULL",
    }
}

impl SqliteWorkbenchView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_table_tab(
        &self,
        inner_id: u64,
        table: &TableTabState,
        session: &crate::session::SqliteTabSession,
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
        let filter_toggle_entity = entity.clone();
        let col_picker_entity = entity.clone();
        let table_import_entity = entity.clone();
        let insert_entity = entity.clone();
        let del_entity = entity.clone();
        let hover_bg = surface::control_soft_hover_color(tokens);
        let is_rw = session.is_sqlite() && session.mode() == SqliteOpenMode::ReadWrite;

        let can_edit_rows = session.mode() == SqliteOpenMode::ReadWrite
            && !table.is_view
            && table.structure.as_ref().is_some_and(|s| {
                !s.is_view
                    && (!session.is_sqlite()
                        || s.rowid_alias.is_some()
                        || !s.key_columns.is_empty())
            });

        let delete_target = table
            .data_grid
            .read(cx)
            .selection_info()
            .and_then(|(focus, _, _)| Some((focus.row, table.delete_target(focus.row)?)));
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

        let mut toolbar = div().gap(px(8.0)).child(
            div()
                .flex_none()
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
            let filter_tip = i18n.t("sqlite.filter.title");
            let cols_tip = i18n.t("sqlite.columns.title");
            let import_tip = i18n.t("sqlite.import.title");
            let hidden_count = table.hidden_columns.len();
            let filter_active = table.filter_builder_open || !table.filter_rules.is_empty();
            let table_name_for_import = table.table_name.clone();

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
                                .id(("sqlite-filter-builder-toggle", inner_id))
                                .size(px(24.0))
                                .flex_none()
                                .rounded(px(tokens.radii.xs))
                                .border_1()
                                .border_color(if filter_active {
                                    surface::color_with_alpha(theme.accent, 0x66)
                                } else {
                                    border
                                })
                                .bg(if filter_active {
                                    surface::color_with_alpha(theme.accent, 0x1a)
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .hover(move |s| s.bg(hover_bg))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(move |_, cx| {
                                    oxideterm_gpui_ui::tooltip::tooltip_view(
                                        tokens_copy,
                                        filter_tip.clone(),
                                        None,
                                        cx,
                                    )
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        filter_toggle_entity.update(cx, |s, cx| {
                                            s.toggle_filter_builder(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::Funnel.path())
                                        .size(px(12.5))
                                        .text_color(if filter_active {
                                            rgb(theme.accent)
                                        } else {
                                            rgb(theme.text_muted)
                                        }),
                                ),
                        )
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
                .child(
                    div()
                        .id(("sqlite-col-picker-btn", inner_id))
                        .h(px(24.0))
                        .px(px(7.0))
                        .flex_none()
                        .rounded(px(tokens.radii.xs))
                        .border_1()
                        .border_color(if table.column_picker_open || hidden_count > 0 {
                            surface::color_with_alpha(theme.accent, 0x66)
                        } else {
                            border
                        })
                        .bg(if table.column_picker_open || hidden_count > 0 {
                            surface::color_with_alpha(theme.accent, 0x18)
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(move |s| s.bg(hover_bg))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                tokens_copy,
                                cols_tip.clone(),
                                None,
                                cx,
                            )
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                col_picker_entity.update(cx, |s, cx| {
                                    s.toggle_column_picker(tab_id, inner_id, cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            svg()
                                .path(LucideIcon::Columns3.path())
                                .size(px(12.0))
                                .text_color(if hidden_count > 0 || table.column_picker_open {
                                    rgb(theme.accent)
                                } else {
                                    rgb(theme.text_muted)
                                }),
                        )
                        .when(hidden_count > 0, |btn| {
                            btn.child(
                                div()
                                    .font_family(mono_font.clone())
                                    .text_size(px(10.0))
                                    .text_color(rgb(theme.accent))
                                    .child(format!("-{hidden_count}")),
                            )
                        }),
                )
                .when(
                    session.can_insert() && session.can_transfer() && !table.is_view,
                    |row| {
                        row.child(
                            div()
                                .id(("sqlite-table-import-btn", inner_id))
                                .size(px(24.0))
                                .flex_none()
                                .rounded(px(tokens.radii.xs))
                                .border_1()
                                .border_color(border)
                                .hover(move |s| s.bg(hover_bg))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(move |_, cx| {
                                    oxideterm_gpui_ui::tooltip::tooltip_view(
                                        tokens_copy,
                                        import_tip.clone(),
                                        None,
                                        cx,
                                    )
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        table_import_entity.update(cx, |s, cx| {
                                            s.request_import_file(
                                                tab_id,
                                                Some(table_name_for_import.clone()),
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::FileUp.path())
                                        .size(px(12.0))
                                        .text_color(rgb(theme.text_muted)),
                                ),
                        )
                    },
                )
                .when(can_edit_rows && session.can_insert(), |row| {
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
                })
                .when(can_edit_rows && session.can_delete(), |row| {
                    row.child(
                        button(
                            tokens,
                            if delete_target.is_some_and(|(_, deleted)| deleted) {
                                i18n.t("sqlite.grid.unmark_delete")
                            } else {
                                i18n.t("sqlite.grid.mark_delete")
                            },
                            ButtonTone::Secondary,
                        )
                        .h(px(24.0))
                        .px(px(8.0))
                        .when(delete_target.is_none(), |el| el.opacity(0.4))
                        .when_some(delete_target, |el, (row, _)| {
                            el.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    del_entity.update(cx, |s, cx| {
                                        s.toggle_delete_row(tab_id, inner_id, row, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                        }),
                    )
                });
        } else if is_rw {
            if !table.is_view {
                let alter_e = entity.clone();
                let rename_e = entity.clone();
                let add_col_e = entity.clone();
                let add_idx_e = entity.clone();
                let t1 = table.table_name.clone();
                let t2 = table.table_name.clone();
                let t3 = table.table_name.clone();
                let t4 = table.table_name.clone();
                toolbar = toolbar.child(
                    div()
                        .ml_auto()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button(
                                tokens,
                                i18n.t("sqlite.ddl.alter_table"),
                                ButtonTone::Primary,
                            )
                            .h(px(24.0))
                            .px(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    alter_e.update(cx, |s, cx| {
                                        s.open_alter_table_dialog(tab_id, t1.clone(), cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(
                            button(
                                tokens,
                                format!("+ {}", i18n.t("sqlite.ddl.add_column")),
                                ButtonTone::Secondary,
                            )
                            .h(px(24.0))
                            .px(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    add_col_e.update(cx, |s, cx| {
                                        s.open_add_column_dialog(tab_id, t2.clone(), cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(
                            button(
                                tokens,
                                i18n.t("sqlite.ddl.rename_table"),
                                ButtonTone::Secondary,
                            )
                            .h(px(24.0))
                            .px(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    rename_e.update(cx, |s, cx| {
                                        s.open_rename_table_dialog(tab_id, t3.clone(), cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(
                            button(
                                tokens,
                                format!("+ {}", i18n.t("sqlite.ddl.create_index")),
                                ButtonTone::Secondary,
                            )
                            .h(px(24.0))
                            .px(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    add_idx_e.update(cx, |s, cx| {
                                        s.open_create_index_dialog(tab_id, t4.clone(), cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        ),
                );
            } else {
                let drop_view_e = entity.clone();
                let view_name = table.table_name.clone();
                toolbar = toolbar.child(
                    div().ml_auto().child(
                        button(
                            tokens,
                            i18n.t("sqlite.ddl.drop_view"),
                            ButtonTone::Secondary,
                        )
                        .h(px(24.0))
                        .px(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                drop_view_e.update(cx, |s, cx| {
                                    s.open_drop_view_dialog(tab_id, view_name.clone(), cx);
                                });
                                cx.stop_propagation();
                            }),
                        ),
                    ),
                );
            }
        }

        let mut body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col();
        body = body.child(toolbar_strip(
            ("sqlite-table-toolbar", inner_id),
            tokens,
            self.canvas_bg(tokens, has_background),
            toolbar,
        ));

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
            if table.filter_builder_open {
                let comb_and_e = entity.clone();
                let comb_or_e = entity.clone();
                let add_rule_e = entity.clone();
                let apply_rules_e = entity.clone();
                let active_comb_idx = usize::from(table.filter_combinator == FilterCombinator::Or);
                let prev_comb_idx = self
                    .user_motion
                    .previous_index_for(SQLITE_FILTER_COMB_SELECTOR_ID, active_comb_idx)
                    .unwrap_or(active_comb_idx)
                    .min(1);
                let comb_transitioning = self
                    .user_motion
                    .is_active_for(SQLITE_FILTER_COMB_SELECTOR_ID, active_comb_idx);
                let comb_indicator = segmented_control::selection_indicator(
                    tokens,
                    SQLITE_FILTER_COMB_SELECTOR_ID,
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(relative(0.5))
                        .rounded(px(tokens.radii.xs))
                        .bg(rgb(theme.bg_card)),
                    prev_comb_idx as f32 * 0.5,
                    active_comb_idx as f32 * 0.5,
                    comb_transitioning,
                );
                let mut rules_col = div().flex().flex_col().gap(px(6.0));
                for (r_idx, rule) in table.filter_rules.iter().enumerate() {
                    let col_e = entity.clone();
                    let op_e = entity.clone();
                    let rm_e = entity.clone();
                    let needs_value = !matches!(rule.op, FilterOp::IsNull | FilterOp::IsNotNull);
                    rules_col = rules_col.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                select_trigger(
                                    tokens,
                                    ("sqlite-flt-col", (inner_id << 8) | r_idx as u64),
                                    rule.column.clone(),
                                    false,
                                    true,
                                    Some(mono_font),
                                    cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                        col_e.update(cx, |s, cx| {
                                            s.open_dropdown(
                                                tab_id,
                                                event.position,
                                                160.0,
                                                DropdownTarget::FilterColumn {
                                                    inner_id,
                                                    rule_index: r_idx,
                                                },
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .min_w(px(120.0)),
                            )
                            .child(
                                select_trigger(
                                    tokens,
                                    ("sqlite-flt-op", (inner_id << 8) | r_idx as u64),
                                    filter_op_label(rule.op).to_owned(),
                                    false,
                                    true,
                                    Some(mono_font),
                                    cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                        op_e.update(cx, |s, cx| {
                                            s.open_dropdown(
                                                tab_id,
                                                event.position,
                                                128.0,
                                                DropdownTarget::FilterOp {
                                                    inner_id,
                                                    rule_index: r_idx,
                                                },
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .w(px(108.0))
                                .flex_none(),
                            )
                            .when(needs_value, |row| {
                                row.child(
                                    div()
                                        .flex_1()
                                        .min_w(px(120.0))
                                        .max_w(px(220.0))
                                        .child(rule.value_field.clone()),
                                )
                            })
                            .child(
                                div()
                                    .id(("sqlite-flt-rm", (inner_id << 8) | r_idx as u64))
                                    .size(px(22.0))
                                    .rounded(px(tokens.radii.xs))
                                    .hover(move |s| s.bg(hover_bg))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            rm_e.update(cx, |s, cx| {
                                                s.remove_filter_rule(tab_id, inner_id, r_idx, cx);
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
                            ),
                    );
                }
                body = body.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .border_b_1()
                        .border_color(border)
                        .bg(self.chrome_bg(tokens, has_background))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(rules_col)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .p(px(2.0))
                                        .rounded(px(tokens.radii.sm))
                                        .border_1()
                                        .border_color(border)
                                        .bg(surface::control_soft_fill_color(tokens))
                                        .overflow_hidden()
                                        .clip_rounded()
                                        .child(
                                            div()
                                                .relative()
                                                .grid()
                                                .grid_cols(2)
                                                .child(comb_indicator)
                                                .child(
                                                    div()
                                                        .id(("sqlite-flt-comb-and", inner_id))
                                                        .relative()
                                                        .h(px(20.0))
                                                        .px(px(8.0))
                                                        .rounded(px(tokens.radii.xs))
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .whitespace_nowrap()
                                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                                        .font_weight(if active_comb_idx == 0 {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if active_comb_idx == 0 {
                                                            rgb(theme.text_heading)
                                                        } else {
                                                            rgb(theme.text_muted)
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.user_motion
                                                                    .begin_with_previous_index(
                                                                    SQLITE_FILTER_COMB_SELECTOR_ID,
                                                                    Some(active_comb_idx),
                                                                    0,
                                                                    None,
                                                                );
                                                                comb_and_e.update(cx, |s, cx| {
                                                                    s.set_filter_combinator(
                                                                        tab_id,
                                                                        inner_id,
                                                                        FilterCombinator::And,
                                                                        cx,
                                                                    );
                                                                });
                                                                cx.stop_propagation();
                                                            }),
                                                        )
                                                        .child(i18n.t("sqlite.filter.and")),
                                                )
                                                .child(
                                                    div()
                                                        .id(("sqlite-flt-comb-or", inner_id))
                                                        .relative()
                                                        .h(px(20.0))
                                                        .px(px(8.0))
                                                        .rounded(px(tokens.radii.xs))
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .whitespace_nowrap()
                                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                                        .font_weight(if active_comb_idx == 1 {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if active_comb_idx == 1 {
                                                            rgb(theme.text_heading)
                                                        } else {
                                                            rgb(theme.text_muted)
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.user_motion
                                                                    .begin_with_previous_index(
                                                                    SQLITE_FILTER_COMB_SELECTOR_ID,
                                                                    Some(active_comb_idx),
                                                                    1,
                                                                    None,
                                                                );
                                                                comb_or_e.update(cx, |s, cx| {
                                                                    s.set_filter_combinator(
                                                                        tab_id,
                                                                        inner_id,
                                                                        FilterCombinator::Or,
                                                                        cx,
                                                                    );
                                                                });
                                                                cx.stop_propagation();
                                                            }),
                                                        )
                                                        .child(i18n.t("sqlite.filter.or")),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            toolbar_action(
                                                tokens,
                                                i18n.t("sqlite.filter.add_rule"),
                                                Some(LucideIcon::Plus),
                                                true,
                                                false,
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |_, _, _, cx| {
                                                    add_rule_e.update(cx, |s, cx| {
                                                        s.add_filter_rule(tab_id, inner_id, cx);
                                                    });
                                                    cx.stop_propagation();
                                                }),
                                            ),
                                        )
                                        .child(
                                            button(
                                                tokens,
                                                i18n.t("sqlite.table.apply_filter"),
                                                ButtonTone::Primary,
                                            )
                                            .h(px(24.0))
                                            .px(px(10.0))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |_, _, _, cx| {
                                                    apply_rules_e.update(cx, |s, cx| {
                                                        s.apply_filter_builder(
                                                            tab_id, inner_id, cx,
                                                        );
                                                    });
                                                    cx.stop_propagation();
                                                }),
                                            ),
                                        ),
                                ),
                        ),
                );
            }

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
                            .flex_1()
                            .min_w(px(210.0))
                            .max_w(px(300.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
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
                                        select_trigger(
                                            tokens,
                                            ("sqlite-ins-mode", (inner_id << 8) | col as u64),
                                            field.mode.label().to_owned(),
                                            matches!(field.mode, InsertMode::Auto),
                                            true,
                                            Some(mono_font),
                                            cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                                input_mode.update(cx, |s, cx| {
                                                    s.open_dropdown(
                                                        tab_id,
                                                        event.position,
                                                        120.0,
                                                        DropdownTarget::InsertMode {
                                                            inner_id,
                                                            col_index: col,
                                                        },
                                                        cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .flex_none()
                                        .tooltip(
                                            move |_window, cx| {
                                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                                    tokens_copy,
                                                    mode_tip.clone(),
                                                    None,
                                                    cx,
                                                )
                                            },
                                        )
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

            let can_undo = table.pending_edits.can_undo()
                || table.backend_edits.as_ref().is_some_and(|e| e.can_undo());
            let can_redo = table.pending_edits.can_redo()
                || table.backend_edits.as_ref().is_some_and(|e| e.can_redo());
            if table.has_changes() || can_undo || can_redo {
                let undo_entity = entity.clone();
                let redo_entity = entity.clone();
                let preview_entity = entity.clone();
                let commit_entity = entity.clone();
                let discard_entity = entity.clone();
                let count = table.change_count();
                let undo_tip = i18n.t("sqlite.edits.undo");
                let redo_tip = i18n.t("sqlite.edits.redo");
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
                                    div()
                                        .id(("sqlite-edits-undo", inner_id))
                                        .size(px(24.0))
                                        .rounded(px(tokens.radii.xs))
                                        .border_1()
                                        .border_color(border)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .tooltip(move |_, cx| {
                                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                                tokens_copy,
                                                undo_tip.clone(),
                                                None,
                                                cx,
                                            )
                                        })
                                        .when(can_undo, |el| {
                                            el.cursor_pointer()
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |_, _, _, cx| {
                                                        undo_entity.update(cx, |s, cx| {
                                                            s.undo_pending_edits(
                                                                tab_id, inner_id, cx,
                                                            );
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                        })
                                        .when(!can_undo, |el| el.opacity(0.35))
                                        .child(
                                            svg()
                                                .path(LucideIcon::Undo2.path())
                                                .size(px(12.5))
                                                .text_color(rgb(theme.text)),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(("sqlite-edits-redo", inner_id))
                                        .size(px(24.0))
                                        .rounded(px(tokens.radii.xs))
                                        .border_1()
                                        .border_color(border)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .tooltip(move |_, cx| {
                                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                                tokens_copy,
                                                redo_tip.clone(),
                                                None,
                                                cx,
                                            )
                                        })
                                        .when(can_redo, |el| {
                                            el.cursor_pointer()
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |_, _, _, cx| {
                                                        redo_entity.update(cx, |s, cx| {
                                                            s.redo_pending_edits(
                                                                tab_id, inner_id, cx,
                                                            );
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                        })
                                        .when(!can_redo, |el| el.opacity(0.35))
                                        .child(
                                            svg()
                                                .path(LucideIcon::Redo2.path())
                                                .size(px(12.5))
                                                .text_color(rgb(theme.text)),
                                        ),
                                )
                                .when(table.has_changes(), |row| {
                                    row.child(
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
                                            cx.listener(move |_, _, window, cx| {
                                                discard_entity.update(cx, |s, cx| {
                                                    s.request_discard_edits(
                                                        tab_id, inner_id, window, cx,
                                                    );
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
                                    )
                                }),
                        ),
                );
                if table.show_sql_preview && table.has_changes() {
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
                                table
                                    .backend_edits
                                    .as_ref()
                                    .and_then(|e| e.preview.clone())
                                    .unwrap_or_else(|| {
                                        table.pending_edits.shared_preview(&table.table_name)
                                    }),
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

            if table.column_picker_open
                && let Some(result) = &table.result
            {
                let reset_e = entity.clone();
                let searchable = result.columns.len() >= crate::session::COLUMN_SEARCH_THRESHOLD;
                let query = if searchable {
                    table.column_search.read(cx).text().trim().to_lowercase()
                } else {
                    String::new()
                };
                let mut matched = false;
                let show_all_e = entity.clone();
                let close_picker_e = entity.clone();
                let mut col_list = div()
                    .id(("sqlite-col-picker-scroll", inner_id))
                    .max_h(px(260.0))
                    .overflow_y_scrollbar()
                    .stop_scroll_propagation()
                    .occlude()
                    .p(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0));
                let folded = (!query.is_empty()).then(|| {
                    table.column_names_folded.get_or_init(|| {
                        result
                            .columns
                            .iter()
                            .map(|name| name.to_lowercase())
                            .collect()
                    })
                });
                for (c_idx, col_name) in result.columns.iter().enumerate() {
                    if folded.is_some_and(|names| !names[c_idx].contains(&query)) {
                        continue;
                    }
                    matched = true;
                    let visible = !table.hidden_columns.contains(col_name.as_str());
                    let locked = visible && result.columns.len() == table.hidden_columns.len() + 1;
                    let toggle_e = entity.clone();
                    let name_clone = col_name.clone();
                    col_list = col_list.child(
                        div()
                            .id(("sqlite-col-vis", (inner_id << 32) | c_idx as u64))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(tokens.radii.xs))
                            .when(locked, |el| el.opacity(0.5))
                            .when(!locked, |el| {
                                el.hover(move |s| s.bg(hover_bg)).cursor_pointer()
                            })
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!locked, |el| {
                                el.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        toggle_e.update(cx, |s, cx| {
                                            s.toggle_column_visibility(
                                                tab_id,
                                                inner_id,
                                                &name_clone,
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                            })
                            .child(oxideterm_gpui_ui::checkbox::checkbox_with(
                                tokens,
                                ("sqlite-col-chk", (inner_id << 32) | c_idx as u64),
                                String::new(),
                                visible,
                                oxideterm_gpui_ui::checkbox::CheckboxOptions {
                                    focused: false,
                                    disabled: locked,
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .text_color(if visible {
                                        rgb(theme.text)
                                    } else {
                                        rgb(theme.text_muted)
                                    })
                                    .child(col_name.clone()),
                            ),
                    );
                }
                if !matched {
                    col_list = col_list.child(
                        div()
                            .p(px(8.))
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("command_palette.no_results")),
                    );
                }
                let picker = popover_surface(tokens)
                    .absolute()
                    .top(px(40.0))
                    .right(px(12.0))
                    .min_w(px(230.0))
                    .max_w(px(360.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .border_b_1()
                            .border_color(seam)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(i18n.t("sqlite.columns.title")),
                            )
                            .child(
                                div()
                                    .id(("sqlite-col-picker-close", inner_id))
                                    .size(px(18.0))
                                    .flex_none()
                                    .rounded(px(tokens.radii.xs))
                                    .hover(move |s| s.bg(hover_bg))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            close_picker_e.update(cx, |s, cx| {
                                                s.toggle_column_picker(tab_id, inner_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(
                                        svg()
                                            .path(LucideIcon::X.path())
                                            .size(px(11.0))
                                            .text_color(rgb(theme.text_muted)),
                                    ),
                            ),
                    )
                    .when(searchable, |panel| {
                        panel.child(
                            div()
                                .px(px(8.))
                                .py(px(4.))
                                .child(table.column_search.clone()),
                        )
                    })
                    .child(col_list)
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_t_1()
                            .border_color(seam)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().when(!table.hidden_columns.is_empty(), |r| {
                                r.child(
                                    div()
                                        .id(("sqlite-col-show-all", inner_id))
                                        .cursor_pointer()
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.accent))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                show_all_e.update(cx, |s, cx| {
                                                    s.show_all_columns(tab_id, inner_id, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(i18n.t("sqlite.columns.show_all")),
                                )
                            }))
                            .child(
                                div()
                                    .id(("sqlite-col-reset", inner_id))
                                    .cursor_pointer()
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .hover(|s| s.text_color(rgb(theme.text)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            reset_e.update(cx, |s, cx| {
                                                s.reset_columns(tab_id, inner_id, cx)
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(i18n.t("sqlite.grid.reset_columns")),
                            ),
                    );
                body = body.child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    tokens,
                    ("sqlite-col-picker-anim", inner_id),
                    self.popover(picker, crate::state::Popover::Columns(inner_id)),
                    -6.0,
                    point(0.92, 0.0),
                ));
            }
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
                            let can_drop_ix = is_rw
                                && ix.origin == "c"
                                && !ix.name.starts_with("sqlite_autoindex_");
                            let drop_ix_e = entity.clone();
                            let ix_name = ix.name.clone();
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
                                            .flex_1()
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
                                    )
                                    .when(can_drop_ix, |row| {
                                        row.child(
                                            div()
                                                .id((
                                                    "sqlite-drop-ix",
                                                    (inner_id << 8) | idx as u64,
                                                ))
                                                .size(px(22.0))
                                                .flex_none()
                                                .rounded(px(tokens.radii.xs))
                                                .hover(move |s| s.bg(hover_bg))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |_, _, _, cx| {
                                                        drop_ix_e.update(cx, |s, cx| {
                                                            s.open_drop_index_dialog(
                                                                tab_id,
                                                                ix_name.clone(),
                                                                cx,
                                                            );
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::Trash2.path())
                                                        .size(px(12.0))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        )
                                    }),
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
