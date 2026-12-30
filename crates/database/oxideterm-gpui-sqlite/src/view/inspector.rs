// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{InnerTabKind, InspectorFormat, SqliteTabSession};
use crate::state::MAX_INLINE_HEX_EDIT_BYTES;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement, StatusPillOptions, StatusTone,
    button::{ButtonTone, button},
    icons::LucideIcon,
    segmented_control, status_pill, surface,
};

const SQLITE_INSPECTOR_FMT_SELECTOR_ID: &str = "sqlite-inspector-format-selector";
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

impl SqliteWorkbenchView {
    pub(super) fn render_inspector(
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
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let close_entity = entity.clone();
        let copy_entity = entity.clone();
        let stage_entity = entity.clone();
        let null_entity = entity.clone();

        let mut pane = div()
            .w(px(self.inspector_width))
            .h_full()
            .flex_none()
            .min_h_0()
            .border_l_1()
            .border_color(seam)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .flex_col();

        let Some(sel) = &session.selected_cell else {
            let empty = pane
                .child(
                    div()
                        .h(px(34.0))
                        .px(px(10.0))
                        .border_b_1()
                        .border_color(seam)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(i18n.t("sqlite.inspector.title")),
                        )
                        .child(
                            div()
                                .id(("sqlite-insp-close-empty", tab_id.0))
                                .size(px(20.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme.bg_hover)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        close_entity
                                            .update(cx, |s, cx| s.toggle_inspector(tab_id, cx));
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
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(16.0))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(i18n.t("sqlite.inspector.empty")),
                );
            return empty.into_any_element();
        };

        let formatted = sel.preview(session.inspector_format);

        let col_constraints = session
            .tabs
            .iter()
            .find(|t| t.id == sel.inner_tab_id)
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => table.structure.as_deref(),
                _ => None,
            })
            .and_then(|structure| {
                let col = structure
                    .columns
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(&sel.column_name))?;
                let is_unique = structure.indexes.iter().any(|idx| {
                    idx.unique
                        && idx.columns.len() == 1
                        && idx.columns[0].eq_ignore_ascii_case(&col.name)
                });
                let fk = col
                    .foreign_key
                    .as_deref()
                    .map(|s| s.trim_end_matches('.').to_owned());
                (col.primary_key > 0 || fk.is_some() || is_unique || col.not_null).then_some((
                    col.primary_key > 0,
                    fk,
                    is_unique && col.primary_key == 0,
                    crate::convert::column_requires_value(structure, &sel.column_name),
                ))
            });

        let nullable = !col_constraints.as_ref().is_some_and(|c| c.3);
        pane = pane.child(
            div()
                .h(px(34.0))
                .px(px(10.0))
                .border_b_1()
                .border_color(seam)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(sel.column_name.clone()),
                        )
                        .child(status_pill(
                            tokens,
                            sel.value.type_name().to_string(),
                            StatusPillOptions::new(StatusTone::Info).compact(),
                        )),
                )
                .child(
                    div()
                        .id(("sqlite-insp-close", tab_id.0))
                        .size(px(20.0))
                        .rounded(px(tokens.radii.xs))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme.bg_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                close_entity.update(cx, |s, cx| s.toggle_inspector(tab_id, cx));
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

        if let Some((is_pk, fk, is_unique, not_null)) = col_constraints {
            pane = pane.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(seam)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .when(is_pk, |row| {
                        row.child(status_pill(
                            tokens,
                            "PK",
                            StatusPillOptions::new(StatusTone::Warning).compact(),
                        ))
                    })
                    .when_some(fk, |row, target| {
                        row.child(status_pill(
                            tokens,
                            format!("FK → {target}"),
                            StatusPillOptions::new(StatusTone::Info).compact(),
                        ))
                    })
                    .when(is_unique, |row| {
                        row.child(status_pill(
                            tokens,
                            "UNIQUE",
                            StatusPillOptions::new(StatusTone::Neutral).compact(),
                        ))
                    })
                    .when(not_null, |row| {
                        row.child(status_pill(
                            tokens,
                            "NOT NULL",
                            StatusPillOptions::new(StatusTone::Neutral).compact(),
                        ))
                    }),
            );
        }

        let active_fmt_index = match session.inspector_format {
            InspectorFormat::Pretty => 0usize,
            InspectorFormat::Raw => 1,
            InspectorFormat::Hex => 2,
        };
        let previous_fmt_index = self
            .user_motion
            .previous_index_for(SQLITE_INSPECTOR_FMT_SELECTOR_ID, active_fmt_index)
            .unwrap_or(active_fmt_index)
            .min(2);
        let fmt_transitioning = self
            .user_motion
            .is_active_for(SQLITE_INSPECTOR_FMT_SELECTOR_ID, active_fmt_index);
        let fmt_item_width = 1.0_f32 / 3.0_f32;
        let fmt_indicator = segmented_control::selection_indicator(
            tokens,
            SQLITE_INSPECTOR_FMT_SELECTOR_ID,
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(fmt_item_width))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(theme.bg_card)),
            previous_fmt_index as f32 * fmt_item_width,
            active_fmt_index as f32 * fmt_item_width,
            fmt_transitioning,
        );
        let mut fmt_track = div().relative().grid().grid_cols(3).child(fmt_indicator);
        for (idx, (label, fmt)) in [
            ("Pretty", InspectorFormat::Pretty),
            ("Raw", InspectorFormat::Raw),
            ("Hex", InspectorFormat::Hex),
        ]
        .into_iter()
        .enumerate()
        {
            let active = session.inspector_format == fmt;
            let fmt_entity = entity.clone();
            let tokens_copy = *tokens;
            fmt_track = fmt_track.child(
                div()
                    .id(("sqlite-insp-fmt", (tab_id.0 << 3) | fmt as u64))
                    .relative()
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(tokens.radii.xs))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(tokens.metrics.ui_text_2xs))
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
                        cx.listener(move |this, _, _, cx| {
                            this.begin_segmented_transition(
                                SQLITE_INSPECTOR_FMT_SELECTOR_ID,
                                active_fmt_index,
                                idx,
                                &tokens_copy,
                                cx,
                            );
                            fmt_entity.update(cx, |s, cx| s.set_inspector_format(tab_id, fmt, cx));
                            cx.stop_propagation();
                        }),
                    )
                    .child(label),
            );
        }
        let format_group = div()
            .p(px(2.0))
            .rounded(px(tokens.radii.sm))
            .border_1()
            .border_color(border)
            .bg(self.canvas_bg(tokens, has_background))
            .overflow_hidden()
            .child(fmt_track);

        pane = pane.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(seam)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(format_group)
                .child(
                    button(tokens, i18n.t("menu.copy"), ButtonTone::Secondary)
                        .h(px(22.0))
                        .px(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                copy_entity.update(cx, |s, cx| s.copy_inspector_value(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                ),
        );

        let display_formatted = if oxideterm_gpui_ui::privacy_mode_enabled() {
            let col_lower = sel.column_name.to_lowercase();
            let sensitive_col = [
                "pass",
                "pwd",
                "token",
                "secret",
                "key",
                "credential",
                "auth",
                "cookie",
                "session",
                "email",
                "mail",
                "phone",
                "mobile",
                "tel",
                "address",
                "card",
                "ssn",
                "密码",
                "密钥",
                "令牌",
                "邮箱",
                "手机",
                "电话",
                "地址",
                "身份证",
            ]
            .iter()
            .any(|part| col_lower.contains(*part));
            if sensitive_col && !matches!(sel.value.as_ref(), oxideterm_sqlite::SqliteValue::Null) {
                SharedString::from("••••••••")
            } else {
                SharedString::from(oxideterm_gpui_ui::redact_sensitive_text(
                    &formatted, true, true,
                ))
            }
        } else {
            formatted
        };

        pane = pane.child(
            div()
                .id(("sqlite-insp-scroll", tab_id.0))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .p(px(10.0))
                .font_family(mono_font.clone())
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text))
                .child(display_formatted),
        );

        if matches!(
            sel.value.as_ref(),
            oxideterm_sqlite::SqliteValue::Deferred { .. }
        ) && let Some(active) = session.active_tab()
            && let crate::session::InnerTabKind::Query(query) = &active.kind
            && query.result.as_ref().is_some_and(|r| r.rerun_sql.is_some())
        {
            let target = self.entity.clone();
            pane = pane.child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .border_t_1()
                    .border_color(seam)
                    .child(
                        button(
                            tokens,
                            i18n.t("sqlite.work.rerun_cell"),
                            ButtonTone::Secondary,
                        )
                        .h(px(24.0))
                        .px(px(8.0))
                        .w_full()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                target.update(cx, |s, cx| s.rerun_selected_cell(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );
        }

        let binary = matches!(sel.value.as_ref(), oxideterm_sqlite::SqliteValue::Blob(_));
        let large_blob = binary && sel.value.byte_len() > MAX_INLINE_HEX_EDIT_BYTES;
        if binary
            || (sel.editable
                && sel
                    .column_type
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("blob")))
        {
            let mut actions = div()
                .px(px(10.0))
                .py(px(8.0))
                .border_t_1()
                .border_color(seam)
                .flex()
                .items_center()
                .gap(px(6.0));
            for (import, key) in [
                (false, "sqlite.work.blob_out"),
                (true, "sqlite.work.blob_in"),
            ] {
                if (import && !sel.editable) || (!import && !binary) {
                    continue;
                }
                let target = self.entity.clone();
                actions = actions.child(
                    button(tokens, i18n.t(key), ButtonTone::Secondary)
                        .h(px(24.0))
                        .px(px(8.0))
                        .flex_1()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                target.update(cx, |s, cx| s.binary_file(tab_id, import, cx));
                                cx.stop_propagation();
                            }),
                        ),
                );
            }
            if nullable && large_blob && sel.editable {
                let large_null_entity = null_entity.clone();
                actions = actions.child(
                    button(tokens, "NULL".to_string(), ButtonTone::Secondary)
                        .h(px(24.0))
                        .px(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                large_null_entity.update(cx, |s, cx| {
                                    s.stage_inspector_cell_edit(tab_id, true, cx);
                                });
                                cx.stop_propagation();
                            }),
                        ),
                );
            }
            pane = pane.child(actions);
        }
        if sel.editable
            && !large_blob
            && !matches!(
                sel.value.as_ref(),
                oxideterm_sqlite::SqliteValue::Deferred { .. }
            )
        {
            pane = pane.child(
                div()
                    .p(px(10.0))
                    .border_t_1()
                    .border_color(seam)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(if binary {
                                "HEX".to_string()
                            } else {
                                i18n.t("sqlite.inspector.edit_value")
                            }),
                    )
                    .child(session.inspector_edit_field.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                button(
                                    tokens,
                                    i18n.t("sqlite.inspector.stage_edit"),
                                    ButtonTone::Primary,
                                )
                                .h(px(24.0))
                                .px(px(8.0))
                                .flex_1()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        stage_entity.update(cx, |s, cx| {
                                            s.stage_inspector_cell_edit(tab_id, false, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                            .when(nullable, |row| {
                                row.child(
                                    button(tokens, "NULL".to_string(), ButtonTone::Secondary)
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                null_entity.update(cx, |s, cx| {
                                                    s.stage_inspector_cell_edit(tab_id, true, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        ),
                                )
                            }),
                    ),
            );
        }

        pane.child(
            div()
                .h(px(28.0))
                .px(px(10.0))
                .border_t_1()
                .border_color(seam)
                .flex()
                .items_center()
                .justify_between()
                .font_family(mono_font.clone())
                .text_size(px(tokens.metrics.ui_text_2xs))
                .text_color(rgb(theme.text_muted))
                .child(format!("Row {}", sel.row_index + 1))
                .child(format!("{} B", sel.value.byte_len())),
        )
        .into_any_element()
    }
}
