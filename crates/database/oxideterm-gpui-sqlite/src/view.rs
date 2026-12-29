// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod inspector;
mod query;
mod table;
mod toolbar;
mod tree;

use crate::session::{InnerTabKind, SqliteTabSession};
use crate::state::SqliteWorkbenchEntity;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    motion::{self, MotionDuration, UserSegmentedControlMotionState},
    surface,
};
use oxideterm_sqlite::{ExportFormat, SqliteOpenMode};
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::TabId;

pub struct SqliteWorkbenchView {
    pub(crate) tab_id: TabId,
    pub(crate) entity: Entity<SqliteWorkbenchEntity>,
    pub(crate) user_motion: UserSegmentedControlMotionState,
    _observer: Subscription,
}

impl SqliteWorkbenchView {
    pub fn new(
        tab_id: TabId,
        entity: Entity<SqliteWorkbenchEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observer = cx.observe(&entity, |_, _, cx| cx.notify());
        Self {
            tab_id,
            entity,
            user_motion: UserSegmentedControlMotionState::default(),
            _observer: observer,
        }
    }

    pub(crate) fn begin_segmented_transition(
        &mut self,
        control_id: &'static str,
        previous_index: usize,
        target_index: usize,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) {
        if previous_index == target_index {
            return;
        }
        let Some(motion) = oxideterm_gpui_ui::segmented_control_motion(tokens) else {
            self.user_motion.clear(control_id);
            return;
        };
        let generation = self.user_motion.begin_with_previous_index(
            control_id,
            Some(previous_index),
            target_index,
            None,
        );
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(motion.duration).await;
            let _ = weak.update(cx, |this, cx| {
                if this.user_motion.finish(control_id, generation) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn chrome_bg(&self, tokens: &ThemeTokens, has_background: bool) -> Hsla {
        if has_background {
            rgba(0x00000000).into()
        } else if tokens.is_modern_shell() {
            rgb(tokens.ui.shell_bg()).into()
        } else {
            rgb(tokens.ui.bg_panel).into()
        }
    }

    pub(crate) fn canvas_bg(&self, tokens: &ThemeTokens, has_background: bool) -> Hsla {
        if has_background {
            rgba(0x00000000).into()
        } else {
            rgb(tokens.ui.bg).into()
        }
    }

    fn render_inner_tab_strip(
        &self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        has_background: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let active_id = session.active_inner_tab;
        let tab_count = session.tabs.len();
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let mut strip = div()
            .id(("sqlite-inner-tabs", tab_id.0))
            .h(px(34.0))
            .w_full()
            .flex_none()
            .px(px(6.0))
            .border_b_1()
            .border_color(border)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .items_center()
            .gap(px(2.0))
            .overflow_x_scroll();

        for inner in &session.tabs {
            let inner_id = inner.id;
            let active = active_id == Some(inner_id);
            let is_table = matches!(inner.kind, InnerTabKind::Table(_));
            let dirty = match &inner.kind {
                InnerTabKind::Table(t) => !t.pending_edits.is_empty(),
                InnerTabKind::Query(_) => false,
            };
            let icon = if is_table {
                LucideIcon::Table
            } else {
                LucideIcon::Terminal
            };
            let select_entity = entity.clone();
            let close_entity = entity.clone();

            strip = strip.child(
                div()
                    .id(("sqlite-inner-tab", inner_id))
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded_t(px(tokens.radii.sm))
                    .border_b_2()
                    .border_color(if active {
                        rgb(theme.accent)
                    } else {
                        rgba(0x00000000).into()
                    })
                    .bg(if active {
                        self.canvas_bg(tokens, has_background)
                    } else {
                        rgba(0x00000000).into()
                    })
                    .hover(|s| if active { s } else { s.bg(rgb(theme.bg_hover)) })
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            select_entity.update(cx, |state, cx| {
                                state.select_inner_tab(tab_id, inner_id, cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        svg()
                            .path(icon.path())
                            .size(px(12.0))
                            .flex_none()
                            .text_color(if active {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text_muted)
                            }),
                    )
                    .child(
                        div()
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
                            .whitespace_nowrap()
                            .child(inner.title.clone()),
                    )
                    .when(dirty, |row| {
                        row.child(
                            div()
                                .size(px(5.0))
                                .rounded_full()
                                .flex_none()
                                .bg(rgb(theme.warning)),
                        )
                    })
                    .when(tab_count > 1, |row| {
                        row.child(
                            div()
                                .id(("sqlite-inner-tab-close", inner_id))
                                .size(px(16.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(theme.text_muted))
                                .hover(|s| s.bg(rgb(theme.bg_hover)).text_color(rgb(theme.text)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        close_entity.update(cx, |state, cx| {
                                            state.close_inner_tab(tab_id, inner_id, cx);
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
                        )
                    }),
            );
        }

        let add_entity = entity.clone();
        strip = strip.child(
            div()
                .id(("sqlite-inner-tab-add", tab_id.0))
                .ml(px(2.0))
                .size(px(24.0))
                .rounded(px(tokens.radii.sm))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme.bg_hover)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        add_entity.update(cx, |state, cx| {
                            state.open_query_tab(tab_id, None, cx);
                        });
                        cx.stop_propagation();
                    }),
                )
                .child(
                    svg()
                        .path(LucideIcon::Plus.path())
                        .size(px(13.0))
                        .text_color(rgb(theme.text_muted)),
                ),
        );

        strip.into_any_element()
    }

    fn render_status_bar(
        &self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &oxideterm_i18n::I18n,
        mono_font: &SharedString,
        has_background: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let left_summary = if let Some((notice, is_error)) = &session.status_notice {
            (notice.clone(), *is_error)
        } else if let Some(active) = session.active_tab() {
            match &active.kind {
                InnerTabKind::Table(table) => {
                    if let Some(ref res) = table.result {
                        let total = res.total_rows.unwrap_or(res.rows.len() as u64);
                        (
                            format!(
                                "{} · {} / {} · {:.1} ms",
                                table.table_name,
                                res.rows.len(),
                                total,
                                res.duration_ms
                            ),
                            false,
                        )
                    } else {
                        (table.table_name.clone(), false)
                    }
                }
                InnerTabKind::Query(query) => {
                    if let Some(ref err) = query.last_error {
                        (err.clone(), true)
                    } else if let Some(ref msg) = query.message {
                        (msg.clone(), false)
                    } else {
                        (active.title.clone(), false)
                    }
                }
            }
        } else {
            (session.display_name.clone(), false)
        };

        let cell_coord = session.selected_cell.as_ref().map(|c| {
            format!(
                "R{} · {} ({})",
                c.row_index + 1,
                c.column_name,
                c.value.type_name()
            )
        });
        let can_export = session.active_tab().is_some_and(|tab| match &tab.kind {
            InnerTabKind::Table(t) => t.result.is_some(),
            InnerTabKind::Query(q) => q.result.is_some(),
        });
        let mode_label = match session.mode() {
            SqliteOpenMode::ReadOnly => i18n.t("sqlite.mode.readonly"),
            SqliteOpenMode::ReadWrite => i18n.t("sqlite.mode.readwrite"),
        };

        let mut bar = div()
            .h(px(28.0))
            .w_full()
            .flex_none()
            .px(px(12.0))
            .border_t_1()
            .border_color(border)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .text_size(px(tokens.metrics.ui_text_2xs))
            .font_family(mono_font.clone());

        bar = bar.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(if left_summary.1 {
                    rgb(theme.error)
                } else {
                    rgb(theme.text_muted)
                })
                .child(left_summary.0),
        );

        let mut right = div().flex_none().flex().items_center().gap(px(10.0));
        if let Some(coord) = cell_coord {
            right = right.child(div().text_color(rgb(theme.text_muted)).child(coord));
        }
        right = right.child(
            div()
                .text_color(if session.mode() == SqliteOpenMode::ReadOnly {
                    rgb(theme.warning)
                } else {
                    rgb(theme.success)
                })
                .child(mode_label),
        );
        if can_export {
            for (label, fmt) in [
                ("CSV", ExportFormat::Csv),
                ("JSON", ExportFormat::Json),
                ("SQL", ExportFormat::SqlInsert),
            ] {
                let export_entity = entity.clone();
                right = right.child(
                    div()
                        .id(("sqlite-export", (tab_id.0 << 4) | fmt as u64))
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(tokens.radii.xs))
                        .cursor_pointer()
                        .text_color(rgb(theme.text))
                        .hover(|s| s.bg(rgb(theme.bg_hover)).text_color(rgb(theme.accent)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                export_entity.update(cx, |state, cx| {
                                    state.export_active_result(tab_id, fmt, cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(label),
                );
            }
        }

        bar.child(right).into_any_element()
    }
}

impl Render for SqliteWorkbenchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.entity.read(cx);
        let tokens = state.env.tokens;
        let i18n = state.env.i18n.clone();
        let mono_font = state.env.mono_font.clone();
        let has_background = state.env.has_background;
        let Some(session) = state.session(self.tab_id) else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(self.canvas_bg(&tokens, has_background))
                .text_color(rgb(tokens.ui.text_muted))
                .child(i18n.t("sqlite.empty_session"))
                .into_any_element();
        };

        let top_bar = self.render_toolbar(session, &tokens, &i18n, &mono_font, has_background, cx);
        let pragma_popover = session
            .pragma_popover_open
            .then(|| self.render_pragma_popover(session, &tokens, &i18n, &mono_font, cx));
        let library_popover = session
            .library_popover_open
            .then(|| self.render_library_popover(&tokens, &i18n, &mono_font, cx));
        let drop_entity = self.entity.clone();
        let drop_tab_id = self.tab_id;
        let tree_pane = session.tree_visible.then(|| {
            self.render_object_tree(session, &tokens, &i18n, &mono_font, has_background, cx)
        });
        let tab_strip = self.render_inner_tab_strip(session, &tokens, has_background, cx);
        let active_inner_id = session.active_inner_tab.unwrap_or(0);
        let active_body = if let Some(inner) = session.active_tab() {
            let content = match &inner.kind {
                InnerTabKind::Table(table) => self.render_table_tab(
                    inner.id,
                    table,
                    session.mode(),
                    &tokens,
                    &i18n,
                    &mono_font,
                    has_background,
                    cx,
                ),
                InnerTabKind::Query(query) => self.render_query_tab(
                    inner.id,
                    query,
                    session,
                    &tokens,
                    &i18n,
                    &mono_font,
                    has_background,
                    window,
                    cx,
                ),
            };
            motion::fade_in(
                &tokens,
                ("sqlite-inner-tab-body", active_inner_id),
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(content),
                MotionDuration::Micro,
            )
        } else {
            div().flex_1().into_any_element()
        };
        let inspector_pane = session.inspector_open.then(|| {
            self.render_inspector(session, &tokens, &i18n, &mono_font, has_background, cx)
        });
        let status_bar =
            self.render_status_bar(session, &tokens, &i18n, &mono_font, has_background, cx);

        div()
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(self.canvas_bg(&tokens, has_background))
            .text_color(rgb(tokens.ui.text))
            .on_drop::<gpui::ExternalPaths>(cx.listener(
                move |_, paths: &gpui::ExternalPaths, _, cx| {
                    for path in paths.paths() {
                        if oxideterm_sqlite::is_sqlite_database_path(path) {
                            drop_entity.update(cx, |s, cx| {
                                s.request_open_path(
                                    drop_tab_id,
                                    path.clone(),
                                    None,
                                    SqliteOpenMode::ReadOnly,
                                    cx,
                                );
                            });
                        }
                    }
                },
            ))
            .child(top_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .when_some(tree_pane, |row, pane| row.child(pane))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(tab_strip)
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .flex()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .min_h_0()
                                            .flex()
                                            .flex_col()
                                            .child(active_body),
                                    )
                                    .when_some(inspector_pane, |row, pane| row.child(pane)),
                            )
                            .child(status_bar),
                    ),
            )
            .when_some(pragma_popover, |root, popover| root.child(popover))
            .when_some(library_popover, |root, popover| root.child(popover))
            .into_any_element()
    }
}
