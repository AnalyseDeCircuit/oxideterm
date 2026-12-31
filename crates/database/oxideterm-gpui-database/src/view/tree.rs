// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{InnerTabKind, SqliteContextMenuTarget, SqliteTabSession};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{ScrollableElement, icons::LucideIcon, motion};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::SqliteObjectEntry;
use oxideterm_theme::ThemeTokens;

fn tree_group_motion_key(tab_id: u64, group_idx: usize) -> String {
    format!("sqlite:{tab_id}:grp:{group_idx}")
}

fn table_columns_motion_key(tab_id: u64, table_name: &str) -> String {
    format!("sqlite:{tab_id}:tbl:{table_name}")
}

fn format_compact_count(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

use oxideterm_gpui_ui::virtual_list::{
    TauriVirtualListSpec, tauri_virtual_list, tauri_virtual_list_state,
};
use std::rc::Rc;

#[derive(Clone, Copy)]
enum TreeSlice {
    BackendObject(usize),
    Header(usize),
    Entries(usize, usize, usize),
}
#[derive(Default)]
struct TreeRows {
    visible: [Vec<usize>; 4],
    open: [bool; 4],
    forced: [bool; 4],
    slices: Vec<TreeSlice>,
}
#[derive(Default)]
pub(super) struct TreeCache {
    key: Option<(String, u64, [bool; 4], u64)>,
    rows: Rc<TreeRows>,
    state: Option<ListState>,
}
fn groups(session: &SqliteTabSession) -> [&[SqliteObjectEntry]; 4] {
    let schema = &session.schema;
    [
        &schema.tables,
        &schema.views,
        &schema.indexes,
        &schema.triggers,
    ]
}

impl SqliteWorkbenchView {
    pub(super) fn render_object_tree(
        &self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        has_background: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let tab_id = self.tab_id;
        let query = session
            .tree_filter_field
            .read(cx)
            .text()
            .trim()
            .to_ascii_lowercase();
        let spec = TauriVirtualListSpec::new(px(26.), 10);
        let mut cache = self.tree_cache.borrow_mut();
        let key = (
            query,
            session.schema_epoch,
            session.expanded_groups,
            self.disclosure_motions.signature("sqlite:"),
        );
        let large = groups(session).iter().map(|g| g.len()).sum::<usize>()
            + session.backend().map_or(0, |b| b.folders.len())
            > 96;
        if cache.key.as_ref() != Some(&key) {
            let mut rows = TreeRows::default();
            let query = &key.0;
            if let Some(b) = session.backend() {
                for (index, object) in b.folders.iter().enumerate() {
                    if query.is_empty()
                        || object.has_children
                        || oxideterm_sqlite::identifier_contains(&object.path.name, query)
                    {
                        rows.slices.push(TreeSlice::BackendObject(index));
                    }
                }
            }
            for (group, entries) in groups(session).into_iter().enumerate() {
                let indices = &mut rows.visible[group];
                indices.extend(entries.iter().enumerate().filter_map(|(i, entry)| {
                    (query.is_empty()
                        || oxideterm_sqlite::identifier_contains(&entry.name, query)
                        || entry
                            .columns
                            .iter()
                            .any(|c| oxideterm_sqlite::identifier_contains(&c.name, query)))
                    .then_some(i)
                }));
                rows.forced[group] = !query.is_empty() && (group == 0 || !indices.is_empty());
                rows.open[group] = session.expanded_groups[group] || rows.forced[group];
                rows.slices.push(TreeSlice::Header(group));
                if self
                    .disclosure_motions
                    .retained(&tree_group_motion_key(tab_id.0, group), rows.open[group])
                {
                    let chunk = if large { 8 } else { usize::MAX };
                    for start in (0..indices.len()).step_by(chunk) {
                        rows.slices.push(TreeSlice::Entries(
                            group,
                            start,
                            (start + chunk).min(indices.len()),
                        ));
                    }
                }
            }
            if large {
                let state = cache
                    .state
                    .get_or_insert_with(|| tauri_virtual_list_state(0, ListAlignment::Top, spec));
                let len = state.item_count();
                let count = rows.slices.len();
                if count > len {
                    state.splice(len..len, count - len);
                } else if count < len {
                    state.splice(count..len, 0);
                }
                state.remeasure_items(0..count);
            } else {
                cache.state = None;
            }
            cache.key = Some(key);
            cache.rows = Rc::new(rows);
        }
        let rows = cache.rows.clone();
        let state = cache.state.clone();
        drop(cache);
        let list = if let Some(state) = state {
            let owner = cx.entity();
            let scrollbar =
                oxideterm_gpui_ui::scroll::Scrollbar::for_list(&state).id("sqlite-tree-scrollbar");
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .px(px(6.))
                .py(px(6.))
                .child(tauri_virtual_list(state, spec, move |index, _, cx| {
                    owner.update(cx, |view, cx| {
                        let workbench = view.entity.read(cx);
                        let Some(session) = workbench.session(view.tab_id) else {
                            return div().into_any_element();
                        };
                        let env = &workbench.env;
                        let Some(slice) = rows.slices.get(index) else {
                            return div().into_any_element();
                        };
                        div()
                            .id(("sqlite-tree-part", index))
                            .pb(px(2.))
                            .child(view.render_tree_slice(
                                session,
                                &rows,
                                *slice,
                                &env.tokens,
                                &env.i18n,
                                &env.mono_font,
                                cx,
                            ))
                            .into_any_element()
                    })
                }))
                .child(scrollbar)
                .into_any_element()
        } else {
            div()
                .id(("sqlite-tree-scroll", tab_id.0))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .px(px(6.))
                .py(px(6.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(rows.slices.iter().map(|slice| {
                    self.render_tree_slice(session, &rows, *slice, tokens, i18n, mono_font, cx)
                }))
                .into_any_element()
        };
        let empty_ctx_entity = self.entity.clone();
        div()
            .w(px(self.tree_width))
            .h_full()
            .flex_none()
            .min_h_0()
            .border_r_1()
            .border_color(seam)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    empty_ctx_entity.update(cx, |s, cx| {
                        s.open_context_menu(
                            tab_id,
                            event.position,
                            SqliteContextMenuTarget::TreeEmpty,
                            cx,
                        );
                    });
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .h(px(34.0))
                    .flex_none()
                    .px(px(10.0))
                    .gap(px(6.0))
                    .border_b_1()
                    .border_color(seam)
                    .flex()
                    .items_center()
                    .child(
                        svg()
                            .path(LucideIcon::Search.path())
                            .size(px(13.0))
                            .flex_none()
                            .text_color(rgb(tokens.ui.text_muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(session.tree_filter_field.clone()),
                    ),
            )
            .child(list)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tree_slice(
        &self,
        session: &SqliteTabSession,
        rows: &TreeRows,
        slice: TreeSlice,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let active_row_bg = rgba((theme.accent << 8) | 0x1a);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let is_rw =
            session.is_sqlite() && session.mode() == oxideterm_sqlite::SqliteOpenMode::ReadWrite;
        let active_table_name = session.active_tab().and_then(|t| match &t.kind {
            InnerTabKind::Table(t) => Some(t.table_name.as_str()),
            _ => None,
        });
        let (group, start, end) = match slice {
            TreeSlice::BackendObject(index) => {
                let Some(b) = session.backend() else {
                    return div().into_any_element();
                };
                let Some(entry) = b.folders.get(index) else {
                    return div().into_any_element();
                };
                let path = entry.path.clone();
                let label = crate::backend::qualified(&path);
                let expand = entry.has_children && !b.expanded.contains(&path);
                let icon = if expand {
                    LucideIcon::ChevronRight
                } else {
                    LucideIcon::Database
                };
                return div()
                    .id(("db-object", index))
                    .h(px(26.))
                    .px(px(6.))
                    .rounded(px(tokens.radii.sm))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text))
                    .when(expand, |row| {
                        row.cursor_pointer()
                            .hover(move |s| s.bg(rgb(theme.bg_hover)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    entity.update(cx, |s, cx| {
                                        s.expand_backend_folder(tab_id, path.clone(), cx)
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                    })
                    .child(
                        svg()
                            .path(icon.path())
                            .size(px(13.))
                            .flex_none()
                            .text_color(rgb(theme.text_muted)),
                    )
                    .child(div().min_w_0().truncate().child(label))
                    .into_any_element();
            }
            TreeSlice::Header(i) => {
                let label = [
                    "sqlite.tree.tables",
                    "sqlite.tree.views",
                    "sqlite.tree.indexes",
                    "sqlite.tree.triggers",
                ][i];
                return self.render_tree_group_header(
                    i,
                    i18n.t(label),
                    rows.visible[i].len(),
                    rows.open[i],
                    rows.forced[i],
                    is_rw,
                    tokens,
                    mono_font,
                    cx,
                );
            }
            TreeSlice::Entries(g, s, e) => (g, s, e),
        };
        let entries = groups(session)[group];
        let mut group_items = div().w_full().flex().flex_col().gap(px(2.));
        for &idx in &rows.visible[group][start..end] {
            let Some(entry) = entries.get(idx) else {
                continue;
            };
            match group {
                0 => {
                    let is_active = active_table_name == Some(entry.name.as_str());
                    let is_expanded = session.expanded_tables.contains(&entry.name);
                    let cols_key = table_columns_motion_key(tab_id.0, &entry.name);
                    let name_open = entry.name.clone();
                    let name_toggle = entry.name.clone();
                    let name_ctx = entry.name.clone();
                    let open_entity = entity.clone();
                    let toggle_entity = entity.clone();
                    let tbl_ctx_entity = entity.clone();
                    let tokens_copy = *tokens;

                    group_items = group_items.child(
                        div()
                            .pl(px(6.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "sqlite-tree-tbl-{}-{}",
                                        tab_id.0, entry.name
                                    )))
                                    .h(px(26.0))
                                    .px(px(6.0))
                                    .rounded(px(tokens.radii.sm))
                                    .bg(if is_active {
                                        active_row_bg
                                    } else {
                                        rgba(0x00000000).into()
                                    })
                                    .hover(move |s| {
                                        if is_active {
                                            s
                                        } else {
                                            s.bg(rgb(theme.bg_hover))
                                        }
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            open_entity.update(cx, |s, cx| {
                                                s.open_table_tab(
                                                    tab_id,
                                                    name_open.clone(),
                                                    false,
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                            tbl_ctx_entity.update(cx, |s, cx| {
                                                s.open_context_menu(
                                                    tab_id,
                                                    event.position,
                                                    SqliteContextMenuTarget::TreeTable {
                                                        name: name_ctx.clone(),
                                                    },
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "sqlite-tree-tbl-exp-{}-{}",
                                                tab_id.0, entry.name
                                            )))
                                            .size(px(16.0))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.begin_disclosure_motion(
                                                        table_columns_motion_key(
                                                            tab_id.0,
                                                            &name_toggle,
                                                        ),
                                                        !is_expanded,
                                                        &tokens_copy,
                                                        cx,
                                                    );
                                                    toggle_entity.update(cx, |s, cx| {
                                                        s.toggle_table_columns(
                                                            tab_id,
                                                            &name_toggle,
                                                            cx,
                                                        );
                                                    });
                                                    cx.stop_propagation();
                                                }),
                                            )
                                            .child(motion::animated_chevron(
                                                tokens,
                                                SharedString::from(format!(
                                                    "sqlite-tree-tbl-chevron-{}-{}",
                                                    tab_id.0, entry.name
                                                )),
                                                svg()
                                                    .path(LucideIcon::ChevronRight.path())
                                                    .size(px(11.0))
                                                    .text_color(rgb(theme.text_muted)),
                                                is_expanded,
                                            )),
                                    )
                                    .child(
                                        svg()
                                            .path(LucideIcon::Table.path())
                                            .size(px(12.0))
                                            .flex_none()
                                            .text_color(if is_active {
                                                rgb(theme.accent)
                                            } else {
                                                rgb(theme.text_muted)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .font_family(mono_font.clone())
                                            .text_size(px(tokens.metrics.ui_text_xs))
                                            .font_weight(if is_active {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if is_active {
                                                rgb(theme.text_heading)
                                            } else {
                                                rgb(theme.text)
                                            })
                                            .child(entry.name.clone()),
                                    )
                                    .when_some(entry.row_count, |row, count| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .font_family(mono_font.clone())
                                                .text_size(px(tokens.metrics.ui_text_2xs))
                                                .text_color(rgb(theme.text_muted))
                                                .child(format_compact_count(count)),
                                        )
                                    }),
                            )
                            .when(
                                self.disclosure_motions.retained(&cols_key, is_expanded),
                                |container| {
                                    let mut cols = div()
                                        .ml(px(13.0))
                                        .pl(px(10.0))
                                        .py(px(2.0))
                                        .border_l_1()
                                        .border_color(seam)
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.0));
                                    for col in &entry.columns {
                                        let is_pk = col.primary_key > 0;
                                        let fk_target = col
                                            .foreign_key
                                            .as_deref()
                                            .map(|s| s.trim_end_matches('.'));
                                        let col_tooltip = {
                                            let mut parts = Vec::new();
                                            if !col.data_type.is_empty() {
                                                parts.push(col.data_type.clone());
                                            }
                                            if is_pk {
                                                parts.push("PK".to_string());
                                            }
                                            if let Some(fk) = fk_target {
                                                parts.push(format!("FK → {fk}"));
                                            }
                                            if col.not_null {
                                                parts.push("NOT NULL".to_string());
                                            }
                                            (!parts.is_empty()).then(|| {
                                                format!("{} · {}", col.name, parts.join(" · "))
                                            })
                                        };
                                        let ren_e = entity.clone();
                                        let drop_e = entity.clone();
                                        let col_ctx_e = entity.clone();
                                        let tbl_for_ren = entry.name.clone();
                                        let col_for_ren = col.name.clone();
                                        let tbl_for_drop = entry.name.clone();
                                        let col_for_drop = col.name.clone();
                                        let tbl_for_ctx = entry.name.clone();
                                        let col_for_ctx = col.name.clone();
                                        let col_group: SharedString = format!(
                                            "sqlite-tree-col-{}-{}-{}",
                                            tab_id.0, entry.name, col.name
                                        )
                                        .into();
                                        cols = cols.child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "sqlite-tree-col-row-{}-{}-{}",
                                                    tab_id.0, entry.name, col.name
                                                )))
                                                .group(col_group.clone())
                                                .h(px(22.0))
                                                .px(px(4.0))
                                                .rounded(px(tokens.radii.xs))
                                                .hover(|s| s.bg(rgb(theme.bg_hover)))
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .font_family(mono_font.clone())
                                                .text_size(px(tokens.metrics.ui_text_2xs))
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    cx.listener(
                                                        move |_, event: &MouseDownEvent, _, cx| {
                                                            col_ctx_e.update(cx, |s, cx| {
                                                                s.open_context_menu(
                                                                    tab_id,
                                                                    event.position,
                                                                    SqliteContextMenuTarget::TreeColumn {
                                                                        table: tbl_for_ctx.clone(),
                                                                        column: col_for_ctx.clone(),
                                                                    },
                                                                    cx,
                                                                );
                                                            });
                                                            cx.stop_propagation();
                                                        },
                                                    ),
                                                )
                                                .when_some(col_tooltip, |row, tip| {
                                                    row.tooltip(move |_, cx| {
                                                        oxideterm_gpui_ui::tooltip::tooltip_view(
                                                            tokens_copy,
                                                            tip.clone(),
                                                            None,
                                                            cx,
                                                        )
                                                    })
                                                })
                                                .child(
                                                    div()
                                                        .min_w(px(14.0))
                                                        .flex_none()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(2.0))
                                                        .when(is_pk, |icons| {
                                                            icons.child(
                                                                svg()
                                                                    .path(
                                                                        LucideIcon::KeyRound.path(),
                                                                    )
                                                                    .size(px(10.5))
                                                                    .text_color(rgb(theme.warning)),
                                                            )
                                                        })
                                                        .when(fk_target.is_some(), |icons| {
                                                            icons.child(
                                                                svg()
                                                                    .path(LucideIcon::Link2.path())
                                                                    .size(px(10.5))
                                                                    .text_color(rgb(theme.accent)),
                                                            )
                                                        })
                                                        .when(
                                                            !is_pk && fk_target.is_none(),
                                                            |icons| {
                                                                icons.child(
                                                                    div()
                                                                        .w(px(14.0))
                                                                        .flex()
                                                                        .justify_center()
                                                                        .text_color(rgb(
                                                                            theme.text_muted
                                                                        ))
                                                                        .child("·"),
                                                                )
                                                            },
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .truncate()
                                                        .text_color(rgb(theme.text))
                                                        .child(col.name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .text_color(rgb(theme.text_muted))
                                                        .child(col.data_type.clone()),
                                                )
                                                .when(is_rw, |row| {
                                                    row.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "sqlite-col-ren-{}-{}-{}",
                                                                tab_id.0, entry.name, col.name
                                                            )))
                                                            .size(px(16.0))
                                                            .flex_none()
                                                            .rounded(px(tokens.radii.xs))
                                                            .cursor_pointer()
                                                            .opacity(0.0)
                                                            .group_hover(col_group.clone(), |s| {
                                                                s.opacity(1.0)
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |_, _, _, cx| {
                                                                    ren_e.update(cx, |s, cx| {
                                                                        s.open_rename_column_dialog(
                                                                            tab_id,
                                                                            tbl_for_ren.clone(),
                                                                            col_for_ren.clone(),
                                                                            cx,
                                                                        );
                                                                    });
                                                                    cx.stop_propagation();
                                                                }),
                                                            )
                                                            .child(
                                                                svg()
                                                                    .path(LucideIcon::Pencil.path())
                                                                    .size(px(10.0))
                                                                    .text_color(rgb(
                                                                        theme.text_muted
                                                                    )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "sqlite-col-drop-{}-{}-{}",
                                                                tab_id.0, entry.name, col.name
                                                            )))
                                                            .size(px(16.0))
                                                            .flex_none()
                                                            .rounded(px(tokens.radii.xs))
                                                            .cursor_pointer()
                                                            .opacity(0.0)
                                                            .group_hover(col_group, |s| {
                                                                s.opacity(1.0)
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |_, _, _, cx| {
                                                                    drop_e.update(cx, |s, cx| {
                                                                        s.open_drop_column_dialog(
                                                                            tab_id,
                                                                            tbl_for_drop.clone(),
                                                                            col_for_drop.clone(),
                                                                            cx,
                                                                        );
                                                                    });
                                                                    cx.stop_propagation();
                                                                }),
                                                            )
                                                            .child(
                                                                svg()
                                                                    .path(LucideIcon::Trash2.path())
                                                                    .size(px(10.0))
                                                                    .text_color(rgb(
                                                                        theme.text_muted
                                                                    )),
                                                            ),
                                                    )
                                                }),
                                        );
                                    }
                                    container.child(
                                        self.disclosure_motions
                                            .render(&cols_key, tokens, cols, None),
                                    )
                                },
                            ),
                    );
                }
                1 => {
                    let is_active = active_table_name == Some(entry.name.as_str());
                    let name_open = entry.name.clone();
                    let name_drop = entry.name.clone();
                    let name_ctx = entry.name.clone();
                    let open_entity = entity.clone();
                    let drop_entity = entity.clone();
                    let view_ctx_entity = entity.clone();
                    let view_group: SharedString =
                        format!("sqlite-tree-view-grp-{}-{}", tab_id.0, entry.name).into();
                    group_items = group_items.child(
                        div()
                            .id(SharedString::from(format!(
                                "sqlite-tree-view-{}-{}",
                                tab_id.0, entry.name
                            )))
                            .group(view_group.clone())
                            .ml(px(14.0))
                            .h(px(24.0))
                            .px(px(6.0))
                            .rounded(px(tokens.radii.sm))
                            .bg(if is_active {
                                active_row_bg
                            } else {
                                rgba(0x00000000).into()
                            })
                            .hover(move |s| {
                                if is_active {
                                    s
                                } else {
                                    s.bg(rgb(theme.bg_hover))
                                }
                            })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    open_entity.update(cx, |s, cx| {
                                        s.open_table_tab(tab_id, name_open.clone(), true, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                    view_ctx_entity.update(cx, |s, cx| {
                                        s.open_context_menu(
                                            tab_id,
                                            event.position,
                                            SqliteContextMenuTarget::TreeView {
                                                name: name_ctx.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::Eye.path())
                                    .size(px(12.0))
                                    .text_color(if is_active {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.text_muted)
                                    }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text))
                                    .child(entry.name.clone()),
                            )
                            .when(is_rw, |row| {
                                row.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "sqlite-tree-view-drop-{}-{}",
                                            tab_id.0, entry.name
                                        )))
                                        .size(px(16.0))
                                        .flex_none()
                                        .rounded(px(tokens.radii.xs))
                                        .opacity(0.0)
                                        .group_hover(view_group, |s| s.opacity(1.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                drop_entity.update(cx, |s, cx| {
                                                    s.open_drop_view_dialog(
                                                        tab_id,
                                                        name_drop.clone(),
                                                        cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .path(LucideIcon::Trash2.path())
                                                .size(px(10.5))
                                                .text_color(rgb(theme.text_muted)),
                                        ),
                                )
                            }),
                    );
                }
                2 => {
                    let ddl = entry.ddl.clone();
                    let ddl_ctx = entry.ddl.clone();
                    let name_drop = entry.name.clone();
                    let name_ctx = entry.name.clone();
                    let tbl_ctx = entry.table_name.clone();
                    let open_entity = entity.clone();
                    let drop_entity = entity.clone();
                    let idx_ctx_entity = entity.clone();
                    let idx_group: SharedString =
                        format!("sqlite-tree-idx-grp-{}-{}", tab_id.0, entry.name).into();
                    let can_drop = is_rw && !entry.name.starts_with("sqlite_autoindex_");
                    group_items = group_items.child(
                        div()
                            .id(SharedString::from(format!(
                                "sqlite-tree-idx-{}-{}",
                                tab_id.0, entry.name
                            )))
                            .group(idx_group.clone())
                            .ml(px(14.0))
                            .h(px(23.0))
                            .px(px(6.0))
                            .rounded(px(tokens.radii.sm))
                            .hover(|s| s.bg(rgb(theme.bg_hover)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    if let Some(sql) = ddl.clone() {
                                        open_entity.update(cx, |s, cx| {
                                            s.open_query_tab(tab_id, Some(sql), cx);
                                        });
                                    }
                                    cx.stop_propagation();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                    idx_ctx_entity.update(cx, |s, cx| {
                                        s.open_context_menu(
                                            tab_id,
                                            event.position,
                                            SqliteContextMenuTarget::TreeIndex {
                                                name: name_ctx.clone(),
                                                table: tbl_ctx.clone(),
                                                ddl: ddl_ctx.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::KeyRound.path())
                                    .size(px(11.0))
                                    .text_color(rgb(theme.text_muted)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(entry.name.clone()),
                            )
                            .when(can_drop, |row| {
                                row.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "sqlite-tree-idx-drop-{}-{}",
                                            tab_id.0, entry.name
                                        )))
                                        .size(px(16.0))
                                        .flex_none()
                                        .rounded(px(tokens.radii.xs))
                                        .opacity(0.0)
                                        .group_hover(idx_group, |s| s.opacity(1.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                drop_entity.update(cx, |s, cx| {
                                                    s.open_drop_index_dialog(
                                                        tab_id,
                                                        name_drop.clone(),
                                                        cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .path(LucideIcon::Trash2.path())
                                                .size(px(10.5))
                                                .text_color(rgb(theme.text_muted)),
                                        ),
                                )
                            }),
                    );
                }
                3 => {
                    let ddl = entry.ddl.clone();
                    let ddl_ctx = entry.ddl.clone();
                    let open_entity = entity.clone();
                    let drop_entity = entity.clone();
                    let trg_ctx_entity = entity.clone();
                    let name_drop = entry.name.clone();
                    let name_ctx = entry.name.clone();
                    let trg_group = SharedString::from(format!(
                        "sqlite-tree-trg-grp-{}-{}",
                        tab_id.0, entry.name
                    ));
                    group_items = group_items.child(
                        div()
                            .id(SharedString::from(format!(
                                "sqlite-tree-trg-{}-{}",
                                tab_id.0, entry.name
                            )))
                            .group(trg_group.clone())
                            .ml(px(14.0))
                            .h(px(23.0))
                            .px(px(6.0))
                            .rounded(px(tokens.radii.sm))
                            .hover(|s| s.bg(rgb(theme.bg_hover)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    if let Some(sql) = ddl.clone() {
                                        open_entity.update(cx, |s, cx| {
                                            s.open_query_tab(tab_id, Some(sql), cx);
                                        });
                                    }
                                    cx.stop_propagation();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                    trg_ctx_entity.update(cx, |s, cx| {
                                        s.open_context_menu(
                                            tab_id,
                                            event.position,
                                            SqliteContextMenuTarget::TreeTrigger {
                                                name: name_ctx.clone(),
                                                ddl: ddl_ctx.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::Zap.path())
                                    .size(px(11.0))
                                    .text_color(rgb(theme.text_muted)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(entry.name.clone()),
                            )
                            .when(is_rw, |row| {
                                row.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "sqlite-tree-trg-drop-{}-{}",
                                            tab_id.0, entry.name
                                        )))
                                        .size(px(16.0))
                                        .flex_none()
                                        .rounded(px(tokens.radii.xs))
                                        .opacity(0.0)
                                        .group_hover(trg_group, |s| s.opacity(1.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                drop_entity.update(cx, |s, cx| {
                                                    s.open_drop_trigger_dialog(
                                                        tab_id,
                                                        name_drop.clone(),
                                                        cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .path(LucideIcon::Trash2.path())
                                                .size(px(10.5))
                                                .text_color(rgb(theme.text_muted)),
                                        ),
                                )
                            }),
                    );
                }
                _ => unreachable!(),
            }
        }
        self.disclosure_motions.render(
            &tree_group_motion_key(tab_id.0, group),
            tokens,
            group_items,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tree_group_header(
        &self,
        group_idx: usize,
        label: String,
        count: usize,
        expanded: bool,
        forced_open: bool,
        is_rw: bool,
        tokens: &ThemeTokens,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let add_entity = self.entity.clone();
        let tokens_copy = *tokens;
        let can_add = is_rw && matches!(group_idx, 0 | 1 | 3);
        div()
            .id(("sqlite-tree-grp", (tab_id.0 << 3) | group_idx as u64))
            .h(px(26.0))
            .px(px(6.0))
            .rounded(px(tokens.radii.sm))
            .hover(|s| s.bg(rgb(theme.bg_hover)))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(5.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if !forced_open {
                        this.begin_disclosure_motion(
                            tree_group_motion_key(tab_id.0, group_idx),
                            !expanded,
                            &tokens_copy,
                            cx,
                        );
                    }
                    entity.update(cx, |s, cx| s.toggle_group(tab_id, group_idx, cx));
                    cx.stop_propagation();
                }),
            )
            .child(motion::animated_chevron(
                tokens,
                (
                    "sqlite-tree-grp-chevron",
                    (tab_id.0 << 3) | group_idx as u64,
                ),
                svg()
                    .path(LucideIcon::ChevronRight.path())
                    .size(px(12.0))
                    .text_color(rgb(theme.text_muted)),
                expanded,
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_muted))
                    .child(label),
            )
            .when(can_add, |row| {
                row.child(
                    div()
                        .id(("sqlite-tree-grp-add", (tab_id.0 << 3) | group_idx as u64))
                        .size(px(18.0))
                        .flex_none()
                        .rounded(px(tokens.radii.xs))
                        .hover(|s| s.bg(rgb(theme.bg_active)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                add_entity.update(cx, |s, cx| {
                                    if group_idx == 0 {
                                        s.open_create_table_dialog(tab_id, cx);
                                    } else if group_idx == 1 {
                                        s.open_create_view_dialog(tab_id, cx);
                                    } else {
                                        s.open_create_trigger_dialog(tab_id, None, cx);
                                    }
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            svg()
                                .path(LucideIcon::Plus.path())
                                .size(px(11.5))
                                .text_color(rgb(theme.text_muted)),
                        ),
                )
            })
            .child(
                div()
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .child(count.to_string()),
            )
            .into_any_element()
    }
}
