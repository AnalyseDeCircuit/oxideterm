// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{SqliteWorkbenchView, WorkbenchDrag};
use crate::session::{QueryResultViewMode, QueryTabState, SqliteTabSession};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement,
    button::{ButtonTone, button},
    icons::LucideIcon,
    motion, surface,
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
        let border = surface::control_border_color(tokens);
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

        let toolbar = div()
            .h(px(36.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .border_b_1()
            .border_color(seam)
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
                        button(tokens, i18n.t("sqlite.work.current"), ButtonTone::Secondary)
                            .h(px(24.))
                            .px(px(8.))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    current_entity
                                        .update(cx, |s, cx| s.run_current(tab_id, inner_id, cx));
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
                    .child(
                        button(tokens, i18n.t("sqlite.query.format"), ButtonTone::Secondary)
                            .h(px(24.0))
                            .px(px(8.0))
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
                    .child({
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
                        div()
                            .id(("sqlite-query-save-btn", inner_id))
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(tokens.radii.sm))
                            .border_1()
                            .border_color(if query.dirty {
                                surface::color_with_alpha(theme.accent, 0x66)
                            } else {
                                border
                            })
                            .bg(if query.dirty {
                                surface::color_with_alpha(theme.accent, 0x16)
                            } else {
                                surface::control_soft_fill_color(tokens)
                            })
                            .hover(move |s| s.bg(hover_bg))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(if query.dirty {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if query.dirty {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text)
                            })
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
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::Save.path())
                                    .size(px(12.0))
                                    .text_color(if query.dirty {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.text_muted)
                                    }),
                            )
                            .child(i18n.t("sqlite.query.save"))
                    })
                    .child({
                        let tokens_copy = *tokens;
                        let open_tip = format!(
                            "{} ({})",
                            i18n.t("sqlite.query.open_sql"),
                            if cfg!(target_os = "macos") {
                                "⌘O"
                            } else {
                                "Ctrl+O"
                            }
                        );
                        div()
                            .id(("sqlite-query-open-btn", inner_id))
                            .size(px(24.0))
                            .rounded(px(tokens.radii.sm))
                            .border_1()
                            .border_color(border)
                            .bg(surface::control_soft_fill_color(tokens))
                            .hover(move |s| s.bg(hover_bg))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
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
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::FolderOpen.path())
                                    .size(px(12.0))
                                    .text_color(rgb(theme.text_muted)),
                            )
                    })
                    .child(
                        button(
                            tokens,
                            if snippet_count > 0 {
                                format!("{} ({snippet_count})", i18n.t("sqlite.snippets.title"))
                            } else {
                                i18n.t("sqlite.snippets.title")
                            },
                            if session.snippets_open {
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
                                snippets_entity
                                    .update(cx, |s, cx| s.toggle_snippets_drawer(tab_id, cx));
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
                        "⌘↵ · ⌘S"
                    } else {
                        "Ctrl+↵ · Ctrl+S"
                    }),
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
            .child(toolbar)
            .child(editor_pane)
            .child(result_tabs)
            .child(result_body)
            .child(split_handle);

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
            let popup = div()
                .absolute()
                .top(px(popup_top))
                .left(px(popup_left))
                .w(px(POPUP_WIDTH_PX))
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(border)
                .bg(rgb(theme.bg_panel))
                .shadow_lg()
                .overflow_hidden()
                .child(popup_list);
            root = root.child(motion::popover_zoom_enter(
                tokens,
                ("sqlite-comp-pop-anim", inner_id),
                popup,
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
            let list = div()
                .absolute()
                .top(px(38.0))
                .left(px(12.0))
                .w(px(420.0))
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(border)
                .bg(rgb(theme.bg_panel))
                .shadow_lg()
                .overflow_hidden()
                .child(history_list);
            root = root.child(motion::popover_zoom_enter(
                tokens,
                ("sqlite-history-pop-anim", inner_id),
                list,
                -4.0,
                point(0.0, 0.0),
            ));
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
