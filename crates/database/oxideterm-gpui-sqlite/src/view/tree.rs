// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{InnerTabKind, SqliteTabSession};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement,
    icons::LucideIcon,
    motion::{self, MotionDuration},
    surface,
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::SqliteObjectEntry;
use oxideterm_theme::ThemeTokens;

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
        let border = surface::control_border_color(tokens);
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
        let tables_open = session.expanded_groups[0] || !query.is_empty();
        list = list.child(self.render_tree_group_header(
            0,
            i18n.t("sqlite.tree.tables"),
            tables.len(),
            tables_open,
            tokens,
            mono_font,
            cx,
        ));
        if tables_open {
            for entry in tables {
                let is_active = active_table_name == Some(entry.name.as_str());
                let is_expanded = session.expanded_tables.contains(&entry.name);
                let name_open = entry.name.clone();
                let name_toggle = entry.name.clone();
                let open_entity = entity.clone();
                let toggle_entity = entity.clone();

                list = list.child(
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
                                    rgb(theme.bg_hover)
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .hover(|s| s.bg(rgb(theme.bg_hover)))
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
                                            cx.listener(move |_, _, _, cx| {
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
                                        .child(
                                            svg()
                                                .path(if is_expanded {
                                                    LucideIcon::ChevronDown.path()
                                                } else {
                                                    LucideIcon::ChevronRight.path()
                                                })
                                                .size(px(11.0))
                                                .text_color(rgb(theme.text_muted)),
                                        ),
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
                        .when(is_expanded, |container| {
                            let mut cols = div()
                                .ml(px(13.0))
                                .pl(px(10.0))
                                .py(px(2.0))
                                .border_l_1()
                                .border_color(border)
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
                            container.child(cols)
                        }),
                );
            }
        }

        // Views section
        let views_open = session.expanded_groups[1] || (!query.is_empty() && !views.is_empty());
        list = list.child(self.render_tree_group_header(
            1,
            i18n.t("sqlite.tree.views"),
            views.len(),
            views_open,
            tokens,
            mono_font,
            cx,
        ));
        if views_open {
            for entry in views {
                let is_active = active_table_name == Some(entry.name.as_str());
                let name_open = entry.name.clone();
                let open_entity = entity.clone();
                list = list.child(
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
                            rgb(theme.bg_hover)
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(|s| s.bg(rgb(theme.bg_hover)))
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
        }

        // Indexes section
        let idx_open = session.expanded_groups[2] || (!query.is_empty() && !indexes.is_empty());
        list = list.child(self.render_tree_group_header(
            2,
            i18n.t("sqlite.tree.indexes"),
            indexes.len(),
            idx_open,
            tokens,
            mono_font,
            cx,
        ));
        if idx_open {
            for entry in indexes {
                let ddl = entry.ddl.clone();
                let open_entity = entity.clone();
                list = list.child(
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
        }

        // Triggers section
        let trg_open = session.expanded_groups[3] || (!query.is_empty() && !triggers.is_empty());
        list = list.child(self.render_tree_group_header(
            3,
            i18n.t("sqlite.tree.triggers"),
            triggers.len(),
            trg_open,
            tokens,
            mono_font,
            cx,
        ));
        if trg_open {
            for entry in triggers {
                let ddl = entry.ddl.clone();
                let open_entity = entity.clone();
                list = list.child(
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
        }

        let pane = div()
            .w(px(232.0))
            .flex_none()
            .min_h_0()
            .border_r_1()
            .border_color(border)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .flex_col()
            .child(
                div()
                    .p(px(8.0))
                    .border_b_1()
                    .border_color(border)
                    .child(session.tree_filter_field.clone()),
            )
            .child(list);

        motion::slide_fade_in_x(
            tokens,
            ("sqlite-object-tree-pane", tab_id.0),
            pane,
            -14.0,
            MotionDuration::Control,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tree_group_header(
        &self,
        group_idx: usize,
        label: String,
        count: usize,
        expanded: bool,
        tokens: &ThemeTokens,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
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
                cx.listener(move |_, _, _, cx| {
                    entity.update(cx, |s, cx| s.toggle_group(tab_id, group_idx, cx));
                    cx.stop_propagation();
                }),
            )
            .child(
                svg()
                    .path(if expanded {
                        LucideIcon::ChevronDown.path()
                    } else {
                        LucideIcon::ChevronRight.path()
                    })
                    .size(px(12.0))
                    .text_color(rgb(theme.text_muted)),
            )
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
