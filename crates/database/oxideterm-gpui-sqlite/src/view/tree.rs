// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{InnerTabKind, SqliteTabSession};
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
        let theme = tokens.ui;
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let active_row_bg = rgba((theme.accent << 8) | 0x1a);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let query = session
            .tree_filter_field
            .read(cx)
            .text()
            .trim()
            .to_ascii_lowercase();
        let active_table_name = session.active_tab().and_then(|t| match &t.kind {
            InnerTabKind::Table(table) => Some(table.table_name.as_str()),
            _ => None,
        });

        fn filter_entries<'a>(
            entries: &'a [SqliteObjectEntry],
            query: &str,
        ) -> Vec<&'a SqliteObjectEntry> {
            entries
                .iter()
                .filter(|entry| {
                    query.is_empty()
                        || entry.name.to_ascii_lowercase().contains(query)
                        || entry
                            .columns
                            .iter()
                            .any(|c| c.name.to_ascii_lowercase().contains(query))
                })
                .collect()
        }

        let tables = filter_entries(&session.schema.tables, &query);
        let views = filter_entries(&session.schema.views, &query);
        let indexes = filter_entries(&session.schema.indexes, &query);
        let triggers = filter_entries(&session.schema.triggers, &query);

        let mut list = div()
            .id(("sqlite-tree-scroll", tab_id.0))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .px(px(6.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0));

        // Tables section
        let filter_active = !query.is_empty();
        let tables_open = session.expanded_groups[0] || filter_active;
        let tables_key = tree_group_motion_key(tab_id.0, 0);
        list = list.child(self.render_tree_group_header(
            0,
            i18n.t("sqlite.tree.tables"),
            tables.len(),
            tables_open,
            filter_active,
            tokens,
            mono_font,
            cx,
        ));
        if self.disclosure_motions.retained(&tables_key, tables_open) && !tables.is_empty() {
            let mut group_items = div().w_full().flex().flex_col().gap(px(2.0));
            for entry in tables {
                let is_active = active_table_name == Some(entry.name.as_str());
                let is_expanded = session.expanded_tables.contains(&entry.name);
                let cols_key = table_columns_motion_key(tab_id.0, &entry.name);
                let name_open = entry.name.clone();
                let name_toggle = entry.name.clone();
                let open_entity = entity.clone();
                let toggle_entity = entity.clone();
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
                                            s.open_table_tab(tab_id, name_open.clone(), false, cx);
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
                                    let badge = if col.primary_key > 0 {
                                        ("PK", rgb(theme.warning))
                                    } else if col.foreign_key.is_some() {
                                        ("FK", rgb(theme.accent))
                                    } else {
                                        ("·", rgb(theme.text_muted))
                                    };
                                    cols = cols.child(
                                        div()
                                            .h(px(22.0))
                                            .px(px(4.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .font_family(mono_font.clone())
                                            .text_size(px(tokens.metrics.ui_text_2xs))
                                            .child(
                                                div()
                                                    .w(px(18.0))
                                                    .flex_none()
                                                    .text_color(badge.1)
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(badge.0),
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
                                            ),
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
            list =
                list.child(
                    self.disclosure_motions
                        .render(&tables_key, tokens, group_items, None),
                );
        }

        // Views section
        let views_forced_open = filter_active && !views.is_empty();
        let views_open = session.expanded_groups[1] || views_forced_open;
        let views_key = tree_group_motion_key(tab_id.0, 1);
        list = list.child(self.render_tree_group_header(
            1,
            i18n.t("sqlite.tree.views"),
            views.len(),
            views_open,
            views_forced_open,
            tokens,
            mono_font,
            cx,
        ));
        if self.disclosure_motions.retained(&views_key, views_open) && !views.is_empty() {
            let mut group_items = div().w_full().flex().flex_col().gap(px(2.0));
            for entry in views {
                let is_active = active_table_name == Some(entry.name.as_str());
                let name_open = entry.name.clone();
                let open_entity = entity.clone();
                group_items = group_items.child(
                    div()
                        .id(SharedString::from(format!(
                            "sqlite-tree-view-{}-{}",
                            tab_id.0, entry.name
                        )))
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
                        ),
                );
            }
            list =
                list.child(
                    self.disclosure_motions
                        .render(&views_key, tokens, group_items, None),
                );
        }

        // Indexes section
        let idx_forced_open = filter_active && !indexes.is_empty();
        let idx_open = session.expanded_groups[2] || idx_forced_open;
        let idx_key = tree_group_motion_key(tab_id.0, 2);
        list = list.child(self.render_tree_group_header(
            2,
            i18n.t("sqlite.tree.indexes"),
            indexes.len(),
            idx_open,
            idx_forced_open,
            tokens,
            mono_font,
            cx,
        ));
        if self.disclosure_motions.retained(&idx_key, idx_open) && !indexes.is_empty() {
            let mut group_items = div().w_full().flex().flex_col().gap(px(2.0));
            for entry in indexes {
                let ddl = entry.ddl.clone();
                let open_entity = entity.clone();
                group_items = group_items.child(
                    div()
                        .id(SharedString::from(format!(
                            "sqlite-tree-idx-{}-{}",
                            tab_id.0, entry.name
                        )))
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
                        ),
                );
            }
            list = list.child(
                self.disclosure_motions
                    .render(&idx_key, tokens, group_items, None),
            );
        }

        // Triggers section
        let trg_forced_open = filter_active && !triggers.is_empty();
        let trg_open = session.expanded_groups[3] || trg_forced_open;
        let trg_key = tree_group_motion_key(tab_id.0, 3);
        list = list.child(self.render_tree_group_header(
            3,
            i18n.t("sqlite.tree.triggers"),
            triggers.len(),
            trg_open,
            trg_forced_open,
            tokens,
            mono_font,
            cx,
        ));
        if self.disclosure_motions.retained(&trg_key, trg_open) && !triggers.is_empty() {
            let mut group_items = div().w_full().flex().flex_col().gap(px(2.0));
            for entry in triggers {
                let ddl = entry.ddl.clone();
                let open_entity = entity.clone();
                group_items = group_items.child(
                    div()
                        .id(SharedString::from(format!(
                            "sqlite-tree-trg-{}-{}",
                            tab_id.0, entry.name
                        )))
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
                        ),
                );
            }
            list = list.child(
                self.disclosure_motions
                    .render(&trg_key, tokens, group_items, None),
            );
        }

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
            .child(
                div()
                    .h(px(34.0))
                    .flex_none()
                    .px(px(6.0))
                    .border_b_1()
                    .border_color(seam)
                    .flex()
                    .items_center()
                    .child(div().w_full().child(session.tree_filter_field.clone())),
            )
            .child(list)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tree_group_header(
        &self,
        group_idx: usize,
        label: String,
        count: usize,
        expanded: bool,
        forced_open: bool,
        tokens: &ThemeTokens,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let tokens_copy = *tokens;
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
