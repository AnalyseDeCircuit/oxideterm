// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    SqliteWorkbenchView, WorkbenchDrag, anchor_bounds_probe, popover_surface, toolbar_action,
    toolbar_sep, toolbar_strip,
};
use crate::session::{QueryResultViewMode, QueryTabState, SqliteTabSession};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement, StatusPillOptions, StatusTone,
    button::{ButtonTone, button},
    icons::LucideIcon,
    modal::TAURI_POPOVER_LAYER_PRIORITY,
    status_pill, surface,
    typography::tabular_nums_features,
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
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let run_entity = entity.clone();
        let current_entity = entity.clone();
        let run_key_entity = entity.clone();
        let completion_key_entity = entity.clone();
        let save_entity = entity.clone();
        let open_sql_entity = entity.clone();
        let explain_entity = entity.clone();
        let format_entity = entity.clone();
        let snippets_entity = entity.clone();
        let history_entity = entity.clone();
        let res_entity = entity.clone();
        let chart_entity = entity.clone();
        let msg_entity = entity.clone();
        let plan_entity = entity.clone();
        let completion_open = query.completion.is_some();
        let snippet_count = self.entity.read(cx).snippets().len();

        let tokens_copy = *tokens;
        let save_tip = format!(
            "{} ({})",
            i18n.t("sqlite.query.save"),
            if cfg!(target_os = "macos") {
                "⌘S"
            } else {
                "Ctrl+S"
            }
        );
        let open_tip = format!(
            "{} ({})",
            i18n.t("sqlite.query.open_sql"),
            if cfg!(target_os = "macos") {
                "⌘O"
            } else {
                "Ctrl+O"
            }
        );
        let toolbar = toolbar_strip(
            ("sqlite-query-toolbar", inner_id),
            tokens,
            self.canvas_bg(tokens, has_background),
            div()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            button(tokens, i18n.t("sqlite.query.run"), ButtonTone::Primary)
                                .h(px(24.0))
                                .px(px(10.0))
                                .flex_none()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        run_entity
                                            .update(cx, |s, cx| s.run_query(tab_id, inner_id, cx));
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                        .when(
                            session.capabilities().is_none_or(|c| c.multi_statement),
                            |row| {
                                row.child(toolbar_sep(tokens)).child(
                                    toolbar_action(
                                        tokens,
                                        i18n.t("sqlite.work.current"),
                                        None,
                                        true,
                                        false,
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            current_entity.update(cx, |s, cx| {
                                                s.run_current(tab_id, inner_id, cx)
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                            },
                        )
                        .when(session.can_explain(), |row| {
                            row.child(toolbar_sep(tokens)).child(
                                toolbar_action(
                                    tokens,
                                    i18n.t("sqlite.query.explain"),
                                    None,
                                    true,
                                    false,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        explain_entity.update(cx, |s, cx| {
                                            s.explain_query(tab_id, inner_id, cx)
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                        })
                        .child(toolbar_sep(tokens))
                        .child(
                            toolbar_action(
                                tokens,
                                i18n.t("sqlite.query.format"),
                                Some(LucideIcon::WandSparkles),
                                true,
                                false,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    format_entity.update(cx, |s, cx| {
                                        s.format_query_sql(tab_id, inner_id, cx)
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(toolbar_sep(tokens))
                        .child(
                            toolbar_action(
                                tokens,
                                i18n.t("sqlite.query.save"),
                                Some(LucideIcon::Save),
                                true,
                                query.dirty,
                            )
                            .id(("sqlite-query-save-btn", inner_id))
                            .tooltip(move |_, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tokens_copy,
                                    save_tip.clone(),
                                    None,
                                    cx,
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                    let save_as = event.modifiers.shift;
                                    save_entity.update(cx, |s, cx| {
                                        s.save_query(tab_id, inner_id, save_as, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(toolbar_sep(tokens))
                        .child(
                            toolbar_action(
                                tokens,
                                i18n.t("sqlite.query.open_sql"),
                                Some(LucideIcon::FolderOpen),
                                true,
                                false,
                            )
                            .id(("sqlite-query-open-btn", inner_id))
                            .tooltip(move |_, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tokens_copy,
                                    open_tip.clone(),
                                    None,
                                    cx,
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    open_sql_entity
                                        .update(cx, |s, cx| s.request_open_query_file(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(toolbar_sep(tokens))
                        .child(anchor_bounds_probe(
                            toolbar_action(
                                tokens,
                                if snippet_count > 0 {
                                    format!("{} ({snippet_count})", i18n.t("sqlite.snippets.title"))
                                } else {
                                    i18n.t("sqlite.snippets.title")
                                },
                                Some(LucideIcon::Bookmark),
                                true,
                                session.snippets_open,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    snippets_entity
                                        .update(cx, |s, cx| s.toggle_snippets_drawer(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                            self.snippets_anchor.clone(),
                        ))
                        .when(!session.query_history.is_empty(), |row| {
                            row.child(toolbar_sep(tokens)).child(anchor_bounds_probe(
                                toolbar_action(
                                    tokens,
                                    format!(
                                        "{} ({})",
                                        i18n.t("sqlite.query.history"),
                                        session.query_history.len()
                                    ),
                                    Some(LucideIcon::History),
                                    true,
                                    query.show_history,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        history_entity.update(cx, |s, cx| {
                                            s.toggle_query_history(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                                self.history_anchor.clone(),
                            ))
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(if cfg!(target_os = "macos") {
                            "⌘↵ · ⌘S"
                        } else {
                            "Ctrl+↵ · Ctrl+S"
                        }),
                ),
        );

        let editor_height = self.clamp_query_editor_height(window);
        let resizing_split = matches!(self.active_drag, Some(WorkbenchDrag::QuerySplit { .. }));
        let split_hover_bar = surface::color_with_alpha(theme.accent, 0xcc);

        let editor_pane = div()
            .h(px(editor_height))
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(seam)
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
                    run_key_entity.update(cx, |s, cx| {
                        if mods.shift {
                            s.run_current(tab_id, inner_id, cx)
                        } else {
                            s.run_query(tab_id, inner_id, cx)
                        }
                    });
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
            .border_color(seam)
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
                    .when(query.results.len() > 1, |row| {
                        let mut pager = div().flex().items_center().gap(px(2.0)).ml(px(2.0));
                        for (idx, (icon, delta)) in [
                            (LucideIcon::ChevronLeft, -1isize),
                            (LucideIcon::ChevronRight, 1isize),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let dest = (query.result_index as isize + delta)
                                .rem_euclid(query.results.len() as isize)
                                as usize;
                            let owner = entity.clone();
                            pager = pager.child(
                                div()
                                    .id(("sqlite-query-res-nav", (inner_id << 2) | idx as u64))
                                    .size(px(20.0))
                                    .rounded(px(tokens.radii.xs))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            owner.update(cx, |s, cx| {
                                                s.select_result(tab_id, inner_id, dest, cx)
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(
                                        svg()
                                            .path(icon.path())
                                            .size(px(12.0))
                                            .text_color(rgb(theme.text_muted)),
                                    ),
                            );
                        }
                        row.child(
                            pager.child(
                                div()
                                    .px(px(3.0))
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!(
                                        "{}/{}",
                                        query.result_index + 1,
                                        query.results.len()
                                    )),
                            ),
                        )
                    })
                    .child(self.render_result_subtab(
                        inner_id,
                        QueryResultViewMode::Chart,
                        query.result_mode == QueryResultViewMode::Chart,
                        i18n.t("sqlite.chart.tab"),
                        tokens,
                        chart_entity,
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
                    .when(session.can_explain(), |row| {
                        row.child(self.render_result_subtab(
                            inner_id,
                            QueryResultViewMode::Explain,
                            query.result_mode == QueryResultViewMode::Explain,
                            i18n.t("sqlite.query.explain_plan"),
                            tokens,
                            plan_entity,
                            cx,
                        ))
                    }),
            )
            .when_some(
                (query.result_mode != QueryResultViewMode::Messages)
                    .then_some(query.last_duration_ms)
                    .flatten(),
                |bar, ms| {
                    bar.child(
                        div()
                            .font_family(mono_font.clone())
                            .font_features(tabular_nums_features())
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(format!("{ms:.2} ms")),
                    )
                },
            );

        let result_body: AnyElement = match query.result_mode {
            QueryResultViewMode::Result => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(query.result_grid.clone())
                .into_any_element(),
            QueryResultViewMode::Chart => self.render_query_chart_pane(
                inner_id,
                query,
                tokens,
                i18n,
                mono_font,
                has_background,
                cx,
            ),
            QueryResultViewMode::Messages => {
                let border = surface::control_border_color(tokens);
                let mut box_div = div()
                    .id(("sqlite-query-msg", inner_id))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0));

                let executed_sql = query
                    .executed_text
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                if let Some(err) = &query.last_error {
                    let copy_err = err.clone();
                    let err_card = div()
                        .w_full()
                        .p(px(10.0))
                        .rounded(px(tokens.radii.md))
                        .border_1()
                        .border_color(surface::color_with_alpha(theme.error, 0x66))
                        .bg(surface::color_with_alpha(theme.error, 0x12))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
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
                                            svg()
                                                .path(LucideIcon::AlertCircle.path())
                                                .size(px(14.0))
                                                .text_color(rgb(theme.error)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(tokens.metrics.ui_text_xs))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.error))
                                                .child(i18n.t("sqlite.query.messages")),
                                        ),
                                )
                                .child(
                                    button(tokens, i18n.t("menu.copy"), ButtonTone::Secondary)
                                        .h(px(22.0))
                                        .px(px(8.0))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    copy_err.clone(),
                                                ));
                                                cx.stop_propagation();
                                            }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text))
                                .child(err.clone()),
                        );
                    box_div = box_div.child(err_card);
                } else if query.message.is_some() || !query.results.is_empty() {
                    let total_rows: usize = query.results.iter().map(|r| r.rows.len()).sum();
                    let total_cols: usize = query
                        .results
                        .get(query.result_index)
                        .map_or(0, |r| r.columns.len());
                    let any_truncated = query.results.iter().any(|r| r.truncated);
                    let duration_str = query
                        .last_duration_ms
                        .map(|ms| format!("{ms:.2} ms"))
                        .unwrap_or_default();

                    let mut copy_lines = Vec::new();
                    if let Some(msg) = &query.message {
                        copy_lines.push(msg.clone());
                    }
                    if let Some(sql) = executed_sql {
                        copy_lines.push(sql.to_owned());
                    }
                    let copy_payload = copy_lines.join("\n");

                    let summary_card = div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(tokens.radii.md))
                        .border_1()
                        .border_color(border)
                        .bg(self.card_bg(tokens, has_background))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    svg()
                                        .path(LucideIcon::CheckCircle.path())
                                        .size(px(14.0))
                                        .text_color(rgb(theme.success)),
                                )
                                .child(status_pill(
                                    tokens,
                                    format!("{} rows", total_rows),
                                    StatusPillOptions::new(StatusTone::Success).compact(),
                                ))
                                .when(total_cols > 0, |row| {
                                    row.child(status_pill(
                                        tokens,
                                        format!("{} cols", total_cols),
                                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                                    ))
                                })
                                .when(!duration_str.is_empty(), |row| {
                                    row.child(status_pill(
                                        tokens,
                                        duration_str,
                                        StatusPillOptions::new(StatusTone::Info).compact(),
                                    ))
                                })
                                .when(any_truncated, |row| {
                                    row.child(status_pill(
                                        tokens,
                                        i18n.t("sqlite.work.limit"),
                                        StatusPillOptions::new(StatusTone::Warning).compact(),
                                    ))
                                }),
                        )
                        .child(
                            button(tokens, i18n.t("menu.copy"), ButtonTone::Secondary)
                                .h(px(22.0))
                                .px(px(8.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_payload.clone(),
                                        ));
                                        cx.stop_propagation();
                                    }),
                                ),
                        );
                    box_div = box_div.child(summary_card);

                    if !query.results.is_empty() {
                        let mut list = div()
                            .w_full()
                            .rounded(px(tokens.radii.md))
                            .border_1()
                            .border_color(border)
                            .bg(self.card_bg(tokens, has_background))
                            .overflow_hidden()
                            .clip_rounded()
                            .flex()
                            .flex_col();

                        for (idx, res) in query.results.iter().enumerate() {
                            let active = idx == query.result_index;
                            let select_entity = entity.clone();
                            let sql_preview = res
                                .rerun_sql
                                .as_deref()
                                .or_else(|| {
                                    (query.results.len() == 1).then_some(executed_sql).flatten()
                                })
                                .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                                .unwrap_or_else(|| format!("Result #{}", idx + 1));

                            list = list.child(
                                div()
                                    .id(("sqlite-msg-res", (inner_id << 8) | idx as u64))
                                    .w_full()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .when(idx > 0, |row| row.border_t_1().border_color(seam))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(theme.bg_hover)))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            select_entity.update(cx, |s, cx| {
                                                s.select_result(tab_id, inner_id, idx, cx);
                                                s.set_query_result_mode(
                                                    tab_id,
                                                    inner_id,
                                                    QueryResultViewMode::Result,
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .font_family(mono_font.clone())
                                                    .font_features(tabular_nums_features())
                                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(if active {
                                                        rgb(theme.accent)
                                                    } else {
                                                        rgb(theme.text_muted)
                                                    })
                                                    .child(format!("#{}", idx + 1)),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .truncate()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(tokens.metrics.ui_text_xs))
                                                    .text_color(rgb(theme.text))
                                                    .child(sql_preview),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .font_family(mono_font.clone())
                                            .font_features(tabular_nums_features())
                                            .text_size(px(tokens.metrics.ui_text_2xs))
                                            .text_color(rgb(theme.text_muted))
                                            .child(format!(
                                                "{} × {}",
                                                res.rows.len(),
                                                res.columns.len()
                                            ))
                                            .child(format!("{:.2} ms", res.duration_ms)),
                                    ),
                            );
                        }
                        box_div = box_div.child(list);
                    }
                } else {
                    box_div = box_div.child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("sqlite.query.empty_result")),
                    );
                }

                if let Some(sql) = executed_sql
                    && query.last_error.is_some()
                {
                    box_div = box_div.child(
                        div()
                            .w_full()
                            .p(px(10.0))
                            .rounded(px(tokens.radii.md))
                            .border_1()
                            .border_color(border)
                            .bg(self.card_bg(tokens, has_background))
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(sql.to_owned()),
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

        const EDITOR_TOP_PX: f32 = 36.0;
        let split_handle = div()
            .id(("sqlite-query-split-handle", inner_id))
            .group("sqlite-query-split-handle")
            .absolute()
            .left_0()
            .right_0()
            .top(px(EDITOR_TOP_PX + editor_height - 4.0))
            .h(px(7.0))
            .flex()
            .items_center()
            .cursor(CursorStyle::ResizeRow)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if event.click_count >= 2 {
                        this.reset_query_split_height(cx);
                    } else {
                        this.begin_query_split_resize(f32::from(event.position.y), window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .w_full()
                    .h(px(if resizing_split { 2.0 } else { 1.0 }))
                    .bg(if resizing_split {
                        rgb(theme.accent)
                    } else {
                        rgba(0x00000000)
                    })
                    .group_hover("sqlite-query-split-handle", move |bar| {
                        bar.h(px(2.0)).bg(split_hover_bar)
                    }),
            );

        let mut root = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .when(session.can_query(), |root| {
                root.child(toolbar).child(editor_pane)
            })
            .child(result_tabs)
            .child(result_body)
            .when(session.can_query(), |root| root.child(split_handle));

        if let Some(completion) = &query.completion
            && !completion.items.is_empty()
        {
            const POPUP_WIDTH_PX: f32 = 300.0;
            let (caret, viewport_size) = query.editor.read(cx).cursor_viewport_bounds(window);
            let caret_x = f32::from(caret.origin.x).max(8.0);
            let popup_left = match viewport_size {
                Some(size) => {
                    let max_left = (f32::from(size.width) - POPUP_WIDTH_PX - 8.0).max(8.0);
                    caret_x.clamp(8.0, max_left)
                }
                None => caret_x,
            };
            let caret_bottom =
                f32::from(caret.origin.y + caret.size.height).clamp(0.0, editor_height);
            let popup_top = EDITOR_TOP_PX + caret_bottom + 4.0;

            let mut popup_list = div()
                .id(("sqlite-comp-pop", inner_id))
                .w_full()
                .max_h(px(210.0))
                .overflow_y_scrollbar()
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
                popup_list = popup_list.child(
                    div()
                        .id(("sqlite-comp-item", (inner_id << 8) | idx as u64))
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(tokens.radii.xs))
                        .bg(if active {
                            rgb(theme.bg_hover)
                        } else {
                            rgba(0x00000000)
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
            let popup = popover_surface(tokens)
                .absolute()
                .top(px(popup_top))
                .left(px(popup_left))
                .w(px(POPUP_WIDTH_PX))
                .child(popup_list);
            root = root.child(self.animated_popover(
                tokens,
                ("sqlite-comp-pop-anim", inner_id),
                popup,
                crate::state::Popover::Completion(inner_id),
                -4.0,
                point(0.0, 0.0),
            ));
        }

        if query.show_history && !session.query_history.is_empty() {
            let mut history_list = div()
                .id(("sqlite-history-pop", inner_id))
                .w_full()
                .max_h(px(240.0))
                .overflow_y_scrollbar()
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(2.0));
            for (idx, sql) in session.query_history.iter().enumerate() {
                let load_entity = entity.clone();
                let sql_clone = sql.clone();
                let preview = sql.replace('\n', " ");
                history_list = history_list.child(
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
            let history_popover: AnyElement = if let Some(anchor) = self.history_anchor.get() {
                let list = popover_surface(tokens)
                    .w(px(420.0))
                    .max_w(px(420.0))
                    .child(history_list);
                deferred(
                    anchored()
                        .anchor(Corner::TopLeft)
                        .position(point(anchor.left(), anchor.bottom() + px(6.0)))
                        .position_mode(AnchoredPositionMode::Window)
                        .snap_to_window_with_margin(px(8.0))
                        .child(self.animated_popover(
                            tokens,
                            ("sqlite-history-pop-anim", inner_id),
                            list,
                            crate::state::Popover::History(inner_id),
                            -4.0,
                            point(0.0, 0.0),
                        )),
                )
                .with_priority(TAURI_POPOVER_LAYER_PRIORITY)
                .into_any_element()
            } else {
                let list = popover_surface(tokens)
                    .absolute()
                    .top(px(38.0))
                    .right(px(12.0))
                    .w(px(420.0))
                    .max_w_full()
                    .child(history_list);
                self.animated_popover(
                    tokens,
                    ("sqlite-history-pop-anim", inner_id),
                    list,
                    crate::state::Popover::History(inner_id),
                    -4.0,
                    point(1.0, 0.0),
                )
            };
            root = root.child(history_popover);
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
                rgba(0x00000000)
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
