// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::convert::foreign_key_target;
use crate::session::{
    InnerTab, InnerTabKind, SqliteContextMenu, SqliteContextMenuTarget, SqliteTabSession,
};
use crate::state::SqliteWorkbenchEntity;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement,
    context_menu::{
        clamp_context_menu_position, context_menu_action, context_menu_content,
        context_menu_event_boundary, context_menu_item_height_estimate,
        context_menu_item_with_icon, context_menu_item_with_icon_and_shortcut,
        context_menu_separator, context_menu_separator_height_estimate, context_menu_shortcut,
        context_menu_viewport_backdrop,
    },
    estimate_menu_width_with_shortcuts,
    icons::LucideIcon,
    modal::TAURI_POPOVER_LAYER_PRIORITY,
    motion::{MotionDuration, zoom_fade_y},
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::{SqliteOpenMode, SqliteSortDirection, SqliteValue};
use oxideterm_theme::ThemeTokens;

const SQLITE_CONTEXT_MENU_VIEWPORT_MARGIN: f32 = 8.0;

enum MenuEntry {
    Item {
        icon: LucideIcon,
        label: String,
        shortcut: Option<&'static str>,
        danger: bool,
        disabled: bool,
        action: Box<
            dyn Fn(&mut SqliteWorkbenchEntity, &mut Window, &mut Context<SqliteWorkbenchEntity>),
        >,
    },
    Separator,
}

impl SqliteWorkbenchView {
    pub(super) fn render_context_menu(
        &self,
        menu: &SqliteContextMenu,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &I18n,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let is_rw = session.is_sqlite() && session.mode() == SqliteOpenMode::ReadWrite;
        let is_busy = session.busy.is_some();

        let entries =
            self.build_context_menu_entries(&menu.target, session, is_rw, is_busy, i18n, cx);
        if entries.is_empty() {
            return div().into_any_element();
        }

        let item_height = context_menu_item_height_estimate(tokens);
        let sep_height = context_menu_separator_height_estimate(tokens);
        let vertical_chrome = tokens.metrics.ui_menu_padding * 2.0 + 4.0;
        let mut estimated_height = vertical_chrome;
        let mut width_samples: Vec<(&str, Option<&str>)> = Vec::new();
        for entry in &entries {
            match entry {
                MenuEntry::Item {
                    label, shortcut, ..
                } => {
                    estimated_height += item_height;
                    width_samples.push((label.as_str(), *shortcut));
                }
                MenuEntry::Separator => {
                    estimated_height += sep_height;
                }
            }
        }

        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width);
        let viewport_h = f32::from(viewport.height);
        let max_height = (viewport_h - SQLITE_CONTEXT_MENU_VIEWPORT_MARGIN * 2.0).max(120.0);
        let menu_width = estimate_menu_width_with_shortcuts(
            tokens,
            tokens.metrics.ui_menu_min_width,
            280.0,
            true,
            width_samples,
        );
        let placement = clamp_context_menu_position(
            menu.x,
            menu.y,
            viewport_w,
            viewport_h,
            menu_width,
            estimated_height.min(max_height),
            SQLITE_CONTEXT_MENU_VIEWPORT_MARGIN,
        );
        let inner_max_height = (max_height - vertical_chrome).max(100.0);

