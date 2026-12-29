// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{QueryResultViewMode, QueryTabState, SqliteTabSession};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement,
    button::{ButtonTone, button},
    surface,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

impl SqliteWorkbenchView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_query_tab(
        &self,
        inner_id: u64,
        query: &QueryTabState,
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
        let run_entity = entity.clone();
        let run_key_entity = entity.clone();
        let completion_key_entity = entity.clone();
        let explain_entity = entity.clone();
        let history_entity = entity.clone();
        let res_entity = entity.clone();
        let msg_entity = entity.clone();
        let plan_entity = entity.clone();
        let completion_open = query.completion.is_some();

        let toolbar = div()
            .h(px(36.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .border_b_1()
            .border_color(border)
            .bg(self.canvas_bg(tokens, has_background))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        button(tokens, i18n.t("sqlite.query.run"), ButtonTone::Primary)
                            .h(px(24.0))
                            .px(px(10.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    run_entity
                                        .update(cx, |s, cx| s.run_query(tab_id, inner_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .child(
                        button(
                            tokens,
                            i18n.t("sqlite.query.explain"),
                            ButtonTone::Secondary,
                        )
                        .h(px(24.0))
                        .px(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                explain_entity
                                    .update(cx, |s, cx| s.explain_query(tab_id, inner_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .when(!session.query_history.is_empty(), |row| {
                        row.child(
                            button(
                                tokens,
                                format!(
                                    "{} ({})",
                                    i18n.t("sqlite.query.history"),
                                    session.query_history.len()
                                ),
                                ButtonTone::Secondary,
                            )
                            .h(px(24.0))
                            .px(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    history_entity.update(cx, |s, cx| {
                                        s.toggle_query_history(tab_id, inner_id, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .child(if cfg!(target_os = "macos") {
                        "⌘↵"
                    } else {
                        "Ctrl+↵"
                    }),
            );

        let editor_pane = div()
            .h(px(200.0))
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(border)
            .overflow_hidden()
            .capture_key_down(cx.listener(move |_, event: &KeyDownEvent, window, cx| {
                let mods = event.keystroke.modifiers;
                let key = event.keystroke.key.as_str();
                if mods.control && !mods.platform && !mods.alt && (key == "space" || key == " ") {
                    completion_key_entity.update(cx, |s, cx| {
                        s.refresh_query_completion(tab_id, inner_id, true, cx);
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if completion_open && !mods.platform && !mods.control && !mods.alt {
                    match key {
                        "down" | "arrowdown" => {
                            completion_key_entity.update(cx, |s, cx| {
                                s.move_query_completion(tab_id, inner_id, 1, cx);
                            });
                            window.prevent_default();
                            cx.stop_propagation();
                            return;
                        }
                        "up" | "arrowup" => {
                            completion_key_entity.update(cx, |s, cx| {
                                s.move_query_completion(tab_id, inner_id, -1, cx);
                            });
                            window.prevent_default();
                            cx.stop_propagation();
                            return;
                        }
                        "tab" | "enter" => {
                            let accepted = completion_key_entity.update(cx, |s, cx| {
                                s.accept_query_completion(tab_id, inner_id, None, cx)
                            });
                            if accepted {
                                window.prevent_default();
                                cx.stop_propagation();
                                return;
                            }
                        }
                        "escape" => {
                            completion_key_entity.update(cx, |s, cx| {
                                s.dismiss_query_completion(tab_id, inner_id, cx);
                            });
                            window.prevent_default();
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
            }))
            .on_key_down(cx.listener(move |_, event: &KeyDownEvent, _, cx| {
                let mods = event.keystroke.modifiers;
                if (mods.platform || mods.control) && event.keystroke.key == "enter" {
                    run_key_entity.update(cx, |s, cx| s.run_query(tab_id, inner_id, cx));
                    cx.stop_propagation();
                }
            }))
            .child(query.editor.clone());

        let result_tabs = div()
            .h(px(32.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .border_b_1()
            .border_color(border)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(self.render_result_subtab(
                        inner_id,
                        QueryResultViewMode::Result,
                        query.result_mode == QueryResultViewMode::Result,
                        match &query.result {
                            Some(res) => {
                                format!("{} ({})", i18n.t("sqlite.query.result"), res.rows.len())
                            }
                            None => i18n.t("sqlite.query.result"),
                        },
                        tokens,
                        res_entity,
                        cx,
                    ))
                    .child(self.render_result_subtab(
                        inner_id,
                        QueryResultViewMode::Messages,
                        query.result_mode == QueryResultViewMode::Messages,
                        i18n.t("sqlite.query.messages"),
                        tokens,
                        msg_entity,
                        cx,
                    ))
                    .child(self.render_result_subtab(
                        inner_id,
                        QueryResultViewMode::Explain,
                        query.result_mode == QueryResultViewMode::Explain,
                        i18n.t("sqlite.query.explain_plan"),
                        tokens,
                        plan_entity,
                        cx,
                    )),
            )
            .when_some(query.last_duration_ms, |bar, ms| {
                bar.child(
                    div()
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("{ms:.2} ms")),
                )
            });

        let result_body: AnyElement = match query.result_mode {
            QueryResultViewMode::Result => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(6.0))
                .child(query.result_grid.clone())
                .into_any_element(),
            QueryResultViewMode::Messages => {
                let mut box_div = div()
                    .id(("sqlite-query-msg", inner_id))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_xs));
                if let Some(err) = &query.last_error {
                    box_div = box_div.child(div().text_color(rgb(theme.error)).child(err.clone()));
                } else if let Some(msg) = &query.message {
                    box_div =
                        box_div.child(div().text_color(rgb(theme.success)).child(msg.clone()));
                } else {
                    box_div = box_div.child(
                        div()
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("sqlite.query.empty_result")),
                    );
                }
                box_div.into_any_element()
            }
            QueryResultViewMode::Explain => {
                let mut box_div = div()
                    .id(("sqlite-query-plan", inner_id))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_xs));
                if query.explain_rows.is_empty() {
                    box_div = box_div.child(
                        div()
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("sqlite.query.empty_plan")),
                    );
                } else {
                    for row in &query.explain_rows {
                        box_div = box_div.child(
                            div()
                                .text_color(rgb(theme.text))
                                .child(format!("|-- [{}] {}", row.id, row.detail)),
                        );
                    }
                }
                box_div.into_any_element()
            }
        };

        let mut root = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(editor_pane)
            .child(result_tabs)
            .child(result_body);

        if let Some(completion) = &query.completion
            && !completion.items.is_empty()
        {
            let mut popup = div()
                .id(("sqlite-comp-pop", inner_id))
                .absolute()
                .top(px(44.0))
                .right(px(14.0))
                .w(px(300.0))
                .max_h(px(210.0))
                .overflow_y_scrollbar()
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(border)
                .bg(rgb(theme.bg_panel))
                .shadow_lg()
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(2.0));
            for (idx, item) in completion.items.iter().enumerate() {
                let active = idx == query.completion_index;
                let accept_entity = entity.clone();
                let badge_color = match item.kind {
                    oxideterm_sqlite::SqlCompletionKind::Table => rgb(theme.accent),
                    oxideterm_sqlite::SqlCompletionKind::View => rgb(theme.success),
                    oxideterm_sqlite::SqlCompletionKind::Column => rgb(theme.warning),
                    oxideterm_sqlite::SqlCompletionKind::Keyword => rgb(theme.text_muted),
                    oxideterm_sqlite::SqlCompletionKind::Function => rgb(theme.accent),
                };
                popup = popup.child(
                    div()
                        .id(("sqlite-comp-item", (inner_id << 8) | idx as u64))
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(tokens.radii.xs))
                        .bg(if active {
                            rgb(theme.bg_hover)
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(|s| s.bg(rgb(theme.bg_hover)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                accept_entity.update(cx, |s, cx| {
                                    s.accept_query_completion(tab_id, inner_id, Some(idx), cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            div()
                                .w(px(30.0))
                                .flex_none()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(badge_color)
                                .child(item.kind.badge()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(if active {
                                    rgb(theme.text_heading)
                                } else {
                                    rgb(theme.text)
                                })
                                .child(item.label.clone()),
                        )
                        .when_some(item.detail.clone(), |row, detail| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_color(rgb(theme.text_muted))
                                    .child(detail),
                            )
                        }),
                );
            }
            root = root.child(popup);
        }

        if query.show_history && !session.query_history.is_empty() {
            let mut list = div()
                .id(("sqlite-history-pop", inner_id))
                .absolute()
                .top(px(38.0))
                .left(px(12.0))
                .w(px(420.0))
                .max_h(px(240.0))
                .overflow_y_scrollbar()
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(border)
                .bg(rgb(theme.bg_panel))
                .shadow_lg()
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(2.0));
            for (idx, sql) in session.query_history.iter().enumerate() {
                let load_entity = entity.clone();
                let sql_clone = sql.clone();
                let preview = sql.replace('\n', " ");
                list = list.child(
                    div()
                        .id(("sqlite-history-item", (inner_id << 8) | idx as u64))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(tokens.radii.xs))
                        .hover(|s| s.bg(rgb(theme.bg_hover)))
                        .cursor_pointer()
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text))
                        .truncate()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                load_entity.update(cx, |s, cx| {
                                    s.load_query_sql(tab_id, inner_id, sql_clone.clone(), cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(preview),
                );
            }
            root = root.child(list);
        }

        root.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_result_subtab(
        &self,
        inner_id: u64,
        mode: QueryResultViewMode,
        active: bool,
        label: String,
        tokens: &ThemeTokens,
        entity: Entity<crate::state::SqliteWorkbenchEntity>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        div()
            .id(("sqlite-rt", (inner_id << 3) | mode as u64))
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
                    entity.update(cx, |s, cx| {
                        s.set_query_result_mode(tab_id, inner_id, mode, cx);
                    });
                    cx.stop_propagation();
                }),
            )
            .child(label)
            .into_any_element()
    }
}
