// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::SqliteTabSession;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    StatusPillOptions, StatusTone,
    button::{ButtonTone, button},
    icons::LucideIcon,
    motion, status_pill, surface,
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::SqliteOpenMode;
use oxideterm_theme::ThemeTokens;

fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

impl SqliteWorkbenchView {
    pub(super) fn render_toolbar(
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
        let hover_bg = surface::control_soft_hover_color(tokens);
        let tokens_copy = *tokens;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let toggle_tree_entity = entity.clone();
        let pin_entity = entity.clone();
        let library_entity = entity.clone();
        let ro_entity = entity.clone();
        let new_sql_entity = entity.clone();
        let refresh_entity = entity.clone();
        let pragma_entity = entity.clone();
        let inspector_entity = entity.clone();

        let is_pinned = self.entity.read(cx).is_path_pinned(&session.path);
        let is_remote = session.remote_source_label.is_some();
        let path_display = session.path.display().to_string();
        let size_display = session
            .pragma
            .as_ref()
            .map(|p| format_file_size(p.file_size_bytes));
        let is_ro = session.mode() == SqliteOpenMode::ReadOnly;

        let divider = || div().w(px(1.0)).h(px(14.0)).flex_none().bg(seam);

        let library_tip = i18n.t("sqlite.library.button");
        let refresh_tip = i18n.t("fileManager.refresh");
        let pragma_tip = i18n.t("sqlite.pragma.title");
        let inspector_tip = i18n.t("sqlite.inspector.title");

        div()
            .h(px(40.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .border_b_1()
            .border_color(border)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id(("sqlite-toggle-tree", tab_id.0))
                            .size(px(26.0))
                            .flex_none()
                            .rounded(px(tokens.radii.sm))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(if session.tree_visible {
                                hover_bg
                            } else {
                                rgba(0x00000000).into()
                            })
                            .hover(move |s| s.bg(hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    toggle_tree_entity
                                        .update(cx, |s, cx| s.toggle_tree(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(if session.tree_visible {
                                        LucideIcon::PanelLeftClose.path()
                                    } else {
                                        LucideIcon::PanelLeft.path()
                                    })
                                    .size(px(14.0))
                                    .text_color(if session.tree_visible {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.text_muted)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id(("sqlite-library-btn", tab_id.0))
                            .h(px(26.0))
                            .px(px(7.0))
                            .flex_none()
                            .rounded(px(tokens.radii.sm))
                            .bg(if session.library_popover_open {
                                hover_bg
                            } else {
                                rgba(0x00000000).into()
                            })
                            .hover(move |s| s.bg(hover_bg))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .tooltip(move |_window, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tokens_copy,
                                    library_tip.clone(),
                                    None,
                                    cx,
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    library_entity
                                        .update(cx, |s, cx| s.toggle_library_popover(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::Database.path())
                                    .size(px(14.0))
                                    .flex_none()
                                    .text_color(rgb(theme.accent)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(tokens.metrics.ui_text_sm))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(session.display_name.clone()),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::ChevronDown.path())
                                    .size(px(11.0))
                                    .flex_none()
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    )
                    .when(!is_remote, |row| {
                        row.child(
                            div()
                                .id(("sqlite-pin-btn", tab_id.0))
                                .size(px(24.0))
                                .flex_none()
                                .rounded(px(tokens.radii.sm))
                                .hover(move |s| s.bg(hover_bg))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        pin_entity.update(cx, |s, cx| {
                                            s.request_toggle_pin_current(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::Star.path())
                                        .size(px(13.0))
                                        .text_color(if is_pinned {
                                            rgb(theme.warning)
                                        } else {
                                            rgb(theme.text_muted)
                                        }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .pl(px(2.0))
                            .truncate()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(if let Some(size) = size_display {
                                format!("{path_display} · {size}")
                            } else {
                                path_display
                            }),
                    )
                    .when_some(session.remote_source_label.clone(), |row, remote_label| {
                        row.child(status_pill(
                            tokens,
                            remote_label,
                            StatusPillOptions::new(StatusTone::Info).compact(),
                        ))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id(("sqlite-ro-toggle", tab_id.0))
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(tokens.radii.sm))
                            .border_1()
                            .border_color(if is_ro {
                                rgba((theme.warning << 8) | 0x38)
                            } else {
                                rgba((theme.success << 8) | 0x38)
                            })
                            .bg(if is_ro {
                                rgba((theme.warning << 8) | 0x16)
                            } else {
                                rgba((theme.success << 8) | 0x16)
                            })
                            .hover(move |s| {
                                s.bg(if is_ro {
                                    rgba((theme.warning << 8) | 0x26)
                                } else {
                                    rgba((theme.success << 8) | 0x26)
                                })
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    ro_entity.update(cx, |s, cx| s.toggle_read_only(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(if is_ro {
                                        LucideIcon::Lock.path()
                                    } else {
                                        LucideIcon::Pencil.path()
                                    })
                                    .size(px(11.5))
                                    .text_color(if is_ro {
                                        rgb(theme.warning)
                                    } else {
                                        rgb(theme.success)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_ro {
                                        rgb(theme.warning)
                                    } else {
                                        rgb(theme.success)
                                    })
                                    .child(if is_ro {
                                        i18n.t("sqlite.mode.readonly")
                                    } else {
                                        i18n.t("sqlite.mode.readwrite")
                                    }),
                            ),
                    )
                    .child(
                        button(
                            tokens,
                            format!("+ {}", i18n.t("sqlite.toolbar.sql")),
                            ButtonTone::Primary,
                        )
                        .h(px(26.0))
                        .px(px(10.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                new_sql_entity
                                    .update(cx, |s, cx| s.open_query_tab(tab_id, None, cx));
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(divider())
                    .child(
                        div()
                            .id(("sqlite-refresh", tab_id.0))
                            .size(px(26.0))
                            .rounded(px(tokens.radii.sm))
                            .hover(move |s| s.bg(hover_bg))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(move |_window, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tokens_copy,
                                    refresh_tip.clone(),
                                    None,
                                    cx,
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    refresh_entity.update(cx, |s, cx| s.refresh_all(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::RefreshCw.path())
                                    .size(px(13.5))
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    )
                    .child(
                        div()
                            .id(("sqlite-pragma", tab_id.0))
                            .size(px(26.0))
                            .rounded(px(tokens.radii.sm))
                            .bg(if session.pragma_popover_open {
                                hover_bg
                            } else {
                                rgba(0x00000000).into()
                            })
                            .hover(move |s| s.bg(hover_bg))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(move |_window, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tokens_copy,
                                    pragma_tip.clone(),
                                    None,
                                    cx,
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    pragma_entity
                                        .update(cx, |s, cx| s.toggle_pragma_popover(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::Info.path())
                                    .size(px(13.5))
                                    .text_color(if session.pragma_popover_open {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.text_muted)
                                    }),
                            ),
                    )
                    .child(divider())
                    .child(
                        div()
                            .id(("sqlite-inspector-btn", tab_id.0))
                            .size(px(26.0))
                            .rounded(px(tokens.radii.sm))
                            .bg(if session.inspector_open {
                                hover_bg
                            } else {
                                rgba(0x00000000).into()
                            })
                            .hover(move |s| s.bg(hover_bg))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(move |_window, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tokens_copy,
                                    inspector_tip.clone(),
                                    None,
                                    cx,
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    inspector_entity
                                        .update(cx, |s, cx| s.toggle_inspector(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(if session.inspector_open {
                                        LucideIcon::PanelRightClose.path()
                                    } else {
                                        LucideIcon::PanelRight.path()
                                    })
                                    .size(px(14.0))
                                    .text_color(if session.inspector_open {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.text_muted)
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_pragma_popover(
        &self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let integrity_entity = entity.clone();
        let vacuum_entity = entity.clone();
        let analyze_entity = entity.clone();
        let close_entity = entity.clone();

        let rows: Vec<(&str, String)> = if let Some(p) = &session.pragma {
            vec![
                ("SQLite", p.sqlite_version.clone()),
                ("journal_mode", p.journal_mode.clone()),
                (
                    "foreign_keys",
                    if p.foreign_keys { "ON" } else { "OFF" }.to_string(),
                ),
                ("page_size", format!("{} B", p.page_size)),
                ("page_count", p.page_count.to_string()),
                ("encoding", p.encoding.clone()),
                ("busy_timeout", format!("{} ms", p.busy_timeout_ms)),
                ("schema_version", p.schema_version.to_string()),
            ]
        } else {
            Vec::new()
        };

        let mut card = div()
            .absolute()
            .top(px(44.0))
            .right(px(42.0))
            .w(px(300.0))
            .p(px(12.0))
            .rounded(px(tokens.radii.md))
            .border_1()
            .border_color(border)
            .bg(rgb(theme.bg_panel))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        card = card.child(
            div()
                .pb(px(6.0))
                .border_b_1()
                .border_color(border)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(i18n.t("sqlite.pragma.title")),
                )
                .child(
                    div()
                        .id(("sqlite-pragma-close", tab_id.0))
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
                                    .update(cx, |s, cx| s.toggle_pragma_popover(tab_id, cx));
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

        let mut grid = div().flex().flex_col().gap(px(4.0));
        for (key, value) in rows {
            grid = grid.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .child(div().text_color(rgb(theme.text_muted)).child(key))
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_color(rgb(theme.text))
                            .child(value),
                    ),
            );
        }
        card = card.child(grid);

        card = card.child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(border)
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    button(tokens, "Integrity".to_string(), ButtonTone::Secondary)
                        .h(px(24.0))
                        .px(px(8.0))
                        .flex_1()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                integrity_entity
                                    .update(cx, |s, cx| s.run_integrity_check(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                )
                .child(
                    button(tokens, "VACUUM".to_string(), ButtonTone::Secondary)
                        .h(px(24.0))
                        .px(px(8.0))
                        .flex_1()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                vacuum_entity.update(cx, |s, cx| s.run_vacuum(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                )
                .child(
                    button(tokens, "ANALYZE".to_string(), ButtonTone::Secondary)
                        .h(px(24.0))
                        .px(px(8.0))
                        .flex_1()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                analyze_entity.update(cx, |s, cx| s.run_analyze(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                ),
        );

        if let Some((msg, is_error)) = &session.pragma_feedback {
            card = card.child(
                div()
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(if *is_error {
                        rgb(theme.error)
                    } else {
                        rgb(theme.success)
                    })
                    .child(msg.clone()),
            );
        }

        motion::popover_zoom_enter(
            tokens,
            ("sqlite-pragma-popover", tab_id.0),
            card,
            -6.0,
            point(0.92, 0.0),
        )
    }

    pub(super) fn render_library_popover(
        &self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let open_entity = entity.clone();
        let create_entity = entity.clone();
        let close_entity = entity.clone();
        let entries = self.entity.read(cx).env.library_entries.clone();

        let mut card = div()
            .absolute()
            .top(px(44.0))
            .left(px(42.0))
            .w(px(340.0))
            .max_h(px(380.0))
            .p(px(12.0))
            .rounded(px(tokens.radii.md))
            .border_1()
            .border_color(border)
            .bg(rgb(theme.bg_panel))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        card = card.child(
            div()
                .pb(px(6.0))
                .border_b_1()
                .border_color(border)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(i18n.t("sqlite.library.title")),
                )
                .child(
                    div()
                        .id(("sqlite-lib-close", tab_id.0))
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
                                    .update(cx, |s, cx| s.toggle_library_popover(tab_id, cx));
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

        card = card.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    button(
                        tokens,
                        i18n.t("sqlite.library.open_existing"),
                        ButtonTone::Secondary,
                    )
                    .h(px(26.0))
                    .px(px(8.0))
                    .flex_1()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            open_entity.update(cx, |s, cx| s.request_open_file_picker(tab_id, cx));
                            cx.stop_propagation();
                        }),
                    ),
                )
                .child(
                    button(
                        tokens,
                        i18n.t("sqlite.library.create_new"),
                        ButtonTone::Primary,
                    )
                    .h(px(26.0))
                    .px(px(8.0))
                    .flex_1()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            create_entity.update(cx, |s, cx| s.request_create_database(tab_id, cx));
                            cx.stop_propagation();
                        }),
                    ),
                ),
        );

        if entries.is_empty() {
            card = card.child(
                div()
                    .py(px(12.0))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sqlite.library.empty")),
            );
        } else {
            let mut list = div()
                .id(("sqlite-lib-list", tab_id.0))
                .max_h(px(260.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(3.0));
            for (idx, item) in entries.into_iter().enumerate() {
                let open_item_entity = entity.clone();
                let pin_item_entity = entity.clone();
                let remove_item_entity = entity.clone();
                let path_open = item.path.clone();
                let name_open = item.name.clone();
                let mode_open = if item.default_read_only {
                    SqliteOpenMode::ReadOnly
                } else {
                    SqliteOpenMode::ReadWrite
                };
                let path_pin = item.path.clone();
                let name_pin = item.name.clone();
                let ro_pin = item.default_read_only;
                let path_rm = item.path.clone();
                let path_label = item.path.display().to_string();

                list = list.child(
                    div()
                        .id(("sqlite-lib-row", (tab_id.0 << 8) | idx as u64))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(tokens.radii.sm))
                        .hover(|s| s.bg(rgb(theme.bg_hover)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                open_item_entity.update(cx, |s, cx| {
                                    s.request_open_path(
                                        tab_id,
                                        path_open.clone(),
                                        Some(name_open.clone()),
                                        mode_open,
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
                                .flex_col()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(tokens.metrics.ui_text_xs))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text))
                                        .child(item.name),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(mono_font.clone())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(path_label),
                                ),
                        )
                        .child(
                            div()
                                .id(("sqlite-lib-pin", (tab_id.0 << 8) | idx as u64))
                                .size(px(20.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(rgb(theme.bg_card)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        pin_item_entity.update(cx, |s, cx| {
                                            s.request_toggle_pin_path(
                                                path_pin.clone(),
                                                name_pin.clone(),
                                                ro_pin,
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::Star.path())
                                        .size(px(12.0))
                                        .text_color(if item.pinned {
                                            rgb(theme.warning)
                                        } else {
                                            rgb(theme.text_muted)
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id(("sqlite-lib-rm", (tab_id.0 << 8) | idx as u64))
                                .size(px(20.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(rgb(theme.bg_card)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        remove_item_entity.update(cx, |s, cx| {
                                            s.request_remove_bookmark(path_rm.clone(), cx);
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
                );
            }
            card = card.child(list);
        }

        motion::popover_zoom_enter(
            tokens,
            ("sqlite-library-popover", tab_id.0),
            card,
            -6.0,
            point(0.12, 0.0),
        )
    }
}