        let mut rows: Vec<AnyElement> = Vec::with_capacity(entries.len());
        for (idx, entry) in entries.into_iter().enumerate() {
            match entry {
                MenuEntry::Separator => {
                    rows.push(context_menu_separator(tokens).into_any_element());
                }
                MenuEntry::Item {
                    icon,
                    label,
                    shortcut,
                    danger,
                    disabled,
                    action,
                } => {
                    let row = if let Some(sc) = shortcut {
                        context_menu_item_with_icon_and_shortcut(
                            tokens,
                            icon.path(),
                            label,
                            context_menu_shortcut(tokens, sc),
                            danger,
                            disabled,
                        )
                    } else {
                        context_menu_item_with_icon(tokens, icon.path(), label, danger, disabled)
                    };
                    let act_entity = entity.clone();
                    let row = context_menu_action(
                        row,
                        disabled,
                        false,
                        cx.listener(move |_, _, window, cx| {
                            act_entity.update(cx, |s, cx| {
                                s.close_context_menu(tab_id, cx);
                                action(s, window, cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .id(("sqlite-ctx-item", (tab_id.0 << 8) | idx as u64));
                    rows.push(row.into_any_element());
                }
            }
        }

        let popup = context_menu_event_boundary(
            context_menu_content(tokens)
                .w(px(menu_width))
                .min_w_0()
                .max_h(px(max_height))
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(("sqlite-ctx-scroll", tab_id.0))
                        .w_full()
                        .max_h(px(inner_max_height))
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .children(rows),
                ),
        );

        let close_left = entity.clone();
        let close_right = entity;
        let backdrop = deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(point(px(0.0), px(0.0)))
                .position_mode(AnchoredPositionMode::Window)
                .child(
                    context_menu_viewport_backdrop(viewport)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                close_left.update(cx, |s, cx| s.close_context_menu(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |_, _, _, cx| {
                                close_right.update(cx, |s, cx| s.close_context_menu(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                ),
        )
        .with_priority(TAURI_POPOVER_LAYER_PRIORITY);

        let panel = deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::surface::opaque_control_surface(
                    zoom_fade_y(
                        tokens,
                        ("sqlite-ctx-motion", tab_id.0),
                        div().child(popup),
                        -4.0,
                        0.95,
                        point(0.0, 0.0),
                        MotionDuration::Micro,
                        true,
                    ),
                )),
        )
        .with_priority(TAURI_POPOVER_LAYER_PRIORITY);

        div().child(backdrop).child(panel).into_any_element()
    }

    fn build_context_menu_entries(
        &self,
        target: &SqliteContextMenuTarget,
        session: &SqliteTabSession,
        is_rw: bool,
        is_busy: bool,
        i18n: &I18n,
        cx: &Context<Self>,
    ) -> Vec<MenuEntry> {
        let tab_id = self.tab_id;
        let mut entries: Vec<MenuEntry> = Vec::new();
        let push_item = |entries: &mut Vec<MenuEntry>,
                         icon: LucideIcon,
                         label: String,
                         shortcut: Option<&'static str>,
                         danger: bool,
                         disabled: bool,
                         action: Box<
            dyn Fn(&mut SqliteWorkbenchEntity, &mut Window, &mut Context<SqliteWorkbenchEntity>),
        >| {
            entries.push(MenuEntry::Item {
                icon,
                label,
                shortcut,
                danger,
                disabled,
                action,
            });
        };

        match target {
            SqliteContextMenuTarget::TreeTable { name } => {
                let n1 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Table,
                    i18n.t("sqlite.ctx.open_data"),
                    None,
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.open_table_tab(tab_id, n1.clone(), false, cx)),
                );
                let n2 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Layers,
                    i18n.t("sqlite.ctx.open_structure"),
                    None,
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.open_table_structure(tab_id, n2.clone(), false, cx)),
                );
                entries.push(MenuEntry::Separator);
                if session.can_query() {
                    let n3 = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Terminal,
                        i18n.t("sqlite.ctx.select_rows"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| s.open_select_query_for_table(tab_id, &n3, cx)),
                    );
                }
                let n4 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Copy,
                    i18n.t("sqlite.ctx.copy_name"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| {
                        s.copy_plain_text(n4.clone(), "sqlite.notify.copied", cx)
                    }),
                );
                let n5 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::FileCode,
                    i18n.t("sqlite.ctx.copy_ddl"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| s.copy_object_ddl(tab_id, &n5, cx)),
                );
                if session.can_transfer() && session.can_insert() {
                    entries.push(MenuEntry::Separator);
                    let n_imp = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Upload,
                        i18n.t("sqlite.import.title"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.request_import_file(tab_id, Some(n_imp.clone()), cx)
                        }),
                    );
                }
                if is_rw {
                    let n_mock = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Sparkles,
                        i18n.t("sqlite.tools.mock_data"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_mock_modal(tab_id, Some(n_mock.clone()), cx)
                        }),
                    );
                    entries.push(MenuEntry::Separator);
                    let n_alt = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Pencil,
                        i18n.t("sqlite.ddl.alter_table"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_alter_table_dialog(tab_id, n_alt.clone(), cx)
                        }),
                    );
                    let n_add = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Plus,
                        i18n.t("sqlite.ddl.add_column"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_add_column_dialog(tab_id, n_add.clone(), cx)
                        }),
                    );
                    let n_idx = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::KeyRound,
                        i18n.t("sqlite.ddl.create_index"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_create_index_dialog(tab_id, n_idx.clone(), cx)
                        }),
                    );
                    let n_ren = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Pencil,
                        i18n.t("sqlite.ddl.rename_table"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_rename_table_dialog(tab_id, n_ren.clone(), cx)
                        }),
                    );
                    entries.push(MenuEntry::Separator);
                    let n_drop = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Trash2,
                        i18n.t("sqlite.ddl.drop_table"),
                        None,
                        true,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_drop_table_dialog(tab_id, n_drop.clone(), cx)
                        }),
                    );
                }
            }
            SqliteContextMenuTarget::TreeView { name } => {
                let n1 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Eye,
                    i18n.t("sqlite.ctx.open_data"),
                    None,
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.open_table_tab(tab_id, n1.clone(), true, cx)),
                );
                let n2 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::FileCode,
                    i18n.t("sqlite.ctx.open_structure"),
                    None,
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.open_table_structure(tab_id, n2.clone(), true, cx)),
                );
                entries.push(MenuEntry::Separator);
                let n3 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Copy,
                    i18n.t("sqlite.ctx.copy_name"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| {
                        s.copy_plain_text(n3.clone(), "sqlite.notify.copied", cx)
                    }),
                );
                let n4 = name.clone();
                push_item(
                    &mut entries,
                    LucideIcon::FileCode,
                    i18n.t("sqlite.ctx.copy_ddl"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| s.copy_object_ddl(tab_id, &n4, cx)),
                );
                if is_rw {
                    entries.push(MenuEntry::Separator);
                    let n_drop = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Trash2,
                        i18n.t("sqlite.ddl.drop_view"),
                        None,
                        true,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_drop_view_dialog(tab_id, n_drop.clone(), cx)
                        }),
                    );
                }
            }
            SqliteContextMenuTarget::TreeColumn { table, column } => {
                let c1 = column.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Copy,
                    i18n.t("sqlite.ctx.copy_name"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| {
                        s.copy_plain_text(c1.clone(), "sqlite.notify.copied", cx)
                    }),
                );
                if is_rw {
                    entries.push(MenuEntry::Separator);
                    let t_idx = table.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::KeyRound,
                        i18n.t("sqlite.ddl.create_index"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_create_index_dialog(tab_id, t_idx.clone(), cx)
                        }),
                    );
                    let (t_ren, c_ren) = (table.clone(), column.clone());
                    push_item(
                        &mut entries,
                        LucideIcon::Pencil,
                        i18n.t("sqlite.ddl.rename_column"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_rename_column_dialog(tab_id, t_ren.clone(), c_ren.clone(), cx)
                        }),
                    );
                    entries.push(MenuEntry::Separator);
                    let (t_drop, c_drop) = (table.clone(), column.clone());
                    push_item(
                        &mut entries,
                        LucideIcon::Trash2,
                        i18n.t("sqlite.ddl.drop_column"),
                        None,
                        true,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_drop_column_dialog(tab_id, t_drop.clone(), c_drop.clone(), cx)
                        }),
                    );
                }
            }
            SqliteContextMenuTarget::TreeIndex { name, table, ddl } => {
                if let Some(tbl) = table.clone() {
                    push_item(
                        &mut entries,
                        LucideIcon::Table,
                        i18n.t("sqlite.ctx.open_structure"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_table_structure(tab_id, tbl.clone(), false, cx)
                        }),
                    );
                }
                if let Some(sql) = ddl.clone() {
                    push_item(
                        &mut entries,
                        LucideIcon::FileCode,
                        i18n.t("sqlite.ctx.copy_ddl"),
                        None,
                        false,
                        false,
                        Box::new(move |s, _, cx| {
                            s.copy_plain_text(sql.clone(), "sqlite.notify.ddl_copied", cx)
                        }),
                    );
                }
                if is_rw && !name.starts_with("sqlite_autoindex_") {
                    entries.push(MenuEntry::Separator);
                    let n_drop = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Trash2,
                        i18n.t("sqlite.ddl.drop_index"),
                        None,
                        true,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_drop_index_dialog(tab_id, n_drop.clone(), cx)
                        }),
                    );
                }
            }
            SqliteContextMenuTarget::TreeTrigger { name, ddl } => {
                if let Some(sql) = ddl.clone() {
                    let sql_copy = sql.clone();
                    if session.can_query() {
                        push_item(
                            &mut entries,
                            LucideIcon::Terminal,
                            i18n.t("sqlite.ctx.open_ddl"),
                            None,
                            false,
                            is_busy,
                            Box::new(move |s, _, cx| {
                                s.open_query_tab(tab_id, Some(sql.clone()), cx)
                            }),
                        );
                    }
                    push_item(
                        &mut entries,
                        LucideIcon::Copy,
                        i18n.t("sqlite.ctx.copy_ddl"),
                        None,
                        false,
                        false,
                        Box::new(move |s, _, cx| {
                            s.copy_plain_text(sql_copy.clone(), "sqlite.notify.ddl_copied", cx)
                        }),
                    );
                }
                if is_rw {
                    entries.push(MenuEntry::Separator);
                    let n_drop = name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Trash2,
                        i18n.t("sqlite.ddl.drop_trigger"),
                        None,
                        true,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.open_drop_trigger_dialog(tab_id, n_drop.clone(), cx)
                        }),
                    );
                }
            }
            SqliteContextMenuTarget::TreeEmpty => {
                if is_rw {
                    push_item(
                        &mut entries,
                        LucideIcon::Table,
                        i18n.t("sqlite.ddl.create_table"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| s.open_create_table_dialog(tab_id, cx)),
                    );
                    push_item(
                        &mut entries,
                        LucideIcon::Eye,
                        i18n.t("sqlite.ddl.create_view"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| s.open_create_view_dialog(tab_id, cx)),
                    );
                    push_item(
                        &mut entries,
                        LucideIcon::Zap,
                        i18n.t("sqlite.ddl.create_trigger"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| s.open_create_trigger_dialog(tab_id, None, cx)),
                    );
                    entries.push(MenuEntry::Separator);
                }
                push_item(
                    &mut entries,
                    LucideIcon::RefreshCw,
                    i18n.t("fileManager.refresh"),
                    Some(if cfg!(target_os = "macos") {
                        "⌘R"
                    } else {
                        "Ctrl+R"
                    }),
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.refresh_all(tab_id, cx)),
                );
            }
            SqliteContextMenuTarget::GridCell {
                inner_id,
                is_table,
                row,
                col,
            } => {
                let (inner_id, is_table, row, col) = (*inner_id, *is_table, *row, *col);
                let grid = session
                    .active_tab()
                    .filter(|t| t.id == inner_id)
                    .and_then(InnerTab::visible_grid);
                let shortcut = Some(if cfg!(target_os = "macos") {
                    "⌘C"
                } else {
                    "Ctrl+C"
                });
                let multi = grid.filter(|g| {
                    g.read(cx)
                        .selection_info()
                        .is_some_and(|(_, r, c)| r > 1 || c > 1)
                });
                if let Some(grid) = multi.cloned() {
                    push_item(
                        &mut entries,
                        LucideIcon::Copy,
                        i18n.t("sqlite.grid.copy_selection"),
                        shortcut,
                        false,
                        false,
                        Box::new(move |_, _, cx| grid.update(cx, |g, cx| g.copy_selection(cx))),
                    );
                }
                push_item(
                    &mut entries,
                    LucideIcon::Copy,
                    i18n.t("sqlite.ctx.copy_value"),
                    if multi.is_some() { None } else { shortcut },
                    false,
                    false,
                    Box::new(move |s, _, cx| {
                        s.copy_grid_cell_value(tab_id, inner_id, is_table, row, col, cx)
                    }),
                );
                push_item(
                    &mut entries,
                    LucideIcon::Code2,
                    i18n.t("sqlite.ctx.copy_row_json"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| {
                        s.copy_grid_row_json(tab_id, inner_id, is_table, row, cx)
                    }),
                );
                if session.is_sqlite() {
                    push_item(
                        &mut entries,
                        LucideIcon::FileCode,
                        i18n.t("sqlite.ctx.copy_row_sql"),
                        None,
                        false,
                        false,
                        Box::new(move |s, _, cx| {
                            s.copy_grid_row_insert_sql(tab_id, inner_id, is_table, row, cx)
                        }),
                    );
                }

                if is_table {
                    let table_state = session.tabs.iter().find_map(|t| match &t.kind {
                        InnerTabKind::Table(tbl) if t.id == inner_id => Some(tbl),
                        _ => None,
                    });
                    if let Some(tbl) = table_state {
                        let identity = tbl
                            .result
                            .as_ref()
                            .and_then(|r| r.identities.get(row))
                            .and_then(Option::as_deref);
                        let name = tbl.result.as_ref().and_then(|r| r.columns.get(col));
                        let staged = identity
                            .and_then(|key| tbl.pending_edits.update_for(key, name?))
                            .or_else(|| tbl.backend_value(row, name?).map(std::sync::Arc::as_ref));
                        let displayed =
                            staged.or_else(|| tbl.result.as_ref()?.rows.get(row)?.get(col));
                        let no_value =
                            matches!(displayed, None | Some(SqliteValue::Deferred { .. }));
                        let filter_label = |label: String| {
                            if staged.is_some() {
                                i18n.t("sqlite.grid.filter_pending")
                                    .replace("{{action}}", &label)
                            } else {
                                label
                            }
                        };
                        entries.push(MenuEntry::Separator);
                        push_item(
                            &mut entries,
                            LucideIcon::ListFilter,
                            filter_label(i18n.t("sqlite.ctx.filter_equal")),
                            None,
                            false,
                            is_busy || no_value,
                            Box::new(move |s, _, cx| {
                                s.filter_table_by_cell(tab_id, inner_id, row, col, false, cx)
                            }),
                        );
                        push_item(
                            &mut entries,
                            LucideIcon::ListFilter,
                            filter_label(i18n.t("sqlite.ctx.filter_not_equal")),
                            None,
                            false,
                            is_busy || no_value,
                            Box::new(move |s, _, cx| {
                                s.filter_table_by_cell(tab_id, inner_id, row, col, true, cx)
                            }),
                        );

                        // Single-column foreign key jump when cell is non-NULL
                        let fk_label = tbl.result.as_ref().and_then(|res| {
                            let val = displayed?;
                            if matches!(val, SqliteValue::Null | SqliteValue::Deferred { .. }) {
                                return None;
                            }
                            let col_name = res.columns.get(col)?;
                            let fk = foreign_key_target(tbl.structure.as_deref()?, col_name)?;
                            Some(if fk.to_column.is_empty() {
                                fk.to_table.clone()
                            } else {
                                format!("{}.{}", fk.to_table, fk.to_column)
                            })
                        });
                        if let Some(target_label) = fk_label {
                            push_item(
                                &mut entries,
                                LucideIcon::ExternalLink,
                                i18n.t("sqlite.ctx.jump_fk")
                                    .replace("{{target}}", &target_label),
                                None,
                                false,
                                is_busy,
                                Box::new(move |s, _, cx| {
                                    s.jump_to_foreign_key(tab_id, inner_id, row, col, cx)
                                }),
                            );
                        }

                        if !tbl.is_view {
                            let target = tbl.delete_target(row);
                            let can_edit_cell = session.can_edit()
                                && target == Some(false)
                                && tbl.structure.as_ref().zip(name).is_some_and(|(st, name)| {
                                    st.columns.iter().any(|c| c.name == *name && !c.generated)
                                });
                            let has_identity = session.can_delete() && target.is_some();
                            if can_edit_cell || has_identity {
                                entries.push(MenuEntry::Separator);
                            }
                            if can_edit_cell {
                                if tbl.data_grid.read(cx).can_edit_cell(row, col) {
                                    push_item(
                                        &mut entries,
                                        LucideIcon::Pencil,
                                        i18n.t("sqlite.ctx.edit_cell"),
                                        Some("F2"),
                                        false,
                                        is_busy,
                                        Box::new(move |s, window, cx| {
                                            s.start_grid_cell_edit(
                                                tab_id, inner_id, row, col, window, cx,
                                            )
                                        }),
                                    );
                                }
                                if !tbl.structure.as_deref().zip(name).is_some_and(
                                    |(info, name)| {
                                        crate::convert::column_requires_value(info, name)
                                    },
                                ) {
                                    push_item(
                                        &mut entries,
                                        LucideIcon::Minus,
                                        i18n.t("sqlite.ctx.set_null"),
                                        None,
                                        false,
                                        is_busy,
                                        Box::new(move |s, _, cx| {
                                            s.stage_grid_cell_null(tab_id, inner_id, row, col, cx)
                                        }),
                                    );
                                }
                            }
                            if let Some(deleted) = target.filter(|_| session.can_delete()) {
                                push_item(
                                    &mut entries,
                                    if deleted {
                                        LucideIcon::Undo2
                                    } else {
                                        LucideIcon::Trash2
                                    },
                                    if deleted {
                                        i18n.t("sqlite.grid.unmark_delete")
                                    } else {
                                        i18n.t("sqlite.grid.mark_delete")
                                    },
                                    None,
                                    !deleted,
                                    is_busy,
                                    Box::new(move |s, _, cx| {
                                        s.toggle_delete_row(tab_id, inner_id, row, cx)
                                    }),
                                );
                            }
                        }
                    }
                }
            }
            SqliteContextMenuTarget::GridHeader {
                inner_id,
                is_table,
                col,
            } => {
                let (inner_id, is_table, col) = (*inner_id, *is_table, *col);
                let col_name = session.tabs.iter().find_map(|t| match (&t.kind, is_table) {
                    (InnerTabKind::Table(tbl), true) if t.id == inner_id => {
                        tbl.result.as_ref()?.columns.get(col).cloned()
                    }
                    (InnerTabKind::Query(q), false) if t.id == inner_id => {
                        q.result.as_ref()?.columns.get(col).cloned()
                    }
                    _ => None,
                });
                let Some(col_name) = col_name else {
                    return entries;
                };
                if let Some(grid) = session
                    .active_tab()
                    .filter(|t| t.id == inner_id)
                    .and_then(InnerTab::visible_grid)
                    .cloned()
                {
                    let select = grid.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Table,
                        i18n.t("sqlite.grid.select_column"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |_, window, cx| {
                            window.focus(&select.focus_handle(cx), cx);
                            select.update(cx, |g, cx| g.select_column(col, false, cx));
                        }),
                    );
                    push_item(
                        &mut entries,
                        LucideIcon::RotateCcw,
                        i18n.t("sqlite.grid.reset_width"),
                        None,
                        false,
                        false,
                        Box::new(move |_, _, cx| grid.update(cx, |g, cx| g.reset_width(col, cx))),
                    );
                    entries.push(MenuEntry::Separator);
                }
                if is_table {
                    let c_asc = col_name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::ArrowUp,
                        i18n.t("sqlite.ctx.sort_asc"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.set_table_sort_explicit(
                                tab_id,
                                inner_id,
                                Some((c_asc.clone(), SqliteSortDirection::Asc)),
                                cx,
                            )
                        }),
                    );
                    let c_desc = col_name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::ArrowDown,
                        i18n.t("sqlite.ctx.sort_desc"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| {
                            s.set_table_sort_explicit(
                                tab_id,
                                inner_id,
                                Some((c_desc.clone(), SqliteSortDirection::Desc)),
                                cx,
                            )
                        }),
                    );
                    let has_sort = session.tabs.iter().any(|t| {
                        t.id == inner_id
                            && matches!(&t.kind, InnerTabKind::Table(tbl) if tbl.sort_column.is_some())
                    });
                    if has_sort {
                        push_item(
                            &mut entries,
                            LucideIcon::X,
                            i18n.t("sqlite.ctx.clear_sort"),
                            None,
                            false,
                            is_busy,
                            Box::new(move |s, _, cx| {
                                s.set_table_sort_explicit(tab_id, inner_id, None, cx)
                            }),
                        );
                    }
                    entries.push(MenuEntry::Separator);
                    let c_hide = col_name.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::EyeOff,
                        i18n.t("sqlite.ctx.hide_column"),
                        None,
                        false,
                        session.active_tab().is_some_and(|t|matches!(&t.kind,InnerTabKind::Table(tbl) if tbl.result.as_ref().is_none_or(|r|r.columns.len()<=tbl.hidden_columns.len()+1))),
                        Box::new(move |s, _, cx| {
                            s.toggle_column_visibility(tab_id, inner_id, &c_hide, cx)
                        }),
                    );
                    let has_hidden = session.tabs.iter().any(|t| {
                        t.id == inner_id
                            && matches!(&t.kind, InnerTabKind::Table(tbl) if !tbl.hidden_columns.is_empty())
                    });
                    if has_hidden {
                        push_item(
                            &mut entries,
                            LucideIcon::Eye,
                            i18n.t("sqlite.ctx.show_all_columns"),
                            None,
                            false,
                            false,
                            Box::new(move |s, _, cx| s.show_all_columns(tab_id, inner_id, cx)),
                        );
                    }
                    entries.push(MenuEntry::Separator);
                }
                push_item(
                    &mut entries,
                    LucideIcon::Copy,
                    i18n.t("sqlite.ctx.copy_name"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| {
                        s.copy_plain_text(col_name.clone(), "sqlite.notify.copied", cx)
                    }),
                );
            }
            SqliteContextMenuTarget::InnerTab { inner_id } => {
                let inner_id = *inner_id;
                let tab_pos = session.tabs.iter().position(|t| t.id == inner_id);
                let is_query = tab_pos
                    .and_then(|p| session.tabs.get(p))
                    .is_some_and(|t| matches!(t.kind, InnerTabKind::Query(_)));
                let has_others = session.tabs.len() > 1;
                let has_right = tab_pos.is_some_and(|p| p + 1 < session.tabs.len());

                if is_query && session.can_query() {
                    push_item(
                        &mut entries,
                        LucideIcon::Save,
                        i18n.t("sqlite.query.save"),
                        Some(if cfg!(target_os = "macos") {
                            "⌘S"
                        } else {
                            "Ctrl+S"
                        }),
                        false,
                        false,
                        Box::new(move |s, _, cx| s.save_query(tab_id, inner_id, false, cx)),
                    );
                    push_item(
                        &mut entries,
                        LucideIcon::Save,
                        i18n.t("sqlite.query.save_as"),
                        Some(if cfg!(target_os = "macos") {
                            "⌘⇧S"
                        } else {
                            "Ctrl+Shift+S"
                        }),
                        false,
                        false,
                        Box::new(move |s, _, cx| s.save_query(tab_id, inner_id, true, cx)),
                    );
                    entries.push(MenuEntry::Separator);
                }
                push_item(
                    &mut entries,
                    LucideIcon::X,
                    i18n.t("sqlite.ctx.close_tab"),
                    Some(if cfg!(target_os = "macos") {
                        "⌘⇧W"
                    } else {
                        "Ctrl+Shift+W"
                    }),
                    false,
                    is_busy,
                    Box::new(move |s, window, cx| {
                        s.request_inner_close(tab_id, inner_id, window, cx)
                    }),
                );
                push_item(
                    &mut entries,
                    LucideIcon::X,
                    i18n.t("sqlite.ctx.close_other_tabs"),
                    None,
                    false,
                    !has_others || is_busy,
                    Box::new(move |s, _, cx| s.close_other_inner_tabs(tab_id, inner_id, cx)),
                );
                push_item(
                    &mut entries,
                    LucideIcon::ChevronRight,
                    i18n.t("sqlite.ctx.close_tabs_right"),
                    None,
                    false,
                    !has_right || is_busy,
                    Box::new(move |s, _, cx| s.close_inner_tabs_to_right(tab_id, inner_id, cx)),
                );
            }
            SqliteContextMenuTarget::ErNode { table } => {
                let t1 = table.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Table,
                    i18n.t("sqlite.ctx.open_data"),
                    None,
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.open_table_tab(tab_id, t1.clone(), false, cx)),
                );
                let t2 = table.clone();
                push_item(
                    &mut entries,
                    LucideIcon::Layers,
                    i18n.t("sqlite.ctx.open_structure"),
                    None,
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.open_table_structure(tab_id, t2.clone(), false, cx)),
                );
                if is_rw {
                    entries.push(MenuEntry::Separator);
                    let t3 = table.clone();
                    push_item(
                        &mut entries,
                        LucideIcon::Sparkles,
                        i18n.t("sqlite.tools.mock_data"),
                        None,
                        false,
                        is_busy,
                        Box::new(move |s, _, cx| s.open_mock_modal(tab_id, Some(t3.clone()), cx)),
                    );
                }
            }
            SqliteContextMenuTarget::ErCanvas => {
                push_item(
                    &mut entries,
                    LucideIcon::RefreshCw,
                    i18n.t("sqlite.er.refresh"),
                    None,
                    false,
                    is_busy,
                    Box::new(move |s, _, cx| s.refresh_er_tab(tab_id, cx)),
                );
                push_item(
                    &mut entries,
                    LucideIcon::RefreshCw,
                    i18n.t("sqlite.er.reset_view"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| s.reset_er_view(tab_id, cx)),
                );
                if !session.can_transfer() {
                    return entries;
                }
                entries.push(MenuEntry::Separator);
                push_item(
                    &mut entries,
                    LucideIcon::Download,
                    i18n.t("sqlite.er.export_svg"),
                    None,
                    false,
                    false,
                    Box::new(move |s, _, cx| s.export_er_svg(tab_id, cx)),
                );
            }
        }

        entries
    }
}
